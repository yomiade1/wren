//! Live input level for the recording indicator and the setup microphone test.

/// Level below which the meter shows nothing, in dBFS.
const FLOOR_DB: f32 = -60.0;

/// Root mean square of `samples` (full scale is 1.0).
pub fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum: f64 = samples.iter().map(|s| f64::from(*s) * f64::from(*s)).sum();
    (sum / samples.len() as f64).sqrt() as f32
}

/// Maps an RMS value to 0..=1 on a decibel scale from -60 dBFS (0) to 0 dBFS (1), which
/// matches how loud speech looks to people better than a linear meter does.
pub fn meter(rms: f32) -> f32 {
    if !rms.is_finite() || rms <= 0.0 {
        return 0.0;
    }
    let db = 20.0 * rms.log10();
    ((db - FLOOR_DB) / -FLOOR_DB).clamp(0.0, 1.0)
}

/// One reading of the input level.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Level {
    /// 0..=1 on the meter scale of [`meter`].
    pub meter: f32,
    /// Raw RMS of the block, 0..=1.
    pub rms: f32,
    /// Largest absolute sample in the block.
    pub peak: f32,
}

/// Collects samples and yields one [`Level`] per block of `block` samples.
#[derive(Debug, Clone)]
pub struct LevelTracker {
    block: usize,
    count: usize,
    sum_sq: f64,
    peak: f32,
}

impl LevelTracker {
    pub fn new(block: usize) -> Self {
        Self {
            block: block.max(1),
            count: 0,
            sum_sq: 0.0,
            peak: 0.0,
        }
    }

    /// Feeds samples, calling `emit` for each completed block.
    pub fn push(&mut self, samples: &[f32], mut emit: impl FnMut(Level)) {
        for &s in samples {
            self.sum_sq += f64::from(s) * f64::from(s);
            self.peak = self.peak.max(s.abs());
            self.count += 1;
            if self.count == self.block {
                let rms = (self.sum_sq / self.count as f64).sqrt() as f32;
                emit(Level {
                    meter: meter(rms),
                    rms,
                    peak: self.peak.min(1.0),
                });
                self.count = 0;
                self.sum_sq = 0.0;
                self.peak = 0.0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meter_scale() {
        assert_eq!(meter(0.0), 0.0);
        assert_eq!(meter(f32::NAN), 0.0);
        assert!((meter(1.0) - 1.0).abs() < 1e-6);
        assert!((meter(0.001) - 0.0).abs() < 1e-3); // -60 dBFS
        assert!((meter(0.031_622_8) - 0.5).abs() < 1e-3); // -30 dBFS
        assert_eq!(meter(4.0), 1.0);
    }

    #[test]
    fn tracker_emits_one_level_per_block() {
        let mut t = LevelTracker::new(800);
        let mut levels = Vec::new();
        t.push(&vec![0.5; 2_000], |l| levels.push(l));
        assert_eq!(levels.len(), 2);
        assert!((levels[0].rms - 0.5).abs() < 1e-6);
        assert!((levels[0].peak - 0.5).abs() < 1e-6);
        t.push(&vec![0.0; 400], |l| levels.push(l));
        assert_eq!(levels.len(), 3);
        // The third block mixed 400 samples at 0.5 with 400 of silence.
        assert!((levels[2].rms - (0.125f32).sqrt()).abs() < 1e-4);
    }
}
