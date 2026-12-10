//! Once-a-second hardware readings. Sources: PDH counters (as Task Manager), D3DKMT adapter perf data, DXGI, sysinfo.
//! Anything a source can't give is `None` — never 0, never estimated.
use serde::Serialize;
use std::collections::HashMap;
use windows::Wdk::Graphics::Direct3D::{
    D3DKMT_ADAPTER_PERFDATA, D3DKMT_ADAPTER_PERFDATACAPS, D3DKMT_CLOSEADAPTER, D3DKMT_NODE_PERFDATA, D3DKMT_OPENADAPTERFROMLUID,
    D3DKMT_QUERYADAPTERINFO, D3DKMTCloseAdapter, D3DKMTOpenAdapterFromLuid, D3DKMTQueryAdapterInfo, KMTQAITYPE_ADAPTERPERFDATA,
    KMTQAITYPE_ADAPTERPERFDATA_CAPS, KMTQAITYPE_NODEPERFDATA,
};
use windows::Win32::Foundation::LUID;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1};
use windows::Win32::System::Performance::{
    PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData,
    PdhGetFormattedCounterArrayW, PdhOpenQueryW,
};
use windows::core::{HSTRING, PCWSTR};

#[derive(Debug, Clone, Default, Serialize)]
pub struct Sample {
    pub cpu_pct: Option<f64>,
    pub cores_pct: Vec<f64>,
    pub cpu_ghz: Option<f64>,
    pub gpu_pct: Option<f64>,
    pub gpu_mhz: Option<f64>,
    pub gpu_temp_c: Option<f64>,
    pub gpu_power_pct: Option<f64>,
    pub fan_rpm: Option<u32>,
    pub vram_used_mb: Option<f64>,
    pub vram_total_mb: Option<f64>,
    pub ram_used_mb: Option<f64>,
    pub ram_total_mb: Option<f64>,
    /// (pid, exe, % of total CPU), busiest first.
    #[serde(skip)]
    pub proc_cpu: Vec<(u32, String, f64)>,
    /// Every running process: pid -> (exe name, exe path).
    #[serde(skip)]
    pub procs: HashMap<u32, (String, Option<std::path::PathBuf>)>,
}

#[derive(Debug, Clone, Copy)]
pub struct RawPerf { pub temperature_deci: u32, pub power_tenths: u32, pub fan_rpm: u32, pub max_fan_rpm: u32 }

/// Drivers that don't report a value leave it 0; a running GPU is never 0 °C or 0% power. Fan 0 is real only if the card reports fans.
pub fn perf_to_values(r: RawPerf) -> (Option<f64>, Option<f64>, Option<u32>) {
    (
        (r.temperature_deci > 0).then(|| r.temperature_deci as f64 / 10.0),
        (r.power_tenths > 0).then(|| r.power_tenths as f64 / 10.0),
        (r.max_fan_rpm > 0).then_some(r.fan_rpm),
    )
}

/// Effective clock, the way Task Manager computes it.
pub fn ghz(perf_pct: f64, base_mhz: f64) -> f64 { perf_pct * base_mhz / 100.0 / 1000.0 }

/// Busiest engine type on one adapter, summing every process's share of that engine type.
pub fn gpu_busiest(instances: &[(String, f64)], luid: &str) -> Option<f64> {
    let luid = luid.to_ascii_lowercase();
    let mut by_type: HashMap<&str, f64> = HashMap::new();
    for (name, v) in instances.iter().filter(|(n, _)| n.to_ascii_lowercase().contains(&luid)) {
        let ty = name.rsplit_once("engtype_").map_or("", |(_, t)| t);
        *by_type.entry(ty).or_default() += v;
    }
    by_type.into_values().reduce(f64::max).map(|v| v.min(100.0))
}

