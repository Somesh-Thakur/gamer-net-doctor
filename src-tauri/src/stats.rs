use serde::{Deserialize, Serialize};

pub fn mbps(bytes: u64, secs: f64) -> f64 {
    if secs <= 0.0 { return 0.0; }
    bytes as f64 * 8.0 / secs / 1_000_000.0
}

pub fn median(samples: &[f64]) -> Option<f64> {
    if samples.is_empty() { return None; }
    let mut s = samples.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    let m = s.len() / 2;
    Some(if s.len() % 2 == 0 { (s[m - 1] + s[m]) / 2.0 } else { s[m] })
}

/// Mean absolute difference of consecutive samples.
pub fn jitter(samples: &[f64]) -> Option<f64> {
    if samples.len() < 2 { return None; }
    let sum: f64 = samples.windows(2).map(|w| (w[1] - w[0]).abs()).sum();
    Some(sum / (samples.len() - 1) as f64)
}

pub fn loss_pct(sent: u32, received: u32) -> f64 {
    if sent == 0 { return 0.0; }
    (sent.saturating_sub(received)) as f64 * 100.0 / sent as f64
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Grade { A, B, C, D, F }

pub fn bufferbloat_grade(idle_ms: f64, loaded_ms: f64) -> Grade {
    let added = (loaded_ms - idle_ms).max(0.0);
    match added {
        a if a < 30.0 => Grade::A,
        a if a < 60.0 => Grade::B,
        a if a < 200.0 => Grade::C,
        a if a < 400.0 => Grade::D,
        _ => Grade::F,
    }
}

/// Samples more than `over_median_ms` above the median.
pub fn count_spikes(samples: &[f64], over_median_ms: f64) -> usize {
    let Some(m) = median(samples) else { return 0 };
    samples.iter().filter(|&&s| s > m + over_median_ms).count()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn mbps_converts() { assert_eq!(mbps(12_500_000, 1.0), 100.0); }
    #[test] fn jitter_mean_abs_diff() { assert_eq!(jitter(&[10.0, 20.0, 10.0]), Some(10.0)); }
    #[test] fn jitter_needs_two() { assert_eq!(jitter(&[5.0]), None); }
    #[test] fn median_even() { assert_eq!(median(&[1.0, 3.0, 2.0, 4.0]), Some(2.5)); }
    #[test] fn median_empty() { assert_eq!(median(&[]), None); }
    #[test] fn loss_zero_sent() { assert_eq!(loss_pct(0, 0), 0.0); }
    #[test] fn loss_pct_basic() { assert_eq!(loss_pct(100, 97), 3.0); }
    #[test] fn grades() {
        assert_eq!(bufferbloat_grade(20.0, 45.0), Grade::A);
        assert_eq!(bufferbloat_grade(20.0, 80.0), Grade::C); // added 60 → not < 60
        assert_eq!(bufferbloat_grade(20.0, 500.0), Grade::F);
    }
    #[test] fn spikes() { assert_eq!(count_spikes(&[20., 21., 150., 20., 190., 22.], 100.0), 2); }
}
