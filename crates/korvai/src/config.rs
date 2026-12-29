use std::{env, error::Error, path::PathBuf};

use chrono::NaiveDateTime;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("Failed to read environment variable '{key}': {source}")]
    Environment {
        key: String,

        #[source]
        source: env::VarError,
    },
}

#[derive(Debug)]
pub struct AppConfig {
    pub nadai: nadai::config::Config,
    pub input_path: PathBuf,
}

impl AppConfig {
    pub fn load() -> Result<Self, Box<dyn Error>> {
        dotenvy::dotenv().ok();

        Ok(Self {
            nadai: nadai::config::Config::new(
                required_env("START_DATE")?.parse::<NaiveDateTime>()?,
                required_env("END_DATE")?.parse::<NaiveDateTime>()?,
                required_env("SHIPPER_COUNT")?.parse()?,
                required_env("SEED")?.parse()?,
            )?,
            input_path: required_env("INPUT_FILE")?.into(),
        })
    }
}

fn required_env(key: &str) -> Result<String, ConfigError> {
    env::var(key).map_err(|source| ConfigError::Environment {
        key: key.to_owned(),
        source,
    })
}
