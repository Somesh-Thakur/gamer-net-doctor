//! The monitor's brain: which process is the game, when sessions start and end, recording, events and history.
//! Pure state fed one `Tick` per second, so it is tested without ETW; `run` (below) feeds it from the real sources.
use super::frames::{FrameStats, drop_windows, frame_stats};
use super::sensors::Sample;
use super::verdict::{Event, Kind, NetWindow, Second, net_window, ping_spike, verdict_fps, verdict_ping};
use crate::stats::median;
use serde::Serialize;
use std::collections::{HashMap, VecDeque};

const HISTORY: usize = 60;
const LIVE_SECS: usize = 10;
const PING_WINDOW: usize = 30;
/// A session ends this many seconds after the game process exits.
const GONE_SECS: u32 = 5;
/// Medians need this many seconds before spikes and drops are judged.
const MIN_SECONDS: usize = 10;
/// A process outside the game folders must present at least this many frames a second to count as a game.
const FALLBACK_MIN_FRAMES: usize = 30;
/// Presenting processes that are never "the game" (lower-case exe names).
const IGNORE: &[&str] = &[
    "dwm.exe", "explorer.exe", "msedgewebview2.exe", "msedge.exe", "chrome.exe", "firefox.exe", "opera.exe", "brave.exe",
    "discord.exe", "steamwebhelper.exe", "gamer-net-doctor.exe", "textinputhost.exe", "searchhost.exe", "applicationframehost.exe",
    "shellexperiencehost.exe", "startmenuexperiencehost.exe", "obs64.exe", "spotify.exe",
    // Live wallpapers draw frames all the time.
    "stillframe.exe", "wallpaper32.exe", "wallpaper64.exe", "lively.exe",
    // Desktop apps built from web pages animate at 60 FPS.
    "claude.exe", "chatgpt.exe", "code.exe", "cursor.exe", "slack.exe", "ms-teams.exe", "teams.exe", "whatsapp.exe", "notion.exe", "telegram.exe",
    // Launchers, not games.
    "riotclientservices.exe", "riotclientux.exe", "riotclientuxrender.exe", "leagueclient.exe", "leagueclientux.exe", "leagueclientuxrender.exe", "epicgameslauncher.exe", "eadesktop.exe", "battle.net.exe",
];

pub struct Proc { pub name: String, pub in_game_dir: bool }

/// One second of input.
pub struct Tick {
    pub frames: HashMap<u32, Vec<f32>>,
    /// Every running process.
    pub procs: HashMap<u32, Proc>,
    pub sample: Sample,
    pub server_ms: Option<f64>,
    pub gateway_ms: Option<f64>,
    pub top_net: Option<(String, u64)>,
    /// Local time, "YYYY-MM-DD HH-mm".
    pub now: String,
    /// Process that owns the window in front; None when unknown.
    pub foreground: Option<u32>,
    /// Processes with a visible top-level window (a tabbed-out fullscreen game draws nothing but still has one).
    pub windowed: std::collections::HashSet<u32>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub game: String,
    pub started: String,
    pub secs: u32,
    pub stats: FrameStats,
    pub events: Vec<Event>,
    pub folder: Option<String>,
}

pub enum Out { Started(String), Ended(Report), RecordingEnded(Report) }

#[derive(Debug, Clone, Default, Serialize)]
pub struct History {
    pub fps: VecDeque<Option<f64>>,
    pub cpu: VecDeque<Option<f64>>,
    pub ghz: VecDeque<Option<f64>>,
    pub gpu: VecDeque<Option<f64>>,
    pub gpu_mhz: VecDeque<Option<f64>>,
    pub gpu_temp: VecDeque<Option<f64>>,
    pub gpu_power: VecDeque<Option<f64>>,
    pub fan: VecDeque<Option<f64>>,
    pub vram: VecDeque<Option<f64>>,
    pub ram: VecDeque<Option<f64>>,
    pub server: VecDeque<Option<f64>>,
    pub gateway: VecDeque<Option<f64>>,
}

/// One stored second, for reports and CSV export.
#[derive(Debug, Clone)]
pub struct Row { pub second: Second, pub sample: Sample }

