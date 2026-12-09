use crate::lists::ProcessLists;
use serde::Serialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::core::BOOL;
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId, PostMessageW, WM_CLOSE};

#[derive(Debug, Clone, Serialize)]
pub struct ProcInfo {
    pub pid: u32,
    pub exe: String,
    pub path: Option<PathBuf>,
    /// Share of the whole CPU (all cores), 0–100.
    pub cpu_pct: f32,
    pub ram_mb: u64,
    pub fullscreen: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Class { Protected, Suggested, Other }

fn under_any(path: &Path, dirs: &[PathBuf]) -> bool {
    let p = path.to_string_lossy().to_lowercase();
    dirs.iter().any(|d| {
        let d = d.to_string_lossy().to_lowercase();
        !d.is_empty() && p.starts_with(d.trim_end_matches('\\'))
    })
}

pub fn classify(p: &ProcInfo, lists: &ProcessLists, game_dirs: &[PathBuf], game_running: bool) -> Class {
    let exe = p.exe.to_lowercase();
    let has = |l: &Vec<String>| l.iter().any(|x| *x == exe);
    if p.fullscreen || has(&lists.never_touch) || has(&lists.anti_cheat) || p.path.as_deref().is_some_and(|x| under_any(x, game_dirs)) {
        return Class::Protected;
    }
    if has(&lists.launchers) {
        // Closing a launcher can kill the game it started.
        return if game_running { Class::Protected } else { Class::Suggested };
    }
    if has(&lists.suggest_close) { Class::Suggested } else { Class::Other }
}

fn fullscreen_pid() -> Option<u32> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_invalid() { return None; }
        let mut r = RECT::default();
        GetWindowRect(hwnd, &mut r).ok()?;
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() { return None; }
        let m = mi.rcMonitor;
        if (r.left, r.top, r.right, r.bottom) != (m.left, m.top, m.right, m.bottom) { return None; }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        Some(pid)
    }
}

fn refresh(s: &mut System) {
    s.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_cpu().with_memory().with_exe(UpdateKind::OnlyIfNotSet),
    );
}

/// All processes with CPU sampled over 1 s.
pub fn snapshot() -> Vec<ProcInfo> {
    let Ok(mut s) = System::new() else { return vec![] };
    refresh(&mut s);
    std::thread::sleep(Duration::from_secs(1));
    refresh(&mut s);
    let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) as f32;
    let fs = fullscreen_pid();
    s.processes()
        .iter()
        .map(|(pid, p)| ProcInfo {
            pid: pid.as_u32(),
            exe: p.name().to_string_lossy().into_owned(),
            path: p.exe().map(Path::to_path_buf),
            cpu_pct: p.cpu_usage() / cores,
            ram_mb: p.memory() / 1_048_576,
            fullscreen: Some(pid.as_u32()) == fs,
        })
        .collect()
}

fn alive(pids: &[u32]) -> HashSet<u32> {
    let Ok(mut s) = System::new() else { return HashSet::new() };
    let ids: Vec<Pid> = pids.iter().map(|&p| Pid::from_u32(p)).collect();
    s.refresh_processes(ProcessesToUpdate::Some(&ids), true);
    pids.iter().copied().filter(|p| s.process(Pid::from_u32(*p)).is_some()).collect()
}

/// Ask apps to close like clicking X (they can still show "Save changes?"). Waits up to 5 s.
/// Returns (pid, exited).
pub fn close_polite(pids: &[u32]) -> Vec<(u32, bool)> {
    struct Ctx<'a> { pids: &'a [u32] }
    unsafe extern "system" fn each(hwnd: HWND, lp: LPARAM) -> BOOL {
        let ctx = unsafe { &*(lp.0 as *const Ctx) };
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if ctx.pids.contains(&pid) {
            let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
        BOOL(1)
    }
    let ctx = Ctx { pids };
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&ctx as *const Ctx as isize)) };
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut left = alive(pids);
    while !left.is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(250));
        left = alive(pids);
    }
    pids.iter().map(|p| (*p, !left.contains(p))).collect()
}

#[derive(Debug, Clone, Serialize)]
pub struct CleanupItem {
    pub exe: String,
    pub pids: Vec<u32>,
    pub cpu_pct: f32,
    pub ram_mb: u64,
    pub class: Class,
}

