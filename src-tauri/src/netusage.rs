use ferrisetw::parser::Parser;
use ferrisetw::provider::Provider;
use ferrisetw::schema_locator::SchemaLocator;
use ferrisetw::trace::UserTrace;
use ferrisetw::EventRecord;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::Win32::NetworkManagement::IpHelper::{GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_CONNECTIONS};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcNet {
    pub pid: u32,
    pub exe: String,
    pub bytes: u64,
}

/// Microsoft-Windows-Kernel-Network.
const KERNEL_NETWORK: &str = "7dd42a49-5329-4832-8dfd-43d979153a88";
/// TCP send/recv and UDP send/recv, IPv4 and IPv6.
const DATA_EVENTS: [u16; 8] = [10, 11, 26, 27, 42, 43, 58, 59];

fn exe_names() -> HashMap<u32, String> {
    let Ok(mut s) = sysinfo::System::new() else { return HashMap::new() };
    s.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    s.processes().iter().map(|(pid, p)| (pid.as_u32(), p.name().to_string_lossy().into_owned())).collect()
}

fn top5(map: HashMap<u32, u64>) -> Vec<ProcNet> {
    let names = exe_names();
    let mut v: Vec<ProcNet> = map
        .into_iter()
        .filter(|(pid, _)| *pid > 4)
        .map(|(pid, bytes)| ProcNet { pid, exe: names.get(&pid).cloned().unwrap_or_else(|| format!("PID {pid}")), bytes })
        .collect();
    v.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    v.truncate(5);
    v
}

/// Kernel-Network provider that adds each process's sent+received bytes into `totals`.
pub fn provider(totals: Arc<Mutex<HashMap<u32, u64>>>) -> Provider {
    let cb = move |record: &EventRecord, locator: &SchemaLocator| {
        if !DATA_EVENTS.contains(&record.event_id()) { return; }
        let Ok(schema) = locator.event_schema(record) else { return };
        let p = Parser::create(record, &schema);
        if let (Ok(pid), Ok(size)) = (p.try_parse::<u32>("PID"), p.try_parse::<u32>("size")) {
            *totals.lock().unwrap().entry(pid).or_default() += size as u64;
        }
    };
    Provider::by_guid(KERNEL_NETWORK).add_callback(cb).build()
}

/// Bytes sent+received per process over `window`. Needs admin (ETW session).
pub fn measure(window: Duration) -> Result<Vec<ProcNet>, String> {
    let totals: Arc<Mutex<HashMap<u32, u64>>> = Arc::default();
    let provider = provider(totals.clone());
    let trace = UserTrace::new()
        .named(format!("GamerNetDoctor-{}", std::process::id()))
        .enable(provider)
        .start_and_process()
        .map_err(|e| format!("{e:?}"))?;
    std::thread::sleep(window);
    let _ = trace.stop();
    let map = std::mem::take(&mut *totals.lock().unwrap());
    Ok(top5(map))
}

/// Processes with established TCP connections (no byte counts). No admin needed.
pub fn connections_only() -> Vec<ProcNet> {
    const AF_INET: u32 = 2;
    const ESTABLISHED: u32 = 5;
    let mut size = 0u32;
    unsafe { GetExtendedTcpTable(None, &mut size, false, AF_INET, TCP_TABLE_OWNER_PID_CONNECTIONS, 0) };
    let mut buf = vec![0u8; size as usize + 1024];
    size = buf.len() as u32;
    if unsafe { GetExtendedTcpTable(Some(buf.as_mut_ptr() as _), &mut size, false, AF_INET, TCP_TABLE_OWNER_PID_CONNECTIONS, 0) } != 0 {
        return vec![];
    }
    let n = u32::from_ne_bytes(buf[0..4].try_into().unwrap()) as usize;
    let rows = unsafe { std::slice::from_raw_parts(buf.as_ptr().add(4) as *const MIB_TCPROW_OWNER_PID, n) };
    let mut counts: HashMap<u32, u64> = HashMap::new();
    for r in rows.iter().filter(|r| r.dwState == ESTABLISHED) {
        *counts.entry(r.dwOwningPid).or_default() += 1;
    }
    // shortcut: ranks by connection count, not bytes — only used when the user declines admin.
    top5(counts).into_iter().map(|p| ProcNet { bytes: 0, ..p }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn connections_only_runs_without_admin() {
        let v = connections_only();
        assert!(v.len() <= 5);
        assert!(v.iter().all(|p| p.bytes == 0));
    }
    #[test]
    #[ignore = "needs admin and traffic"]
    fn live_measure() { println!("{:#?}", measure(Duration::from_secs(5))); }
}