/// The adapter a process renders on, from "pid_<n>_luid_0x…_0x…_phys…" instance names.
pub fn luid_of_pid(instances: &[(String, f64)], pid: u32) -> Option<String> {
    let prefix = format!("pid_{pid}_");
    let rest = instances.iter().find_map(|(n, _)| n.strip_prefix(&prefix))?;
    let end = rest.find("_phys").unwrap_or(rest.len());
    Some(rest[..end].to_string())
}

fn luid_name(l: LUID) -> String { format!("luid_0x{:08X}_0x{:08X}", l.HighPart as u32, l.LowPart) }

struct Adapter { luid: LUID, name: String, vram_mb: f64 }

fn adapters() -> Vec<Adapter> {
    let Ok(f) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else { return vec![] };
    (0..).map_while(|i| unsafe { f.EnumAdapters1(i) }.ok())
        .filter_map(|a| unsafe { a.GetDesc1() }.ok())
        .filter(|d| d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0)
        .map(|d| Adapter { luid: d.AdapterLuid, name: luid_name(d.AdapterLuid), vram_mb: d.DedicatedVideoMemory as f64 / 1048576.0 })
        .collect()
}

/// Temperature, power %, fan and core clock for one adapter via D3DKMT. Each `None` if unsupported.
fn kmt(luid: LUID) -> (Option<f64>, Option<f64>, Option<u32>, Option<f64>) {
    unsafe {
        let mut open = D3DKMT_OPENADAPTERFROMLUID { AdapterLuid: luid, ..Default::default() };
        if D3DKMTOpenAdapterFromLuid(&mut open).is_err() { return (None, None, None, None); }
        let query = |ty, p: *mut core::ffi::c_void, size: usize| {
            let mut q = D3DKMT_QUERYADAPTERINFO { hAdapter: open.hAdapter, Type: ty, pPrivateDriverData: p, PrivateDriverDataSize: size as u32 };
            D3DKMTQueryAdapterInfo(&mut q).is_ok()
        };
        let mut perf = D3DKMT_ADAPTER_PERFDATA::default();
        let mut caps = D3DKMT_ADAPTER_PERFDATACAPS::default();
        let mut node = D3DKMT_NODE_PERFDATA::default();
        let have_perf = query(KMTQAITYPE_ADAPTERPERFDATA, (&mut perf as *mut D3DKMT_ADAPTER_PERFDATA).cast(), size_of_val(&perf));
        let _ = query(KMTQAITYPE_ADAPTERPERFDATA_CAPS, (&mut caps as *mut D3DKMT_ADAPTER_PERFDATACAPS).cast(), size_of_val(&caps));
        let have_node = query(KMTQAITYPE_NODEPERFDATA, (&mut node as *mut D3DKMT_NODE_PERFDATA).cast(), size_of_val(&node));
        let _ = D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: open.hAdapter });
        let (t, p, f) = if have_perf {
            perf_to_values(RawPerf { temperature_deci: perf.Temperature, power_tenths: perf.Power, fan_rpm: perf.FanRPM, max_fan_rpm: caps.MaxFanRPM })
        } else { (None, None, None) };
        let mhz = (have_node && node.Frequency > 0).then(|| node.Frequency as f64 / 1e6);
        (t, p, f, mhz)
    }
}

struct Pdh { q: PDH_HQUERY, util: PDH_HCOUNTER, perf: PDH_HCOUNTER, base: PDH_HCOUNTER, engine: PDH_HCOUNTER, mem: PDH_HCOUNTER }

