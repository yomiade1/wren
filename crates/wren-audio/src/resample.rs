//! Sample-rate conversion to the 16 kHz mono that the speech engine takes.
//!
//! A streaming windowed-sinc resampler: band-limited, so downsampling 44.1 or 48 kHz audio does
//! not fold high frequencies into the speech band. Quality is chosen for speech, not music.

use std::f64::consts::PI;

/// Zero crossings of the sinc kernel on each side, at the output rate.
const ZERO_CROSSINGS: f64 = 16.0;
/// Pass band as a fraction of the lower Nyquist frequency.
const PASS_BAND: f64 = 0.92;

/// Streaming converter from `from_hz` to `to_hz`, one channel.
#[derive(Debug, Clone)]
pub struct Resampler {
    /// Input samples advanced per output sample.
    step: f64,
    /// Cutoff as a fraction of the input Nyquist frequency (0..=1).
    cutoff: f64,
    /// Kernel half-width in input samples.
    half: usize,
    /// Buffered input, starting `half` zeros before the first real sample.
    buffer: Vec<f32>,
    /// Position of the next output sample in `buffer` coordinates.
    position: f64,
    /// Input samples received.
    received: u64,
    /// Output samples produced.
    produced: u64,
    from_hz: u32,
    to_hz: u32,
    passthrough: bool,
}

impl Resampler {
    /// # Panics
    /// Never; a zero rate is treated as 1 Hz so the arithmetic stays finite. Callers validate
    /// rates before reaching here.
    pub fn new(from_hz: u32, to_hz: u32) -> Self {
        let from_hz = from_hz.max(1);
        let to_hz = to_hz.max(1);
        let step = f64::from(from_hz) / f64::from(to_hz);
        let cutoff = (f64::from(to_hz) / f64::from(from_hz)).min(1.0) * PASS_BAND;
        let half = (ZERO_CROSSINGS / cutoff).ceil() as usize;
        Self {
            step,
            cutoff,
            half,
            buffer: vec![0.0; half],
            position: half as f64,
            received: 0,
            produced: 0,
            from_hz,
            to_hz,
            passthrough: from_hz == to_hz,
        }
    }

    /// Feeds `input` and appends every output sample that is now fully determined.
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        self.received += input.len() as u64;
        if self.passthrough {
            out.extend_from_slice(input);
            self.produced += input.len() as u64;
            return;
        }
        self.buffer.extend_from_slice(input);
        self.drain(out, None);
    }

    /// Flushes the tail. The total output is `round(input * to / from)` samples.
    pub fn finish(&mut self, out: &mut Vec<f32>) {
        if self.passthrough {
            return;
        }
        let target = (self.received as u128 * u128::from(self.to_hz)
            + u128::from(self.from_hz) / 2)
            / u128::from(self.from_hz);
        let target = target as u64;
        self.buffer
            .extend(std::iter::repeat_n(0.0, self.half * 2 + 2));
        self.drain(out, Some(target));
    }

    fn drain(&mut self, out: &mut Vec<f32>, limit: Option<u64>) {
        let half = self.half as isize;
        loop {
            if limit.is_some_and(|limit| self.produced >= limit) {
                break;
            }
            let centre = self.position.floor() as isize;
            if centre + half >= self.buffer.len() as isize {
                break;
            }
            let mut acc = 0.0f64;
            let mut weight = 0.0f64;
            for k in (centre - half + 1)..=(centre + half) {
                let distance = self.position - k as f64;
                let tap = self.tap(distance);
                weight += tap;
                if k >= 0 {
                    acc += f64::from(self.buffer[k as usize]) * tap;
                }
            }
            // Normalising by the kernel sum keeps DC gain at exactly 1 for every phase.
            out.push(if weight.abs() > f64::EPSILON {
                (acc / weight) as f32
            } else {
                0.0
            });
            self.produced += 1;
            self.position += self.step;
        }
        // Drop input that no later output needs.
        let keep_from = (self.position.floor() as isize - half).max(0) as usize;
        if keep_from > 0 {
            self.buffer.drain(..keep_from);
            self.position -= keep_from as f64;
        }
    }

    fn tap(&self, distance: f64) -> f64 {
        let x = distance / self.half as f64;
        if x.abs() >= 1.0 {
            return 0.0;
        }
        let window = 0.42 + 0.5 * (PI * x).cos() + 0.08 * (2.0 * PI * x).cos();
        let arg = self.cutoff * distance;
        let sinc = if arg.abs() < 1e-9 {
            1.0
        } else {
            (PI * arg).sin() / (PI * arg)
        };
        self.cutoff * sinc * window
    }
}

/// Averages interleaved frames of `channels` channels into one channel.
pub fn downmix(interleaved: &[f32], channels: usize, out: &mut Vec<f32>) {
    if channels <= 1 {
        out.extend_from_slice(interleaved);
        return;
    }
    let scale = 1.0 / channels as f32;
    out.extend(
        interleaved
            .chunks_exact(channels)
            .map(|frame| frame.iter().sum::<f32>() * scale),
    );
}

