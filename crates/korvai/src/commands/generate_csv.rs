use nadai::ShipmentObservation;

use crate::{config::AppConfig, storage};
use std::error::Error;

pub fn execute(config: &AppConfig) -> Result<(), Box<dyn Error>> {
    let shipment_observation: Vec<ShipmentObservation> = nadai::generate(&config.nadai)?;
    storage::writer::write_rows(&config.input_path, shipment_observation)?;
    println!(
        "\nSynth Shipment Observation Data Created. {:#?}",
        &config.input_path
    );
    Ok(())
}