impl Pdh {
    fn open() -> Option<Pdh> {
        unsafe {
            let mut q = PDH_HQUERY::default();
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut q) != 0 { return None; }
            let add = |path: &str| { let mut c = PDH_HCOUNTER::default(); let _ = PdhAddEnglishCounterW(q, &HSTRING::from(path), 0, &mut c); c };
            let p = Pdh {
                q,
                util: add(r"\Processor Information(*)\% Processor Utility"),
                perf: add(r"\Processor Information(_Total)\% Processor Performance"),
                base: add(r"\Processor Information(_Total)\Processor Frequency"),
                engine: add(r"\GPU Engine(*)\Utilization Percentage"),
                mem: add(r"\GPU Adapter Memory(*)\Dedicated Usage"),
            };
            let _ = PdhCollectQueryData(q);
            Some(p)
        }
    }

    /// (instance, value) pairs; empty if the counter is missing or not ready yet.
    fn read(c: PDH_HCOUNTER) -> Vec<(String, f64)> {
        if c.is_invalid() { return vec![]; }
        unsafe {
            let (mut size, mut n) = (0u32, 0u32);
            let _ = PdhGetFormattedCounterArrayW(c, PDH_FMT_DOUBLE, &mut size, &mut n, None);
            if size == 0 { return vec![]; }
            let mut buf = vec![0u64; (size as usize).div_ceil(8)];
            let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
            if PdhGetFormattedCounterArrayW(c, PDH_FMT_DOUBLE, &mut size, &mut n, Some(items)) != 0 { return vec![]; }
            std::slice::from_raw_parts(items, n as usize)
                .iter()
                .filter(|i| i.FmtValue.CStatus == 0)
                .map(|i| (i.szName.to_string().unwrap_or_default(), i.FmtValue.Anonymous.doubleValue))
                .collect()
        }
    }
}

impl Drop for Pdh {
    fn drop(&mut self) { unsafe { let _ = PdhCloseQuery(self.q); } }
}

pub struct Sensors { pdh: Option<Pdh>, adapters: Vec<Adapter>, sys: Option<sysinfo::System>, cpus: f64 }

impl Sensors {
    pub fn new() -> Sensors {
        let sys = sysinfo::System::new().ok();
        let cpus = std::thread::available_parallelism().map_or(1.0, |n| n.get() as f64);
        Sensors { pdh: Pdh::open(), adapters: adapters(), sys, cpus }
    }

