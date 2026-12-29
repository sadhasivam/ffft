use clap::{Parser, Subcommand};

#[derive(Debug, Parser)]
#[command(version, about)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Generate CSV files
    GenerateCsv,

    /// Generate FFT Frequency
    GenerateFrequency,

    /// Visualize FFT Frequence
    Visualize,
}
