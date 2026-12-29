use std::cmp::Ordering;
use std::collections::{BTreeMap, HashSet};
use std::error::Error;
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use chrono::{DateTime, Duration, Timelike, Utc};
use clap::Parser;
use nadam::FrequencyBin;
use plotly::{
    Plot, Scatter,
    common::{DashType, Line, Mode},
    layout::{Axis, HoverMode, Layout, Legend},
};

const MAX_SELECTED_BINS: usize = 5;
const SAMPLING_INTERVAL_HOURS: f64 = 1.0;
const FREQ_TOLERANCE: f64 = 1e-9;
const PERIOD_REL_TOLERANCE: f64 = 1e-6;
const PLOTLY_CDN_URL: &str = "https://cdn.plot.ly/plotly-3.0.1.min.js";
const CHART_4_ID: &str = "constituent-waves";
const CHART_5_ID: &str = "signal-reconstruction";

const WAVE_COLORS: [&str; MAX_SELECTED_BINS] = [
    "#257de0", "#f47230", "#00b894", "#f2a600", "#ee7fac",
];
const WAVE_DASHES: [DashType; MAX_SELECTED_BINS] = [
    DashType::Solid,
    DashType::Dash,
    DashType::Dot,
    DashType::DashDot,
    DashType::LongDash,
];
const ORIGINAL_COLOR: &str = "#257de0";
const RECONSTRUCTED_COLOR: &str = "#f47230";

#[derive(Debug, Parser)]
#[command(
    name = "ffft_charts_4_5",
    about = "Generate standalone companion HTML report containing FFFT Charts 4 and 5"
)]
struct Cli {
    /// Path to the shipment observations CSV
    shipments_csv: PathBuf,

    /// Path to the precomputed FFT frequency CSV
    frequency_csv: PathBuf,

    /// Path to the NEW standalone HTML report (refuses to overwrite existing files)
    output_html: PathBuf,
}

#[derive(Debug, Clone)]
struct HourlySeries {
    timestamps: Vec<DateTime<Utc>>,
    counts: Vec<f64>,
    mean: f64,
}

#[derive(Debug, Clone)]
struct FrequencyEntry {
    bin_index: usize,
    period_hours: Option<f64>,
    bin: FrequencyBin,
}

#[derive(Debug, Clone)]
struct ConstituentWave {
    bin_index: usize,
    frequency: f64,
    period_hours: f64,
    amplitude: f64,
    phase: f64,
    values: Vec<f64>,
}

#[derive(Debug, Clone)]
struct ReportData {
    series: HourlySeries,
    selected_waves: Vec<ConstituentWave>,
    reconstructed: Vec<f64>,
}

fn main() -> Result<(), Box<dyn Error>> {
    let cli = Cli::parse();

    let report = load_and_compute(&cli.shipments_csv, &cli.frequency_csv)?;
    let html = render_html_report(&report);
    write_new_file(&cli.output_html, &html)?;

    println!(
        "Charts 4 and 5 report generated: {} (N={} hours, mean={:.2}, selected {} non-DC {})",
        cli.output_html.display(),
        report.series.counts.len(),
        report.series.mean,
        report.selected_waves.len(),
        if report.selected_waves.len() == 1 {
            "bin"
        } else {
            "bins"
        }
    );

    Ok(())
}

fn load_and_compute(
    shipments_path: &Path,
    frequency_path: &Path,
) -> Result<ReportData, Box<dyn Error>> {
    let shipments_file = std::fs::File::open(shipments_path)
        .map_err(|e| format!("Failed to open shipments CSV '{}': {e}", shipments_path.display()))?;
    let series = parse_shipments_reader(shipments_file)?;

    let frequency_file = std::fs::File::open(frequency_path)
        .map_err(|e| format!("Failed to open frequency CSV '{}': {e}", frequency_path.display()))?;
    let bins = parse_frequencies_reader(frequency_file, series.counts.len())?;

    Ok(compute_report_data(series, &bins))
}

fn compute_report_data(series: HourlySeries, bins: &[FrequencyEntry]) -> ReportData {
    let selected_refs = select_top_non_dc_bins(bins);
    let selected_waves = compute_constituent_waves(&series, &selected_refs);
    let reconstructed = reconstruct_signal(series.mean, series.counts.len(), &selected_waves);

    ReportData {
        series,
        selected_waves,
        reconstructed,
    }
}

fn locate_required_header(
    headers: &csv::StringRecord,
    name: &str,
    csv_kind: &str,
) -> Result<usize, Box<dyn Error>> {
    let mut matches = headers
        .iter()
        .enumerate()
        .filter(|(_, h)| h.trim() == name)
        .map(|(i, _)| i);

    let first = matches.next().ok_or_else(|| {
        let actual: Vec<&str> = headers.iter().collect();
        format!("{csv_kind} CSV is missing required header '{name}' (found headers: {actual:?})")
    })?;

    if matches.next().is_some() {
        return Err(format!("{csv_kind} CSV contains duplicate header '{name}'").into());
    }

    Ok(first)
}