/// Frames, seconds and events of a finished session or recording, kept for export.
#[derive(Debug, Clone)]
pub struct Capture { pub game: String, pub started: String, pub frames: Vec<f32>, pub rows: Vec<Row>, pub events: Vec<Event> }

impl Capture {
    pub fn report(&self) -> Option<Report> {
        Some(Report {
            game: self.game.clone(),
            started: self.started.clone(),
            secs: self.rows.len() as u32,
            stats: frame_stats(&self.frames)?,
            events: self.events.clone(),
            folder: None,
        })
    }
}

struct Session {
    pid: u32,
    game: String,
    in_game_dir: bool,
    started: String,
    frames: Vec<f32>,
    sec_frames: VecDeque<usize>,
    rows: Vec<Row>,
    events: Vec<Event>,
    gone: u32,
    idle: u32,
    in_spike: bool,
    /// The game was in front last second too.
    was_front: bool,
    in_drop: bool,
}

struct Recording { started: String, frame0: usize, row0: usize, event0: usize }

#[derive(Debug, Clone, Serialize)]
pub struct Snapshot {
    pub game: Option<String>,
    pub presenting: Vec<(u32, String)>,
    pub live: Option<FrameStats>,
    pub frame_ms_10s: Vec<f32>,
    pub sample: Sample,
    pub net: NetWindow,
    pub server_ms: Option<f64>,
    pub gateway_ms: Option<f64>,
    pub history: History,
    pub events: Vec<Event>,
    pub recording: bool,
    pub report: Option<Report>,
    /// Set when the monitor couldn't start (for example Windows refused the ETW session).
    pub error: Option<String>,
}

pub struct Core {
    own_pid: u32,
    history: History,
    session: Option<Session>,
    recording: Option<Recording>,
    picked: Option<u32>,
    presenting: Vec<(u32, String)>,
    sample: Sample,
    server_ms: Option<f64>,
    gateway_ms: Option<f64>,
    pings: VecDeque<Option<f64>>,
    now: String,
    report: Option<Report>,
    /// The last finished session, for the report's Export button.
    pub last_session: Option<Capture>,
    /// A recording that just ended, waiting to be written to disk.
    pub pending_recording: Option<Capture>,
    pub error: Option<String>,
}

fn push<T>(q: &mut VecDeque<T>, v: T, cap: usize) {
    q.push_back(v);
    while q.len() > cap { q.pop_front(); }
}

fn ignored(name: &str) -> bool { IGNORE.contains(&name.to_ascii_lowercase().as_str()) }

fn med(rows: &[Row], f: impl Fn(&Second) -> Option<f64>) -> Option<f64> {
    median(&rows.iter().filter_map(|r| f(&r.second)).collect::<Vec<_>>())
}

impl Core {
    pub fn new(own_pid: u32) -> Core {
        Core {
            own_pid,
            history: History::default(),
            session: None,
            recording: None,
            picked: None,
            presenting: vec![],
            sample: Sample::default(),
            server_ms: None,
            gateway_ms: None,
            pings: VecDeque::new(),
            now: String::new(),
            report: None,
            last_session: None,
            pending_recording: None,
            error: None,
        }
    }

    /// Switch "the game" to another presenting process.
    pub fn pick(&mut self, pid: u32) { self.picked = Some(pid); }

