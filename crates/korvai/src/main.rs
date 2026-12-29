mod cli;
mod commands;
mod config;
mod storage;

use crate::cli::Cli;
use crate::cli::Command;
use clap::Parser;
use config::AppConfig;
use std::error::Error;

fn main() -> Result<(), Box<dyn Error>> {
    dotenvy::dotenv().ok();
    let cli = Cli::parse();

    let app_config = AppConfig::load()?;

    match cli.command {
        Command::GenerateCsv => commands::generate_csv::execute(&app_config)?,
        Command::GenerateFrequency => commands::generate_frequency::execute(&app_config)?,
        Command::Visualize => commands::visualize::execute(&app_config)?,
    };

    Ok(())
}