fn parse_shipments_reader<R: io::Read>(reader: R) -> Result<HourlySeries, Box<dyn Error>> {
    let mut csv_reader = csv::Reader::from_reader(reader);
    let headers = csv_reader.headers()?.clone();

    let shipper_col = locate_required_header(&headers, "shipper_id", "Shipments")?;
    let timestamp_col = locate_required_header(&headers, "timestamp_hour", "Shipments")?;
    let count_col = locate_required_header(&headers, "shipment_count", "Shipments")?;

    let mut seen_shipper_hours: HashSet<(String, DateTime<Utc>)> = HashSet::new();
    let mut hourly_counts: BTreeMap<DateTime<Utc>, u64> = BTreeMap::new();

    for (row_idx, record_result) in csv_reader.records().enumerate() {
        let line_no = row_idx + 2;
        let record = record_result
            .map_err(|e| format!("Failed to read shipments CSV row at line {line_no}: {e}"))?;

        let shipper_id = record
            .get(shipper_col)
            .ok_or_else(|| format!("Shipments CSV line {line_no}: missing shipper_id column"))?
            .trim();
        if shipper_id.is_empty() {
            return Err(format!("Shipments CSV line {line_no}: shipper_id must not be empty").into());
        }

        let ts_raw = record
            .get(timestamp_col)
            .ok_or_else(|| format!("Shipments CSV line {line_no}: missing timestamp_hour column"))?
            .trim();
        let ts_utc = DateTime::parse_from_rfc3339(ts_raw)
            .map_err(|e| {
                format!("Shipments CSV line {line_no}: invalid RFC3339 timestamp '{ts_raw}': {e}")
            })?
            .with_timezone(&Utc);

        if ts_utc.minute() != 0 || ts_utc.second() != 0 || ts_utc.nanosecond() != 0 {
            return Err(format!(
                "Shipments CSV line {line_no}: timestamp '{ts_raw}' is not aligned to an exact UTC hour"
            )
            .into());
        }

        let count_raw = record
            .get(count_col)
            .ok_or_else(|| format!("Shipments CSV line {line_no}: missing shipment_count column"))?
            .trim();
        let count: u64 = count_raw.parse().map_err(|e| {
            format!("Shipments CSV line {line_no}: invalid shipment_count '{count_raw}': {e}")
        })?;

        if !seen_shipper_hours.insert((shipper_id.to_owned(), ts_utc)) {
            return Err(format!(
                "Shipments CSV line {line_no}: duplicate entry for shipper '{shipper_id}' at UTC hour {}",
                ts_utc.to_rfc3339()
            )
            .into());
        }

        let entry = hourly_counts.entry(ts_utc).or_insert(0);
        *entry = entry.checked_add(count).ok_or_else(|| {
            format!(
                "Shipments CSV line {line_no}: shipment_count overflow at UTC hour {}",
                ts_utc.to_rfc3339()
            )
        })?;
    }

    if hourly_counts.is_empty() {
        return Err("Shipments CSV contains no data rows".into());
    }
    if hourly_counts.len() < 2 {
        return Err(
            "Shipments CSV must contain at least 2 distinct hourly timestamps to match an FFT window"
                .into(),
        );
    }

    let first_ts = *hourly_counts.keys().next().unwrap();
    let last_ts = *hourly_counts.keys().next_back().unwrap();
    let elapsed_span = last_ts - first_ts;
    let span_hours = elapsed_span.num_hours();
    if elapsed_span != Duration::hours(span_hours) || span_hours < 0 {
        return Err("Shipments timestamps are not aligned to whole UTC hours".into());
    }

    let expected_len = usize::try_from(span_hours + 1)
        .map_err(|_| "Shipments time window exceeds supported size")?;

    if hourly_counts.len() != expected_len {
        let mut missing_count = 0usize;
        let mut first_missing: Option<DateTime<Utc>> = None;
        for h in 0..=span_hours {
            let expected_ts = first_ts + Duration::hours(h);
            if !hourly_counts.contains_key(&expected_ts) {
                if first_missing.is_none() {
                    first_missing = Some(expected_ts);
                }
                missing_count += 1;
            }
        }
        return Err(format!(
            "Shipments CSV has {missing_count} missing UTC hour(s) between {} and {} (first gap at {})",
            first_ts.to_rfc3339(),
            last_ts.to_rfc3339(),
            first_missing.unwrap().to_rfc3339()
        )
        .into());
    }

    let timestamps: Vec<DateTime<Utc>> = hourly_counts.keys().copied().collect();
    let counts: Vec<f64> = hourly_counts.values().map(|&c| c as f64).collect();
    let mean = counts.iter().sum::<f64>() / (counts.len() as f64);

    Ok(HourlySeries {
        timestamps,
        counts,
        mean,
    })
}