    pub fn tick(&mut self, mut t: Tick) -> Vec<Out> {
        let mut out = vec![];
        self.now = t.now.clone();
        // (pid, name, frames this second, in a game folder)
        let mut presenting: Vec<(u32, String, usize, bool)> = t.frames.iter()
            .filter(|(pid, f)| !f.is_empty() && **pid != self.own_pid)
            .filter_map(|(pid, f)| t.procs.get(pid).filter(|p| !ignored(&p.name)).map(|p| (*pid, p.name.clone(), f.len(), p.in_game_dir)))
            .collect();
        presenting.sort_by(|a, b| b.2.cmp(&a.2));
        self.presenting = presenting.iter().map(|p| (p.0, p.1.clone())).collect();

        if let Some(s) = &mut self.session {
            s.gone = if t.procs.contains_key(&s.pid) { 0 } else { s.gone + 1 };
            s.idle = if t.frames.get(&s.pid).is_some_and(|f| !f.is_empty()) { 0 } else { s.idle + 1 };
            let picked_other = self.picked.is_some_and(|p| p != s.pid && presenting.iter().any(|x| x.0 == p));
            // A real game (in a game folder) takes over from a launcher that stopped presenting, or at once from a non-game app.
            let launcher_handoff = (s.idle >= GONE_SECS || !s.in_game_dir) && presenting.iter().any(|x| x.0 != s.pid && x.3);
            if s.gone >= GONE_SECS || picked_other || launcher_handoff { out.extend(self.end_session()); }
        }
        if self.session.is_none() {
            let cand = self.picked.and_then(|p| presenting.iter().find(|x| x.0 == p))
                .or_else(|| presenting.iter().find(|x| x.3))
                .or_else(|| presenting.iter().find(|x| x.2 >= FALLBACK_MIN_FRAMES)).cloned()
                // A tabbed-out fullscreen game draws nothing, but it is running from a game folder and has a window.
                .or_else(|| t.procs.iter()
                    .filter(|(pid, p)| p.in_game_dir && **pid != self.own_pid && !ignored(&p.name) && t.windowed.contains(pid))
                    .min_by_key(|(pid, _)| **pid).map(|(pid, p)| (*pid, p.name.clone(), 0, true)));
            if let Some(c) = cand {
                self.session = Some(Session {
                    pid: c.0, game: c.1.clone(), in_game_dir: c.3, started: t.now.clone(), frames: vec![], sec_frames: VecDeque::new(), rows: vec![],
                    events: vec![], gone: 0, idle: 0, in_spike: false, in_drop: false, was_front: true,
                });
                self.report = None;
                out.push(Out::Started(c.1.clone()));
            }
        }

        let mut fps = None;
        if let Some(s) = &mut self.session {
            let fr = t.frames.remove(&s.pid).unwrap_or_default();
            fps = frame_stats(&fr).map(|x| x.fps);
            s.frames.extend_from_slice(&fr);
            push(&mut s.sec_frames, fr.len(), LIVE_SECS);
            let (own, game) = (self.own_pid, s.pid);
            let second = Second {
                t: s.rows.len() as u32,
                server_ms: t.server_ms,
                gateway_ms: t.gateway_ms,
                fps,
                gpu_pct: t.sample.gpu_pct,
                vram_used_mb: t.sample.vram_used_mb,
                vram_total_mb: t.sample.vram_total_mb,
                core_max_pct: t.sample.cores_pct.iter().copied().reduce(f64::max),
                top_cpu: t.sample.proc_cpu.iter().find(|(p, ..)| *p != own && *p != game).map(|(_, n, c)| (n.clone(), *c)),
                top_net: t.top_net.clone(),
            };
            if s.rows.len() >= MIN_SECONDS {
                let spike = med(&s.rows, |x| x.server_ms).is_some_and(|m| ping_spike(&second, m));
                if spike && !s.in_spike {
                    let (cause, evidence) = verdict_ping(&second, med(&s.rows, |x| x.gateway_ms));
                    s.events.push(Event { t: second.t, kind: Kind::PingSpike, cause, evidence });
                }
                s.in_spike = spike;
                let fps_med = med(&s.rows, |x| x.fps);
                // A game in the background (alt-tab) draws few frames on purpose: not a stutter.
                let in_front = t.foreground.is_none_or(|p| p == s.pid);
                // The first second back from alt-tab is still ramping up.
                let steady = in_front && s.was_front;
                s.was_front = in_front;
                let drop = steady && fps.zip(fps_med).is_some_and(|(f, m)| !drop_windows(&[f], m).is_empty());
                if drop && !s.in_drop {
                    let (cause, evidence) = verdict_fps(&second, fps_med.unwrap_or_default());
                    s.events.push(Event { t: second.t, kind: Kind::FpsDrop, cause, evidence });
                }
                s.in_drop = drop;
            }
            let mut sample = t.sample.clone();
            sample.proc_cpu.clear();
            s.rows.push(Row { second, sample });
        }

        let (h, x) = (&mut self.history, &t.sample);
        for (q, v) in [
            (&mut h.fps, fps), (&mut h.cpu, x.cpu_pct), (&mut h.ghz, x.cpu_ghz), (&mut h.gpu, x.gpu_pct), (&mut h.gpu_mhz, x.gpu_mhz),
            (&mut h.gpu_temp, x.gpu_temp_c), (&mut h.gpu_power, x.gpu_power_pct), (&mut h.fan, x.fan_rpm.map(f64::from)),
            (&mut h.vram, x.vram_used_mb), (&mut h.ram, x.ram_used_mb), (&mut h.server, t.server_ms), (&mut h.gateway, t.gateway_ms),
        ] { push(q, v, HISTORY); }
        push(&mut self.pings, t.server_ms, PING_WINDOW);
        (self.server_ms, self.gateway_ms) = (t.server_ms, t.gateway_ms);
        self.sample = t.sample;
        out
    }

