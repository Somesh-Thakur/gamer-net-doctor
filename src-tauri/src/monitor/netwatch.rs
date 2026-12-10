//! Per-second pings to the router and the game server, and which other app moved the most bytes.
use std::collections::HashMap;
use std::net::IpAddr;

const FALLBACK: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(1, 1, 1, 1));

/// First relay of the region set on the Regions page, else 1.1.1.1.
pub fn pick_server(regions: &[crate::regions::Region], code: Option<&str>) -> IpAddr {
    code.and_then(|c| regions.iter().find(|r| r.code == c))
        .and_then(|r| r.relays.first())
        .map_or(FALLBACK, |a| IpAddr::V4(*a.ip()))
}

pub fn server_target(regions: &[crate::regions::Region]) -> IpAddr {
    let code = crate::settings::get("my_region").and_then(|v| v.as_str().map(str::to_string));
    pick_server(regions, code.as_deref())
}

/// One ping each, in parallel, 900 ms timeout. `None` = lost (or no gateway).
pub fn ping_pair(server: IpAddr, gateway: Option<IpAddr>) -> (Option<f64>, Option<f64>) {
    let one = |a: IpAddr| crate::icmp::ping(a, 1, 900).rtts_ms.first().copied();
    std::thread::scope(|s| {
        let g = gateway.map(|gw| s.spawn(move || one(gw)));
        let sv = one(server);
        (sv, g.and_then(|h| h.join().ok().flatten()))
    })
}

/// The non-game, non-system process that moved the most bytes.
pub fn top_other(bytes: &HashMap<u32, u64>, game_pid: Option<u32>, names: &HashMap<u32, String>) -> Option<(String, u64)> {
    bytes.iter()
        .filter(|(pid, b)| **pid > 4 && Some(**pid) != game_pid && **b > 0)
        .max_by_key(|(_, b)| **b)
        .map(|(pid, b)| (names.get(pid).cloned().unwrap_or_else(|| format!("PID {pid}")), *b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn top_other_skips_game_and_system() {
        let bytes = HashMap::from([(0, 9_000_000), (4, 8_000_000), (77, 7_000_000), (100, 2_000_000), (200, 3_000_000)]);
        let names = HashMap::from([(100, "chrome.exe".to_string()), (200, "steam.exe".to_string())]);
        assert_eq!(top_other(&bytes, Some(77), &names), Some(("steam.exe".to_string(), 3_000_000)));
        assert_eq!(top_other(&HashMap::new(), Some(77), &names), None);
    }

    #[test]
    fn server_is_region_relay_else_cloudflare() {
        let r = crate::regions::Region { code: "fra".into(), name: "Frankfurt".into(), relays: vec!["155.133.226.1:27015".parse().unwrap()] };
        assert_eq!(pick_server(&[r.clone()], Some("fra")), "155.133.226.1".parse::<IpAddr>().unwrap());
        assert_eq!(pick_server(&[r], Some("sto")), "1.1.1.1".parse::<IpAddr>().unwrap());
        assert_eq!(pick_server(&[], None), "1.1.1.1".parse::<IpAddr>().unwrap());
    }
}
