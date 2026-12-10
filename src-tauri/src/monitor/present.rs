//! Present events per process from ETW: the same sources PresentMon reads (IDs checked against PresentMon's PresentData/ETW headers).
use ferrisetw::provider::{EventFilter, Provider};
use ferrisetw::{EventRecord, schema_locator::SchemaLocator};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

const DXGI: &str = "CA11C036-0102-4A2D-A6AD-F03CFED5D3C9";
const D3D9: &str = "783ACA0A-790E-4D7F-8451-AA850511C6B9";
const DXGKRNL: &str = "802EC45A-1E99-4B83-9920-87C98277BA9D";
/// DXGI Present_Start (42) and PresentMultiplaneOverlay_Start (55).
const DXGI_PRESENTS: [u16; 2] = [42, 55];
const D3D9_PRESENT: u16 = 1;
/// DxgKrnl Present_Info, logged for every kernel present (how Vulkan/OpenGL presents show up).
const KRNL_PRESENT: u16 = 184;
/// DxgKrnl "Present" keyword only; enabling every keyword would flood the session.
const KRNL_PRESENT_KEYWORD: u64 = 0x8000000;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Source { Runtime, Kernel }

/// A process that presents through DXGI/D3D9 also shows up in the kernel provider; count it once, from the runtime.
pub fn accept(pid: u32, source: Source, seen_runtime: &mut HashSet<u32>) -> bool {
    match source {
        Source::Runtime => { seen_runtime.insert(pid); true }
        Source::Kernel => !seen_runtime.contains(&pid),
    }
}

#[derive(Default)]
struct State { ts: HashMap<u32, Vec<u64>>, seen_runtime: HashSet<u32> }

#[derive(Default)]
pub struct PresentSink(Mutex<State>);

impl PresentSink {
    pub fn push(&self, pid: u32, qpc: u64, source: Source) {
        let mut s = self.0.lock().unwrap();
        if accept(pid, source, &mut s.seen_runtime) { s.ts.entry(pid).or_default().push(qpc); }
    }
    /// Forget processes that exited, so a reused PID (e.g. a Vulkan game) is judged afresh.
    pub fn retain(&self, live: &HashSet<u32>) {
        self.0.lock().unwrap().seen_runtime.retain(|p| live.contains(p));
    }
    /// Present timestamps (QPC ticks) per PID since the last call.
    pub fn take(&self) -> HashMap<u32, Vec<u64>> {
        std::mem::take(&mut self.0.lock().unwrap().ts)
    }
}

pub fn providers(sink: Arc<PresentSink>) -> Vec<Provider> {
    let cb = |src: Source, ids: &'static [u16]| {
        let s = sink.clone();
        move |r: &EventRecord, _: &SchemaLocator| {
            if ids.contains(&r.event_id()) { s.push(r.process_id(), r.raw_timestamp() as u64, src); }
        }
    };
    vec![
        Provider::by_guid(DXGI).add_filter(EventFilter::ByEventIds(DXGI_PRESENTS.to_vec())).add_callback(cb(Source::Runtime, &DXGI_PRESENTS)).build(),
        Provider::by_guid(D3D9).add_filter(EventFilter::ByEventIds(vec![D3D9_PRESENT])).add_callback(cb(Source::Runtime, &[D3D9_PRESENT])).build(),
        Provider::by_guid(DXGKRNL)
            .any(KRNL_PRESENT_KEYWORD)
            .add_filter(EventFilter::ByEventIds(vec![KRNL_PRESENT]))
            .add_callback(cb(Source::Kernel, &[KRNL_PRESENT]))
            .build(),
    ]
}

/// Frame times in ms between consecutive presents. `prev` is the last timestamp of the previous batch.
pub fn to_frame_ms(ts: &[u64], qpc_freq: u64, prev: Option<u64>) -> Vec<f32> {
    let mut t: Vec<u64> = ts.to_vec();
    t.sort_unstable();
    let mut last = prev;
    let mut out = Vec::with_capacity(t.len());
    for x in t {
        if let Some(p) = last {
            if x <= p { continue; }
            out.push(((x - p) as f64 * 1000.0 / qpc_freq as f64) as f32);
        }
        last = Some(x);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: &[f32], b: &[f32]) -> bool { a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-3) }

    #[test]
    fn qpc_to_ms() {
        assert!(close(&to_frame_ms(&[0, 166670, 333340], 10_000_000, None), &[16.667, 16.667]));
    }

    #[test]
    fn prev_carries_across_batches() {
        assert!(close(&to_frame_ms(&[166670], 10_000_000, Some(0)), &[16.667]));
    }

    #[test]
    fn out_of_order_timestamps_are_sorted() {
        assert!(close(&to_frame_ms(&[333340, 166670], 10_000_000, Some(0)), &[16.667, 16.667]));
    }

    #[test]
    fn dxgi_suppresses_kernel_for_same_pid() {
        let mut seen = HashSet::new();
        assert!(accept(7, Source::Runtime, &mut seen));
        assert!(!accept(7, Source::Kernel, &mut seen));
        assert!(accept(9, Source::Kernel, &mut seen), "Vulkan/OpenGL process counts kernel presents");
    }

    #[test]
    fn sink_drains() {
        let s = PresentSink::default();
        s.push(7, 100, Source::Runtime);
        s.push(7, 200, Source::Runtime);
        s.push(7, 150, Source::Kernel);
        assert_eq!(s.take().get(&7), Some(&vec![100, 200]));
        assert!(s.take().is_empty());
    }

    /// Manual: needs ETW access. Play a game or a video for 5 s.
    #[test]
    #[ignore]
    fn live_present_counts() {
        let sink = Arc::new(PresentSink::default());
        let mut t = ferrisetw::trace::UserTrace::new().named("GND-PresentProbe".to_string());
        for p in providers(sink.clone()) { t = t.enable(p); }
        let trace = t.start_and_process().expect("ETW access");
        std::thread::sleep(std::time::Duration::from_secs(5));
        let _ = trace.stop();
        let mut v: Vec<_> = sink.take().into_iter().map(|(pid, ts)| (ts.len(), pid)).collect();
        v.sort();
        println!("presents per pid (count, pid): {:?}", v.iter().rev().take(5).collect::<Vec<_>>());
        assert!(v.last().is_some_and(|(n, _)| *n > 100));
    }
}

#[cfg(test)]
mod review_tests {
    use super::*;
    #[test]
    fn reused_pid_counts_kernel_presents_again() {
        let s = PresentSink::default();
        s.push(7, 1, Source::Runtime);
        s.retain(&HashSet::new()); // pid 7 exited
        s.push(7, 2, Source::Kernel); // a Vulkan game got pid 7
        assert_eq!(s.take().get(&7), Some(&vec![1, 2]));
    }
}
