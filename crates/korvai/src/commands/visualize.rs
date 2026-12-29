use plotly::{
    Plot, Scatter,
    common::Mode,
    layout::{Axis, Layout},
};

use std::{collections::BTreeMap, error::Error, fs};

use chrono::{DateTime, Utc};

use crate::config::AppConfig;
use crate::storage::reader::read_rows;

// Adjust these imports to your module structure
use super::generate_frequency::{FrequencyRecord, SignalRow};

const FREQUENCY_FILE: &str = "data/frequencies.csv";
const OUTPUT_FILE: &str = "data/spectrum.html";

pub(crate) fn execute(config: &AppConfig) -> Result<(), Box<dyn Error>> {
    let rows: Vec<SignalRow> = read_rows(&config.input_path)?;

    let frequencies: Vec<FrequencyRecord> = read_rows(FREQUENCY_FILE)?;

    // Aggregate shipment counts chronologically
    let mut hourly_counts: BTreeMap<DateTime<Utc>, u64> = BTreeMap::new();

    for row in &rows {
        *hourly_counts.entry(row.timestamp_hour).or_default() += row.shipment_count;
    }

    let timestamps: Vec<String> = hourly_counts
        .keys()
        .map(|timestamp| timestamp.to_rfc3339())
        .collect();

    let counts: Vec<f64> = hourly_counts.values().map(|&count| count as f64).collect();

    // Prepare frequency-domain data
    let cycles_per_day: Vec<f64> = frequencies.iter().map(|bin| bin.frequency * 24.0).collect();

    let amplitudes: Vec<f64> = frequencies.iter().map(|bin| bin.amplitude).collect();

    // Exclude DC component for period visualization
    let (periods, period_amplitudes): (Vec<f64>, Vec<f64>) = frequencies
        .iter()
        .filter_map(|bin| bin.period_hours.map(|p| (p, bin.amplitude)))
        .unzip();

    // Generate individual charts
    let signal_plot = create_plot(
        timestamps,
        counts,
        "Time Domain — Shipment Activity",
        "Date and Time (UTC)",
        "Shipment Count",
    );

    let frequency_plot = create_plot(
        cycles_per_day,
        amplitudes,
        "Frequency Domain — FFT Spectrum",
        "Cycles per Day",
        "Amplitude",
    );

    let period_plot = create_plot(
        periods,
        period_amplitudes,
        "Period Domain — Recurring Patterns",
        "Period (Hours)",
        "Amplitude",
    );

    // Combine charts into one HTML page
    let html = format!(
        r#"<!DOCTYPE html>
        <html>
        <head>
            <meta charset="UTF-8">
            <title>FFFT — Siva Effect</title>
            <script src="https://cdn.plot.ly/plotly-3.0.1.min.js"></script>
            <style>
                body {{
                    font-family: Arial, sans-serif;
                    background: #f5f7fa;
                    margin: 30px;
                    color: #172b4d;
                }}
                .chart {{
                    background: white;
                    padding: 20px;
                    margin-bottom: 25px;
                    border-radius: 12px;
                    box-shadow: 0 2px 8px #00000010;
                }}
            </style>
        </head>
        <body>
            <h1>FFFT — Siva Effect</h1>
            <p>Shipment Frequency Analysis</p>

            <div class="chart">{}</div>
            <div class="chart">{}</div>
            <div class="chart">{}</div>
        </body>
        </html>"#,
        signal_plot.to_inline_html(Some("signal")),
        frequency_plot.to_inline_html(Some("frequency")),
        period_plot.to_inline_html(Some("period")),
    );

    fs::write(OUTPUT_FILE, html)?;

    println!("Visualization generated: {OUTPUT_FILE}");

    Ok(())
}

fn create_plot<T>(x: Vec<T>, y: Vec<f64>, title: &str, x_label: &str, y_label: &str) -> Plot
where
    T: serde::Serialize + Clone + 'static,
{
    let mut plot = Plot::new();

    let trace = Scatter::new(x, y).mode(Mode::LinesMarkers);

    let layout = Layout::new()
        .title(title)
        .x_axis(Axis::new().title(x_label))
        .y_axis(Axis::new().title(y_label))
        .height(400);

    plot.add_trace(trace);
    plot.set_layout(layout);

    plot
}