/// Converts interleaved audio at any rate and channel count to mono at a fixed rate.
#[derive(Debug, Clone)]
pub struct Converter {
    channels: usize,
    resampler: Resampler,
    mono: Vec<f32>,
}

impl Converter {
    pub fn new(from_hz: u32, channels: u16, to_hz: u32) -> Self {
        Self {
            channels: usize::from(channels.max(1)),
            resampler: Resampler::new(from_hz, to_hz),
            mono: Vec::new(),
        }
    }

    pub fn process(&mut self, interleaved: &[f32], out: &mut Vec<f32>) {
        self.mono.clear();
        downmix(interleaved, self.channels, &mut self.mono);
        self.resampler.process(&self.mono, out);
    }

    pub fn finish(&mut self, out: &mut Vec<f32>) {
        self.resampler.finish(out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f64, rate: u32, seconds: f64) -> Vec<f32> {
        let n = (f64::from(rate) * seconds) as usize;
        (0..n)
            .map(|i| (2.0 * PI * freq * i as f64 / f64::from(rate)).sin() as f32 * 0.5)
            .collect()
    }

    fn rms(samples: &[f32]) -> f64 {
        (samples.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / samples.len() as f64).sqrt()
    }

    fn resample_all(input: &[f32], from: u32, to: u32, chunk: usize) -> Vec<f32> {
        let mut r = Resampler::new(from, to);
        let mut out = Vec::new();
        for part in input.chunks(chunk) {
            r.process(part, &mut out);
        }
        r.finish(&mut out);
        out
    }

    #[test]
    fn output_length_matches_the_rate_ratio() {
        for (from, to) in [
            (48_000, 16_000),
            (44_100, 16_000),
            (8_000, 16_000),
            (22_050, 16_000),
        ] {
            let input = sine(440.0, from, 1.37);
            let out = resample_all(&input, from, to, 997);
            let expected = (input.len() as f64 * f64::from(to) / f64::from(from)).round() as usize;
            assert_eq!(out.len(), expected, "{from} -> {to}");
        }
    }

    #[test]
    fn chunking_does_not_change_the_result() {
        let input = sine(700.0, 44_100, 0.5);
        let a = resample_all(&input, 44_100, 16_000, 64);
        let b = resample_all(&input, 44_100, 16_000, 100_000);
        assert_eq!(a.len(), b.len());
        for (x, y) in a.iter().zip(&b) {
            assert!((x - y).abs() < 1e-5);
        }
    }

    #[test]
    fn speech_band_tone_keeps_its_level_and_frequency() {
        let input = sine(1_000.0, 48_000, 1.0);
        let out = resample_all(&input, 48_000, 16_000, 480);
        let body = &out[1_000..out.len() - 1_000];
        let level = rms(body);
        assert!((level - 0.5 / 2f64.sqrt()).abs() < 0.01, "rms {level}");
        // Zero crossings per second should be twice the frequency.
        let crossings = body
            .windows(2)
            .filter(|w| (w[0] < 0.0) != (w[1] < 0.0))
            .count() as f64;
        let seconds = body.len() as f64 / 16_000.0;
        assert!(((crossings / seconds) - 2_000.0).abs() < 10.0);
    }

    #[test]
    fn tones_above_the_new_nyquist_are_removed() {
        // 12 kHz would alias to 4 kHz at 16 kHz if it were not filtered out.
        let input = sine(12_000.0, 48_000, 1.0);
        let out = resample_all(&input, 48_000, 16_000, 4_800);
        let level = rms(&out[1_000..out.len() - 1_000]);
        assert!(level < 0.005, "aliased level {level}");
    }

    #[test]
    fn same_rate_passes_through() {
        let input = sine(300.0, 16_000, 0.1);
        assert_eq!(resample_all(&input, 16_000, 16_000, 33), input);
    }

    #[test]
    fn converter_downmixes_before_resampling() {
        // Left and right in opposite phase cancel; equal channels keep their level.
        let tone = sine(500.0, 32_000, 0.5);
        let opposite: Vec<f32> = tone.iter().flat_map(|s| [*s, -*s]).collect();
        let equal: Vec<f32> = tone.iter().flat_map(|s| [*s, *s]).collect();
        let mut a = Vec::new();
        let mut c = Converter::new(32_000, 2, 16_000);
        c.process(&opposite, &mut a);
        c.finish(&mut a);
        assert!(rms(&a) < 1e-6);
        let mut b = Vec::new();
        let mut c = Converter::new(32_000, 2, 16_000);
        c.process(&equal, &mut b);
        c.finish(&mut b);
        assert!((rms(&b[500..b.len() - 500]) - 0.5 / 2f64.sqrt()).abs() < 0.01);
    }
}
