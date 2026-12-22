//! From the rate of the microphone to 16 kHz, without the high notes folding back over the
//! voice: a windowed sinc, its values worked out once for each position it takes.

use std::f64::consts::PI;

use crate::RATE;

/// Zero crossings of the sinc on each side.
const REACH: f64 = 16.0;
/// How much of what the new rate can hold is kept.
const KEPT: f64 = 0.92;

pub(crate) struct Resampler {
    /// `up` output samples for `down` input ones.
    up: usize,
    down: usize,
    /// Input samples looked at on each side.
    half: usize,
    /// `2 * half` weights for each of the `up` positions between two input samples.
    weights: Vec<f32>,
    /// What is still needed of the input.
    kept: Vec<f32>,
    /// The next output sample is `position / up` input samples after `kept[half - 1]`.
    position: usize,
}

impl Resampler {
    pub fn new(rate: usize) -> Self {
        let common = gcd(rate, RATE);
        let (up, down) = (RATE / common, rate / common);
        let cutoff = (RATE as f64 / rate as f64).min(1.0) * KEPT;
        let half = (REACH / cutoff).ceil() as usize;
        let mut weights = Vec::with_capacity(up * 2 * half);
        for step in 0..up {
            let between = step as f64 / up as f64;
            let row: Vec<f64> = (0..2 * half)
                .map(|i| {
                    let x = i as f64 - (half - 1) as f64 - between;
                    let window = 0.5 + 0.5 * (PI * x / half as f64).cos();
                    let sinc = if x == 0.0 { 1.0 } else { (PI * cutoff * x).sin() / (PI * cutoff * x) };
                    if x.abs() < half as f64 { sinc * window } else { 0.0 }
                })
                .collect();
            let sum: f64 = row.iter().sum();
            weights.extend(row.iter().map(|w| (w / sum) as f32));
        }
        Self { up, down, half, weights, kept: vec![0.0; half - 1], position: 0 }
    }

    /// Adds to `out` what these samples give.
    pub fn push(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if self.up == self.down {
            out.extend_from_slice(input);
            return;
        }
        self.kept.extend_from_slice(input);
        let width = 2 * self.half;
        let mut first = 0;
        while first + width <= self.kept.len() {
            let row = &self.weights[self.position * width..][..width];
            out.push(self.kept[first..first + width].iter().zip(row).map(|(sample, weight)| sample * weight).sum());
            self.position += self.down;
            first += self.position / self.up;
            self.position %= self.up;
        }
        // `first` may be past the end, at the highest rates: those samples are still to come.
        let gone = first.min(self.kept.len());
        self.kept.drain(..gone);
        self.position += (first - gone) * self.up;
    }
}

fn gcd(a: usize, b: usize) -> usize {
    if b == 0 { a } else { gcd(b, a % b) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: usize, hertz: f64, seconds: f64) -> Vec<f32> {
        (0..(rate as f64 * seconds) as usize).map(|i| (2.0 * PI * hertz * i as f64 / rate as f64).sin() as f32).collect()
    }

    /// In pieces of uneven sizes, as they come from a microphone.
    fn resampled(rate: usize, input: &[f32]) -> Vec<f32> {
        let mut resampler = Resampler::new(rate);
        let mut out = Vec::new();
        for piece in input.chunks(441).flat_map(|chunk| chunk.chunks(100)) {
            resampler.push(piece, &mut out);
        }
        out
    }

    fn loudness(samples: &[f32]) -> f32 {
        (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
    }

    #[test]
    fn a_voice_keeps_its_length_and_its_strength() {
        for rate in [8_000, 11_025, 16_000, 22_050, 44_100, 48_000, 96_000, 192_000] {
            let out = resampled(rate, &tone(rate, 440.0, 1.0));
            assert!((15_900..=16_000).contains(&out.len()), "{rate}: {} samples", out.len());
            let middle = loudness(&out[2_000..14_000]);
            assert!((middle - std::f32::consts::FRAC_1_SQRT_2).abs() < 0.01, "{rate}: {middle}");
        }
    }

    #[test]
    fn it_is_the_same_wave_not_only_the_same_strength() {
        let out = resampled(44_100, &tone(44_100, 440.0, 1.0));
        let wanted = tone(16_000, 440.0, 1.0);
        let worst = out.iter().zip(&wanted).skip(200).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(worst < 0.01, "{worst}");
    }

    #[test]
    fn what_16_khz_cannot_hold_is_taken_away() {
        for rate in [44_100, 48_000] {
            let out = resampled(rate, &tone(rate, 11_000.0, 1.0));
            let left = loudness(&out[2_000..14_000]);
            assert!(left < 0.002, "{rate}: {left}");
        }
    }
}
