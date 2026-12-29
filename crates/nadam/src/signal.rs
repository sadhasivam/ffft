use std::error::Error;

pub fn preprocess(signal: &[f64]) -> Result<Vec<f64>, Box<dyn Error>> {
    if signal.len() < 2 {
        return Err("Signal must contain at least two elements".into());
    }
    // 2. Reject NaN and infinite values using is_finite()
    if !signal.iter().all(|x| x.is_finite()) {
        return Err("Signal contains NaN or infinite values".into());
    }
    // 3. Calculate the arithmetic mean
    let mean = signal.iter().sum::<f64>() / (signal.len() as f64);

    // 4 & 5. Subtract the mean from each element and return a new Vec<f64>
    let centered = signal.iter().map(|&x| x - mean).collect();

    Ok(centered)
}