fn parse_frequencies_reader<R: io::Read>(
    reader: R,
    signal_len: usize,
) -> Result<Vec<FrequencyEntry>, Box<dyn Error>> {
    if signal_len < 2 {
        return Err("Signal length must be at least 2".into());
    }

    let mut csv_reader = csv::Reader::from_reader(reader);
    let headers = csv_reader.headers()?.clone();

    let bin_index_col = locate_required_header(&headers, "BIN_INDEX", "Frequency")?;
    let period_col = locate_required_header(&headers, "PERIOD_HOURS", "Frequency")?;
    let frequency_col = locate_required_header(&headers, "FREQUENCY", "Frequency")?;
    let amplitude_col = locate_required_header(&headers, "AMPLITUDE", "Frequency")?;
    let phase_col = locate_required_header(&headers, "PHASE", "Frequency")?;

    let mut entries = Vec::new();

    for (row_idx, record_result) in csv_reader.records().enumerate() {
        let line_no = row_idx + 2;
        let record = record_result
            .map_err(|e| format!("Failed to read frequency CSV row at line {line_no}: {e}"))?;

        let bin_raw = record
            .get(bin_index_col)
            .ok_or_else(|| format!("Frequency CSV line {line_no}: missing BIN_INDEX column"))?
            .trim();
        let bin_index: usize = bin_raw.parse().map_err(|e| {
            format!("Frequency CSV line {line_no}: invalid BIN_INDEX '{bin_raw}': {e}")
        })?;

        let period_raw = record
            .get(period_col)
            .ok_or_else(|| format!("Frequency CSV line {line_no}: missing PERIOD_HOURS column"))?
            .trim();
        let period_hours = if period_raw.is_empty() {
            None
        } else {
            let p: f64 = period_raw.parse().map_err(|e| {
                format!("Frequency CSV line {line_no}: invalid PERIOD_HOURS '{period_raw}': {e}")
            })?;
            if !p.is_finite() || p <= 0.0 {
                return Err(format!(
                    "Frequency CSV line {line_no}: PERIOD_HOURS must be finite and positive (got {p})"
                )
                .into());
            }
            Some(p)
        };

        let freq_raw = record
            .get(frequency_col)
            .ok_or_else(|| format!("Frequency CSV line {line_no}: missing FREQUENCY column"))?
            .trim();
        let frequency: f64 = freq_raw.parse().map_err(|e| {
            format!("Frequency CSV line {line_no}: invalid FREQUENCY '{freq_raw}': {e}")
        })?;
        if !frequency.is_finite() || frequency < 0.0 {
            return Err(format!(
                "Frequency CSV line {line_no}: FREQUENCY must be finite and non-negative (got {frequency})"
            )
            .into());
        }

        let amp_raw = record
            .get(amplitude_col)
            .ok_or_else(|| format!("Frequency CSV line {line_no}: missing AMPLITUDE column"))?
            .trim();
        let amplitude: f64 = amp_raw.parse().map_err(|e| {
            format!("Frequency CSV line {line_no}: invalid AMPLITUDE '{amp_raw}': {e}")
        })?;
        if !amplitude.is_finite() || amplitude < 0.0 {
            return Err(format!(
                "Frequency CSV line {line_no}: AMPLITUDE must be finite and non-negative (got {amplitude})"
            )
            .into());
        }

        let phase_raw = record
            .get(phase_col)
            .ok_or_else(|| format!("Frequency CSV line {line_no}: missing PHASE column"))?
            .trim();
        let phase: f64 = phase_raw.parse().map_err(|e| {
            format!("Frequency CSV line {line_no}: invalid PHASE '{phase_raw}': {e}")
        })?;
        if !phase.is_finite() {
            return Err(
                format!("Frequency CSV line {line_no}: PHASE must be finite (got {phase})").into(),
            );
        }

        entries.push(FrequencyEntry {
            bin_index,
            period_hours,
            bin: FrequencyBin {
                frequency,
                amplitude,
                phase,
            },
        });
    }

    let expected_bins = signal_len / 2 + 1;
    if entries.len() != expected_bins {
        return Err(format!(
            "FFT window mismatch: shipments series has N={signal_len} hourly samples requiring floor(N/2)+1 = {expected_bins} frequency bins, but frequency CSV contains {} bin(s)",
            entries.len()
        )
        .into());
    }

    for (expected_k, entry) in entries.iter().enumerate() {
        let line_no = expected_k + 2;
        if entry.bin_index != expected_k {
            return Err(format!(
                "Frequency CSV line {line_no}: non-contiguous or out-of-order BIN_INDEX (expected {expected_k}, found {})",
                entry.bin_index
            )
            .into());
        }

        let expected_freq = (expected_k as f64) / ((signal_len as f64) * SAMPLING_INTERVAL_HOURS);
        if (entry.bin.frequency - expected_freq).abs() > FREQ_TOLERANCE {
            return Err(format!(
                "Frequency CSV line {line_no}: bin {expected_k} frequency mismatch for hourly sampling with N={signal_len} (expected k/N = {expected_freq:.12} cycles/hour, found {:.12})",
                entry.bin.frequency
            )
            .into());
        }

        if expected_k == 0 {
            if entry.period_hours.is_some() {
                return Err(format!(
                    "Frequency CSV line {line_no}: DC bin 0 must have an empty PERIOD_HOURS value"
                )
                .into());
            }
        } else if let Some(period) = entry.period_hours {
            let expected_period = 1.0 / expected_freq;
            let tol = PERIOD_REL_TOLERANCE * expected_period.max(1.0);
            if (period - expected_period).abs() > tol {
                return Err(format!(
                    "Frequency CSV line {line_no}: bin {expected_k} PERIOD_HOURS mismatch (expected {expected_period:.6}, found {period:.6})"
                )
                .into());
            }
        }
    }

    Ok(entries)
}

