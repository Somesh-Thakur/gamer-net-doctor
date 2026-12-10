//! Frame-time maths. Definitions match the design doc so they can be checked against PresentMon.
use serde::Serialize;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct FrameStats {
    pub fps: f64,
    pub low1: f64,
    pub low01: f64,
    pub min_fps: f64,
    pub max_fps: f64,
    pub stability_pct: f64,
    pub frames: usize,
}

/// Mean FPS of the slowest `share` of frames (at least one frame). `desc` is sorted slowest first.
fn low(desc: &[f64], share: f64) -> f64 {
    let n = ((desc.len() as f64 * share).ceil() as usize).max(1);
    desc[..n].iter().map(|ms| 1000.0 / ms).sum::<f64>() / n as f64
}

pub fn frame_stats(frame_ms: &[f32]) -> Option<FrameStats> {
    let mut desc: Vec<f64> = frame_ms.iter().map(|&m| m as f64).filter(|m| *m > 0.0).collect();
    if desc.is_empty() { return None; }
    desc.sort_by(|a, b| b.total_cmp(a));
    let n = desc.len();
    let median = crate::stats::median(&desc)?;
    let stable = desc.iter().filter(|m| (*m - median).abs() <= median * 0.2).count();
    Some(FrameStats {
        fps: 1000.0 / (desc.iter().sum::<f64>() / n as f64),
        low1: low(&desc, 0.01),
        low01: low(&desc, 0.001),
        min_fps: 1000.0 / desc[0],
        max_fps: 1000.0 / desc[n - 1],
        stability_pct: stable as f64 * 100.0 / n as f64,
        frames: n,
    })
}

/// Indexes of seconds whose FPS is below 70% of the session median.
pub fn drop_windows(per_sec_fps: &[f64], median_fps: f64) -> Vec<usize> {
    per_sec_fps.iter().enumerate().filter(|(_, f)| **f < median_fps * 0.7).map(|(i, _)| i).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64, tol: f64) -> bool { (a - b).abs() <= tol }

    #[test]
    fn steady_60fps() {
        let s = frame_stats(&vec![16.667f32; 600]).unwrap();
        assert!(close(s.fps, 60.0, 0.01), "{}", s.fps);
        assert!(close(s.low1, 60.0, 0.01) && close(s.low01, 60.0, 0.01));
        assert!(close(s.stability_pct, 100.0, 1e-9));
        assert_eq!(s.frames, 600);
    }

    #[test]
    fn one_hitch_dominates_point_one_low() {
        let mut f = vec![10.0f32; 999];
        f.push(2000.0);
        let s = frame_stats(&f).unwrap();
        assert!(close(s.low01, 0.5, 1e-6), "{}", s.low01);
        assert!(close(s.low1, 90.05, 1e-3), "{}", s.low1);
        assert!(close(s.fps, 83.40, 0.01), "{}", s.fps);
        assert!(close(s.min_fps, 0.5, 1e-6) && close(s.max_fps, 100.0, 1e-3));
    }

    #[test]
    fn empty_is_none() {
        assert!(frame_stats(&[]).is_none());
    }

    #[test]
    fn tiny_sample_lows_use_at_least_one_frame() {
        let mut f = vec![10.0f32; 49];
        f.push(50.0);
        let s = frame_stats(&f).unwrap();
        assert!(close(s.low1, 20.0, 1e-6) && close(s.low01, 20.0, 1e-6));
    }

    #[test]
    fn drop_detection() {
        assert_eq!(drop_windows(&[90.0, 92.0, 60.0, 91.0], 91.0), vec![2]);
    }
}
