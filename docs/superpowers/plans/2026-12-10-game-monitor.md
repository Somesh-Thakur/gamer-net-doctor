# Game Monitor Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A Monitor page that measures FPS, frame times, hardware load and the connection while a game runs, explains every stutter, and exports CSV. Its FPS must match PresentMon within 1%.

**Architecture:**
- A long-lived Rust service (`src-tauri/src/monitor/`) starts with the app once ETW access exists. It runs:
  - an ETW session for present events and per-process network bytes;
  - a 1 Hz sampler for performance counters (PDH), GPU sensors (D3DKMT) and pings.
- Pure-maths modules (frame stats, spike and drop detection, cause rules) are separate and fully unit-tested.
- The service emits a `monitor-tick` event to the UI at 1 Hz with a compact snapshot, and `monitor-session` events when a session starts or ends.
- The Svelte route `src/routes/monitor` renders the snapshot.

**Tech stack:**
- Rust (edition 2024), Tauri 2, `ferrisetw` 1.2, `windows` 0.101, `sysinfo` 0.40.
- SvelteKit with Svelte 5 runes.

**Spec:** `docs/superpowers/specs/2026-12-10-game-monitor-design.md`

## Global Constraints

- **No made-up values.** Never show an estimate. Any value a source can't give is `None` in Rust and "—" in the UI, for the whole session. Never 0 and never interpolated.
- **No injection or drivers.** Nothing touches a game process, and no kernel driver is loaded.
- **Performance budget,** the whole time the app is open:
  - backend under 1% CPU and under 80 MB RAM;
  - the UI redraws at most 4 times a second.