fn select_top_non_dc_bins(bins: &[FrequencyEntry]) -> Vec<&FrequencyEntry> {
    let mut non_dc: Vec<&FrequencyEntry> = bins.iter().filter(|e| e.bin_index != 0).collect();

    non_dc.sort_by(|a, b| {
        b.bin
            .amplitude
            .partial_cmp(&a.bin.amplitude)
            .unwrap_or(Ordering::Equal)
            .then_with(|| a.bin_index.cmp(&b.bin_index))
    });

    non_dc.truncate(MAX_SELECTED_BINS);
    non_dc
}

fn compute_constituent_waves(
    series: &HourlySeries,
    selected: &[&FrequencyEntry],
) -> Vec<ConstituentWave> {
    let first_ts = series.timestamps[0];
    let elapsed_hours: Vec<f64> = series
        .timestamps
        .iter()
        .map(|ts| (*ts - first_ts).num_hours() as f64)
        .collect();

    selected
        .iter()
        .map(|entry| {
            let frequency = entry.bin.frequency;
            let amplitude = entry.bin.amplitude;
            let phase = entry.bin.phase;
            let period_hours = entry.period_hours.unwrap_or(1.0 / frequency);

            let values = elapsed_hours
                .iter()
                .map(|&t| amplitude * (std::f64::consts::TAU * frequency * t + phase).cos())
                .collect();

            ConstituentWave {
                bin_index: entry.bin_index,
                frequency,
                period_hours,
                amplitude,
                phase,
                values,
            }
        })
        .collect()
}

fn reconstruct_signal(mean: f64, len: usize, waves: &[ConstituentWave]) -> Vec<f64> {
    (0..len)
        .map(|i| {
            let wave_sum: f64 = waves.iter().map(|w| w.values[i]).sum();
            mean + wave_sum
        })
        .collect()
}

fn build_chart_4(timestamps: &[String], waves: &[ConstituentWave]) -> Plot {
    let mut plot = Plot::new();

    for (idx, wave) in waves.iter().enumerate() {
        let color = WAVE_COLORS[idx % WAVE_COLORS.len()];
        let dash = WAVE_DASHES[idx % WAVE_DASHES.len()].clone();

        let legend_name = format!(
            "Bin {} | Period {:.2} h | Amp {:.2}",
            wave.bin_index, wave.period_hours, wave.amplitude
        );
        let hover_template = format!(
            "Deviation: %{{y:.2f}} | Phase: {:.4} rad<extra>Bin {}</extra>",
            wave.phase, wave.bin_index
        );

        let trace = Scatter::new(timestamps.to_vec(), wave.values.clone())
            .mode(Mode::Lines)
            .name(&legend_name)
            .line(Line::new().color(color).width(2.0).dash(dash))
            .hover_template(&hover_template);

        plot.add_trace(trace);
    }

    let layout = Layout::new()
        .title("Chart 4 — Individual Constituent Waves")
        .x_axis(Axis::new().title("Date and Time (UTC)"))
        .y_axis(
            Axis::new()
                .title("Signed Deviation from Mean (Shipments)")
                .zero_line(true)
                .zero_line_color("#94a3b8")
                .zero_line_width(1),
        )
        .hover_mode(HoverMode::XUnified)
        .show_legend(true)
        .legend(Legend::new())
        .height(460);

    plot.set_layout(layout);
    plot
}

fn build_chart_5(
    timestamps: &[String],
    original: &[f64],
    reconstructed: &[f64],
    selected_count: usize,
) -> Plot {
    let mut plot = Plot::new();

    let original_trace = Scatter::new(timestamps.to_vec(), original.to_vec())
        .mode(Mode::Lines)
        .name("Original Hourly Totals")
        .line(
            Line::new()
                .color(ORIGINAL_COLOR)
                .width(2.5)
                .dash(DashType::Solid),
        )
        .hover_template("%{y:.2f} shipments");

    let bin_word = if selected_count == 1 { "bin" } else { "bins" };
    let reconstructed_name = format!("Partial Reconstruction ({selected_count} {bin_word})");
    let reconstructed_trace = Scatter::new(timestamps.to_vec(), reconstructed.to_vec())
        .mode(Mode::Lines)
        .name(&reconstructed_name)
        .line(
            Line::new()
                .color(RECONSTRUCTED_COLOR)
                .width(2.5)
                .dash(DashType::Dash),
        )
        .hover_template("%{y:.2f} shipments");

    plot.add_trace(original_trace);
    plot.add_trace(reconstructed_trace);

    let layout = Layout::new()
        .title(format!(
            "Chart 5 — Original vs. Reconstructed Shipment Signal ({selected_count} {bin_word})"
        ))
        .x_axis(Axis::new().title("Date and Time (UTC)"))
        .y_axis(Axis::new().title("Shipment Count"))
        .hover_mode(HoverMode::XUnified)
        .show_legend(true)
        .legend(Legend::new())
        .height(440);

    plot.set_layout(layout);
    plot
}

