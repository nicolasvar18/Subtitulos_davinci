//! The sound in the test files, and how far a decoded copy is from it.

use std::f64::consts::PI;

/// Length of each tone in the signal.
const LENGTH: f64 = 0.08;

/// Short rising tones that begin at `starts`, at 16 kHz.
pub fn signal(seconds: f64, starts: &[f64]) -> Vec<f32> {
    (0..(seconds * 16_000.0).round() as usize)
        .map(|n| {
            let tone = |start: &f64| {
                let t = n as f64 / 16_000.0 - start;
                if !(0.0..=LENGTH).contains(&t) {
                    return 0.0;
                }
                let window = 0.5 - 0.5 * (2.0 * PI * t / LENGTH).cos();
                let phase = 2.0 * PI * (400.0 * t + 0.5 * 2_600.0 / LENGTH * t * t);
                0.5 * window * phase.sin()
            };
            starts.iter().map(tone).sum::<f64>() as f32
        })
        .collect()
}

pub struct Match {
    /// How late the copy is. Negative when it's early.
    pub milliseconds: f64,
    /// How alike the two are once that is corrected; 1 is the same.
    pub likeness: f64,
    /// How loud the copy is; 1 is the same.
    pub level: f64,
}

/// Compares a copy with the original, up to 150 ms apart.
pub fn compare(copy: &[f32], original: &[f32]) -> Match {
    const FARTHEST: i64 = 2_400;
    let product = |shift: i64| -> f64 {
        (0..original.len() as i64)
            .filter_map(|n| {
                Some(f64::from(*copy.get(usize::try_from(n + shift).ok()?)?) * f64::from(original[n as usize]))
            })
            .sum()
    };
    let energy = |samples: &[f32]| samples.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>();
    let products: Vec<f64> = (-FARTHEST..=FARTHEST).map(product).collect();
    let best = (1..products.len() - 1).max_by(|a, b| products[*a].total_cmp(&products[*b])).unwrap();
    // The true maximum lies between samples; a parabola through three of them finds it.
    let (before, top, after) = (products[best - 1], products[best], products[best + 1]);
    let between = 0.5 * (before - after) / (before - 2.0 * top + after);
    Match {
        milliseconds: (best as f64 - FARTHEST as f64 + between) / 16.0,
        likeness: top / (energy(copy) * energy(original)).sqrt(),
        level: top / energy(original),
    }
}