- **FPS definition:** application-presented FPS, one frame per Present call by the game process (PresentMon's `MsBetweenPresents`).
- **Formulas:**
  - FPS = 1000 ÷ the mean frame time.
  - 1% and 0.1% low = the mean FPS of the slowest 1% and 0.1% of frames.
  - Stability = the share of frames within ±20% of the median frame time.
  - Drop = a 1 s window with FPS below 70% of the session's median FPS.
  - Ping spike = server ping ≥ 30 ms above the session's median server ping.
- **Cause rules:** exactly the spec's table, first match wins. Every verdict carries its evidence text.
- **Power and fan:** GPU power is shown as % of max, never watts. Fan shows RPM or "—".
- **Monitoring runs** automatically while the app is open, once access exists. There is no Start button.
- **Access** means the process is elevated or the user is in Performance Log Users (S-1-5-32-559). No UAC prompt each time.
- **Export:** goes to `Documents\Gamer Net Doctor\<game> <YYYY-MM-DD HH-mm>\` with no dialog. Files: `frames.csv`, `sensors.csv` and `events.csv`.
- **UI:** uses the existing glass tokens in `src/app.css` and the `Trace.svelte` graph style. A new dock item, "Monitor".

## Review Focus

1. **Game exits and relaunches, or a second game starts:** the first session ends 5 s after exit with its report, and a new session starts cleanly with no carried-over frames. (Task 7 test `session_restart_is_clean`.)
2. **A value is unavailable, a ping is lost, or GPU sensors are missing:** the value is `None` and shows "—". A lost ping counts toward loss, never as 0 ms. (Task 2 `lost_ping_is_loss_not_zero`, Task 5 `missing_sensor_is_none`.)
3. **Very low FPS** (under 5) **or a lone huge frame** (a 2 s hitch): no divide-by-zero, and the hitch shows in the lows and as a drop. (Task 1 `one_hitch_dominates_point_one_low`.)
4. **No game running for hours:** buffers don't grow; only the 60 s sensor history is kept. (Task 7 `idle_history_is_bounded`.)
5. **Access missing, revoked, or pending a sign-out:** the service doesn't start and the page shows the setup card, never a crash or an empty dashboard. (Task 3 `no_access_reports_setup_needed`.)

---

### Task 1: Frame maths

**Files:**
- Create: `src-tauri/src/monitor/mod.rs`
- Create: `src-tauri/src/monitor/frames.rs`
- Modify: `src-tauri/src/lib.rs` (add `pub mod monitor;`)

**Interfaces:**
- Produces:
  - `pub struct FrameStats { pub fps: f64, pub low1: f64, pub low01: f64, pub min_fps: f64, pub max_fps: f64, pub stability_pct: f64, pub frames: usize }`
  - `pub fn frame_stats(frame_ms: &[f32]) -> Option<FrameStats>`, which returns `None` for an empty slice.
  - `pub fn drop_windows(per_sec_fps: &[f64], median_fps: f64) -> Vec<usize>`, which returns the indexes of seconds below 70% of the median.

- [ ] **Step 1: Write failing tests in `frames.rs`:**
  - `steady_60fps`: 600 frames of 16.667 ms gives fps 60.0 ±0.01, both lows 60.0 ±0.01 and stability 100.
  - `one_hitch_dominates_point_one_low`: 999 frames of 10 ms plus 1 frame of 2000 ms. Expect:
    - `low01` = 0.5 FPS (the slowest 0.1% is that one frame);
    - `low1` = the mean FPS of the slowest 10 frames, which is (0.5 + 9×100) ÷ 10 = 90.05;
    - fps = 1000 ÷ (11990 ÷ 1000) = 83.40.
  - `empty_is_none`: `frame_stats(&[])` is `None`.
  - `tiny_sample_lows_use_at_least_one_frame`: 50 frames. Both lows use at least 1 frame, and nothing panics.
  - `drop_detection`: per-second `[90,92,60,91]` with median 91 gives `vec![2]`.
- [ ] **Step 2:** `cargo test --manifest-path src-tauri/Cargo.toml monitor::frames`. Expected: FAIL (the functions don't exist yet).
- [ ] **Step 3: Implement.** For the lows, sort the frame times in descending order and take the first `max(1, ceil(n × 0.01))` (or `0.001`) frames. Low = the mean of `1000 / ms` over those frames.
- [ ] **Step 4:** Run again. Expected: PASS.
- [ ] **Step 5:** Commit: `feat(monitor): frame maths`.

### Task 2: Spikes, network window and cause rules

**Files:**
- Create: `src-tauri/src/monitor/verdict.rs`

**Interfaces:**
- Consumes: `crate::stats::{median, jitter, loss_pct}`.
- Produces:
  - `pub struct Second { pub t: u32, pub server_ms: Option<f64>, pub gateway_ms: Option<f64>, pub fps: Option<f64>, pub gpu_pct: Option<f64>, pub vram_used_mb: Option<f64>, pub vram_total_mb: Option<f64>, pub core_max_pct: Option<f64>, pub top_cpu: Option<(String, f64)>, pub top_net: Option<(String, u64)> }`. Here `top_cpu` is another process with its % of total CPU, and `top_net` is another process with its bytes moved in that second.
  - `pub enum Kind { PingSpike, FpsDrop }`
  - `pub struct Event { pub t: u32, pub kind: Kind, pub cause: String, pub evidence: String }`
  - `pub fn ping_spike(s: &Second, server_median: f64) -> bool`
  - `pub fn verdict_ping(s: &Second, gateway_median: f64) -> (String, String)`
  - `pub fn verdict_fps(s: &Second, median_fps: f64) -> (String, String)`
  - `pub struct NetWindow { pub jitter_ms: Option<f64>, pub loss_pct: f64 }`
  - `pub fn net_window(last_30: &[Option<f64>]) -> NetWindow`. `None` means a lost ping.

- [ ] **Step 1: Write failing tests,** one per table row, with exact strings:
  - `ping_wifi_when_gateway_spikes`: gateway median 3, gateway 45. Cause is "Your WiFi or router".
  - `ping_wifi_when_gateway_lost`: gateway `None`. Same cause.
  - `ping_app_when_other_process_moves_1mb`: `top_net` is ("chrome.exe", 2_000_000). Cause is "chrome.exe was using your internet".
  - `ping_isp_otherwise`: cause is "Your internet provider or the game server".
  - FPS drop tests, one per row: "Your GPU was maxed out" (gpu 98), "Your graphics memory was full" (VRAM 96%), "chrome.exe was using your CPU" (top_cpu 20), "Your CPU was maxed out" (core 99), "Couldn't tell".
  - `first_match_wins`: GPU 99 and top_cpu 30 together give the GPU verdict.
  - `evidence_text`: GPU 99, fps 41, median 92 gives evidence "GPU 99%, game at 41 FPS (usual 92)".
  - `lost_ping_is_loss_not_zero`: `[Some(20.0), None, Some(22.0), None]` gives loss 50, and jitter computed only from the received samples (2.0).
  - `spike_threshold`: median 40, server 69 is false; 70 is true.
- [ ] **Step 2:** Run `monitor::verdict`. Expected: FAIL.
- [ ] **Step 3:** Implement. The evidence formats are free text but must name the measured values. Unavailable values are left out of the evidence, never printed as 0.
- [ ] **Step 4:** Run. Expected: PASS.
- [ ] **Step 5:** Commit: `feat(monitor): spike detection and cause rules`.

### Task 3: Access check, one-time setup and the early-risk probe

**Files:**
- Create: `src-tauri/src/monitor/access.rs`
- Modify:
  - `src-tauri/src/lib.rs`: elevated mode `--join-perf-log-users`, and commands `monitor_access`, `monitor_setup` and `monitor_restart_admin`.
  - `src-tauri/Cargo.toml`: windows features `Win32_Security`, `Win32_NetworkManagement_NetManagement`, `Win32_System_Performance` and `Wdk_Graphics_Direct3D`.

**Interfaces:**
- Consumes: `elevate::run_elevated`, `elevate::serve`.
- Produces:
  - `pub enum Access { Ready, NeedsSetup, SignOutPending }`
  - `pub fn check() -> Access`:
    - **Ready:** the process is elevated, or the token is in S-1-5-32-559 (via `CheckTokenMembership`).
    - **SignOutPending:** the user's SID is listed in the group (via `NetLocalGroupGetMembers`), but the current token isn't.
  - `pub fn current_user_sid() -> Result<String, String>` (string SID).
  - `pub fn join_group(sid: String) -> Result<(), String>`. This runs inside the elevated helper. The SID is passed in, because an admin who isn't the signed-in user would otherwise add the wrong account. It calls `NetLocalGroupAddMembers` and treats "already a member" as success.
  - Tauri commands:
    - `monitor_access() -> Access`
    - `monitor_setup() -> Result<(), String>`, which calls `run_elevated("join-perf-log-users", &sid)`.
    - `monitor_restart_admin() -> Result<(), String>`: `ShellExecuteW` with `runas` on the current exe with the `--open-monitor` argument, then exits.

- [ ] **Step 1: Write failing tests:**
  - `sid_roundtrip_is_valid` (live, not ignored): `current_user_sid()` starts with "S-1-5-".
  - `no_access_reports_setup_needed`: test the decision logic. Have `fn decide(elevated: bool, token_in_group: bool, listed_in_group: bool) -> Access` give NeedsSetup / SignOutPending / Ready for the 3 cases.
- [ ] **Step 2:** Run `monitor::access`. Expected: FAIL.
- [ ] **Step 3:** Implement `decide`, `check`, `current_user_sid` and `join_group`, and wire the elevated mode and the commands.
- [ ] **Step 4:** Run. Expected: PASS.
- [ ] **Step 5: Early-risk probe (manual, record the result in the ledger).**
  1. Run `npm run tauri dev`, click Set up, sign out and back in.
  2. Confirm `check()` returns Ready unelevated.
  3. Run the `#[ignore]` live test `probe_etw_as_perf_log_user`. It opens a `UserTrace` with the DXGI provider and the Kernel-Network provider for 3 s, unelevated, and prints the event counts.
  4. Expected: both start without an access error.
  5. **If Kernel-Network fails:** record a ruling, and in Task 6 run network attribution only when elevated, otherwise show "—" for the "app was using your internet" check. Never block the rest.
- [ ] **Step 6:** Commit: `feat(monitor): access check and one-time setup`.

### Task 4: Present-event capture

**Files:**
- Create: `src-tauri/src/monitor/present.rs`

**Interfaces:**
- Produces:
  - `pub struct PresentSink` (thread-safe). Its `pub fn take(&self) -> HashMap<u32, Vec<u64>>` drains the present timestamps (QPC ticks, from `EventRecord::raw_timestamp()`) per PID since the last call.
  - `pub fn providers(sink: Arc<PresentSink>) -> Vec<ferrisetw::provider::Provider>`. This builds the callbacks for:
    - DXGI {CA11C036-0102-4A2D-A6AD-F03CFED5D3C9}, Present_Start event 42;
    - D3D9 {783ACA0A-790E-4D7F-8451-AA850511C6B9}, Present_Start event 1;
    - DxgKrnl {802EC45A-1E99-4B83-9920-87C98277BA9D}, the Present event.
  - **Rule:** for a PID that sent any DXGI or D3D9 event this session, DxgKrnl events are ignored. Otherwise DxgKrnl events count. This covers Vulkan and OpenGL.
  - `pub fn to_frame_ms(ts: &[u64], qpc_freq: u64, prev: Option<u64>) -> Vec<f32>`.

- [ ] **Step 1: Write failing tests:**
  - `qpc_to_ms`: ticks `[0, 166670, 333340]` at frequency 10_000_000 give `[16.667, 16.667]`.
  - `prev_carries_across_batches`: `prev = Some(0)` with ts `[166670]` gives `[16.667]`.
  - `dxgi_suppresses_kernel_for_same_pid`: feed the sink a synthetic DXGI event and a DxgKrnl event for PID 7, and only the DXGI one counts. Factor the rule as `fn accept(pid, source, seen_dxgi: &mut HashSet<u32>) -> bool` so it can be tested without ETW.
- [ ] **Step 2:** Run `monitor::present`. Expected: FAIL.
- [ ] **Step 3:** Implement. Check the event IDs and field names against PresentMon's open-source `PresentData` (ETW provider and event definitions) before relying on them, and record any correction as a ruling.
- [ ] **Step 4:** Run. Expected: PASS. Then run the `#[ignore]` live test `live_present_counts`. With any game or a browser playing video open for 5 s, the top PID has more than 100 timestamps.
- [ ] **Step 5:** Commit: `feat(monitor): present-event capture`.

### Task 5: Sensors

**Files:**
- Create: `src-tauri/src/monitor/sensors.rs`

**Interfaces:**
- Produces:
  - `pub struct Sample { pub cpu_pct: Option<f64>, pub cores_pct: Vec<f64>, pub cpu_ghz: Option<f64>, pub gpu_pct: Option<f64>, pub gpu_mhz: Option<f64>, pub gpu_temp_c: Option<f64>, pub gpu_power_pct: Option<f64>, pub fan_rpm: Option<u32>, pub vram_used_mb: Option<f64>, pub vram_total_mb: Option<f64>, pub ram_used_mb: f64, pub ram_total_mb: f64, pub proc_cpu: Vec<(u32, String, f64)> }`
  - `pub struct Sensors` with `pub fn new() -> Sensors` and `pub fn sample(&mut self, game_pid: Option<u32>) -> Sample`. Call it once a second.
- **Sources:**
  - **CPU usage:** PDH `\Processor Information(*)\% Processor Utility`.
  - **CPU GHz:** `\Processor Information(_Total)\% Processor Performance` × the base MHz (`\Processor Information(_Total)\Processor Frequency`) ÷ 100.
  - **GPU usage:** `\GPU Engine(*)\Utilization Percentage`, summed per engine type, keeping the max type. Filter to the game PID's adapter LUID when `game_pid` is set (instance names include `pid_<n>_luid_<…>`).
  - **VRAM used:** `\GPU Adapter Memory(*)\Dedicated Usage` for that LUID. **VRAM total:** DXGI adapter desc `DedicatedVideoMemory`.
  - **Temperature, power %, fan and clock:** `D3DKMTQueryAdapterInfo` with `KMTQAITYPE_ADAPTERPERFDATA` (temperature in deci-°C, power in tenths of %, fan RPM) and `KMTQAITYPE_NODEPERFDATA` for node 0 (frequency in Hz).
  - **RAM and per-process CPU:** `sysinfo`, for `proc_cpu`.
- **Rule:** a query that fails, or returns 0 for temperature or fan when the driver doesn't report it (the perf-data flags say whether it's supported), gives `None`.

