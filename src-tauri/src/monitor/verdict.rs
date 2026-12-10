//! Spike detection, rolling network stats and the "what caused it" rules (design doc table; first match wins).
use serde::Serialize;

/// One second of measurements. `None` = not measured (or ping lost), never 0.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Second {
    pub t: u32,
    pub server_ms: Option<f64>,
    pub gateway_ms: Option<f64>,
    pub fps: Option<f64>,
    pub gpu_pct: Option<f64>,
    pub vram_used_mb: Option<f64>,
    pub vram_total_mb: Option<f64>,
    pub core_max_pct: Option<f64>,
    /// Busiest other process and its share of total CPU.
    pub top_cpu: Option<(String, f64)>,
    /// Other process that moved the most bytes this second.
    pub top_net: Option<(String, u64)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub enum Kind { PingSpike, FpsDrop }

#[derive(Debug, Clone, Serialize)]
pub struct Event { pub t: u32, pub kind: Kind, pub cause: String, pub evidence: String }

#[derive(Debug, Clone, Serialize, PartialEq)]
/// `loss_pct` is `None` until a ping has been sent.
pub struct NetWindow { pub jitter_ms: Option<f64>, pub loss_pct: Option<f64> }

const SPIKE_MS: f64 = 30.0;

/// A lost server ping is counted as loss, not as a spike.
pub fn ping_spike(s: &Second, server_median: f64) -> bool {
    s.server_ms.is_some_and(|ms| ms >= server_median + SPIKE_MS)
}

/// `gateway_median` is `None` when the router never answered this session (some block pings): the router rule is skipped.
pub fn verdict_ping(s: &Second, gateway_median: Option<f64>) -> (String, String) {
    if let Some(med) = gateway_median {
        match s.gateway_ms {
            None => return ("Your WiFi or router".into(), "Router didn't answer".into()),
            Some(g) if g >= med + SPIKE_MS => {
                return ("Your WiFi or router".into(), format!("Router ping {g:.0} ms (usual {med:.0})"));
            }
            _ => {}
        }
    }
    if let Some((app, bytes)) = s.top_net.as_ref().filter(|(_, b)| *b > 1_000_000) {
        return (format!("{app} was using your internet"), format!("{app} moved {:.1} MB in that second", *bytes as f64 / 1e6));
    }
    let parts: Vec<String> = [s.server_ms.map(|v| format!("Server {v:.0} ms")), s.gateway_ms.map(|v| format!("router {v:.0} ms"))]
        .into_iter().flatten().collect();
    ("Your internet provider or the game server".into(), parts.join(", "))
}

pub fn verdict_fps(s: &Second, median_fps: f64) -> (String, String) {
    let game = s.fps.map(|f| format!("game at {f:.0} FPS (usual {median_fps:.0})"));
    let with = |lead: String| -> String { [Some(lead), game.clone()].into_iter().flatten().collect::<Vec<_>>().join(", ") };
    if let Some(g) = s.gpu_pct.filter(|g| *g >= 97.0) {
        return ("Your GPU was maxed out".into(), with(format!("GPU {g:.0}%")));
    }
    if let (Some(u), Some(t)) = (s.vram_used_mb, s.vram_total_mb) {
        if t > 0.0 && u >= t * 0.95 {
            return ("Your graphics memory was full".into(), with(format!("VRAM {u:.0} of {t:.0} MB")));
        }
    }
    if let Some((app, pct)) = s.top_cpu.as_ref().filter(|(_, p)| *p >= 15.0) {
        return (format!("{app} was using your CPU"), with(format!("{app} {pct:.0}% CPU")));
    }
    if let Some(c) = s.core_max_pct.filter(|c| *c >= 95.0) {
        return ("Your CPU was maxed out".into(), with(format!("A CPU core at {c:.0}%")));
    }
    ("Couldn't tell".into(), game.unwrap_or_default())
}

