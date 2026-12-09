use crate::diagnose::{self, Finding, Measurements, DNS_PAIRS};
use crate::elevate::{self, ElevateError};
use crate::netusage::{self, ProcNet};
use crate::speedtest::{self, Progress, QuickResult};
use crate::{cleanup, fixes, shell, stats, wifi};
use serde::Serialize;
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize)]
pub struct DeepScanResult {
    pub quick: QuickResult,
    pub findings: Vec<Finding>,
    pub net_bytes_known: bool,
}

const SYNC_APPS: [&str; 3] = ["onedrive.exe", "dropbox.exe", "googledrivefs.exe"];
const DNS_NAMES: [&str; 5] = ["www.google.com", "steamcommunity.com", "www.youtube.com", "discord.com", "www.cloudflare.com"];

/// Days since 1970-01-01 → "yyyy-mm-dd" (Howard Hinnant's civil_from_days).
pub fn ymd_from_days(days: i64) -> String {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02}")
}

fn today() -> String {
    ymd_from_days(SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64 / 86_400).unwrap_or(0))
}

/// DNS query for an A record.
pub fn build_query(id: u16, name: &str) -> Vec<u8> {
    let mut q = id.to_be_bytes().to_vec();
    q.extend_from_slice(&[0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0]); // RD; 1 question
    for label in name.split('.') {
        q.push(label.len() as u8);
        q.extend_from_slice(label.as_bytes());
    }
    q.extend_from_slice(&[0, 0, 1, 0, 1]); // root, type A, class IN
    q
}

fn time_lookup(server: IpAddr, name: &str, id: u16) -> Option<f64> {
    let bind: SocketAddr = if server.is_ipv4() { "0.0.0.0:0".parse().ok()? } else { "[::]:0".parse().ok()? };
    let s = UdpSocket::bind(bind).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let t = Instant::now();
    s.send_to(&build_query(id, name), (server, 53)).ok()?;
    let mut buf = [0u8; 512];
    loop {
        let n = s.recv(&mut buf).ok()?;
        if n >= 2 && buf[0..2] == id.to_be_bytes() { return Some(t.elapsed().as_secs_f64() * 1000.0); }
    }
}

/// Median of 10 lookups; None if most fail.
fn dns_ms(server: IpAddr) -> Option<f64> {
    let samples: Vec<f64> = (0..10u16).filter_map(|i| time_lookup(server, DNS_NAMES[i as usize % 5], 0x4700 + i)).collect();
    (samples.len() >= 5).then(|| stats::median(&samples)).flatten()
}

/// The resolver we may time and replace. Loopback (VPN/WARP-style local resolvers) → never touched.
pub fn timeable_dns(current: &[IpAddr]) -> Option<IpAddr> {
    if current.is_empty() || current.iter().any(|ip| ip.is_loopback()) { return None; }
    current.first().copied()
}

fn update_downloading() -> bool {
    shell::ps("@(Get-DeliveryOptimizationStatus | Where-Object Status -eq 'Downloading').Count")
        .ok()
        .and_then(|s| s.parse::<u32>().ok())
        .is_some_and(|n| n > 0)
}

/// Everything except the speed test and per-app bytes. Blocking (~5 s).
fn local_checks() -> (wifi::WifiState, Option<f64>, Option<(IpAddr, f64)>, bool, Vec<ProcNet>, bool, Option<bool>) {
    let w = wifi::read();
    let current = fixes::current_dns().map(|(_, ips, _)| ips).unwrap_or_default();
    let dns_current = timeable_dns(&current).and_then(dns_ms);
    let dns_best = if dns_current.is_some() {
        DNS_PAIRS
            .iter()
            .filter_map(|(p, _)| p.parse::<IpAddr>().ok())
            .filter_map(|ip| dns_ms(ip).map(|ms| (ip, ms)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
    } else {
        None
    };
    let sync: Vec<ProcNet> = cleanup::snapshot()
        .into_iter()
        .filter(|p| SYNC_APPS.contains(&p.exe.to_lowercase().as_str()))
        .map(|p| ProcNet { pid: p.pid, exe: p.exe, bytes: 0 })
        .collect();
    let wifi_power = fixes::wifi_power_index().map(|(ac, dc)| ac != 0 || dc != 0);
    (w, dns_current, dns_best, update_downloading(), sync, fixes::is_power_saver(), wifi_power)
}

/// Steps: "apps" (asks for admin), "pc", "speed". `progress` gets speed-test progress.
pub async fn run_deep(
    step: impl Fn(&'static str) + Send + Sync + 'static,
    progress: impl Fn(Progress) + Send + Sync + 'static,
) -> Result<DeepScanResult, String> {
    let me = std::process::id();
    step("apps");
    let measured = tauri::async_runtime::spawn_blocking(|| {
        elevate::run_elevated::<u64, Result<Vec<ProcNet>, String>>("measure-net", &5)
    })
    .await
    .map_err(|e| e.to_string())?;
    let (hogs, known) = match measured {
        Ok(Ok(v)) => (v, true),
        Ok(Err(_)) | Err(ElevateError::Declined) | Err(ElevateError::Failed(_)) => {
            (tauri::async_runtime::spawn_blocking(netusage::connections_only).await.unwrap_or_default(), false)
        }
    };
    // Never offer to close games, launchers mid-game, Discord, system or this app.
    let lists = crate::lists::load().await;
    let hogs: Vec<ProcNet> = tauri::async_runtime::spawn_blocking(move || {
        let ok = cleanup::closable(&hogs.iter().map(|h| h.pid).collect::<Vec<_>>(), &cleanup::snapshot_light(), &lists, &crate::games::game_dirs(), me);
        hogs.into_iter().filter(|h| ok.contains(&h.pid)).collect()
    })
    .await
    .unwrap_or_default();

    step("pc");
    let (w, dns_current, dns_best, update, sync, saver, wifi_power) =
        tauri::async_runtime::spawn_blocking(local_checks).await.map_err(|e| e.to_string())?;

    step("speed");
    let quick = speedtest::run(progress).await.map_err(|e| e.to_string())?;

    let m = Measurements {
        quick: quick.clone(),
        wifi: w,
        net_hogs: hogs,
        net_bytes_known: known,
        dns_current_ms: dns_current,
        dns_best,
        update_downloading: update,
        sync_apps: sync,
        power_saver: saver,
        wifi_power_saving: wifi_power,
        today: today(),
    };
    Ok(DeepScanResult { quick, findings: diagnose::diagnose(&m), net_bytes_known: known })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn civil_date() {
        assert_eq!(ymd_from_days(0), "1970-01-01");
        assert_eq!(ymd_from_days(20_431), "2025-12-09");
        assert_eq!(ymd_from_days(19_782), "2024-02-29");
    }
    #[test] fn dns_query_encodes_labels() {
        let q = build_query(0x1234, "www.google.com");
        assert_eq!(&q[0..2], &[0x12, 0x34]);
        assert_eq!(&q[12..], b"\x03www\x06google\x03com\x00\x00\x01\x00\x01");
    }
    #[test] fn loopback_dns_is_never_timed_or_replaced() {
        assert_eq!(timeable_dns(&["127.0.2.2".parse().unwrap()]), None);
        assert_eq!(timeable_dns(&["::1".parse().unwrap(), "192.168.1.1".parse().unwrap()]), None);
        assert_eq!(timeable_dns(&["192.168.1.1".parse().unwrap()]), Some("192.168.1.1".parse().unwrap()));
        assert_eq!(timeable_dns(&[]), None);
    }
}
