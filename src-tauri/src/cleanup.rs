use crate::lists::ProcessLists;
use serde::Serialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::core::BOOL;
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE};

#[derive(Debug, Clone, Serialize)]
pub struct ProcInfo {
    pub pid: u32,
    pub exe: String,
    pub path: Option<PathBuf>,
    /// Share of the whole CPU (all cores), 0â€“100.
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

/// Pids owning any visible top-level window that covers its whole monitor (games, even when we're in front).
fn fullscreen_pids() -> HashSet<u32> {
    unsafe extern "system" fn each(hwnd: HWND, lp: LPARAM) -> BOOL {
        let set = unsafe { &mut *(lp.0 as *mut HashSet<u32>) };
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() { return BOOL(1); }
            let mut r = RECT::default();
            if GetWindowRect(hwnd, &mut r).is_err() { return BOOL(1); }
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            if !GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() { return BOOL(1); }
            let m = mi.rcMonitor;
            // Exact match: maximized windows overhang the monitor by a few pixels and must not count.
            if (r.left, r.top, r.right, r.bottom) == (m.left, m.top, m.right, m.bottom) {
                let mut pid = 0u32;
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
                set.insert(pid);
            }
        }
        BOOL(1)
    }
    let mut set = HashSet::new();
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut set as *mut HashSet<u32> as isize)) };
    set
}

/// Processes owning a visible top-level window (minimized ones included).
pub fn windowed_pids() -> HashSet<u32> {
    unsafe extern "system" fn each(hwnd: HWND, lp: LPARAM) -> BOOL {
        let set = unsafe { &mut *(lp.0 as *mut HashSet<u32>) };
        if unsafe { IsWindowVisible(hwnd) }.as_bool() {
            let mut pid = 0u32;
            unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
            set.insert(pid);
        }
        BOOL(1)
    }
    let mut set = HashSet::new();
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut set as *mut HashSet<u32> as isize)) };
    set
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
    let fs = fullscreen_pids();
    s.processes()
        .iter()
        .map(|(pid, p)| ProcInfo {
            pid: pid.as_u32(),
            exe: p.name().to_string_lossy().into_owned(),
            path: p.exe().map(Path::to_path_buf),
            cpu_pct: p.cpu_usage() / cores,
            ram_mb: p.memory() / 1_048_576,
            fullscreen: fs.contains(&pid.as_u32()),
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
/// Tray apps with no normal window ignore WM_CLOSE but ship their own clean-exit switch.
pub fn own_exit_args(exe: &str) -> Option<&'static [&'static str]> {
    exe.eq_ignore_ascii_case("onedrive.exe").then_some(&["/shutdown"][..])
}

pub fn close_polite(pids: &[u32]) -> Vec<(u32, bool)> {
    for p in snapshot_light().iter().filter(|p| pids.contains(&p.pid)) {
        if let (Some(args), Some(path)) = (own_exit_args(&p.exe), &p.path) {
            let _ = crate::shell::run(&path.to_string_lossy(), args);
        }
    }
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

/// Group processes by app, drop Protected, keep Suggested plus any other app using â‰¥1% CPU or â‰¥300 MB.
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

/// The subset of `pids` that may be closed: still running, not this app, not Protected.
/// Checked again right before every close, whatever list the pids came from.
pub fn closable(pids: &[u32], procs: &[ProcInfo], lists: &ProcessLists, game_dirs: &[PathBuf], me: u32) -> Vec<u32> {
    let game_running = procs.iter().any(|p| p.path.as_deref().is_some_and(|x| under_any(x, game_dirs)));
    pids.iter()
        .copied()
        .filter(|&pid| pid != me)
        .filter(|&pid| procs.iter().find(|p| p.pid == pid).is_some_and(|p| classify(p, lists, game_dirs, game_running) != Class::Protected))
        .collect()
}

/// Process list without the 1 s CPU sample (for safety checks).
pub fn snapshot_light() -> Vec<ProcInfo> {
    let Ok(mut s) = System::new() else { return vec![] };
    s.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().with_exe(UpdateKind::OnlyIfNotSet));
    let fs = fullscreen_pids();
    s.processes()
        .iter()
        .map(|(pid, p)| ProcInfo {
            pid: pid.as_u32(),
            exe: p.name().to_string_lossy().into_owned(),
            path: p.exe().map(Path::to_path_buf),
            cpu_pct: 0.0,
            ram_mb: 0,
            fullscreen: fs.contains(&pid.as_u32()),
        })
        .collect()
}

/// Fresh safety check, then filter.
pub fn safe_pids(pids: &[u32], lists: &ProcessLists) -> Vec<u32> {
    closable(pids, &snapshot_light(), lists, &crate::games::game_dirs(), std::process::id())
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
        let tiny = p("tiny.exe", None); // 1% cpu, 100 MB â†’ shown (cpu â‰¥ 1)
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
    #[test] fn tray_apps_use_their_own_exit_command() {
        assert_eq!(own_exit_args("OneDrive.exe"), Some(&["/shutdown"][..]));
        assert_eq!(own_exit_args("onedrive.exe"), Some(&["/shutdown"][..]));
        assert_eq!(own_exit_args("chrome.exe"), None);
    }
    #[test] fn closable_drops_protected_and_self() {
        let mut game = p("x.exe", Some(r"D:\SteamLibrary\steamapps\common\X\x.exe")); game.pid = 1;
        let mut disc = p("Discord.exe", None); disc.pid = 2;
        let mut chrome = p("chrome.exe", None); chrome.pid = 3;
        let mut me = p("Gamer Net Doctor.exe", None); me.pid = 4;
        let mut steam = p("steam.exe", None); steam.pid = 5;
        let procs = [game, disc, chrome, me, steam];
        // pid 9 no longer exists â†’ dropped too
        assert_eq!(closable(&[1, 2, 3, 4, 5, 9], &procs, &lists::bundled(), &games(), 4), vec![3]);
    }
    #[test] fn unknown_is_other() { assert_eq!(classify(&p("notepad.exe", None), &lists::bundled(), &[], false), Class::Other); }
}