- [ ] **Step 1: Write failing tests:**
  - `missing_sensor_is_none`: the pure helper `fn perf_to_values(raw: RawPerf) -> (Option<f64>, Option<f64>, Option<u32>)` maps unsupported fields to `None`, and deci-°C 652 to 65.2.
  - `ghz_formula`: performance 112.5% × base 3600 MHz gives 4.05 GHz.
  - `gpu_instance_filter`: picks only instances whose name contains the game's `luid_0x…` and keeps the busiest engine type.
- [ ] **Step 2:** Run `monitor::sensors`. Expected: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run. Expected: PASS. Then run the `#[ignore]` live test `live_sample_prints`, which prints two samples. Check by eye against Task Manager: usage ±5 points and the same GHz ±0.1.
- [ ] **Step 5:** Commit: `feat(monitor): CPU, GPU and RAM sensors`.

### Task 6: Network watcher

**Files:**
- Modify: `src-tauri/src/netusage.rs`. Extract the Kernel-Network callback into `pub fn provider(sink: Arc<Mutex<HashMap<u32, u64>>>) -> Provider`. Keep `measure()` working by calling it.
- Create: `src-tauri/src/monitor/netwatch.rs`

**Interfaces:**
- Consumes: `icmp::{ping, default_gateway}`, `settings::get("my_region")`, `regions` (to resolve the region code to an IP), `netusage::provider`.
- Produces:
  - `pub fn server_target() -> IpAddr`: the address for the set region, else 1.1.1.1.
  - `pub fn ping_pair(server: IpAddr, gateway: Option<IpAddr>) -> (Option<f64>, Option<f64>)`. One ping each, with a 900 ms timeout, run in parallel threads. `None` means lost.
  - `pub fn top_other(bytes: &HashMap<u32, u64>, game_pid: u32, names: &HashMap<u32, String>) -> Option<(String, u64)>`.

