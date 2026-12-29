use std::error::Error;

use chrono::NaiveDateTime;

#[derive(Debug)]
pub struct Config {
    pub start_datetime: NaiveDateTime,
    pub end_datetime: NaiveDateTime,
    pub shipper_count: usize,
    pub seed: u64,
}

impl Config {
    pub fn new(
        start_datetime: NaiveDateTime,
        end_datetime: NaiveDateTime,
        shipper_count: usize,
        seed: u64,
    ) -> Result<Self, Box<dyn Error>> {
        let config = Self {
            start_datetime,
            end_datetime,
            shipper_count,
            seed,
        };
        config.validate()?;
        Ok(config)
    }

    fn validate(&self) -> Result<(), Box<dyn Error>> {
        if self.start_datetime > self.end_datetime {
            return Err("Start date must not be exceed end date".into());
        }

        if self.shipper_count == 0 {
            return Err("Shipper count must be greater than zero".into());
        }

        Ok(())
    }
}
