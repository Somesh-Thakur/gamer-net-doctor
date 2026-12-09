use crate::netusage::ProcNet;
use crate::speedtest::QuickResult;
use crate::stats::{self, Grade};
use crate::wifi::{Band, WifiState};
use serde::{Deserialize, Serialize};
use std::net::IpAddr;

#[derive(Debug, Clone, Serialize)]
pub struct Measurements {
    pub quick: QuickResult,
    pub wifi: WifiState,
    pub net_hogs: Vec<ProcNet>,
    pub net_bytes_known: bool,
    pub dns_current_ms: Option<f64>,
    pub dns_best: Option<(IpAddr, f64)>,
    pub update_downloading: bool,
    pub sync_apps: Vec<ProcNet>,
    pub power_saver: bool,
    pub wifi_power_saving: Option<bool>,
    /// yyyy-mm-dd
    pub today: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Where { Pc, Wifi, Router, Isp }

/// Info = useful to know, not a problem (doesn't flip the verdict).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum Severity { Bad, Warn, Info }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum Fix {
    /// Includes a DNS cache flush.
    SetDns { primary: IpAddr, secondary: IpAddr },
    DisableWifiPowerSaving,
    SetPowerPlanBalanced,
    CloseApps { pids: Vec<u32>, names: Vec<String> },
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind")]
pub enum Action {
    Fix(Fix),
    Advice { steps: Vec<String>, open: Option<String> },
}

#[derive(Debug, Clone, Serialize)]
pub struct Finding {
    pub id: &'static str,
    pub severity: Severity,
    pub location: Where,
    pub title: String,
    pub explain: String,
    pub action: Action,
    /// Checked by default in "Fix all".
    pub preselect: bool,
}

pub const DNS_PAIRS: [(&str, &str); 3] = [("1.1.1.1", "1.0.0.1"), ("8.8.8.8", "8.8.4.4"), ("9.9.9.9", "149.112.112.112")];

fn advice(steps: &[&str], open: Option<&str>) -> Action {
    Action::Advice { steps: steps.iter().map(|s| s.to_string()).collect(), open: open.map(String::from) }
}

fn close_apps(apps: &[&ProcNet]) -> Action {
    Action::Fix(Fix::CloseApps { pids: apps.iter().map(|p| p.pid).collect(), names: apps.iter().map(|p| p.exe.clone()).collect() })
}

pub fn diagnose(m: &Measurements) -> Vec<Finding> {
    let q = &m.quick;
    let mut out: Vec<Finding> = Vec::new();
    let mut add = |id, severity, location, title: &str, explain: String, action, preselect| {
        out.push(Finding { id, severity, location, title: title.into(), explain, action, preselect })
    };
    let on_wifi = matches!(m.wifi, WifiState::Connected(_));

    // WiFi
    match &m.wifi {
        WifiState::NoLocationAccess => add("wifi_location", Severity::Warn, Where::Wifi, "WiFi details need Location access",
            "Windows only shares WiFi signal and channel details with apps that have Location access. Without it we can't check your WiFi.".into(),
            advice(&["Turn on Location services", "Turn on \"Let desktop apps access your location\"", "Run the scan again"], Some("ms-settings:privacy-location")), false),
        WifiState::Connected(w) => {
            if w.rssi_dbm < -60 {
                let bad = w.rssi_dbm < -70;
                add("wifi_signal", if bad { Severity::Bad } else { Severity::Warn }, Where::Wifi,
                    if bad { "WiFi signal is weak" } else { "WiFi signal is only fair" },
                    format!("Signal is {} dBm. Weak signal causes lag spikes and slower speeds.", w.rssi_dbm),
                    advice(&["Move closer to the router, or remove walls and metal between you", "Raise the router off the floor and out of cabinets", "Use an Ethernet cable for gaming if you can"], None), false);
            }
            if w.band == Band::G2_4 && w.other_band_ssid_visible {
                add("wifi_band", Severity::Warn, Where::Wifi, "You're on the slower 2.4 GHz band",
                    format!("\"{}\" is also broadcasting on 5 GHz, which is faster and less crowded.", w.ssid),
                    advice(&["Connect to the 5 GHz version of your network (often named with \"5G\")", "If the names are the same, ask the router to prefer 5 GHz (band steering)"], None), false);
            }
            if w.same_channel_networks >= 5 {
                add("wifi_congestion", Severity::Warn, Where::Router, "Your WiFi channel is crowded",
                    format!("{} other networks share channel {} with you, so they take turns with your traffic.", w.same_channel_networks, w.channel),
                    advice(&["Open your router's settings page (often 192.168.0.1 or 192.168.1.1)", "Change the WiFi channel; on 2.4 GHz pick 1, 6 or 11", "Or switch to 5 GHz, which has more channels"], None), false);
            }
            if let Some(d) = &w.driver_date {
                let year: i32 = m.today.get(0..4).and_then(|y| y.parse().ok()).unwrap_or(0);
                let cutoff = format!("{}{}", year - 2, m.today.get(4..).unwrap_or(""));
                if d.as_str() < cutoff.as_str() {
                    add("old_driver", Severity::Warn, Where::Wifi, "WiFi driver is over 2 years old",
                        format!("Your WiFi driver is from {d}. Newer drivers often fix disconnects and lag spikes."),
                        advice(&["Download the latest WiFi driver from your laptop or WiFi card maker's website", "Or check Windows Update → Advanced options → Optional updates"], Some("ms-settings:windowsupdate-optionalupdates")), false);
                }
            }
        }
        WifiState::NotOnWifi => {}
    }
    if on_wifi && (q.jitter_ms > 10.0 || q.loss_pct > 1.0) {
        add("ethernet", Severity::Warn, Where::Wifi, "WiFi is making your ping unstable",
            format!("Your ping jumps around by {:.0} ms. A cable removes almost all of this.", q.jitter_ms),
            advice(&["Plug your PC into the router with an Ethernet cable", "No cable run possible? Powerline or MoCA adapters work too"], None), false);
    }

    // Packet loss: where does it start?
    match q.gateway_loss_pct {
        Some(g) if g > 1.0 => add("loss_local", Severity::Bad, if on_wifi { Where::Wifi } else { Where::Router }, "Packets are lost between your PC and router",
            format!("{g:.0}% of packets to your router never arrive. Games feel this as rubber-banding."),
            advice(&["Restart your router", "Move closer to it or use Ethernet", "If it keeps happening, the router may be failing"], None), false),
        Some(_) if q.loss_pct > 1.0 => add("loss_isp", Severity::Bad, Where::Isp, "Your internet provider is losing packets",
            format!("Your router gets every packet, but {:.0}% are lost beyond it, inside your provider's network.", q.loss_pct),
            advice(&["Restart your modem/router", "If it continues, contact your provider and tell them: packet loss beyond the router, measured with these numbers"], None), false),
        None if q.loss_pct > 1.0 => add("loss_unlocated", Severity::Bad, Where::Router, "Packets are being lost",
            format!("{:.0}% of packets are lost. Your router doesn't answer ping, so we can't tell if it's your WiFi or your provider.", q.loss_pct),
            advice(&["Try the test on Ethernet: if the loss goes away, it's your WiFi", "If it stays, contact your provider"], None), false),
        _ => {}
    }

    // Lag under load
    if q.grade >= Grade::C {
        add("bufferbloat", if q.grade >= Grade::D { Severity::Bad } else { Severity::Warn }, Where::Router, "Ping jumps when something downloads",
            format!("Your ping rises by {:.0} ms while the connection is busy (grade {:?}). Downloads on any device will make your game lag.", q.loaded_ping_ms - q.idle_ping_ms, q.grade),
            advice(&["Pause downloads and streams on other devices while gaming", "Turn on SQM or QoS in your router settings if it has it", "Routers with \"Smart Queue\" or \"Game QoS\" fix this best"], None), false);
    }
    let hogs: Vec<&ProcNet> = if m.net_bytes_known {
        m.net_hogs.iter().filter(|p| p.bytes > 1_000_000).collect()
    } else {
        m.net_hogs.iter().collect()
    };
    if !hogs.is_empty() {
        let names: Vec<&str> = hogs.iter().map(|p| p.exe.as_str()).collect();
        let explain = if m.net_bytes_known {
            format!("These apps used your connection during the scan: {}.", names.join(", "))
        } else {
            format!("These apps have open connections (we couldn't measure how much without admin): {}.", names.join(", "))
        };
        add("net_hogs", Severity::Warn, Where::Pc, "Apps are using your internet in the background", explain, close_apps(&hogs), m.net_bytes_known);
    }

    // PC
    if m.update_downloading {
        add("win_update", Severity::Warn, Where::Pc, "Windows Update is downloading",
            "Updates download in the background and compete with your game.".into(),
            advice(&["Open Windows Update", "Click \"Pause updates\" for 1 week"], Some("ms-settings:windowsupdate")), false);
    }
    if !m.sync_apps.is_empty() {
        let s: Vec<&ProcNet> = m.sync_apps.iter().collect();
        add("sync_apps", Severity::Warn, Where::Pc, "Cloud sync apps are running",
            format!("{} can start uploading or downloading at any moment.", s.iter().map(|p| p.exe.as_str()).collect::<Vec<_>>().join(", ")),
            close_apps(&s), true);
    }
    if m.wifi_power_saving == Some(true) && stats::count_spikes(&q.gateway_rtts_ms, 100.0) >= 3 {
        add("wifi_power", Severity::Warn, Where::Wifi, "WiFi power saving is causing lag spikes",
            "Your WiFi card naps between packets to save power, which shows up as regular ping spikes.".into(),
            Action::Fix(Fix::DisableWifiPowerSaving), true);
    }
    if m.power_saver {
        add("power_plan", Severity::Warn, Where::Pc, "Windows is in power saver mode",
            "Power saver slows down your CPU and network card.".into(),
            Action::Fix(Fix::SetPowerPlanBalanced), true);
    }
    if let (Some(cur), Some((best, best_ms))) = (m.dns_current_ms, m.dns_best) {
        if cur > 50.0 && cur - best_ms > 30.0 {
            let secondary = DNS_PAIRS.iter().find(|(p, _)| *p == best.to_string()).and_then(|(_, s)| s.parse().ok()).unwrap_or(best);
            add("dns_slow", Severity::Warn, Where::Isp, "Your DNS is slow",
                format!("Looking up websites and game servers takes {cur:.0} ms; {best} answers in {best_ms:.0} ms."),
                Action::Fix(Fix::SetDns { primary: best, secondary }), true);
        }
    }

    // Plan ceiling: nothing local is wrong and WiFi could carry much more.
    let local_bad = out.iter().any(|f| f.severity == Severity::Bad && f.location != Where::Isp);
    if let WifiState::Connected(w) = &m.wifi {
        if !local_bad && w.link_mbps as f64 >= 2.0 * q.down_mbps {
            out.push(Finding {
                id: "plan_limit", severity: Severity::Info, location: Where::Isp,
                title: "Your internet plan is the speed limit".into(),
                explain: format!("Your WiFi can carry {} Mbps and you're getting {:.0} Mbps, so your PC and WiFi aren't holding you back.", w.link_mbps, q.down_mbps),
                action: advice(&["Check what speed your plan promises", "If you get much less than promised, contact your provider"], None),
                preselect: false,
            });
        }
    }

    out.sort_by_key(|f| f.severity);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::netusage::ProcNet;
    use crate::speedtest::QuickResult;
    use crate::stats::Grade;
    use crate::wifi::{Band, WifiInfo, WifiState};

    fn wifi() -> WifiInfo {
        WifiInfo { ssid: "Home".into(), rssi_dbm: -50, channel: 36, band: Band::G5, link_mbps: 866, same_channel_networks: 1, other_band_ssid_visible: false, driver_date: Some("2026-01-10".into()) }
    }
    fn healthy() -> Measurements {
        Measurements {
            quick: QuickResult { down_mbps: 500.0, up_mbps: 100.0, idle_ping_ms: 20.0, jitter_ms: 2.0, loss_pct: 0.0, loaded_ping_ms: 30.0, grade: Grade::A, gateway_loss_pct: Some(0.0), gateway_rtts_ms: vec![2.0; 100] },
            wifi: WifiState::Connected(wifi()),
            net_hogs: vec![],
            net_bytes_known: true,
            dns_current_ms: Some(20.0),
            dns_best: Some(("1.1.1.1".parse().unwrap(), 15.0)),
            update_downloading: false,
            sync_apps: vec![],
            power_saver: false,
            wifi_power_saving: Some(false),
            today: "2026-12-09".into(),
        }
    }
    fn ids(m: &Measurements) -> Vec<&'static str> { diagnose(m).iter().map(|f| f.id).collect() }
    fn with_wifi(f: impl FnOnce(&mut WifiInfo)) -> Measurements {
        let mut w = wifi(); f(&mut w);
        Measurements { wifi: WifiState::Connected(w), ..healthy() }
    }
    fn hog(pid: u32, bytes: u64) -> ProcNet { ProcNet { pid, exe: format!("app{pid}.exe"), bytes } }

    #[test] fn healthy_has_no_problems() { assert!(diagnose(&healthy()).iter().all(|f| f.severity == Severity::Info), "{:?}", ids(&healthy())); }

    #[test] fn rule_wifi_signal_fires() {
        let f = diagnose(&with_wifi(|w| w.rssi_dbm = -75));
        assert!(f.iter().any(|f| f.id == "wifi_signal" && f.severity == Severity::Bad));
        let f = diagnose(&with_wifi(|w| w.rssi_dbm = -65));
        assert!(f.iter().any(|f| f.id == "wifi_signal" && f.severity == Severity::Warn));
    }
    #[test] fn rule_wifi_signal_quiet() { assert!(!ids(&with_wifi(|w| w.rssi_dbm = -60)).contains(&"wifi_signal")); }