- [ ] **Step 1: Write failing tests:**
  - `top_other_skips_game_and_system`: PIDs 0, 4 and the game PID are excluded, and the largest of the rest wins.
  - `measure_still_works`: the existing ignored live test keeps passing elevated (run it manually once).
- [ ] **Step 2:** Run `monitor::netwatch`. Expected: FAIL.
- [ ] **Step 3:** Implement. Resolve the region IP once per session (Steam relay list, as in `lib.rs::load_regions`), not every second.
- [ ] **Step 4:** Run `cargo test --manifest-path src-tauri/Cargo.toml`. Expected: PASS, with the existing tests still green.
- [ ] **Step 5:** Commit: `feat(monitor): network watcher`.

### Task 7: Monitor service and sessions

**Files:**
- Create: `src-tauri/src/monitor/service.rs`
- Modify: `src-tauri/src/lib.rs`. Start the service in `.setup()` when `access::check()` is Ready, and add the commands `monitor_snapshot`, `monitor_pick` and `monitor_record`.

**Interfaces:**
- Consumes: Tasks 1–6.
- Produces:
  - `pub struct Snapshot { pub game: Option<String>, pub presenting: Vec<(u32, String)>, pub live: Option<FrameStats>, pub frame_ms_10s: Vec<f32>, pub sample: Sample, pub net: NetWindow, pub server_ms: Option<f64>, pub gateway_ms: Option<f64>, pub history: History, pub events: Vec<Event>, pub recording: bool }`. All are serde Serialize. `History` holds 60-entry series for each tile, with `None` where missing.
  - `pub struct Report { pub game: String, pub started: String, pub secs: u32, pub stats: FrameStats, pub events: Vec<Event>, pub folder: Option<String> }`
  - Events emitted: `monitor-tick` (Snapshot) at 1 Hz, and `monitor-session` with `{ "started": game }` or `{ "ended": Report }`.
  - Commands:
    - `monitor_snapshot() -> Option<Snapshot>`
    - `monitor_pick(pid: u32)`
    - `monitor_record(on: bool) -> Result<Option<Report>, String>`. Turning it off returns the recording's report and writes its CSV files.