    fn capture(s: &Session, started: &str, frame0: usize, row0: usize, event0: usize) -> Capture {
        Capture {
            game: s.game.clone(),
            started: started.to_string(),
            frames: s.frames[frame0..].to_vec(),
            rows: s.rows[row0..].to_vec(),
            events: s.events[event0..].to_vec(),
        }
    }

    fn end_session(&mut self) -> Vec<Out> {
        let Some(s) = self.session.take() else { return vec![] };
        if self.picked == Some(s.pid) { self.picked = None; }
        let mut out = vec![];
        if let Some(r) = self.recording.take() {
            let c = Self::capture(&s, &r.started, r.frame0, r.row0, r.event0);
            if let Some(rep) = c.report() { out.push(Out::RecordingEnded(rep)); self.pending_recording = Some(c); }
        }
        let c = Self::capture(&s, &s.started, 0, 0, 0);
        if let Some(rep) = c.report() {
            self.report = Some(rep.clone());
            out.push(Out::Ended(rep));
            self.last_session = Some(c);
        }
        out
    }

    /// Start (`true`) or stop (`false`) a benchmark recording. Stopping returns its report.
    pub fn record(&mut self, on: bool) -> Result<Option<Report>, String> {
        let Some(s) = &self.session else {
            return if on { Err("Start a game first".into()) } else { Ok(None) };
        };
        if on {
            if self.recording.is_none() {
                self.recording = Some(Recording { started: self.now.clone(), frame0: s.frames.len(), row0: s.rows.len(), event0: s.events.len() });
            }
            return Ok(None);
        }
        let Some(r) = self.recording.take() else { return Ok(None) };
        let c = Self::capture(s, &r.started, r.frame0, r.row0, r.event0);
        let rep = c.report().ok_or("Nothing was recorded: the game didn't draw any frames")?;
        self.pending_recording = Some(c);
        Ok(Some(rep))
    }