/// Group processes by app, drop Protected, keep Suggested plus any other app using ≥1% CPU or ≥300 MB.
pub fn group(procs: &[ProcInfo], lists: &ProcessLists, game_dirs: &[PathBuf]) -> Vec<CleanupItem> {
    let game_running = procs.iter().any(|p| p.path.as_deref().is_some_and(|x| under_any(x, game_dirs)));
    let mut items: Vec<CleanupItem> = Vec::new();
    for p in procs {
        let class = classify(p, lists, game_dirs, game_running);
        if class == Class::Protected { continue; }
        match items.iter_mut().find(|i| i.exe.eq_ignore_ascii_case(&p.exe)) {
            Some(i) => { i.pids.push(p.pid); i.cpu_pct += p.cpu_pct; i.ram_mb += p.ram_mb; }
            None => items.push(CleanupItem { exe: p.exe.clone(), pids: vec![p.pid], cpu_pct: p.cpu_pct, ram_mb: p.ram_mb, class }),
        }
    }
    // A protected process anywhere protects every process of that app (e.g. one fullscreen window).
    let protected: HashSet<String> = procs.iter().filter(|p| classify(p, lists, game_dirs, game_running) == Class::Protected).map(|p| p.exe.to_lowercase()).collect();
    items.retain(|i| !protected.contains(&i.exe.to_lowercase()) && (i.class == Class::Suggested || i.cpu_pct >= 1.0 || i.ram_mb >= 300));
    items.sort_by(|a, b| b.cpu_pct.total_cmp(&a.cpu_pct).then(b.ram_mb.cmp(&a.ram_mb)));
    items
}

/// Only after the user clicks "Force close". Unsaved work in these apps is lost.
pub fn force_kill(pids: &[u32]) -> Vec<(u32, bool)> {
    let Ok(mut s) = System::new() else { return pids.iter().map(|p| (*p, false)).collect() };
    s.refresh_processes(ProcessesToUpdate::All, true);
    pids.iter().map(|&p| (p, s.process(Pid::from_u32(p)).is_some_and(|pr| pr.kill()))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lists;
    use std::path::PathBuf;

    fn p(exe: &str, path: Option<&str>) -> ProcInfo {
        ProcInfo { pid: 100, exe: exe.into(), path: path.map(PathBuf::from), cpu_pct: 1.0, ram_mb: 100, fullscreen: false }
    }
    fn games() -> Vec<PathBuf> { vec![PathBuf::from(r"D:\SteamLibrary\steamapps\common\X")] }

    #[test] fn anti_cheat_protected() { assert_eq!(classify(&p("vgc.exe", None), &lists::bundled(), &[], false), Class::Protected); }
    #[test] fn system_protected_case_insensitive() { assert_eq!(classify(&p("CSRSS.EXE", None), &lists::bundled(), &[], false), Class::Protected); }
    #[test] fn fullscreen_protected() {
        let mut x = p("someapp.exe", None); x.fullscreen = true;
        assert_eq!(classify(&x, &lists::bundled(), &[], false), Class::Protected);
    }
    #[test] fn game_dir_protected() {
        let x = p("x.exe", Some(r"d:\steamlibrary\steamapps\common\x\bin\x.exe"));
        assert_eq!(classify(&x, &lists::bundled(), &games(), false), Class::Protected);
    }
    #[test] fn onedrive_suggested() { assert_eq!(classify(&p("OneDrive.exe", None), &lists::bundled(), &[], false), Class::Suggested); }
    #[test] fn launcher_suggested_when_no_game() { assert_eq!(classify(&p("steam.exe", None), &lists::bundled(), &[], false), Class::Suggested); }
    #[test] fn launcher_kept_when_game_running() { assert_eq!(classify(&p("steam.exe", None), &lists::bundled(), &[], true), Class::Protected); }
    #[test] fn group_merges_and_hides_protected() {
        let mut a = p("chrome.exe", None); a.pid = 1; a.ram_mb = 200;
        let mut b = p("chrome.exe", None); b.pid = 2; b.ram_mb = 200;
        let tiny = p("tiny.exe", None); // 1% cpu, 100 MB → shown (cpu ≥ 1)
        let mut idle = p("idle.exe", None); idle.cpu_pct = 0.0;
        let mut fs_chrome = p("Chrome.exe", None); fs_chrome.pid = 3; fs_chrome.fullscreen = true;
        let g = group(&[a.clone(), b.clone(), tiny.clone(), idle.clone()], &lists::bundled(), &[]);
        let c = g.iter().find(|i| i.exe == "chrome.exe").unwrap();
        assert_eq!((c.pids.len(), c.ram_mb), (2, 400));
        assert!(g.iter().all(|i| i.exe != "idle.exe"));
        let g = group(&[a, b, fs_chrome], &lists::bundled(), &[]);
        assert!(g.iter().all(|i| !i.exe.eq_ignore_ascii_case("chrome.exe")), "fullscreen chrome protects all chrome");
    }
    #[test]
    #[ignore = "reads running processes"]
    fn live_group() {
        for i in group(&snapshot(), &lists::bundled(), &crate::games::game_dirs()).iter().take(12) {
            println!("{:<28} {:>5.1}% {:>6} MB {:?} x{}", i.exe, i.cpu_pct, i.ram_mb, i.class, i.pids.len());
        }
    }
    #[test] fn unknown_is_other() { assert_eq!(classify(&p("notepad.exe", None), &lists::bundled(), &[], false), Class::Other); }
}