- **Behaviour:**
  - **The game:**
    - the presenting PID whose exe lives under `games::game_dirs()`;
    - else the PID with the most presents in the last 5 s, ignoring this app's own PID and known non-games (`dwm.exe`, browsers from `lists`);
    - `monitor_pick` overrides this for the session.
  - **Session end:** 5 s after the game PID exits, or if it stops presenting for 5 s. The service then builds the Report (all frames kept as `Vec<f32>`), and emits it.
  - **History:** with no session, only the 60 s ring history is kept.

- [ ] **Step 1: Write failing tests.** Drive a `Session` struct with injected seconds and frames, with no ETW:
  - `session_restart_is_clean`: frames for PID 7, PID 7 gone for 6 s, then frames for PID 9. Two reports, and the second has none of PID 7's frames.
  - `idle_history_is_bounded`: 10,000 idle ticks, and the history length stays 60.
  - `report_events_use_session_medians`: the spikes and drops in a report come from `verdict` with the session's medians.
  - `record_stops_on_game_exit`: recording on, then the game exits, so the recording report is produced and `recording` is false.
  - `record_needs_a_game`: `record(true)` with no session returns `Err("Start a game first")`.
- [ ] **Step 2:** Run `monitor::service`. Expected: FAIL.
- [ ] **Step 3: Implement.**
  - One background thread for ETW (`UserTrace` named `GamerNetDoctor-Monitor-<pid>`) with the Task 4 providers plus `netusage::provider`.
  - One 1 Hz tokio interval doing: sensors, ping pair, drain frames, update the session, emit the tick.
  - Stop the trace on app exit.
