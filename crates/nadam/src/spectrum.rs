use realfft::num_complex::Complex;

#[derive(Debug, Clone)]
pub struct FrequencyBin {
    pub frequency: f64,
    pub amplitude: f64,
    pub phase: f64,
}

pub(crate) fn extract_spectrum(
    coefficients: &[Complex<f64>],
    signal_length: usize,
    sampling_interval: f64,
) -> Vec<FrequencyBin> {
    let n = signal_length as f64;

    coefficients
        .iter()
        .enumerate()
        .map(|(k, coefficient)| {
            // Frequency in cycles per sampling time unit
            let frequency = k as f64 / (n * sampling_interval);

            // Identify DC and Nyquist bins
            let is_dc = k == 0;
            let is_nyquist = signal_length % 2 == 0 && k == signal_length / 2;

            // Normalize one-sided amplitude
            let multiplier = if is_dc || is_nyquist { 1.0 } else { 2.0 };

            let amplitude = multiplier * coefficient.norm() / n;

            // Phase angle in radians
            let phase = coefficient.arg();

            FrequencyBin {
                frequency,
                amplitude,
                phase,
            }
        })
        .collect()
}