    #[test] fn rule_wifi_band_fires() { assert!(ids(&with_wifi(|w| { w.band = Band::G2_4; w.other_band_ssid_visible = true; })).contains(&"wifi_band")); }
    #[test] fn rule_wifi_band_quiet() { assert!(!ids(&with_wifi(|w| { w.band = Band::G2_4; w.other_band_ssid_visible = false; })).contains(&"wifi_band")); }

    #[test] fn rule_wifi_congestion_fires() { assert!(ids(&with_wifi(|w| w.same_channel_networks = 5)).contains(&"wifi_congestion")); }
    #[test] fn rule_wifi_congestion_quiet() { assert!(!ids(&with_wifi(|w| w.same_channel_networks = 4)).contains(&"wifi_congestion")); }

    #[test] fn rule_wifi_location_fires() {
        let f = diagnose(&Measurements { wifi: WifiState::NoLocationAccess, ..healthy() });
        let loc = f.iter().find(|f| f.id == "wifi_location").expect("wifi_location");
        assert!(matches!(&loc.action, Action::Advice { open: Some(u), .. } if u == "ms-settings:privacy-location"));
    }
    #[test] fn rule_wifi_location_quiet() { assert!(!ids(&healthy()).contains(&"wifi_location")); }

    #[test] fn rule_ethernet_fires() { let mut m = healthy(); m.quick.jitter_ms = 15.0; assert!(ids(&m).contains(&"ethernet")); }
    #[test] fn rule_ethernet_quiet() { let mut m = healthy(); m.quick.jitter_ms = 15.0; m.wifi = WifiState::NotOnWifi; assert!(!ids(&m).contains(&"ethernet")); }

    #[test] fn rule_loss_local_fires() { let mut m = healthy(); m.quick.gateway_loss_pct = Some(5.0); m.quick.loss_pct = 5.0; let i = ids(&m); assert!(i.contains(&"loss_local")); assert!(!i.contains(&"loss_isp")); }
    #[test] fn rule_loss_local_quiet() { assert!(!ids(&healthy()).contains(&"loss_local")); }

    #[test] fn rule_loss_isp_fires() {
        let mut m = healthy(); m.quick.loss_pct = 3.0;
        let f = diagnose(&m);
        assert!(f.iter().any(|f| f.id == "loss_isp" && f.location == Where::Isp));
    }
    #[test] fn rule_loss_isp_quiet() { assert!(!ids(&healthy()).contains(&"loss_isp")); }
    #[test] fn loss_with_silent_gateway_is_unlocated() {
        let mut m = healthy(); m.quick.loss_pct = 3.0; m.quick.gateway_loss_pct = None;
        let i = ids(&m); assert!(i.contains(&"loss_unlocated")); assert!(!i.contains(&"loss_isp"));
    }

    #[test] fn rule_bufferbloat_fires() { let mut m = healthy(); m.quick.grade = Grade::D; assert!(diagnose(&m).iter().any(|f| f.id == "bufferbloat" && f.severity == Severity::Bad)); }
    #[test] fn rule_bufferbloat_quiet() { let mut m = healthy(); m.quick.grade = Grade::B; assert!(!ids(&m).contains(&"bufferbloat")); }

    #[test] fn rule_net_hogs_fires() {
        let m = Measurements { net_hogs: vec![hog(10, 5_000_000), hog(11, 500)], ..healthy() };
        let f = diagnose(&m);
        let h = f.iter().find(|f| f.id == "net_hogs").expect("net_hogs");
        assert!(matches!(&h.action, Action::Fix(Fix::CloseApps { pids, .. }) if pids == &vec![10]));
        assert!(h.preselect);
    }
    #[test] fn rule_net_hogs_quiet() { assert!(!ids(&Measurements { net_hogs: vec![hog(11, 500)], ..healthy() }).contains(&"net_hogs")); }
    #[test] fn net_hogs_without_byte_counts_not_preselected() {
        let m = Measurements { net_hogs: vec![hog(10, 0)], net_bytes_known: false, ..healthy() };
        let f = diagnose(&m);
        assert!(f.iter().any(|f| f.id == "net_hogs" && !f.preselect));
    }

    #[test] fn rule_win_update_fires() {
        let f = diagnose(&Measurements { update_downloading: true, ..healthy() });
        assert!(f.iter().any(|f| f.id == "win_update" && matches!(&f.action, Action::Advice { open: Some(u), .. } if u == "ms-settings:windowsupdate")));
    }
    #[test] fn rule_win_update_quiet() { assert!(!ids(&healthy()).contains(&"win_update")); }

    #[test] fn rule_sync_apps_fires() { assert!(ids(&Measurements { sync_apps: vec![hog(20, 0)], ..healthy() }).contains(&"sync_apps")); }
    #[test] fn rule_sync_apps_quiet() { assert!(!ids(&healthy()).contains(&"sync_apps")); }

    #[test] fn rule_wifi_power_fires() {
        let mut m = healthy(); m.wifi_power_saving = Some(true);
        m.quick.gateway_rtts_ms = [vec![2.0; 90], vec![150.0; 3]].concat();
        assert!(diagnose(&m).iter().any(|f| f.id == "wifi_power" && matches!(f.action, Action::Fix(Fix::DisableWifiPowerSaving { .. }))));
    }
    #[test] fn rule_wifi_power_quiet() {
        let mut m = healthy(); m.wifi_power_saving = Some(true); // no spikes → no fix offered
        assert!(!ids(&m).contains(&"wifi_power"));
    }

    #[test] fn rule_power_plan_fires() { assert!(ids(&Measurements { power_saver: true, ..healthy() }).contains(&"power_plan")); }
    #[test] fn rule_power_plan_quiet() { assert!(!ids(&healthy()).contains(&"power_plan")); }

    #[test] fn rule_dns_slow_fires() {
        let m = Measurements { dns_current_ms: Some(120.0), dns_best: Some(("8.8.8.8".parse().unwrap(), 25.0)), ..healthy() };
        let f = diagnose(&m);
        let d = f.iter().find(|f| f.id == "dns_slow").expect("dns_slow");
        assert!(matches!(&d.action, Action::Fix(Fix::SetDns { primary, secondary }) if primary.to_string() == "8.8.8.8" && secondary.to_string() == "8.8.4.4"));
    }
    #[test] fn rule_dns_slow_quiet() {
        assert!(!ids(&Measurements { dns_current_ms: Some(60.0), dns_best: Some(("1.1.1.1".parse().unwrap(), 40.0)), ..healthy() }).contains(&"dns_slow"));
    }

    #[test] fn rule_plan_limit_fires() {
        let mut m = healthy(); m.quick.down_mbps = 90.0; // link 866 ≥ 2×90
        assert!(diagnose(&m).iter().any(|f| f.id == "plan_limit" && f.severity == Severity::Info));
    }
    #[test] fn rule_plan_limit_quiet() {
        let mut m = with_wifi(|w| w.rssi_dbm = -80); m.quick.down_mbps = 90.0; // local problem → not the plan
        assert!(!ids(&m).contains(&"plan_limit"));
    }

    #[test] fn rule_old_driver_fires() { assert!(ids(&with_wifi(|w| w.driver_date = Some("2023-04-19".into()))).contains(&"old_driver")); }
    #[test] fn rule_old_driver_quiet() { assert!(!ids(&with_wifi(|w| w.driver_date = Some("2025-01-01".into()))).contains(&"old_driver")); }

    #[test] fn ethernet_has_no_wifi_findings() {
        let mut m = Measurements { wifi: WifiState::NotOnWifi, ..healthy() };
        m.quick.jitter_ms = 30.0;
        assert!(ids(&m).iter().all(|i| !i.starts_with("wifi_") && *i != "old_driver"));
    }
    #[test] fn bad_sorted_first() {
        let mut m = with_wifi(|w| w.same_channel_networks = 9);
        m.quick.grade = Grade::F;
        let f = diagnose(&m);
        assert_eq!(f[0].severity, Severity::Bad);
    }
}
