use crate::{icmp, stats};
use serde::Serialize;
use std::net::{IpAddr, Ipv4Addr, SocketAddrV4};

pub const SDR_URL: &str = "https://api.steampowered.com/ISteamApps/GetSDRConfig/v1/?appid=730";

#[derive(Debug, Clone)]
pub struct Region {
    pub code: String,
    pub name: String,
    pub relays: Vec<SocketAddrV4>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RegionPing {
    pub code: String,
    pub name: String,
    pub median_ms: Option<f64>,
    pub loss_pct: f64,
}

/// Steam relay config → regions that have relays. Bad JSON → empty.
pub fn parse_sdr(json: &str) -> Vec<Region> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else { return vec![] };
    let Some(pops) = v.get("pops").and_then(|p| p.as_object()) else { return vec![] };
    let mut out: Vec<Region> = pops
        .iter()
        .filter_map(|(code, pop)| {
            let relays: Vec<SocketAddrV4> = pop
                .get("relays")?
                .as_array()?
                .iter()
                .filter_map(|r| {
                    let ip: Ipv4Addr = r.get("ipv4")?.as_str()?.parse().ok()?;
                    let port = r.get("port_range")?.get(0)?.as_u64()? as u16;
                    Some(SocketAddrV4::new(ip, port))
                })
                .collect();
            if relays.is_empty() { return None; }
            let name = pop.get("desc").and_then(|d| d.as_str()).unwrap_or(code).to_string();
            Some(Region { code: code.clone(), name, relays })
        })
        .collect();
    out.sort_by(|a, b| a.code.cmp(&b.code));
    out
}

/// 3 relays × 5 ICMP probes per region, all regions in parallel. Sorted fastest first.
pub fn ping_all(regions: &[Region]) -> Vec<RegionPing> {
    let handles: Vec<_> = regions
        .iter()
        .cloned()
        .map(|r| {
            std::thread::spawn(move || {
                let (mut sent, mut recv, mut rtts) = (0, 0, Vec::new());
                for relay in r.relays.iter().take(3) {
                    let p = icmp::ping(IpAddr::V4(*relay.ip()), 5, 1000);
                    sent += p.sent;
                    recv += p.received;
                    rtts.extend(p.rtts_ms);
                }
                RegionPing { code: r.code, name: r.name, median_ms: stats::median(&rtts), loss_pct: stats::loss_pct(sent, recv) }
            })
        })
        .collect();
    let mut out: Vec<RegionPing> = handles.into_iter().filter_map(|h| h.join().ok()).collect();
    out.sort_by(|a, b| a.median_ms.unwrap_or(f64::MAX).total_cmp(&b.median_ms.unwrap_or(f64::MAX)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parse_fixture() {
        let r = parse_sdr(include_str!("../tests/fixtures/sdr_config.json"));
        assert!(!r.is_empty());
        let bom = r.iter().find(|r| r.code == "bom2").expect("bom2 present");
        assert!(!bom.relays.is_empty());
        assert!(r.iter().all(|r| !r.relays.is_empty()), "pops without relays are skipped");
    }
    #[test]
    #[ignore = "needs network"]
    fn live_ping_all() {
        let r = ping_all(&parse_sdr(include_str!("../tests/fixtures/sdr_config.json")));
        for p in r.iter().take(5) { println!("{} {:?} {}%", p.name, p.median_ms, p.loss_pct); }
        assert!(r[0].median_ms.is_some());
    }
    #[test]
    fn parse_garbage_is_empty() {
        assert!(parse_sdr("{not json").is_empty());
        assert!(parse_sdr(r#"{"pops":{"x":{"desc":"X","extra":1}}}"#).is_empty());
    }
}
