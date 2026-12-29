use realfft::{RealFftPlanner, num_complex::Complex};
use std::error::Error;

pub(crate) fn compute_fft(signal: &mut [f64]) -> Result<Vec<Complex<f64>>, Box<dyn Error>> {
    // 1. Create an FFT planner
    let mut planner = RealFftPlanner::<f64>::new();

    // 2. Prepare the forward FFT for this signal length
    let fft = planner.plan_fft_forward(signal.len());

    // 3. Allocate the output buffer
    let mut output = fft.make_output_vec();

    // 4. Perform the Fourier transformation
    fft.process(signal, &mut output)?;

    // 5. Return the complex frequency components
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_compute_fft() {
        let mut signal = vec![1.0, 0.0, -1.0, 0.0];

        let output = compute_fft(&mut signal).unwrap();

        assert_eq!(output.len(), 3);
        assert!((output[1].re - 2.0).abs() < 1e-10);
        assert!(output[1].im.abs() < 1e-10);
    }
}