    pub fn sample(&mut self, game_pid: Option<u32>) -> Sample {
        let mut s = Sample::default();
        if let Some(p) = &self.pdh {
            unsafe { let _ = PdhCollectQueryData(p.q); }
            let util = Pdh::read(p.util);
            s.cpu_pct = util.iter().find(|(n, _)| n == "_Total").map(|(_, v)| v.min(100.0));
            s.cores_pct = util.iter().filter(|(n, _)| !n.contains("_Total")).map(|(_, v)| v.min(100.0)).collect();
            let one = |c| Pdh::read(c).first().map(|(_, v)| *v);
            s.cpu_ghz = one(p.perf).zip(one(p.base)).filter(|(_, b)| *b > 0.0).map(|(perf, b)| ghz(perf, b));
            let engines = Pdh::read(p.engine);
            // The game's GPU, else the one with the most dedicated memory (the discrete card).
            let luid = game_pid.and_then(|pid| luid_of_pid(&engines, pid));
            let adapter = luid.as_ref().and_then(|l| self.adapters.iter().find(|a| a.name.eq_ignore_ascii_case(l)))
                .or_else(|| self.adapters.iter().max_by(|a, b| a.vram_mb.total_cmp(&b.vram_mb)));
            if let Some(a) = adapter {
                s.gpu_pct = gpu_busiest(&engines, &a.name);
                s.vram_total_mb = (a.vram_mb > 0.0).then_some(a.vram_mb);
                s.vram_used_mb = Pdh::read(p.mem).iter().find(|(n, _)| n.to_ascii_lowercase().contains(&a.name.to_ascii_lowercase())).map(|(_, v)| v / 1048576.0);
                (s.gpu_temp_c, s.gpu_power_pct, s.fan_rpm, s.gpu_mhz) = kmt(a.luid);
            }
        }
        if let Some(sys) = &mut self.sys {
            sys.refresh_memory();
            s.ram_used_mb = Some(sys.used_memory() as f64 / 1048576.0);
            s.ram_total_mb = Some(sys.total_memory() as f64 / 1048576.0);
            sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
            let mut procs: Vec<_> = sys.processes().iter()
                .map(|(pid, p)| (pid.as_u32(), p.name().to_string_lossy().into_owned(), p.cpu_usage() as f64 / self.cpus))
                .filter(|(_, _, c)| *c > 0.0).collect();
            procs.sort_by(|a, b| b.2.total_cmp(&a.2));
            procs.truncate(10);
            s.proc_cpu = procs;
            s.procs = sys.processes().iter()
                .map(|(pid, p)| (pid.as_u32(), (p.name().to_string_lossy().into_owned(), p.exe().map(|e| e.to_path_buf()))))
                .collect();
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_sensor_is_none() {
        let none = RawPerf { temperature_deci: 0, power_tenths: 0, fan_rpm: 0, max_fan_rpm: 0 };
        assert_eq!(perf_to_values(none), (None, None, None));
        let some = RawPerf { temperature_deci: 652, power_tenths: 781, fan_rpm: 0, max_fan_rpm: 3000 };
        let (t, p, f) = perf_to_values(some);
        assert!((t.unwrap() - 65.2).abs() < 1e-9 && (p.unwrap() - 78.1).abs() < 1e-9);
        assert_eq!(f, Some(0), "a stopped fan on a card that reports fans is a real 0 RPM");
    }

    #[test]
    fn ghz_formula() {
        assert!((ghz(112.5, 3600.0) - 4.05).abs() < 1e-9);
    }

    #[test]
    fn gpu_instance_filter() {
        let inst = vec![
            ("pid_10_luid_0x00000000_0x0000C2B5_phys_0_eng_0_engtype_3D".to_string(), 40.0),
            ("pid_11_luid_0x00000000_0x0000C2B5_phys_0_eng_0_engtype_3D".to_string(), 30.0),
            ("pid_10_luid_0x00000000_0x0000C2B5_phys_0_eng_5_engtype_Copy".to_string(), 50.0),
            ("pid_10_luid_0x00000000_0x0000AAAA_phys_0_eng_0_engtype_3D".to_string(), 99.0),
        ];
        assert_eq!(gpu_busiest(&inst, "luid_0x00000000_0x0000c2b5"), Some(70.0));
        assert_eq!(gpu_busiest(&inst, "luid_0x00000000_0x0000FFFF"), None);
    }

    #[test]
    fn luid_of_game_pid() {
        let inst = vec![("pid_10_luid_0x00000000_0x0000C2B5_phys_0_eng_0_engtype_3D".to_string(), 1.0)];
        assert_eq!(luid_of_pid(&inst, 10).as_deref(), Some("luid_0x00000000_0x0000C2B5"));
        assert_eq!(luid_of_pid(&inst, 1), None);
    }

    /// Manual: compare with Task Manager.
    #[test]
    #[ignore]
    fn live_sample_prints() {
        let mut s = Sensors::new();
        let _ = s.sample(None);
        std::thread::sleep(std::time::Duration::from_secs(1));
        let x = s.sample(None);
        println!("{:#?}", Sample { proc_cpu: x.proc_cpu.into_iter().take(3).collect(), ..x });
    }
}

#[cfg(test)]
mod cost {
    /// Manual: average time one `sample()` takes (the per-second CPU cost of the sensors).
    #[test]
    #[ignore]
    fn sample_cost() {
        let mut s = super::Sensors::new();
        let _ = s.sample(None);
        let t = std::time::Instant::now();
        for _ in 0..10 { let _ = s.sample(None); }
        println!("sample(): {:.1} ms each", t.elapsed().as_secs_f64() * 100.0);
    }
}

#[cfg(test)]
mod review_tests {
    #[test]
    fn missing_ram_is_none() {
        assert_eq!(super::Sample::default().ram_used_mb, None);
    }
}
