use std::net::{IpAddr, Ipv4Addr};
use windows::Win32::NetworkManagement::IpHelper::{
    GetIpForwardTable, IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho, ICMP_ECHO_REPLY, MIB_IPFORWARDTABLE,
};

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct PingResult {
    pub sent: u32,
    pub received: u32,
    pub rtts_ms: Vec<f64>,
}

/// Blocking ICMP echo. No admin needed.
/// shortcut: IPv4 only (IcmpSendEcho); IPv6 targets count as all lost — add Icmp6SendEcho2 if IPv6-only users appear.
pub fn ping(addr: IpAddr, count: u32, timeout_ms: u32) -> PingResult {
    let mut r = PingResult { sent: count, ..Default::default() };
    let IpAddr::V4(v4) = addr else { return r };
    let Ok(h) = (unsafe { IcmpCreateFile() }) else { return r };
    let payload = [0x47u8; 32];
    let mut buf = vec![0u8; std::mem::size_of::<ICMP_ECHO_REPLY>() + payload.len() + 8];
    for _ in 0..count {
        let n = unsafe {
            IcmpSendEcho(
                h,
                u32::from_ne_bytes(v4.octets()),
                payload.as_ptr() as _,
                payload.len() as u16,
                None,
                buf.as_mut_ptr() as _,
                buf.len() as u32,
                timeout_ms,
            )
        };
        if n > 0 {
            let reply = unsafe { &*(buf.as_ptr() as *const ICMP_ECHO_REPLY) };
            if reply.Status == 0 {
                r.received += 1;
                r.rtts_ms.push(reply.RoundTripTime as f64);
            }
        }
    }
    unsafe { let _ = IcmpCloseHandle(h); }
    r
}

/// Next hop of the lowest-metric default route.
pub fn default_gateway() -> Option<IpAddr> {
    default_route().map(|(gw, _)| gw)
}

/// (gateway, interface index) of the lowest-metric default route.
pub fn default_route() -> Option<(IpAddr, u32)> {
    let mut size = 0u32;
    unsafe { GetIpForwardTable(None, &mut size, true) };
    if size == 0 { return None; }
    let mut buf = vec![0u8; size as usize];
    let table = buf.as_mut_ptr() as *mut MIB_IPFORWARDTABLE;
    if unsafe { GetIpForwardTable(Some(table), &mut size, true) } != 0 { return None; }
    let n = unsafe { (*table).dwNumEntries } as usize;
    let rows = unsafe { std::slice::from_raw_parts((*table).table.as_ptr(), n) };
    rows.iter()
        .filter(|r| r.dwForwardDest == 0 && r.dwForwardMask == 0 && r.dwForwardNextHop != 0)
        .min_by_key(|r| r.dwForwardMetric1)
        .map(|r| (IpAddr::V4(Ipv4Addr::from(r.dwForwardNextHop.to_ne_bytes())), r.dwForwardIfIndex))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "needs network"]
    fn live_ping_cloudflare() {
        let r = ping("1.1.1.1".parse().unwrap(), 3, 1000);
        assert!(r.received > 0, "{r:?}");
        assert!(default_gateway().is_some());
    }
    #[test]
    fn ipv6_counts_as_lost() {
        let r = ping("::1".parse().unwrap(), 2, 100);
        assert_eq!((r.sent, r.received), (2, 0));
    }
}