- [ ] **Step 4:** Run. Expected: PASS. Then, by hand, run `npm run tauri dev` with a game open for 2 minutes. In Task Manager, the app's CPU averages under 1% and its memory stays under 80 MB. Record the numbers in the ledger.
- [ ] **Step 5:** Commit: `feat(monitor): always-on monitor service`.

### Task 8: CSV export

**Files:**
- Create: `src-tauri/src/monitor/export.rs`

**Interfaces:**
- Produces:
  - `pub fn folder_for(game: &str, started: &str) -> PathBuf`: `Documents\Gamer Net Doctor\<game> <YYYY-MM-DD HH-mm>`. The Documents path comes from `SHGetKnownFolderPath(FOLDERID_Documents)`, and characters Windows forbids in file names are replaced with `_`.
  - `pub fn write(dir: &Path, frames: &[f32], seconds: &[SensorRow], events: &[Event]) -> std::io::Result<()>`
  - `pub struct SensorRow` (one per second, all `Option` fields).
  - Command `monitor_export_session() -> Result<String, String>` for the session report's button, and `open_folder(path)` via `tauri-plugin-opener`.
- **CSV formats** (headers exact):
  - `frames.csv`: `time_s,frame_ms`
  - `sensors.csv`: `time_s,fps,cpu_pct,cpu_ghz,gpu_pct,gpu_mhz,gpu_temp_c,gpu_power_pct,fan_rpm,vram_used_mb,vram_total_mb,ram_used_mb,server_ping_ms,gateway_ping_ms`. Missing values are written as empty cells.
  - `events.csv`: `time_s,kind,cause,evidence`, with fields containing commas quoted.

- [ ] **Step 1: Write failing tests:**
  - `folder_name_sanitized`: `"Half:Life?"` becomes `"Half_Life_ 2026-12-10 21-05"`.
  - `missing_values_are_empty_cells`: a row with `gpu_temp_c: None` writes `,,`.
  - `frames_time_is_cumulative`: `[10.0, 20.0]` writes rows at 0.010 and 0.030.
  - `event_with_comma_is_quoted`.
- [ ] **Step 2:** Run `monitor::export`. Expected: FAIL.
- [ ] **Step 3:** Implement with `std::fmt::Write`. No CSV crate.
- [ ] **Step 4:** Run. Expected: PASS.
- [ ] **Step 5:** Commit: `feat(monitor): CSV export`.