fn render_html_report(report: &ReportData) -> String {
    let timestamps: Vec<String> = report
        .series
        .timestamps
        .iter()
        .map(|ts| ts.to_rfc3339())
        .collect();

    let chart_4 = build_chart_4(&timestamps, &report.selected_waves);
    let chart_5 = build_chart_5(
        &timestamps,
        &report.series.counts,
        &report.reconstructed,
        report.selected_waves.len(),
    );

    let selected_count = report.selected_waves.len();
    let bin_word = if selected_count == 1 { "bin" } else { "bins" };

    let mut table_rows = String::new();
    for (idx, wave) in report.selected_waves.iter().enumerate() {
        let swatch = WAVE_COLORS[idx % WAVE_COLORS.len()];
        table_rows.push_str(&format!(
            "<tr><td><span class=\"swatch\" style=\"background:{swatch};\"></span>Bin {}</td><td>{:.6}</td><td>{:.2}</td><td>{:.2}</td><td>{:.4}</td></tr>\n",
            wave.bin_index, wave.frequency, wave.period_hours, wave.amplitude, wave.phase
        ));
    }

    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
    <meta charset="UTF-8">
    <meta name="viewport" content="width=device-width, initial-scale=1.0">
    <title>FFFT — Siva Effect (Charts 4 &amp; 5)</title>
    <script src="{PLOTLY_CDN_URL}"></script>
    <style>
        body {{
            font-family: Arial, sans-serif;
            background: #f5f7fa;
            margin: 30px;
            color: #172b4d;
        }}
        .subtitle {{
            color: #42526e;
            margin-top: 4px;
            margin-bottom: 24px;
        }}
        .chart {{
            background: white;
            padding: 20px;
            margin-bottom: 25px;
            border-radius: 12px;
            box-shadow: 0 2px 8px #00000010;
        }}
        details.bin-table {{
            margin-top: 12px;
            font-size: 13px;
            color: #42526e;
        }}
        details.bin-table summary {{
            cursor: pointer;
            font-weight: 600;
            color: #172b4d;
        }}
        details.bin-table table {{
            width: 100%;
            border-collapse: collapse;
            margin-top: 10px;
        }}
        details.bin-table th,
        details.bin-table td {{
            text-align: left;
            padding: 6px 10px;
            border-bottom: 1px solid #e2e8f0;
            font-variant-numeric: tabular-nums;
        }}
        .swatch {{
            display: inline-block;
            width: 10px;
            height: 10px;
            border-radius: 2px;
            margin-right: 6px;
            vertical-align: middle;
        }}
    </style>
</head>
<body>
    <h1>FFFT — Siva Effect</h1>
    <p class="subtitle">
        Constituent Waves &amp; Partial Signal Reconstruction &mdash;
        N = {n} hourly samples, mean baseline = {mean:.2} shipments,
        top {selected_count} non-DC {bin_word}
    </p>

    <div class="chart">
        {chart_4_html}
        <details class="bin-table">
            <summary>Selected constituent bins ({selected_count} non-DC {bin_word})</summary>
            <table>
                <thead>
                    <tr>
                        <th>Bin Index</th>
                        <th>Frequency (cycles/hr)</th>
                        <th>Period (hours)</th>
                        <th>Amplitude</th>
                        <th>Phase (rad)</th>
                    </tr>
                </thead>
                <tbody>
                    {table_rows}
                </tbody>
            </table>
        </details>
    </div>

    <div class="chart">
        {chart_5_html}
    </div>
</body>
</html>
"#,
        n = report.series.counts.len(),
        mean = report.series.mean,
        chart_4_html = chart_4.to_inline_html(Some(CHART_4_ID)),
        chart_5_html = chart_5.to_inline_html(Some(CHART_5_ID)),
    )
}