/// Jitter from received pings only; lost pings (`None`) count toward loss.
pub fn net_window(last_30: &[Option<f64>]) -> NetWindow {
    let got: Vec<f64> = last_30.iter().flatten().copied().collect();
    NetWindow { jitter_ms: crate::stats::jitter(&got), loss_pct: (!last_30.is_empty()).then(|| crate::stats::loss_pct(last_30.len() as u32, got.len() as u32)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s() -> Second { Second { server_ms: Some(120.0), gateway_ms: Some(3.0), fps: Some(41.0), ..Default::default() } }

    #[test]
    fn ping_wifi_when_gateway_spikes() {
        let x = Second { gateway_ms: Some(45.0), ..s() };
        assert_eq!(verdict_ping(&x, Some(3.0)).0, "Your WiFi or router");
    }
    #[test]
    fn ping_wifi_when_gateway_lost() {
        let x = Second { gateway_ms: None, ..s() };
        assert_eq!(verdict_ping(&x, Some(3.0)).0, "Your WiFi or router");
    }
    #[test]
    fn ping_app_when_other_process_moves_1mb() {
        let x = Second { top_net: Some(("chrome.exe".into(), 2_000_000)), ..s() };
        assert_eq!(verdict_ping(&x, Some(3.0)).0, "chrome.exe was using your internet");
    }
    #[test]
    fn ping_isp_otherwise() {
        assert_eq!(verdict_ping(&s(), Some(3.0)).0, "Your internet provider or the game server");
    }
    #[test]
    fn fps_gpu() { assert_eq!(verdict_fps(&Second { gpu_pct: Some(98.0), ..s() }, 92.0).0, "Your GPU was maxed out"); }
    #[test]
    fn fps_vram() {
        let x = Second { vram_used_mb: Some(7900.0), vram_total_mb: Some(8192.0), ..s() };
        assert_eq!(verdict_fps(&x, 92.0).0, "Your graphics memory was full");
    }
    #[test]
    fn fps_app_cpu() {
        let x = Second { top_cpu: Some(("chrome.exe".into(), 20.0)), ..s() };
        assert_eq!(verdict_fps(&x, 92.0).0, "chrome.exe was using your CPU");
    }
    #[test]
    fn fps_cpu_core() { assert_eq!(verdict_fps(&Second { core_max_pct: Some(99.0), ..s() }, 92.0).0, "Your CPU was maxed out"); }
    #[test]
    fn fps_unknown() { assert_eq!(verdict_fps(&s(), 92.0).0, "Couldn't tell"); }
    #[test]
    fn first_match_wins() {
        let x = Second { gpu_pct: Some(99.0), top_cpu: Some(("x.exe".into(), 30.0)), ..s() };
        assert_eq!(verdict_fps(&x, 92.0).0, "Your GPU was maxed out");
    }
    #[test]
    fn evidence_text() {
        let x = Second { gpu_pct: Some(99.0), ..s() };
        assert_eq!(verdict_fps(&x, 92.0).1, "GPU 99%, game at 41 FPS (usual 92)");
    }
    #[test]
    fn evidence_skips_missing_values() {
        let x = Second { fps: None, ..s() };
        assert_eq!(verdict_fps(&x, 92.0).1, "");
    }
    #[test]
    fn lost_ping_is_loss_not_zero() {
        let w = net_window(&[Some(20.0), None, Some(22.0), None]);
        assert_eq!(w.loss_pct, Some(50.0));
        assert_eq!(w.jitter_ms, Some(2.0));
    }
    #[test]
    fn spike_threshold() {
        assert!(!ping_spike(&Second { server_ms: Some(69.0), ..s() }, 40.0));
        assert!(ping_spike(&Second { server_ms: Some(70.0), ..s() }, 40.0));
        assert!(!ping_spike(&Second { server_ms: None, ..s() }, 40.0));
    }
}

#[cfg(test)]
mod router_tests {
    use super::*;
    #[test]
    fn ping_unknown_router_skips_wifi_rule() {
        let x = Second { server_ms: Some(120.0), gateway_ms: None, ..Default::default() };
        assert_eq!(verdict_ping(&x, None).0, "Your internet provider or the game server");
    }
}