### Task 9: Monitor page

**Files:**
- Create: `src/routes/monitor/+page.svelte`
- Create: `src/lib/Spark.svelte`, a small sparkline in the `Trace.svelte` style. Gaps (`null`) break the line; it never draws them as 0.
- Modify:
  - `src/lib/state.svelte.ts`: TS types mirroring `Snapshot`, `Report`, `Event`, `FrameStats`, `Sample` and `Access`.
  - `src/routes/+layout.svelte`: dock item `{ href: "/monitor", label: "Monitor" }`, and open `/monitor` at start-up when the app was launched with `--open-monitor` (exposed through a command `launched_for_monitor() -> bool`).

**Interfaces:**
- Consumes: the commands and events from Tasks 3, 7 and 8.

- [ ] **Step 1: Build the page in this order:**
  - **Access card:** shown when `monitor_access()` isn't Ready.
    - *NeedsSetup:* "Set up (recommended)" and "Just this time".
    - *SignOutPending:* "Sign out of Windows and back in to finish setup."
  - **Waiting state:** "Start a game. Monitoring begins automatically." with live hardware tiles.
  - **Top block:**
    - a big FPS number with the 1% and 0.1% lows (tooltip: the spec's definitions, and that FPS counts frames the game presents);
    - a 10 s frame-time graph;
    - the game name with a picker of presenting processes;
    - a Record / Stop button.
  - **Tile grid:** CPU, cores (mini bars), GHz, GPU, GPU MHz, GPU °C, power %, fan, VRAM used/total and RAM. Each has the current value, a `Spark`, and min/avg/max over 60 s. A missing value shows "—" with the tooltip "Your PC doesn't report this".
  - **Network panel:** router and server lines on one graph, with jitter and loss.
  - **Events list:** newest first, with time, cause and evidence.
  - **Report view:** after `monitor-session { ended }` or Stop. Shows the summary, the events, and Export CSV / Open folder.
- [ ] **Step 2: Checks.**
  - `npx svelte-check --threshold error`. Expected: 0 errors.
  - `npm run tauri dev` with a game: tiles update every second, "—" shows where values are missing, and the report appears 5 s after quitting the game.
- [ ] **Step 3:** Commit: `feat(monitor): Monitor page`.

### Task 10: Accuracy gate against PresentMon (needs the user)

**Files:**
- Create: `src-tauri/tests/presentmon_compare.rs`. This is a test that reads two CSVs (our `frames.csv` and PresentMon's CSV) from paths in environment variables, aligns them by timestamp, and asserts that the FPS, 1% low and 0.1% low differences are each at most 1%.
- Create: `docs/accuracy.md` with the results table.

- [ ] **Step 1: Write the comparison test.**
  - Parse PresentMon's `MsBetweenPresents` and `TimeInSeconds` (or `CPUStartTime` in PresentMon 2.x) for the game process.
  - Our series is cumulative `time_s`.
  - Align on the overlapping time range: shift ours so the first frame matches PresentMon's nearest frame, and keep frames inside the shared range.
  - Run `frame_stats` on both.
- [ ] **Step 2:** Self-check: point both variables at the same file. Expected: PASS with 0% difference.
- [ ] **Step 3: User runs** (ask them, one run at a time): RE2 in DX11, RE2 in DX12, Valorant, R.E.P.O., and a free Vulkan game (CS2 `-vulkan` or Dota 2 on Vulkan). For each:
  - play 60 s or more, half in a calm scene and half in a busy one;
  - PresentMon runs with `--process_name <game.exe> --output_file pm.csv`;
  - Record runs in Game monitor at the same time.
- [ ] **Step 4:** Run the comparison for each pair. **Expected: PASS on all five.** Any failure blocks the release. Debug it with superpowers:systematic-debugging, starting from the frame-matching rule in Task 4.
- [ ] **Step 5:** Write the results in `docs/accuracy.md` and commit: `test(monitor): PresentMon accuracy gate`.