fn write_new_file(path: &Path, contents: &str) -> Result<(), Box<dyn Error>> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| {
            if e.kind() == io::ErrorKind::AlreadyExists {
                format!(
                    "Refusing to overwrite existing output file '{}'",
                    path.display()
                )
            } else {
                format!("Failed to create output file '{}': {e}", path.display())
            }
        })?;

    file.write_all(contents.as_bytes())?;
    file.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::FRAC_PI_2;

    fn make_shipments_csv(counts: &[u64]) -> String {
        let start = DateTime::parse_from_rfc3339("2026-11-21T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let mut csv = String::from("shipper_id,timestamp_hour,shipment_count\n");
        for (i, &c) in counts.iter().enumerate() {
            let ts = start + Duration::hours(i as i64);
            csv.push_str(&format!("SHP001,{},{c}\n", ts.to_rfc3339()));
        }
        csv
    }

    fn make_frequencies_csv_from_signal(signal: &[f64]) -> String {
        let bins = nadam::transform(signal, SAMPLING_INTERVAL_HOURS).unwrap();
        let mut csv = String::from("BIN_INDEX,PERIOD_HOURS,FREQUENCY,AMPLITUDE,PHASE\n");
        for (k, bin) in bins.iter().enumerate() {
            let period = if bin.frequency > 0.0 {
                format!("{}", 1.0 / bin.frequency)
            } else {
                String::new()
            };
            csv.push_str(&format!(
                "{k},{period},{},{},{}\n",
                bin.frequency, bin.amplitude, bin.phase
            ));
        }
        csv
    }

    #[test]
    fn canonical_4_hour_cosine_wave_and_exact_recovery() {
        let counts = [150_u64, 100, 50, 100, 150, 100, 50, 100];
        let signal: Vec<f64> = counts.iter().map(|&c| c as f64).collect();

        let series = parse_shipments_reader(make_shipments_csv(&counts).as_bytes()).unwrap();
        let bins =
            parse_frequencies_reader(make_frequencies_csv_from_signal(&signal).as_bytes(), counts.len())
                .unwrap();

        assert!((series.mean - 100.0).abs() < 1e-12);
        assert_eq!(bins.len(), 5);
        assert!((bins[2].bin.frequency - 0.25).abs() < 1e-12);
        assert!((bins[2].bin.amplitude - 50.0).abs() < 1e-12);
        assert!(bins[2].bin.phase.abs() < 1e-12);

        let report = compute_report_data(series, &bins);
        assert_eq!(report.selected_waves.len(), 4); // N=8 has 4 non-DC bins (< 5)

        let strongest = &report.selected_waves[0];
        assert_eq!(strongest.bin_index, 2);
        let expected_prefix = [50.0, 0.0, -50.0, 0.0];
        for (i, &exp) in expected_prefix.iter().enumerate() {
            assert!(
                (strongest.values[i] - exp).abs() < 1e-8,
                "wave[{i}] = {}, expected {exp}",
                strongest.values[i]
            );
        }

        for (i, (&orig, &recon)) in report
            .series
            .counts
            .iter()
            .zip(report.reconstructed.iter())
            .enumerate()
        {
            assert!(
                (orig - recon).abs() < 1e-8,
                "reconstructed[{i}] = {recon}, expected {orig}"
            );
        }
    }

    #[test]
    fn nonzero_phase_sine_and_general_phase_recovery() {
        // Shifted 4-hour wave: phase = -pi/2 on bin 2
        let counts = [100_u64, 150, 100, 50, 100, 150, 100, 50];
        let signal: Vec<f64> = counts.iter().map(|&c| c as f64).collect();

        let series = parse_shipments_reader(make_shipments_csv(&counts).as_bytes()).unwrap();
        let bins =
            parse_frequencies_reader(make_frequencies_csv_from_signal(&signal).as_bytes(), counts.len())
                .unwrap();

        assert!((bins[2].bin.phase + FRAC_PI_2).abs() < 1e-10);

        let report = compute_report_data(series, &bins);
        assert_eq!(report.selected_waves[0].bin_index, 2);
        for (i, (&orig, &recon)) in report
            .series
            .counts
            .iter()
            .zip(report.reconstructed.iter())
            .enumerate()
        {
            assert!(
                (orig - recon).abs() < 1e-8,
                "phase-shifted reconstructed[{i}] = {recon}, expected {orig}"
            );
        }

        // General arbitrary nonzero phase on two components (N = 16)
        let n = 16usize;
        let start = DateTime::parse_from_rfc3339("2026-11-21T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let timestamps: Vec<DateTime<Utc>> =
            (0..n).map(|i| start + Duration::hours(i as i64)).collect();
        let synthetic: Vec<f64> = (0..n)
            .map(|i| {
                let t = i as f64;
                250.0
                    + 35.0 * (std::f64::consts::TAU * (1.0 / 16.0) * t + 0.85).cos()
                    + 18.0 * (std::f64::consts::TAU * (3.0 / 16.0) * t - 1.23).cos()
            })
            .collect();
        let mean = synthetic.iter().sum::<f64>() / (n as f64);
        let synthetic_series = HourlySeries {
            timestamps,
            counts: synthetic.clone(),
            mean,
        };
        let synthetic_bins =
            parse_frequencies_reader(make_frequencies_csv_from_signal(&synthetic).as_bytes(), n)
                .unwrap();
        let synthetic_report = compute_report_data(synthetic_series, &synthetic_bins);

        assert_eq!(synthetic_report.selected_waves.len(), MAX_SELECTED_BINS);
        assert_eq!(synthetic_report.selected_waves[0].bin_index, 1);
        assert_eq!(synthetic_report.selected_waves[1].bin_index, 3);
        for (i, (&orig, &recon)) in synthetic
            .iter()
            .zip(synthetic_report.reconstructed.iter())
            .enumerate()
        {
            assert!(
                (orig - recon).abs() < 1e-8,
                "general-phase reconstructed[{i}] = {recon}, expected {orig}"
            );
        }
    }

    #[test]
    fn constant_counts_recover_flat_baseline() {
        let counts = [100_u64; 12];
        let signal: Vec<f64> = counts.iter().map(|&c| c as f64).collect();

        let series = parse_shipments_reader(make_shipments_csv(&counts).as_bytes()).unwrap();
        let bins =
            parse_frequencies_reader(make_frequencies_csv_from_signal(&signal).as_bytes(), counts.len())
                .unwrap();

        let report = compute_report_data(series, &bins);
        assert_eq!(report.selected_waves.len(), MAX_SELECTED_BINS);
        for wave in &report.selected_waves {
            assert!(wave.amplitude.abs() < 1e-10);
            for &v in &wave.values {
                assert!(v.abs() < 1e-10);
            }
        }
        for &recon in &report.reconstructed {
            assert!((recon - 100.0).abs() < 1e-8);
        }
    }

    #[test]
    fn dc_excluded_ties_broken_by_ascending_bin_and_original_order_preserved() {
        let freq_csv = "\
BIN_INDEX,PERIOD_HOURS,FREQUENCY,AMPLITUDE,PHASE
0,,0.0,99999.0,0.0
1,12.0,0.08333333333333333,10.0,0.1
2,6.0,0.16666666666666666,25.0,0.2
3,4.0,0.25,25.0,0.3
4,3.0,0.3333333333333333,50.0,0.4
5,2.4,0.4166666666666667,25.0,0.5
6,2.0,0.5,5.0,3.141592653589793
";
        let bins = parse_frequencies_reader(freq_csv.as_bytes(), 12).unwrap();
        let selected = select_top_non_dc_bins(&bins);

        let selected_indices: Vec<usize> = selected.iter().map(|b| b.bin_index).collect();
        assert_eq!(selected_indices, vec![4, 2, 3, 5, 1]);
        assert!(!selected_indices.contains(&0));

        // Original bin order must remain untouched (0..=6)
        let original_indices: Vec<usize> = bins.iter().map(|b| b.bin_index).collect();
        assert_eq!(original_indices, vec![0, 1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn fewer_than_five_non_dc_bins_and_singular_plural_labels() {
        // N = 4 => 3 bins (0, 1, 2) => 2 non-DC bins
        let counts_4 = [10_u64, 20, 30, 20];
        let signal_4: Vec<f64> = counts_4.iter().map(|&c| c as f64).collect();
        let series_4 = parse_shipments_reader(make_shipments_csv(&counts_4).as_bytes()).unwrap();
        let bins_4 =
            parse_frequencies_reader(make_frequencies_csv_from_signal(&signal_4).as_bytes(), 4)
                .unwrap();
        let report_4 = compute_report_data(series_4, &bins_4);
        assert_eq!(report_4.selected_waves.len(), 2);
        let html_4 = render_html_report(&report_4);
        assert!(html_4.contains("Partial Reconstruction (2 bins)"));

        // N = 2 => 2 bins (0, 1) => 1 non-DC bin
        let counts_2 = [10_u64, 30];
        let signal_2: Vec<f64> = counts_2.iter().map(|&c| c as f64).collect();
        let series_2 = parse_shipments_reader(make_shipments_csv(&counts_2).as_bytes()).unwrap();
        let bins_2 =
            parse_frequencies_reader(make_frequencies_csv_from_signal(&signal_2).as_bytes(), 2)
                .unwrap();
        let report_2 = compute_report_data(series_2, &bins_2);
        assert_eq!(report_2.selected_waves.len(), 1);
        assert!((report_2.reconstructed[0] - 10.0).abs() < 1e-8);
        assert!((report_2.reconstructed[1] - 30.0).abs() < 1e-8);
        let html_2 = render_html_report(&report_2);
        assert!(html_2.contains("Partial Reconstruction (1 bin)"));
    }

    #[test]
    fn sums_multi_shipper_counts_chronologically_regardless_of_row_order() {
        let csv = "\
shipment_count,timestamp_hour,shipper_id
40,2026-11-21T01:00:00Z,SHP002
10,2026-11-21T00:00:00Z,SHP001
30,2026-11-21T00:00:00Z,SHP002
20,2026-11-21T01:00:00Z,SHP001
";
        let series = parse_shipments_reader(csv.as_bytes()).unwrap();
        assert_eq!(series.counts, vec![40.0, 60.0]);
        assert!((series.mean - 50.0).abs() < 1e-12);
    }

    #[test]
    fn rejects_duplicates_misalignment_gaps_and_window_mismatches() {
        // Duplicate shipper-hour
        let dup_csv = "\
shipper_id,timestamp_hour,shipment_count
SHP001,2026-11-21T00:00:00Z,10
SHP001,2026-11-21T00:00:00Z,20
SHP001,2026-11-21T01:00:00Z,30
";
        assert!(parse_shipments_reader(dup_csv.as_bytes()).is_err());

        // Non-hour-aligned timestamp
        let misaligned_csv = "\
shipper_id,timestamp_hour,shipment_count
SHP001,2026-11-21T00:00:00Z,10
SHP001,2026-11-21T00:30:00Z,20
";
        assert!(parse_shipments_reader(misaligned_csv.as_bytes()).is_err());

        // Missing hour (gap)
        let gap_csv = "\
shipper_id,timestamp_hour,shipment_count
SHP001,2026-11-21T00:00:00Z,10
SHP001,2026-11-21T02:00:00Z,20
";
        assert!(parse_shipments_reader(gap_csv.as_bytes()).is_err());

        // Wrong bin count (3 bins for N=8, which needs 5)
        let wrong_count_freq = "\
BIN_INDEX,PERIOD_HOURS,FREQUENCY,AMPLITUDE,PHASE
0,,0.0,0.0,0.0
1,8.0,0.125,10.0,0.0
2,4.0,0.25,20.0,0.0
";
        assert!(parse_frequencies_reader(wrong_count_freq.as_bytes(), 8).is_err());

        // Non-contiguous bin index
        let non_contig_freq = "\
BIN_INDEX,PERIOD_HOURS,FREQUENCY,AMPLITUDE,PHASE
0,,0.0,0.0,0.0
2,4.0,0.25,10.0,0.0
3,2.0,0.5,20.0,0.0
";
        assert!(parse_frequencies_reader(non_contig_freq.as_bytes(), 4).is_err());

        // Frequency mismatch (cycles/day instead of cycles/hour, or wrong N)
        let wrong_freq = "\
BIN_INDEX,PERIOD_HOURS,FREQUENCY,AMPLITUDE,PHASE
0,,0.0,0.0,0.0
1,4.0,6.0,10.0,0.0
2,2.0,12.0,20.0,0.0
";
        assert!(parse_frequencies_reader(wrong_freq.as_bytes(), 4).is_err());

        // Missing header
        let missing_header = "foo,bar,baz\n1,2,3\n";
        assert!(parse_shipments_reader(missing_header.as_bytes()).is_err());
        assert!(parse_frequencies_reader(missing_header.as_bytes(), 4).is_err());
    }

    #[test]
    fn write_new_file_refuses_overwrite() {
        let dir = std::env::temp_dir().join(format!(
            "ffft_charts_4_5_test_{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("no_overwrite.html");
        let _ = std::fs::remove_file(&target);

        write_new_file(&target, "first").unwrap();
        let err = write_new_file(&target, "second").unwrap_err();
        assert!(err.to_string().contains("Refusing to overwrite"));
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "first");

        let _ = std::fs::remove_file(&target);
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn html_contains_only_charts_4_and_5_with_expected_metadata_and_no_forecast_label() {
        let counts = [150_u64, 100, 50, 100, 150, 100, 50, 100];
        let signal: Vec<f64> = counts.iter().map(|&c| c as f64).collect();
        let series = parse_shipments_reader(make_shipments_csv(&counts).as_bytes()).unwrap();
        let bins =
            parse_frequencies_reader(make_frequencies_csv_from_signal(&signal).as_bytes(), counts.len())
                .unwrap();
        let report = compute_report_data(series, &bins);
        let html = render_html_report(&report);

        assert!(html.contains(PLOTLY_CDN_URL));
        assert!(html.contains(&format!("id=\"{CHART_4_ID}\"")));
        assert!(html.contains(&format!("id=\"{CHART_5_ID}\"")));
        assert!(!html.contains("id=\"signal\""));
        assert!(!html.contains("id=\"frequency\""));
        assert!(!html.contains("id=\"period\""));
        assert!(html.contains("Bin 2 | Period 4.00 h | Amp 50.00"));
        assert!(html.contains("Phase: 0.0000 rad"));
        assert!(html.contains("Original Hourly Totals"));
        assert!(html.contains("Partial Reconstruction (4 bins)"));
        assert!(!html.to_lowercase().contains("forecast"));
    }

    #[test]
    fn workspace_noisy_data_produces_valid_partial_approximation_and_rejects_mismatched_csv() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let workspace_root = manifest_dir.parent().unwrap().parent().unwrap();
        let shipments = workspace_root.join("data/shipments.csv");
        let frequencies = workspace_root.join("data/frequencies.csv");
        let mismatched = workspace_root.join("data/frequence.csv");

        if shipments.exists() && frequencies.exists() {
            let report = load_and_compute(&shipments, &frequencies).unwrap();
            assert_eq!(report.series.counts.len(), 24);
            assert_eq!(report.selected_waves.len(), MAX_SELECTED_BINS);
            assert!(report.selected_waves.iter().all(|w| w.bin_index != 0));

            // Mean of partial reconstruction equals original mean (every non-DC cosine averages to 0 over N)
            let recon_mean =
                report.reconstructed.iter().sum::<f64>() / (report.reconstructed.len() as f64);
            assert!((recon_mean - report.series.mean).abs() < 1e-8);

            // Noisy 24-hour data with only 5 of 12 non-DC bins is an approximation, not exact
            let max_err = report
                .series
                .counts
                .iter()
                .zip(report.reconstructed.iter())
                .map(|(a, b)| (a - b).abs())
                .fold(0.0_f64, f64::max);
            assert!(max_err > 1.0, "expected partial approximation error on noisy data");
        }

        if shipments.exists() && mismatched.exists() {
            assert!(load_and_compute(&shipments, &mismatched).is_err());
        }
    }
}
