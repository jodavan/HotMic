/// Calculate Root Mean Square (RMS) of audio samples
pub fn calculate_rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }

    let sum_squares: f32 = samples.iter().map(|s| s * s).sum();
    (sum_squares / samples.len() as f32).sqrt()
}

/// Convert RMS value to decibels
pub fn rms_to_db(rms: f32) -> f32 {
    if rms <= 0.0 {
        return f32::NEG_INFINITY;
    }
    20.0 * rms.log10()
}

/// Calculate RMS in dB directly from samples
pub fn calculate_rms_db(samples: &[f32]) -> f32 {
    rms_to_db(calculate_rms(samples))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_rms_silence() {
        let samples = vec![0.0; 100];
        assert_eq!(calculate_rms(&samples), 0.0);
    }

    #[test]
    fn test_rms_constant() {
        let samples = vec![0.5; 100];
        assert!((calculate_rms(&samples) - 0.5).abs() < 0.0001);
    }

    #[test]
    fn test_db_conversion() {
        // 0 dB = RMS of 1.0
        assert!((rms_to_db(1.0) - 0.0).abs() < 0.001);
        // -6 dB ≈ RMS of 0.5
        assert!((rms_to_db(0.5) - (-6.02)).abs() < 0.1);
        // -20 dB = RMS of 0.1
        assert!((rms_to_db(0.1) - (-20.0)).abs() < 0.001);
    }
}