    pub fn snapshot(&self) -> Snapshot {
        let (live, recent) = match &self.session {
            Some(s) => {
                let n: usize = s.sec_frames.iter().sum();
                let recent = s.frames[s.frames.len() - n..].to_vec();
                (frame_stats(&recent), recent)
            }
            None => (None, vec![]),
        };
        Snapshot {
            game: self.session.as_ref().map(|s| s.game.clone()),
            presenting: self.presenting.clone(),
            live,
            frame_ms_10s: recent,
            sample: self.sample.clone(),
            net: net_window(&self.pings.iter().copied().collect::<Vec<_>>()),
            server_ms: self.server_ms,
            gateway_ms: self.gateway_ms,
            history: self.history.clone(),
            events: self.session.as_ref().map(|s| s.events.clone()).unwrap_or_default(),
            recording: self.recording.is_some(),
            report: self.report.clone(),
            error: self.error.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(pid: u32) -> HashMap<u32, Proc> { HashMap::from([(pid, Proc { name: format!("game{pid}.exe"), in_game_dir: true })]) }
    fn tick(procs: HashMap<u32, Proc>, frames: &[(u32, usize, f32)]) -> Tick {
        Tick {
            frames: frames.iter().map(|(p, n, ms)| (*p, vec![*ms; *n])).collect(),
            procs,
            sample: Sample { gpu_pct: Some(50.0), ..Default::default() },
            server_ms: Some(20.0),
            gateway_ms: Some(2.0),
            top_net: None,
            now: "2026-12-10 21-05".into(),
            foreground: None, windowed: Default::default(),
        }
    }
    fn ended(out: &[Out]) -> Option<&Report> { out.iter().find_map(|o| if let Out::Ended(r) = o { Some(r) } else { None }) }

    #[test]
    fn session_restart_is_clean() {
        let mut c = Core::new(1);
        let mut reports = vec![];
        for _ in 0..3 { reports.extend(c.tick(tick(game(7), &[(7, 60, 16.667)]))); }
        for _ in 0..6 { reports.extend(c.tick(tick(HashMap::new(), &[]))); }
        for _ in 0..2 { reports.extend(c.tick(tick(game(9), &[(9, 60, 16.667)]))); }
        for _ in 0..6 { reports.extend(c.tick(tick(HashMap::new(), &[]))); }
        let r: Vec<&Report> = reports.iter().filter_map(|o| ended(std::slice::from_ref(o))).collect();
        assert_eq!(r.len(), 2);
        assert_eq!((r[0].game.as_str(), r[0].stats.frames), ("game7.exe", 180));
        assert_eq!((r[1].game.as_str(), r[1].stats.frames), ("game9.exe", 120));
    }

    #[test]
    fn alt_tab_keeps_session() {
        let mut c = Core::new(1);
        c.tick(tick(game(7), &[(7, 60, 16.667)]));
        for _ in 0..20 { assert!(ended(&c.tick(tick(game(7), &[]))).is_none()); }
        assert_eq!(c.snapshot().game.as_deref(), Some("game7.exe"));
    }

    #[test]
    fn ignored_presenters_never_start_a_session() {
        let mut c = Core::new(1);
        let procs = HashMap::from([(5, Proc { name: "dwm.exe".into(), in_game_dir: false }), (1, Proc { name: "gamer-net-doctor.exe".into(), in_game_dir: false })]);
        c.tick(tick(procs, &[(5, 60, 16.667), (1, 60, 16.667)]));
        assert!(c.snapshot().game.is_none());
    }

    #[test]
    fn idle_history_is_bounded() {
        let mut c = Core::new(1);
        for _ in 0..10_000 { c.tick(tick(HashMap::new(), &[])); }
        let s = c.snapshot();
        assert_eq!(s.history.cpu.len(), 60);
        assert!(s.game.is_none());
    }

    #[test]
    fn alt_tab_is_not_an_fps_drop() {
        let mut c = Core::new(1);
        for _ in 0..20 { c.tick(tick(game(7), &[(7, 100, 10.0)])); }
        let mut away = tick(game(7), &[(7, 2, 500.0)]);
        away.foreground = Some(99);
        c.tick(away);
        assert!(c.snapshot().events.is_empty(), "{:?}", c.snapshot().events);
    }

    #[test]
    fn first_second_back_from_alt_tab_is_not_an_fps_drop() {
        let mut c = Core::new(1);
        let at = |front: u32, n: usize, ms: f32| { let mut x = tick(game(7), &[(7, n, ms)]); x.foreground = Some(front); x };
        for _ in 0..20 { c.tick(at(7, 100, 10.0)); }
        c.tick(at(99, 0, 10.0));
        c.tick(at(7, 20, 50.0));
        assert!(c.snapshot().events.is_empty(), "{:?}", c.snapshot().events);
        c.tick(at(7, 20, 50.0));
        assert_eq!(c.snapshot().events.len(), 1, "a real drop in front still counts");
    }

    #[test]
    fn report_events_use_session_medians() {
        let mut c = Core::new(1);
        for _ in 0..20 { c.tick(tick(game(7), &[(7, 100, 10.0)])); }
        let mut bad = tick(game(7), &[(7, 40, 25.0)]);
        bad.sample.gpu_pct = Some(99.0);
        bad.server_ms = Some(80.0);
        c.tick(bad);
        let ev = c.snapshot().events;
        assert!(ev.iter().any(|e| e.kind == Kind::FpsDrop && e.cause == "Your GPU was maxed out"), "{ev:?}");
        assert!(ev.iter().any(|e| e.kind == Kind::PingSpike && e.cause == "Your internet provider or the game server"), "{ev:?}");
    }

    #[test]
    fn long_spike_is_one_event() {
        let mut c = Core::new(1);
        for _ in 0..20 { c.tick(tick(game(7), &[(7, 100, 10.0)])); }
        for _ in 0..4 { let mut t = tick(game(7), &[(7, 100, 10.0)]); t.server_ms = Some(90.0); c.tick(t); }
        assert_eq!(c.snapshot().events.iter().filter(|e| e.kind == Kind::PingSpike).count(), 1);
    }

    #[test]
    fn record_needs_a_game() {
        let mut c = Core::new(1);
        assert_eq!(c.record(true).unwrap_err(), "Start a game first");
    }

    #[test]
    fn record_stops_on_game_exit() {
        let mut c = Core::new(1);
        c.tick(tick(game(7), &[(7, 60, 16.667)]));
        c.record(true).unwrap();
        c.tick(tick(game(7), &[(7, 60, 16.667)]));
        let mut outs = vec![];
        for _ in 0..6 { outs.extend(c.tick(tick(HashMap::new(), &[]))); }
        let rec = outs.iter().find_map(|o| if let Out::RecordingEnded(r) = o { Some(r) } else { None }).expect("recording report");
        assert_eq!(rec.stats.frames, 60, "only frames since Record was pressed");
        assert!(!c.snapshot().recording);
    }
}

// ---- Runtime: feeds `Core` from ETW, sensors and pings once a second. ----

use super::{netwatch, present, sensors::Sensors};
use std::sync::{Arc, Mutex};
use tauri::Emitter;

pub type Shared = Arc<Mutex<Core>>;
pub const TRACE_NAMES: [&str; 2] = ["GamerNetDoctor-Monitor", "GamerNetDoctor-MonitorNet"];

/// Stop our ETW sessions (also clears ones a crash left behind; Windows keeps them otherwise).
pub fn stop_traces() {
    for n in TRACE_NAMES { let _ = ferrisetw::trace::stop_trace_by_name(n); }
}

fn local_now() -> String {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!("{:04}-{:02}-{:02} {:02}-{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute)
}

impl Core {
    pub fn game_pid(&self) -> Option<u32> { self.session.as_ref().map(|s| s.pid) }
}

/// Start the always-on monitor on its own thread. Needs ETW access (see `access`).
pub fn start(app: tauri::AppHandle, regions: Vec<crate::regions::Region>) -> Shared {
    let core: Shared = Arc::new(Mutex::new(Core::new(std::process::id())));
    let c = core.clone();
    std::thread::spawn(move || run(app, c, regions));
    core
}

fn run(app: tauri::AppHandle, core: Shared, regions: Vec<crate::regions::Region>) {
    use ferrisetw::trace::UserTrace;
    stop_traces();
    let sink = Arc::new(present::PresentSink::default());
    let mut tb = UserTrace::new().named(TRACE_NAMES[0].to_string());
    for p in present::providers(sink.clone()) { tb = tb.enable(p); }
    let _present_trace = match tb.start_and_process() {
        Ok(t) => t,
        Err(e) => {
            let msg = format!("Couldn't read frame timings from Windows ({e:?}). Try \"Just this time\" to run as admin.");
            core.lock().unwrap().error = Some(msg.clone());
            let _ = app.emit("monitor-error", msg);
            return;
        }
    };
    // Optional: without it, "<app> was using your internet" can't be told.
    let net_bytes: Arc<Mutex<HashMap<u32, u64>>> = Arc::default();
    let _net_trace = UserTrace::new().named(TRACE_NAMES[1].to_string()).enable(crate::netusage::provider(net_bytes.clone())).start_and_process().ok();

    let mut freq = 0i64;
    unsafe { let _ = windows::Win32::System::Performance::QueryPerformanceFrequency(&mut freq); }
    let dirs = crate::games::game_dirs();
    let mut sensors = Sensors::new();
    let mut prev: HashMap<u32, u64> = HashMap::new();
    let mut server = netwatch::server_target(&regions);
    loop {
        let started = std::time::Instant::now();
        let (server_ms, gateway_ms) = netwatch::ping_pair(server, crate::icmp::default_gateway());
        let game_pid = core.lock().unwrap().game_pid();
        let mut sample = sensors.sample(game_pid);
        let all = std::mem::take(&mut sample.procs);
        let frames: HashMap<u32, Vec<f32>> = sink.take().into_iter().map(|(pid, ts)| {
            let f = present::to_frame_ms(&ts, freq as u64, prev.get(&pid).copied());
            if let Some(m) = ts.iter().max() { prev.insert(pid, *m); }
            (pid, f)
        }).collect();
        prev.retain(|pid, _| all.contains_key(pid));
        sink.retain(&all.keys().copied().collect());
        let names: HashMap<u32, String> = all.iter().map(|(p, (n, _))| (*p, n.clone())).collect();
        let bytes = std::mem::take(&mut *net_bytes.lock().unwrap());
        let windowed = crate::cleanup::windowed_pids();
        let procs = all.into_iter()
            .map(|(pid, (name, exe))| (pid, exe.or_else(|| (frames.contains_key(&pid) || windowed.contains(&pid)).then(|| image_path(pid)).flatten()), name))
            .map(|(pid, exe, name)| (pid, Proc { in_game_dir: exe.is_some_and(|e| is_game_exe(&e, &dirs)), name }))
            .collect();
        let tick = Tick { frames, procs, sample, server_ms, gateway_ms, top_net: netwatch::top_other(&bytes, game_pid, &names), now: local_now(), foreground: foreground_pid(), windowed };
        let (outs, snap) = { let mut c = core.lock().unwrap(); let o = c.tick(tick); (o, c.snapshot()) };
        for o in outs {
            match o {
                Out::Started(g) => { server = netwatch::server_target(&regions); let _ = app.emit("monitor-session", serde_json::json!({ "started": g })); }
                Out::Ended(r) => { let _ = app.emit("monitor-session", serde_json::json!({ "ended": r })); }
                Out::RecordingEnded(mut r) => {
                    let cap = core.lock().unwrap().pending_recording.take();
                    r.folder = cap.and_then(|c| super::export::write(&super::export::export_root(), &c).ok()).map(|d| d.display().to_string());
                    let _ = app.emit("monitor-recording", r);
                }
            }
        }
        let _ = app.emit("monitor-tick", snap);
        std::thread::sleep(std::time::Duration::from_secs(1).saturating_sub(started.elapsed()));
    }
}

#[cfg(test)]
mod review_tests {
    use super::*;
    fn procs(list: &[(u32, &str, bool)]) -> HashMap<u32, Proc> {
        list.iter().map(|(p, n, g)| (*p, Proc { name: n.to_string(), in_game_dir: *g })).collect()
    }
    fn tick(p: HashMap<u32, Proc>, frames: &[(u32, usize)]) -> Tick {
        Tick { frames: frames.iter().map(|(pid, n)| (*pid, vec![10.0; *n])).collect(), procs: p, sample: Sample::default(), foreground: None, windowed: Default::default(),
            server_ms: None, gateway_ms: None, top_net: None, now: "2026-12-10 21-05".into() }
    }

    #[test]
    fn game_takes_over_from_video_player() {
        let mut c = Core::new(1);
        c.tick(tick(procs(&[(5, "vlc.exe", false)]), &[(5, 60)]));
        assert_eq!(c.snapshot().game.as_deref(), Some("vlc.exe"));
        c.tick(tick(procs(&[(5, "vlc.exe", false), (7, "re2.exe", true)]), &[(5, 60), (7, 90)]));
        c.tick(tick(procs(&[(5, "vlc.exe", false), (7, "re2.exe", true)]), &[(5, 60), (7, 90)]));
        assert_eq!(c.snapshot().game.as_deref(), Some("re2.exe"));
    }

    #[test]
    fn failed_start_is_reported_not_an_empty_dashboard() {
        let mut c = Core::new(1);
        c.error = Some("Couldn't read frame timings".into());
        assert_eq!(c.snapshot().error.as_deref(), Some("Couldn't read frame timings"));
    }

    #[test]
    fn no_pings_means_no_loss_figure() {
        assert_eq!(Core::new(1).snapshot().net.loss_pct, None);
    }
}

#[cfg(test)]
mod wallpaper_tests {
    use super::*;
    #[test]
    fn live_wallpapers_never_start_a_session() {
        let mut c = Core::new(1);
        for (pid, name) in [(5, "Stillframe.exe"), (6, "wallpaper64.exe"), (7, "Lively.exe")] {
            let t = Tick { frames: HashMap::from([(pid, vec![16.0; 60])]), procs: HashMap::from([(pid, Proc { name: name.into(), in_game_dir: false })]),
                sample: Sample::default(), server_ms: None, gateway_ms: None, top_net: None, now: String::new(), foreground: None, windowed: Default::default() };
            c.tick(t);
            assert!(c.snapshot().game.is_none(), "{name}");
        }
    }
}

#[cfg(test)]
mod desktop_app_tests {
    use super::*;
    #[test]
    fn chat_and_desktop_apps_never_start_a_session() {
        let mut c = Core::new(1);
        for (pid, name) in [(5, "claude.exe"), (6, "ChatGPT.exe"), (7, "Code.exe"), (8, "RiotClientServices.exe"), (9, "LeagueClientUx.exe")] {
            let t = Tick { frames: HashMap::from([(pid, vec![16.0; 60])]), procs: HashMap::from([(pid, Proc { name: name.into(), in_game_dir: false })]),
                sample: Sample::default(), server_ms: None, gateway_ms: None, top_net: None, now: String::new(), foreground: None, windowed: Default::default() };
            c.tick(t);
            assert!(c.snapshot().game.is_none(), "{name}");
        }
    }
}

fn foreground_pid() -> Option<u32> {
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid)) };
    (pid != 0).then_some(pid)
}

