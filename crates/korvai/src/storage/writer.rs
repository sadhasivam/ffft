use std::{error::Error, path::Path};

use csv::Writer;
use serde::Serialize;

pub(crate) fn write_rows<T: Serialize, P: AsRef<Path>>(
    path: P,
    rows: impl IntoIterator<Item = T>,
) -> Result<(), Box<dyn Error>> {
    let mut writer = Writer::from_path(path)?;

    for row in rows {
        writer.serialize(row)?;
    }
    writer.flush()?;
    Ok(())
}
