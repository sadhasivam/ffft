use std::{error::Error, path::Path};

use serde::de::DeserializeOwned;

pub fn read_rows<T: DeserializeOwned, P: AsRef<Path>>(path: P) -> Result<Vec<T>, Box<dyn Error>> {
    let mut reader = csv::Reader::from_path(path)?;

    let rows = reader.deserialize::<T>().collect::<Result<Vec<T>, _>>()?;

    Ok(rows)
}