#[cfg(test)]
mod image_path_tests {
    #[test]
    fn reads_a_process_path_with_limited_rights() {
        assert_eq!(super::image_path(std::process::id()), std::env::current_exe().ok());
        assert_eq!(super::image_path(0xFFFF_FFF0), None);
    }
}

/// Exe path through the limited query, which anti-cheat-protected games (Valorant) still allow.
fn image_path(pid: u32) -> Option<std::path::PathBuf> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut n = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut n).is_ok();
        let _ = CloseHandle(h);
        ok.then(|| String::from_utf16_lossy(&buf[..n as usize]).into())
    }
}

#[cfg(test)]
mod game_exe_tests {
    #[test]
    fn riot_games_folder_is_a_game_folder() {
        let p = std::path::Path::new(r"D:\Riot Games\VALORANT\live\ShooterGame\Binaries\Win64\VALORANT-Win64-Shipping.exe");
        assert!(super::is_game_exe(p, &[]));
        assert!(!super::is_game_exe(std::path::Path::new(r"C:\Tools\app.exe"), &[]));
    }
}

fn is_game_exe(exe: &std::path::Path, dirs: &[std::path::PathBuf]) -> bool {
    dirs.iter().any(|d| exe.starts_with(d)) || crate::games::in_launcher_games_folder(exe)
}

#[cfg(test)]
mod tabbed_out_tests {
    use super::*;
    fn t(procs: HashMap<u32, Proc>, windowed: &[u32]) -> Tick {
        Tick { frames: HashMap::new(), procs, sample: Sample::default(), server_ms: None, gateway_ms: None, top_net: None,
            now: String::new(), foreground: None, windowed: windowed.iter().copied().collect() }
    }
    #[test]
    fn tabbed_out_game_with_a_window_is_picked_before_it_draws() {
        let mut c = Core::new(1);
        let procs = || HashMap::from([(7, Proc { name: "VALORANT-Win64-Shipping.exe".into(), in_game_dir: true }),
                                      (8, Proc { name: "CrashHandler.exe".into(), in_game_dir: true })]);
        c.tick(t(procs(), &[]));
        assert!(c.snapshot().game.is_none(), "no window, no frames: not a game yet");
        c.tick(t(procs(), &[7]));
        assert_eq!(c.snapshot().game.as_deref(), Some("VALORANT-Win64-Shipping.exe"));
    }
}
