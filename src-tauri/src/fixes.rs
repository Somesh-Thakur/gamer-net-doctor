use crate::diagnose::Fix;
use crate::elevate::{self, ElevateError};
use crate::{icmp, shell};
use serde::{Deserialize, Serialize};
use std::net::IpAddr;
use std::path::{Path, PathBuf};

const WIFI_SUB: &str = "19cbb8fa-5279-450e-9fac-8a3d5fedd0c1"; // Wireless Adapter Settings
const WIFI_POWER: &str = "12bbebe6-58d6-4636-95bb-3217ef867c1a"; // Power Saving Mode (0 = Maximum Performance)
pub const POWER_SAVER: &str = "a1841308-3541-4fab-bc81-f71556f20b4a";
pub const BALANCED: &str = "381b4222-f694-41f0-9685-ff5bb260df2e";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum UndoEntry {
    Dns { if_index: u32, previous: Vec<IpAddr>, was_dhcp: bool },
    WifiPower { scheme: String, previous: (u32, u32) },
    PowerPlan { previous_guid: String },
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UndoLog { pub entries: Vec<UndoEntry> }

impl UndoLog {
    /// Missing, empty or corrupt â†’ empty log.
    pub fn load(path: &Path) -> UndoLog {
        std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }
    /// Temp file + rename, so a crash never leaves a half-written log.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let tmp = path.with_extension("json.tmp");
        // Runs as admin: never write through a pre-planted file or link at the temp name.
        let _ = std::fs::remove_file(&tmp);
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        std::io::Write::write_all(&mut f, &serde_json::to_vec_pretty(self)?)?;
        drop(f);
        std::fs::rename(tmp, path)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ApplyReport {
    pub applied: Vec<String>,
    pub failed: Vec<(String, String)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApplyInput { pub fixes: Vec<Fix>, pub undo_path: PathBuf }

pub fn undo_path() -> PathBuf { crate::paths::app_dir().join("undo.json") }

// ---- reading current state (no admin) ----

pub fn active_scheme() -> Option<String> {
    let s = shell::run("powercfg", &["/getactivescheme"]).ok()?;
    s.split_whitespace().find(|w| w.len() == 36 && w.matches('-').count() == 4).map(str::to_lowercase)
}

pub fn is_power_saver() -> bool { active_scheme().as_deref() == Some(POWER_SAVER) }

/// (AC, DC) index of WiFi power saving on the active scheme.
pub fn wifi_power_index() -> Option<(u32, u32)> {
    let s = shell::run("powercfg", &["/q", "SCHEME_CURRENT", WIFI_SUB, WIFI_POWER]).ok()?;
    let mut idx = s.lines().filter_map(|l| l.rsplit_once("0x")).filter_map(|(_, h)| u32::from_str_radix(h.trim(), 16).ok());
    // Output lists the two "Current ... Index: 0x.." lines last.
    let v: Vec<u32> = idx.by_ref().collect();
    (v.len() >= 2).then(|| (v[v.len() - 2], v[v.len() - 1]))
}

/// DNS servers of the default-route interface: (if_index, servers, configured_statically).
pub fn current_dns() -> Option<(u32, Vec<IpAddr>, bool)> {
    let (_, idx) = icmp::default_route()?;
    let script = format!(
        "$a = Get-NetAdapter -InterfaceIndex {idx}; $ns = (Get-ItemProperty \"HKLM:\\SYSTEM\\CurrentControlSet\\Services\\Tcpip\\Parameters\\Interfaces\\$($a.InterfaceGuid)\" -ErrorAction SilentlyContinue).NameServer; \
         \"$ns|\" + ((Get-DnsClientServerAddress -InterfaceIndex {idx} -AddressFamily IPv4).ServerAddresses -join ',')"
    );
    let out = shell::ps(&script).ok()?;
    let (static_ns, servers) = out.split_once('|')?;
    let ips = servers.split(',').filter_map(|s| s.trim().parse().ok()).collect();
    Some((idx, ips, !static_ns.trim().is_empty()))
}

// ---- changing state (elevated helper) ----

/// Sets WiFi power saving on one specific plan, and re-applies it if that plan is active.
fn set_wifi_power(scheme: &str, ac: u32, dc: u32) -> Result<(), String> {
    shell::run("powercfg", &["/setacvalueindex", scheme, WIFI_SUB, WIFI_POWER, &ac.to_string()])?;
    shell::run("powercfg", &["/setdcvalueindex", scheme, WIFI_SUB, WIFI_POWER, &dc.to_string()])?;
    if active_scheme().as_deref() == Some(scheme) { shell::run("powercfg", &["/setactive", scheme])?; }
    Ok(())
}

fn label(f: &Fix) -> &'static str {
    match f {
        Fix::SetDns { .. } => "Faster DNS",
        Fix::DisableWifiPowerSaving => "WiFi power saving",
        Fix::SetPowerPlanBalanced => "Power plan",
        Fix::CloseApps { .. } => "Close apps",
    }
}

fn set_dns(if_index: u32, servers: &[IpAddr]) -> Result<(), String> {
    let cmd = if servers.is_empty() {
        format!("Set-DnsClientServerAddress -InterfaceIndex {if_index} -ResetServerAddresses")
    } else {
        let list: Vec<String> = servers.iter().map(|s| format!("'{s}'")).collect();
        format!("Set-DnsClientServerAddress -InterfaceIndex {if_index} -ServerAddresses {}", list.join(","))
    };
    shell::ps(&format!("{cmd}; Clear-DnsClientCache")).map(|_| ())
}

/// Record the undo entry, save it, then change the setting.
fn apply_one(fix: &Fix, log: &mut UndoLog, path: &Path) -> Result<String, String> {
    let (entry, label) = match fix {
        Fix::SetDns { .. } => {
            let (if_index, previous, is_static) = current_dns().ok_or("couldn't read current DNS")?;
            (UndoEntry::Dns { if_index, previous, was_dhcp: !is_static }, "Switched to faster DNS")
        }
        Fix::DisableWifiPowerSaving => (
            UndoEntry::WifiPower { scheme: active_scheme().ok_or("couldn't read power plan")?, previous: wifi_power_index().ok_or("couldn't read WiFi power setting")? },
            "Turned off WiFi power saving",
        ),
        Fix::SetPowerPlanBalanced => (UndoEntry::PowerPlan { previous_guid: active_scheme().ok_or("couldn't read power plan")? }, "Switched from power saver to Balanced"),
        Fix::CloseApps { .. } => return Err("apps are closed by the main app".into()),
    };
    log.entries.push(entry);
    log.save(path).map_err(|e| e.to_string())?;
    match fix {
        Fix::SetDns { primary, secondary } => {
            let UndoEntry::Dns { if_index, .. } = log.entries.last().unwrap() else { unreachable!() };
            set_dns(*if_index, &[*primary, *secondary])?
        }
        Fix::DisableWifiPowerSaving => {
            let UndoEntry::WifiPower { scheme, .. } = log.entries.last().unwrap() else { unreachable!() };
            set_wifi_power(&scheme.clone(), 0, 0)?
        }
        Fix::SetPowerPlanBalanced => shell::run("powercfg", &["/setactive", BALANCED]).map(|_| ())?,
        Fix::CloseApps { .. } => unreachable!(),
    }
    Ok(label.into())
}

/// The elevated helper only reads/writes `...\GamerNetDoctor\undo.json`, never through a link.
pub fn valid_undo_path(p: &Path) -> bool {
    let named = p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("undo.json"))
        && p.parent().and_then(|d| d.file_name()).is_some_and(|n| n.eq_ignore_ascii_case(crate::paths::APP_DIR));
    let not_link = |q: &Path| std::fs::symlink_metadata(q).map(|m| !m.file_type().is_symlink()).unwrap_or(true);
    named && not_link(p) && p.parent().is_some_and(not_link)
}

/// The elevated helper only sets DNS servers from the known public pairs.
fn valid_fix(f: &Fix) -> bool {
    match f {
        Fix::SetDns { primary, secondary } => crate::diagnose::DNS_PAIRS.iter().any(|(p, s)| *p == primary.to_string() && *s == secondary.to_string()),
        _ => true,
    }
}

/// Apply in a safe order: power plan before WiFi power (the WiFi setting lives inside the active plan).
pub fn ordered(fixes: &[Fix]) -> Vec<Fix> {
    let mut v = fixes.to_vec();
    v.sort_by_key(|f| match f { Fix::SetPowerPlanBalanced => 0, Fix::DisableWifiPowerSaving => 1, _ => 2 });
    v
}

/// Runs inside the elevated helper.
pub fn apply(input: ApplyInput) -> ApplyReport {
    let mut r = ApplyReport::default();
    if !valid_undo_path(&input.undo_path) {
        r.failed.push(("all fixes".into(), "refused: unexpected undo file location".into()));
        return r;
    }
    let mut log = UndoLog::load(&input.undo_path);
    for f in &ordered(&input.fixes) {
        if !valid_fix(f) {
            r.failed.push((label(f).into(), "refused: not one of the known DNS providers".into()));
            continue;
        }
        match apply_one(f, &mut log, &input.undo_path) {
            Ok(label) => r.applied.push(label),
            Err(e) => r.failed.push((label(f).into(), e)),
        }
    }
    r
}

/// Runs inside the elevated helper. Restores newest first, then clears the log.
pub fn undo_all(undo_path: PathBuf) -> ApplyReport {
    let mut r = ApplyReport::default();
    if !valid_undo_path(&undo_path) {
        r.failed.push(("undo".into(), "refused: unexpected undo file location".into()));
        return r;
    }
    let log = UndoLog::load(&undo_path);
    for e in log.entries.iter().rev() {
        let res = match e {
            UndoEntry::Dns { if_index, previous, was_dhcp } => set_dns(*if_index, if *was_dhcp { &[] } else { previous }).map(|_| "Restored your DNS"),
            UndoEntry::WifiPower { scheme, previous: (ac, dc) } => set_wifi_power(scheme, *ac, *dc).map(|_| "Restored WiFi power saving"),
            UndoEntry::PowerPlan { previous_guid } => shell::run("powercfg", &["/setactive", previous_guid]).map(|_| "Restored your power plan"),
        };
        match res {
            Ok(l) => r.applied.push(l.into()),
            Err(err) => r.failed.push((format!("{e:?}"), err)),
        }
    }
    if r.failed.is_empty() { let _ = UndoLog::default().save(&undo_path); }
    r
}

/// System fixes go to the elevated helper; CloseApps is skipped here (handled by cleanup).
pub fn fix_all_with(
    fixes: &[Fix],
    undo_path: &Path,
    runner: impl FnOnce(&ApplyInput) -> Result<ApplyReport, ElevateError>,
) -> Result<ApplyReport, String> {
    let system: Vec<Fix> = fixes.iter().filter(|f| !matches!(f, Fix::CloseApps { .. })).cloned().collect();
    if system.is_empty() { return Ok(ApplyReport::default()); }
    match runner(&ApplyInput { fixes: system, undo_path: undo_path.to_path_buf() }) {
        Ok(r) => Ok(r),
        Err(ElevateError::Declined) => Err("cancelled, nothing changed".into()),
        Err(ElevateError::Failed(e)) => Err(e),
    }
}

/// Elevated system fixes first; only if that wasn't declined, close apps. A declined prompt changes nothing at all.
pub fn fix_everything_with(
    fixes: &[Fix],
    undo_path: &Path,
    runner: impl FnOnce(&ApplyInput) -> Result<ApplyReport, ElevateError>,
    closer: impl Fn(&[u32]) -> Vec<(u32, bool)>,
) -> Result<ApplyReport, String> {
    let mut report = fix_all_with(fixes, undo_path, runner)?;
    for f in fixes {
        if let Fix::CloseApps { pids, names } = f {
            let res = closer(pids);
            if res.is_empty() {
                report.failed.push((names.join(", "), "kept open: it's needed by a game or Windows".into()));
            } else if res.iter().all(|(_, ok)| *ok) {
                report.applied.push(format!("Closed {}", names.join(", ")));
            } else {
                report.failed.push((names.join(", "), "didn't close; it may be asking to save your work".into()));
            }
        }
    }
    Ok(report)
}

pub fn undo_all_elevated() -> Result<ApplyReport, String> {
    if UndoLog::load(&undo_path()).entries.is_empty() {
        return Ok(ApplyReport { applied: vec!["Nothing to undo".into()], failed: vec![] });
    }
    match elevate::run_elevated::<_, ApplyReport>("undo-fixes", &undo_path()) {
        Ok(r) => Ok(r),
        Err(ElevateError::Declined) => Err("cancelled, nothing changed".into()),
        Err(ElevateError::Failed(e)) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnose::Fix;
    use crate::elevate::ElevateError;

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("gnd-test-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d.join("undo.json")
    }
    #[test]
    #[ignore = "reads this PC's settings"]
    fn live_read_state() {
        println!("scheme={:?} saver={} wifi_power={:?} dns={:?}", active_scheme(), is_power_saver(), wifi_power_index(), current_dns());
        assert!(active_scheme().is_some());
        assert!(wifi_power_index().is_some());
    }
    #[test] fn helper_accepts_only_app_undo_path() {
        assert!(valid_undo_path(&tmp("ok").parent().unwrap().parent().unwrap().join("GamerNetDoctor").join("undo.json")));
        assert!(!valid_undo_path(std::path::Path::new(r"C:\Windows\System32\drivers\etc\hosts")));
        assert!(!valid_undo_path(std::path::Path::new(r"C:\x\GamerNetDoctor\evil.json")));
        assert!(!valid_undo_path(std::path::Path::new(r"C:\x\Other\undo.json")));
    }
    #[test] fn helper_rejects_unknown_dns_and_bad_path() {
        let r = apply(ApplyInput { fixes: vec![Fix::SetDns { primary: "6.6.6.6".parse().unwrap(), secondary: "6.6.6.7".parse().unwrap() }], undo_path: tmp("dns").parent().unwrap().join("x").join("GamerNetDoctor").join("undo.json") });
        assert!(r.applied.is_empty() && r.failed.len() == 1);
        let r = apply(ApplyInput { fixes: vec![Fix::SetPowerPlanBalanced], undo_path: r"C:\Windows\evil.json".into() });
        assert!(r.applied.is_empty() && r.failed.len() == 1);
    }
    #[test] fn power_plan_applied_before_wifi_power() {
        let o = ordered(&[Fix::DisableWifiPowerSaving, Fix::SetDns { primary: "1.1.1.1".parse().unwrap(), secondary: "1.0.0.1".parse().unwrap() }, Fix::SetPowerPlanBalanced]);
        assert_eq!(o[0], Fix::SetPowerPlanBalanced);
        assert_eq!(o[1], Fix::DisableWifiPowerSaving);
    }
    #[test] fn undo_missing_file_is_empty() { assert!(UndoLog::load(&tmp("missing")).entries.is_empty()); }
    #[test] fn undo_corrupt_file_is_empty() {
        let p = tmp("corrupt"); std::fs::write(&p, "{not json").unwrap();
        assert!(UndoLog::load(&p).entries.is_empty());
        let p = tmp("empty"); std::fs::write(&p, "").unwrap();
        assert!(UndoLog::load(&p).entries.is_empty());
    }
    #[test] fn undo_roundtrip() {
        let p = tmp("roundtrip");
        let log = UndoLog { entries: vec![UndoEntry::PowerPlan { previous_guid: "abc".into() }, UndoEntry::WifiPower { scheme: "s".into(), previous: (2, 3) }] };
        log.save(&p).unwrap();
        assert_eq!(UndoLog::load(&p), log);
    }
    #[test] fn save_is_atomic() {
        let p = tmp("atomic");
        UndoLog { entries: vec![UndoEntry::PowerPlan { previous_guid: "x".into() }] }.save(&p).unwrap();
        assert!(!p.with_extension("json.tmp").exists());
        assert_eq!(UndoLog::load(&p).entries.len(), 1);
    }
    #[test] fn declined_means_nothing_changed() {
        let p = tmp("declined");
        let r = fix_all_with(&[Fix::SetPowerPlanBalanced], &p, |_| Err(ElevateError::Declined));
        assert_eq!(r, Err("cancelled, nothing changed".to_string()));
        assert!(UndoLog::load(&p).entries.is_empty());
    }
    #[test] fn declined_closes_no_apps() {
        let p = tmp("declined-apps");
        let fixes = [Fix::SetPowerPlanBalanced, Fix::CloseApps { pids: vec![7], names: vec!["a.exe".into()] }];
        let r = fix_everything_with(&fixes, &p, |_| Err(ElevateError::Declined), |_| panic!("must not close apps after a declined prompt"));
        assert_eq!(r, Err("cancelled, nothing changed".to_string()));
    }
    #[test] fn apps_closed_after_system_fixes() {
        let p = tmp("apps-after");
        let fixes = [Fix::CloseApps { pids: vec![7], names: vec!["a.exe".into()] }, Fix::SetPowerPlanBalanced];
        let r = fix_everything_with(&fixes, &p, |_| Ok(ApplyReport { applied: vec!["sys".into()], failed: vec![] }), |pids| pids.iter().map(|p| (*p, true)).collect()).unwrap();
        assert_eq!(r.applied, vec!["sys".to_string(), "Closed a.exe".to_string()]);
    }
    #[test] fn protected_apps_reported_as_kept_open() {
        let p = tmp("kept");
        let fixes = [Fix::CloseApps { pids: vec![7], names: vec!["steam.exe".into()] }];
        let r = fix_everything_with(&fixes, &p, |_| panic!("no system fixes"), |_| vec![]).unwrap();
        assert!(r.applied.is_empty());
        assert_eq!(r.failed.len(), 1);
    }
    #[test] fn close_apps_never_go_to_elevated_helper() {
        let p = tmp("closeapps");
        let r = fix_all_with(&[Fix::CloseApps { pids: vec![1], names: vec![] }], &p, |_| panic!("should not elevate"));
        assert_eq!(r.unwrap().applied.len(), 0);
    }
}
