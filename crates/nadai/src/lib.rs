pub mod config;

use std::error::Error;

use chrono::{DateTime, Duration, Utc};
use rand::{RngExt, SeedableRng};
use rand_chacha::ChaCha8Rng;
use serde::Serialize;

use crate::config::Config;

#[derive(Debug, Clone, Serialize)]
pub struct ShipmentObservation {
    pub shipper_id: String,
    pub timestamp_hour: DateTime<Utc>,
    pub shipment_count: u64,
}

pub fn generate(config: &Config) -> Result<Vec<ShipmentObservation>, Box<dyn Error>> {
    let mut shipment_observation: Vec<ShipmentObservation> = Vec::new();

    let hours = (config.end_datetime - config.start_datetime)
        .num_hours()
        .max(0);

    // Master RNG to randomly pick how many shippers to generate (1..=max_shippers)
    let mut master_rng = ChaCha8Rng::seed_from_u64(config.seed as u64);
    let active_shippers = if config.shipper_count <= 1 {
        config.shipper_count.max(0)
    } else {
        master_rng.random_range(1..=config.shipper_count)
    };

    for id in 1..=active_shippers {
        let mut rng = ChaCha8Rng::seed_from_u64(config.seed as u64);
        rng.set_stream(id as u64);

        for h in 0..hours {
            let ts = config.start_datetime + Duration::hours(h);
            let shipment_count = rng.random_range(0u32..=10_000);
            shipment_observation.push(ShipmentObservation {
                shipper_id: format!("SHP{id:03}"),
                timestamp_hour: ts.and_utc(),
                shipment_count: u64::from(shipment_count),
            });
        }
    }

    println!(
        "shipments.csv: {active_shippers} shippers x {hours} hours = {} rows",
        hours as u128 * active_shippers as u128
    );

    Ok(shipment_observation)
}
