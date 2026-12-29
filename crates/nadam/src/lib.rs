mod signal;
mod spectrum;
mod transform;

pub use spectrum::FrequencyBin;

use std::error::Error;

pub fn transform(
    signal: &[f64],
    sampling_interval: f64,
) -> Result<Vec<FrequencyBin>, Box<dyn Error>> {
    // Step 1: Validate sampling interval
    if !sampling_interval.is_finite() || sampling_interval <= 0.0 {
        return Err("Sampling interval must be positive and finite".into());
    }

    // Step 2: Remove mean from the signal
    let mut centered = signal::preprocess(signal)?;

    // Step 3: Perform FFT
    let coefficients = transform::compute_fft(&mut centered)?;

    // Step 4: Extract frequency, amplitude and phase
    let bins = spectrum::extract_spectrum(&coefficients, signal.len(), sampling_interval);

    Ok(bins)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_transform() {
        let signal = vec![150.0, 100.0, 50.0, 100.0, 150.0, 100.0, 50.0, 100.0];

        let bins = transform(&signal, 1.0).unwrap();

        assert_eq!(bins.len(), 5);

        // Mean removed, so DC amplitude should be zero
        assert!(bins[0].amplitude.abs() < 1e-10);

        // Pattern repeats every 4 hours
        assert!((bins[2].frequency - 0.25).abs() < 1e-10);

        // Amplitude is 50 shipments
        assert!((bins[2].amplitude - 50.0).abs() < 1e-10);

        // Phase is zero
        assert!(bins[2].phase.abs() < 1e-10);
    }
}
