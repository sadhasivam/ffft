use crate::config::AppConfig;
use std::{collections::BTreeMap, error::Error};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub(crate) struct FrequencyRecord {
    pub(crate) bin_index: usize,
    pub(crate) period_hours: Option<f64>,
    pub(crate) frequency: f64,
    pub(crate) amplitude: f64,
    pub(crate) phase: f64,
}
#[derive(Debug, Deserialize)]
pub struct SignalRow {
    pub timestamp_hour: DateTime<Utc>,
    pub shipment_count: u64,
}

const SAMPLING_INTERVAL: f64 = 1.0;
const FREQUENCY_FILE: &str = "./data/frequencies.csv";

pub fn execute(config: &AppConfig) -> Result<(), Box<dyn Error>> {
    let rows: Vec<SignalRow> = crate::storage::reader::read_rows(&config.input_path)?;

    // Step 1: Aggregate shipment counts by timestamp
    let mut hourly_counts: BTreeMap<DateTime<Utc>, u64> = BTreeMap::new();

    for row in &rows {
        *hourly_counts.entry(row.timestamp_hour).or_default() += row.shipment_count;
    }

    // Step 2: Extract chronologically ordered counts
    let signal: Vec<f64> = build_signal(&rows, config)?;
    let frequence_bin = nadam::transform(&signal, SAMPLING_INTERVAL)?;

    let mut frequency_record: Vec<FrequencyRecord> = Vec::with_capacity(frequence_bin.len());
    for (bin_index, bin) in frequence_bin.iter().enumerate() {
        let period_hours = if bin.frequency > 0.0 {
            Some(1.0 / bin.frequency)
        } else {
            None
        };

        frequency_record.push(FrequencyRecord {
            bin_index: bin_index,
            period_hours: period_hours,
            frequency: bin.frequency,
            amplitude: bin.amplitude,
            phase: bin.phase,
        });
    }

    crate::storage::writer::write_rows(FREQUENCY_FILE, frequency_record)?;

    println!("Shipment Frequence Generated {FREQUENCY_FILE}");
    Ok(())
}

fn build_signal(rows: &[SignalRow], config: &AppConfig) -> Result<Vec<f64>, Box<dyn Error>> {
    let start = config.nadai.start_datetime.and_utc();
    let end = config.nadai.end_datetime.and_utc();
    let total_hours = (end - start).num_hours() as usize;
    // Initialize every expected hour with zero
    let mut counts = vec![0_u64; total_hours];
    for row in rows {
        let timestamp = row.timestamp_hour;

        if timestamp < start || timestamp >= end {
            return Err(format!("Timestamp outside observation window: {timestamp}").into());
        }
        let elapsed = timestamp - start;
        let index = elapsed.num_hours() as usize;

        if elapsed != chrono::Duration::hours(index as i64) {
            return Err(format!("Timestamp is not aligned to an hour: {timestamp}").into());
        }
        counts[index] = counts[index]
            .checked_add(row.shipment_count)
            .ok_or("Shipment count overflow")?;
    }

    Ok(counts.into_iter().map(|count| count as f64).collect())
}
