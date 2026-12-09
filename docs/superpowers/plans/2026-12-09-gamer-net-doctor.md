# Gamer Net Doctor Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A free, open-source Windows app (Tauri 2 + Rust) that tests a gamer's connection, explains *why* it is slow or laggy, fixes what software can fix (with Undo), advises on the rest, and frees resources before gaming.

**Architecture:** One Tauri 2 app. Rust backend split into small modules: pure logic (`stats`, `diagnose`, `classify`, parsers) is unit-tested with fixtures; Windows/network I/O modules are thin wrappers checked by `#[ignore]` integration tests and manual runs. Admin work runs in a second copy of the exe launched with `runas`. Svelte + Vite frontend talks to Rust through Tauri commands and events.

**Tech Stack:** Rust stable, Tauri 2, Svelte 5 + Vite, tokio, reqwest (rustls), serde/serde_json, `windows` crate, `sysinfo`, `ferrisetw`, `tauri-plugin-store`, `tauri-plugin-updater`, GitHub Actions.

**Spec:** `docs/superpowers/specs/2026-12-09-gamer-net-doctor-design.md`

## Global Constraints

- Windows 10 and 11 only.
- Every dependency and endpoint free; no own servers, accounts, telemetry or ads.
- Quick Test never needs admin. Deep Scan asks UAC once; declining degrades (no byte counts), never fails.
- Fixes: only offered when a measured symptom maps to them; every change recorded in `%APPDATA%\GamerNetDoctor\undo.json` *before* it is made; "Undo all" restores.
- No registry tweak packs, no undocumented Windows Update pausing, no driver installs, no router logins.
- Never close: system processes, security software, anti-cheat (Vanguard, EAC, BattlEye), Discord, the running game, anything fullscreen, anything inside a Steam/Epic game install folder.
- Closing apps: always user-confirmed; polite `WM_CLOSE` first; force-kill only on a second explicit click.
- Closing the window exits the app (no tray resident).
- License MIT; public GitHub repo; releases via GitHub Releases.
- App data folder name: `GamerNetDoctor` (placeholder name; change in one const `APP_DIR` in `src-tauri/src/paths.rs`).

## Review Focus

1. **Offline / no internet at test start** — the test must end within 10 s with "Not connected to the internet", not hang. Test in Task 3.
2. **PC on Ethernet, or with no WiFi adapter at all** — WiFi checks report `NotOnWifi`, scan continues. Test in Task 5 and Task 8.
3. **UAC prompt declined** — Deep Scan still completes without byte counts; Fix all reports "cancelled, nothing changed". Test in Task 7 and Task 9.
4. **`undo.json` missing, empty or corrupted** — Undo reports "nothing to undo" and never crashes; writes are atomic (temp file + rename). Test in Task 9.
5. **Steam/Epic not installed, or Steam library on a second drive** — game detection returns empty or all libraries; never errors. Test in Task 6.

---

## File structure

```
src-tauri/
  Cargo.toml, tauri.conf.json, build.rs
  src/main.rs        — Tauri builder, command registration, `--apply-fixes` / `--measure-net` elevated entry points
  src/paths.rs       — APP_DIR, app data paths
  src/stats.rs       — pure math: mbps, median, jitter, loss, bufferbloat grade
  src/icmp.rs        — IcmpSendEcho wrapper
  src/speedtest.rs   — Cloudflare download/upload/latency, loaded latency
  src/regions.rs     — Steam SDR config parse + region ping
  src/wifi.rs        — wlanapi: current connection + BSS list; pure band/congestion helpers
  src/games.rs       — Steam/Epic manifest parsing → game install dirs
  src/lists.rs       — process lists: bundled JSON + daily refresh from GitHub raw
  src/netusage.rs    — per-process bytes over a window (ETW, admin)
  src/elevate.rs     — relaunch self with runas, pass JSON in a temp file, read result
  src/diagnose.rs    — pure rules: Measurements → Vec<Finding>
  src/fixes.rs       — apply/undo each Fix, undo.json
  src/cleanup.rs     — process snapshot, classify, polite close, force kill
  tests/fixtures/    — sdr_config.json, libraryfolders.vdf, appmanifest_730.acf, epic.item
lists/process-lists.json — never-touch, suggested-to-close, anti-cheat, launchers
ui/ (Vite + Svelte)  — src/routes: Home, DeepScan, BeforeAfter, Cleanup, Regions
.github/workflows/ci.yml, release.yml
README.md, LICENSE
```

---

### Task 0: Spikes — verify the three unverified assumptions

Throwaway; results decide fallbacks in Tasks 3–5. No tests, no commit of spike code (only the notes file).

**Files:** Create `docs/superpowers/spikes.md` (results only); spike code in scratch dir.

- [ ] **Step 1:** Read Cloudflare's terms for `speed.cloudflare.com`. Record whether third-party apps may use `__down`/`__up`. If unclear or disallowed → Task 3 uses M-Lab NDT7 (`ndt7` locate API `https://locate.measurementlab.net/v2/nearest/ndt/ndt7`) instead.
- [ ] **Step 2:** `curl "https://api.steampowered.com/ISteamApps/GetSDRConfig/v1/?appid=730"`, save to `src-tauri/tests/fixtures/sdr_config.json`. `ping` 3 relay IPs from 3 regions. Record: ICMP answered yes/no. If no → Task 4 pings via UDP to the relay `port_range` start and measures round-trip of a 1-byte probe; if that also fails, use TCP connect time to `<region>` AWS endpoint list (hard-code 8 regions).
- [ ] **Step 3:** On Windows 11 24H2+ with Location **off**, run `netsh wlan show interfaces`. Record whether SSID/signal/channel are blank or an error. Record the error code `WlanQueryInterface` returns (expect `ERROR_ACCESS_DENIED` = 5).
- [ ] **Step 4:** Write findings in `docs/superpowers/spikes.md`, one line each with the chosen path.

### Task 1: Scaffold, repo, CI

**Files:** Create everything under `src-tauri/`, `ui/`, `.github/workflows/ci.yml`, `LICENSE` (MIT), `.gitignore`, `src-tauri/src/paths.rs`.

**Interfaces:** Produces `paths::app_dir() -> PathBuf` (`%APPDATA%\GamerNetDoctor`, created if missing).

- [ ] **Step 1:** `git init`; `npm create tauri-app@latest` (Svelte, TypeScript, npm) into this folder; move frontend to `ui/` and set `build.frontendDist`/`devUrl` accordingly.
- [ ] **Step 2:** Window config: 1100×720, min 900×600, dark background `#0b0d12`, `decorations: true`. App exits on window close (default Tauri behavior; no tray).
- [ ] **Step 3:** Test `paths::tests::app_dir_ends_with_app_name`: `assert!(app_dir().ends_with("GamerNetDoctor"))`.
- [ ] **Step 4:** `ci.yml`: on push/PR, `windows-latest`, run `cargo test --manifest-path src-tauri/Cargo.toml` and `npm --prefix ui run build`.
- [ ] **Step 5:** Run `cargo test --manifest-path src-tauri/Cargo.toml` → PASS; `npm run tauri dev` → empty window opens.
- [ ] **Step 6:** Commit `chore: scaffold Tauri app`.

### Task 2: `stats` — pure measurement math

**Files:** Create `src-tauri/src/stats.rs` (tests in-file `#[cfg(test)]`).

**Interfaces — Produces:**
- `mbps(bytes: u64, secs: f64) -> f64`
- `median(samples: &[f64]) -> Option<f64>`
- `jitter(samples: &[f64]) -> Option<f64>` — mean absolute difference of consecutive samples
- `loss_pct(sent: u32, received: u32) -> f64`
- `enum Grade { A, B, C, D, F }` (serde, serialized as `"A"`…)
- `bufferbloat_grade(idle_ms: f64, loaded_ms: f64) -> Grade` — added = loaded − idle: `<30` A, `<60` B, `<200` C, `<400` D, else F
- `count_spikes(samples: &[f64], over_median_ms: f64) -> usize`

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn mbps_converts() { assert_eq!(mbps(12_500_000, 1.0), 100.0); }
#[test] fn jitter_mean_abs_diff() { assert_eq!(jitter(&[10.0, 20.0, 10.0]), Some(10.0)); }
#[test] fn jitter_needs_two() { assert_eq!(jitter(&[5.0]), None); }
#[test] fn median_even() { assert_eq!(median(&[1.0, 3.0, 2.0, 4.0]), Some(2.5)); }
#[test] fn loss_zero_sent() { assert_eq!(loss_pct(0, 0), 0.0); }
#[test] fn loss_pct_basic() { assert_eq!(loss_pct(100, 97), 3.0); }
#[test] fn grades() {
    assert_eq!(bufferbloat_grade(20.0, 45.0), Grade::A);
    assert_eq!(bufferbloat_grade(20.0, 80.0), Grade::C); // added 60 → not < 60
    assert_eq!(bufferbloat_grade(20.0, 500.0), Grade::F);
}
#[test] fn spikes() { assert_eq!(count_spikes(&[20.,21.,150.,20.,190.,22.], 100.0), 2); }
```

- [ ] **Step 2:** `cargo test --manifest-path src-tauri/Cargo.toml stats` → FAIL (not defined).
- [ ] **Step 3:** Implement the functions above.
- [ ] **Step 4:** Same command → PASS.
- [ ] **Step 5:** Commit `feat: measurement math`.

### Task 3: Quick Test (ICMP + speed test) and Home screen

**Files:** Create `src-tauri/src/icmp.rs`, `src-tauri/src/speedtest.rs`; modify `main.rs`; create `ui/src/routes/Home.svelte`.

**Interfaces:**
- Consumes: `stats::*`.
- Produces:
  - `icmp::ping(addr: IpAddr, count: u32, timeout_ms: u32) -> PingResult` where `PingResult { sent: u32, received: u32, rtts_ms: Vec<f64> }`
  - `icmp::default_gateway() -> Option<IpAddr>` (via `GetAdaptersAddresses`)
  - `speedtest::run(progress: impl Fn(Progress)) -> Result<QuickResult, TestError>`
  - `QuickResult { down_mbps, up_mbps, idle_ping_ms, jitter_ms, loss_pct, loaded_ping_ms, grade: Grade, gateway_loss_pct: Option<f64>, gateway_rtts_ms: Vec<f64> }` (all `f64` unless stated; serde)
  - `enum TestError { Offline, Server(String) }`
  - Tauri command `quick_test()` emitting event `"quick-progress"` with `Progress { phase: "ping"|"download"|"upload", pct: u8, live_mbps: Option<f64> }`

- [ ] **Step 1:** Test `speedtest::tests::offline_fails_fast` — call internal `run_against(base_url = "http://10.255.255.1", connect_timeout = 2s)`; assert `Err(TestError::Offline)` and elapsed `< 10 s`. (Review Focus 1.)
- [ ] **Step 2:** Run → FAIL.
- [ ] **Step 3:** Implement. Endpoint per Task 0 Step 1. Download: 6 parallel streams, 10 s, sizes 1→25 MB ramp; upload: 4 streams, 8 s. Idle ping: 20 requests to `__down?bytes=0` before load; loaded ping: same during download. Loss: `icmp::ping(1.1.1.1, 100, 1000)`; gateway loss: `icmp::ping(gateway, 100, 500)`. Map connect/DNS failure on first request to `Offline`.
- [ ] **Step 4:** Run → PASS. Add `#[ignore] live_quick_test` that runs real `run` and asserts `down_mbps > 0`; run once with `-- --ignored`.
- [ ] **Step 5:** Home screen: big "Test" button; live gauge from `quick-progress`; result cards (Download, Upload, Ping, Jitter, Loss, Bufferbloat grade); verdict line: "Good to game" if ping < 60, jitter < 10, loss < 1, grade ≤ B, else "Problems found — run Deep Scan" with button. Offline → "Not connected to the internet".
- [ ] **Step 6:** `npm run tauri dev`, run a test manually; screenshot.
- [ ] **Step 7:** Commit `feat: quick test and home screen`.

### Task 4: Game regions

**Files:** Create `src-tauri/src/regions.rs`, `ui/src/routes/Regions.svelte`; add `tauri-plugin-store`.

**Interfaces — Produces:**
- `regions::parse_sdr(json: &str) -> Vec<Region>`; `Region { code: String, name: String, relays: Vec<SocketAddrV4> }`
- `regions::ping_all(regions: &[Region]) -> Vec<RegionPing>`; `RegionPing { code, name, median_ms: Option<f64>, loss_pct: f64 }` — 3 relays × 5 probes each
- Tauri commands `game_regions()`, `set_my_region(code: String)`, `get_my_region() -> Option<String>` (store key `"my_region"`)

- [ ] **Step 1:** Test `parse_fixture` — parse `tests/fixtures/sdr_config.json`; assert non-empty and contains a region whose `relays` is non-empty; assert unknown fields ignored.
- [ ] **Step 2:** Run → FAIL. **Step 3:** Implement (probe method per Task 0 Step 2). **Step 4:** Run → PASS.
- [ ] **Step 5:** Regions screen: table sorted by ping, "Set as my region" button; Home shows "Ping to <my region>" card when set.
- [ ] **Step 6:** Commit `feat: game region ping`.

### Task 5: WiFi info

**Files:** Create `src-tauri/src/wifi.rs`.

**Interfaces — Produces:**
- `enum WifiState { NotOnWifi, NoLocationAccess, Connected(WifiInfo) }`
- `WifiInfo { ssid: String, rssi_dbm: i32, channel: u32, band: Band, link_mbps: u32, same_channel_networks: u32, other_band_ssid_visible: bool, driver_date: Option<String> }`
- `enum Band { G2_4, G5, G6 }`
- pure: `band_from_freq_khz(f: u32) -> Band`; `channel_from_freq_khz(f: u32) -> u32`; `congestion(my_channel: u32, band: Band, others: &[u32]) -> u32` — 2.4 GHz counts channels within ±4, 5/6 GHz counts exact matches
- `wifi::read() -> WifiState`

- [ ] **Step 1:** Tests:
```rust
#[test] fn band_24() { assert_eq!(band_from_freq_khz(2_437_000), Band::G2_4); }
#[test] fn band_5()  { assert_eq!(band_from_freq_khz(5_180_000), Band::G5); }
#[test] fn band_6()  { assert_eq!(band_from_freq_khz(5_955_000), Band::G6); }
#[test] fn chan_6()  { assert_eq!(channel_from_freq_khz(2_437_000), 6); }
#[test] fn overlap_24() { assert_eq!(congestion(6, Band::G2_4, &[1, 3, 6, 11, 9]), 3); } // 3, 6, 9 are within ±4
#[test] fn exact_5ghz() { assert_eq!(congestion(36, Band::G5, &[36, 40, 36]), 2); }
```
- [ ] **Step 2:** Run → FAIL. **Step 3:** Implement with `WlanOpenHandle`, `WlanEnumInterfaces`, `WlanQueryInterface(wlan_intf_opcode_current_connection)`, `WlanGetNetworkBssList`. Access-denied (per Task 0 Step 3) → `NoLocationAccess`. No interfaces or none connected → `NotOnWifi` (Review Focus 2). `other_band_ssid_visible`: same SSID seen on a different band in the BSS list. Driver date via SetupAPI `DEVPKEY_Device_DriverDate`.
- [ ] **Step 4:** Run → PASS. Manual: `#[ignore] live_read` prints result; run on WiFi, on Ethernet with WiFi off, and with Location off.
- [ ] **Step 5:** Commit `feat: wifi info`.

### Task 6: Game detection and process lists

**Files:** Create `src-tauri/src/games.rs`, `src-tauri/src/lists.rs`, `lists/process-lists.json`, fixtures `libraryfolders.vdf`, `appmanifest_730.acf`, `epic.item`.

**Interfaces — Produces:**
- `games::steam_library_paths(vdf: &str) -> Vec<PathBuf>`; `games::steam_installdir(acf: &str) -> Option<String>`; `games::epic_install_location(item_json: &str) -> Option<PathBuf>`
- `games::game_dirs() -> Vec<PathBuf>` — Steam path from registry `HKCU\Software\Valve\Steam\SteamPath`; Epic manifests at `%PROGRAMDATA%\Epic\EpicGamesLauncher\Data\Manifests\*.item`
- `lists::ProcessLists { never_touch: Vec<String>, anti_cheat: Vec<String>, suggest_close: Vec<String>, launchers: Vec<String> }` (lowercase exe names)
- `lists::load() -> ProcessLists` — cached copy in app dir if < 24 h old, else fetch `https://raw.githubusercontent.com/<owner>/<repo>/main/lists/process-lists.json` (5 s timeout), else bundled (`include_str!`)

- [ ] **Step 1:** Tests: `vdf_two_libraries` (fixture has `C:\\Program Files (x86)\\Steam` and `D:\\SteamLibrary` → both returned; Review Focus 5), `acf_installdir` (`"Counter-Strike Global Offensive"`), `epic_location`, `game_dirs_missing_steam_is_empty` (call internal `game_dirs_from(steam_root: None, epic_dir: nonexistent)` → `vec![]`), `lists_bundled_parses` (bundled JSON parses and `never_touch` contains `"csrss.exe"`), `lists_bad_cache_falls_back` (garbage cache file → bundled).
- [ ] **Step 2:** Run → FAIL. **Step 3:** Implement (line-scan the VDF for `"path"` and `"installdir"` keys; no VDF crate). Seed `process-lists.json` from spec's never-touch/suggest lists. **Step 4:** Run → PASS.
- [ ] **Step 5:** Commit `feat: game detection and process lists`.

### Task 7: Elevation and per-process network use

**Files:** Create `src-tauri/src/elevate.rs`, `src-tauri/src/netusage.rs`; modify `main.rs` (arg dispatch).

**Interfaces — Produces:**
- `elevate::run_elevated<I: Serialize, O: DeserializeOwned>(mode: &str, input: &I) -> Result<O, ElevateError>`; `enum ElevateError { Declined, Failed(String) }` — writes input to temp JSON, `ShellExecuteExW` verb `runas` with `--<mode> <in> <out>`, waits, reads out file. `ERROR_CANCELLED` (1223) → `Declined`.
- `netusage::measure(window: Duration) -> Vec<ProcNet>`; `ProcNet { pid: u32, exe: String, bytes: u64 }` sorted desc, top 5 — ETW kernel network provider via `ferrisetw`
- `netusage::connections_only() -> Vec<ProcNet>` (bytes = 0) via `GetExtendedTcpTable`/`GetExtendedUdpTable` owner PIDs, no admin
- main: `--measure-net <in> <out>` runs `measure(5s)` and writes JSON

- [ ] **Step 1:** Test `elevate::tests::cancelled_maps_to_declined` on the pure mapper `map_shell_error(1223) == ElevateError::Declined` (Review Focus 3).
- [ ] **Step 2:** Run → FAIL. **Step 3:** Implement. **Step 4:** Run → PASS.
- [ ] **Step 5:** Manual: `#[ignore] live_measure` while a browser downloads a file → browser exe is in top 5. Click "No" on UAC → caller receives `Declined` and falls back to `connections_only()`.
- [ ] **Step 6:** Commit `feat: elevation and network usage`.

### Task 8: Diagnosis rules

**Files:** Create `src-tauri/src/diagnose.rs`.

**Interfaces:**
- Consumes: `QuickResult`, `WifiState`, `Vec<ProcNet>`, `Option<RegionPing>`.
- Produces:
  - `Measurements { quick: QuickResult, wifi: WifiState, net_hogs: Vec<ProcNet>, net_bytes_known: bool, dns_current_ms: Option<f64>, dns_best: Option<(IpAddr, f64)>, on_ethernet: bool, update_downloading: bool, sync_apps: Vec<String>, power_saver: bool, wifi_power_saving: Option<bool>, plan_ceiling: bool }`
  - `enum Where { Pc, Wifi, Router, Isp }`; `enum Severity { Warn, Bad }`
  - `Finding { id: &'static str, severity, location: Where, title: String, explain: String, action: Action }`
  - `enum Action { Fix(Fix), Advice { steps: Vec<String>, open: Option<String> } }` — `open` is an `ms-settings:` URI or https link
  - `enum Fix { SetDns { primary: IpAddr, secondary: IpAddr }, DisableWifiPowerSaving, SetPowerPlanBalanced, CloseApps(Vec<u32>) }` (FlushDns bundled inside `SetDns`; spec "flush and power-plan bundled")
  - `diagnose(m: &Measurements) -> Vec<Finding>` sorted Bad before Warn

Rules (thresholds pinned here):
| id | condition | action |
|---|---|---|
| `wifi_signal` | rssi < −70 Bad, −70..−60 Warn | Advice: move closer / router placement |
| `wifi_band` | band 2.4 and `other_band_ssid_visible` | Advice: join the 5 GHz network |
| `wifi_congestion` | `same_channel_networks` ≥ 5 | Advice: change router channel |
| `wifi_location` | `NoLocationAccess` | Advice, open `ms-settings:privacy-location` |
| `ethernet` | on WiFi and (jitter > 10 or loss > 1) | Advice: use Ethernet |
| `loss_local` | gateway loss > 1% | Where::Wifi/Router, Advice |
| `loss_isp` | gateway loss ≤ 1% and internet loss > 1% | Where::Isp, Advice: contact ISP with these numbers |
| `bufferbloat` | grade ≥ C | Advice: enable SQM/QoS; plus `net_hogs` finding if any |
| `net_hogs` | any ProcNet > 1 MB in window (or connections listed when bytes unknown) | Fix::CloseApps (not auto-checked if bytes unknown) |
| `win_update` | `update_downloading` | Advice, open `ms-settings:windowsupdate` |
| `sync_apps` | non-empty | Fix::CloseApps |
| `wifi_power` | `wifi_power_saving == Some(true)` and `count_spikes(gateway_rtts, 100) ≥ 3` | Fix::DisableWifiPowerSaving |
| `power_plan` | `power_saver` | Fix::SetPowerPlanBalanced |
| `dns_slow` | current > 50 ms and current − best > 30 ms | Fix::SetDns with pairs 1.1.1.1/1.0.0.1, 8.8.8.8/8.8.4.4, 9.9.9.9/149.112.112.112 |
| `plan_limit` | `plan_ceiling` (link_mbps ≥ 2× down_mbps and no Bad local findings) | Advice: "Your PC gets your full plan; the limit is your ISP plan" |
| `old_driver` | driver_date older than 2 years | Advice + vendor link |

- [ ] **Step 1:** Tests: one per row, named `rule_<id>_fires` and `rule_<id>_quiet`, built from a `fn healthy() -> Measurements` baseline with one field changed. Plus `ethernet_has_no_wifi_findings` (`WifiState::NotOnWifi` → no `wifi_*` ids; Review Focus 2) and `bad_sorted_first`.
- [ ] **Step 2:** Run → FAIL. **Step 3:** Implement. **Step 4:** Run → PASS.
- [ ] **Step 5:** Commit `feat: diagnosis rules`.

### Task 9: Fixes, Undo, elevated apply

**Files:** Create `src-tauri/src/fixes.rs`; modify `main.rs` (`--apply-fixes`).

**Interfaces:**
- Consumes: `Fix`, `elevate::run_elevated`, `paths::app_dir`.
- Produces:
  - `UndoEntry` enum: `Dns { adapter: String, previous: Vec<IpAddr>, was_dhcp: bool }`, `WifiPower { previous: (u32, u32) }` (AC, DC index), `PowerPlan { previous_guid: String }`
  - `UndoLog { entries: Vec<UndoEntry> }` with `load(path) -> UndoLog` (missing/empty/corrupt → empty; Review Focus 4) and `save(&self, path) -> io::Result<()>` (write `undo.json.tmp` then rename)
  - `apply(fixes: &[Fix]) -> ApplyReport` (runs inside elevated instance; for each fix: record UndoEntry, save, then change); `ApplyReport { applied: Vec<String>, failed: Vec<(String, String)> }`
  - `undo_all() -> ApplyReport` (elevated; restores in reverse order, clears log)
  - Tauri commands `fix_all(fixes: Vec<Fix>) -> Result<ApplyReport, String>` (CloseApps handled unelevated via `cleanup`; others via `run_elevated("apply-fixes")`; Declined → `Err("cancelled, nothing changed")`) and `undo_all_cmd()`
- Change mechanisms: DNS via `netsh interface ipv4 set dnsservers` (restore: previous static list, or `dhcp` if `was_dhcp`) followed by `DnsFlushResolverCache`. WiFi power: the power-plan setting "Wireless Adapter Settings → Power Saving Mode" set to 0 (Maximum Performance) on AC and DC for the active scheme via `powercfg /setacvalueindex` and `/setdcvalueindex` — look up its subgroup/setting GUIDs with `powercfg /q` on a real machine and pin them as consts; `WifiPower.previous` stores the previous AC/DC indexes. Power plan via `powercfg /setactive SCHEME_BALANCED`.

- [ ] **Step 1:** Tests: `undo_missing_file_is_empty`, `undo_corrupt_file_is_empty` (write `"{not json"` → empty), `undo_roundtrip`, `save_is_atomic` (after save, no `.tmp` left and file parses), `declined_means_nothing_changed` (with a fake runner returning `Declined`, `fix_all` returns the cancelled error and undo log unchanged).
- [ ] **Step 2:** Run → FAIL. **Step 3:** Implement. **Step 4:** Run → PASS.
- [ ] **Step 5:** Manual on a real PC: apply SetDns → `ipconfig /all` shows new DNS → Undo → original back.
- [ ] **Step 6:** Commit `feat: fixes with undo`.

### Task 10: Pre-game cleanup

**Files:** Create `src-tauri/src/cleanup.rs`, `ui/src/routes/Cleanup.svelte`.

**Interfaces — Produces:**
- `ProcInfo { pid: u32, exe: String, name: String, path: Option<PathBuf>, cpu_pct: f32, ram_mb: u64, has_window: bool, fullscreen: bool }`
- `enum Class { Protected, Suggested, Other }`
- `classify(p: &ProcInfo, lists: &ProcessLists, game_dirs: &[PathBuf], foreground_launcher_games_running: bool) -> Class` — Protected if in never_touch/anti_cheat, fullscreen, or path under any game dir; launchers Suggested only when `!foreground_launcher_games_running`; suggest_close → Suggested; else Other
- `snapshot() -> Vec<ProcInfo>` (`sysinfo`, 1 s CPU sample; fullscreen = foreground window rect equals monitor rect)
- `close_polite(pids: &[u32]) -> Vec<(u32, bool)>` (`EnumWindows` + `PostMessageW(WM_CLOSE)`, wait 5 s, report which exited); `force_kill(pids: &[u32])`
- Tauri commands `cleanup_scan() -> Vec<(ProcInfo, Class)>` (Protected omitted, sorted by CPU then RAM), `cleanup_close(pids)`, `cleanup_force(pids)`

- [ ] **Step 1:** Tests: `anti_cheat_protected`, `fullscreen_protected`, `game_dir_protected` (path `D:\SteamLibrary\steamapps\common\X\x.exe` with game dir `D:\SteamLibrary\steamapps\common\X`), `onedrive_suggested`, `launcher_kept_when_game_running`, `unknown_is_other`.
- [ ] **Step 2:** Run → FAIL. **Step 3:** Implement. **Step 4:** Run → PASS.
- [ ] **Step 5:** Cleanup screen: list with checkboxes (Suggested pre-checked, Other unchecked), CPU/RAM columns, "Free up resources" → polite close; any still running shows "Force close" button.
- [ ] **Step 6:** Manual: open Notepad with unsaved text, select it → polite close shows Notepad's save prompt (work not lost).
- [ ] **Step 7:** Commit `feat: pre-game cleanup`.

### Task 11: Deep Scan screen, Fix all, Before/After

**Files:** Create `ui/src/routes/DeepScan.svelte`, `ui/src/routes/BeforeAfter.svelte`; modify `main.rs` (command `deep_scan`).

**Interfaces:**
- Consumes: everything above.
- Produces: Tauri command `deep_scan() -> DeepScanResult { quick: QuickResult, findings: Vec<Finding>, net_bytes_known: bool }` — runs quick test, wifi read, `run_elevated("measure-net")` (Declined → `connections_only`), DNS timing (10 lookups each of current resolver, 1.1.1.1, 8.8.8.8, 9.9.9.9), update/sync/power checks, then `diagnose`.

- [ ] **Step 1:** Deep Scan screen: progress steps; two groups "We can fix this" (checkbox per Fix, all checked) and "You can fix this" (steps + "Open settings" button); "Where the problem is" strip PC → WiFi → Router → ISP highlighting locations of Bad findings; first-run Location explainer when `wifi_location` present. "Fix all" → `fix_all`, then re-run `quick_test`.
- [ ] **Step 2:** Before/After screen: side-by-side numbers; if no metric improved by ≥10%, show "Fixes applied, but your speed didn't change — the cause is likely <title of top remaining Advice finding>". "Undo all" button.
- [ ] **Step 3:** Manual end-to-end: run while a large download runs in a browser → `net_hogs` shows browser; decline UAC once → scan completes with note "Byte counts need admin". Screenshot both.
- [ ] **Step 4:** Commit `feat: deep scan and fix flow`.

### Task 12: Release pipeline and README

**Files:** Create `.github/workflows/release.yml`, `README.md`; modify `tauri.conf.json` (bundle NSIS, updater).

- [ ] **Step 1:** Add `tauri-plugin-updater`; endpoint `https://github.com/<owner>/<repo>/releases/latest/download/latest.json`; generate updater keypair (`npm run tauri signer generate`), public key in config, private key as GitHub secret `TAURI_SIGNING_PRIVATE_KEY`.
- [ ] **Step 2:** `release.yml`: on tag `v*`, `windows-latest`, `tauri-apps/tauri-action` builds NSIS installer, uploads it and `latest.json` to the release.
- [ ] **Step 3:** README: what it does, screenshots, "Windows SmartScreen warning: app is unsigned until SignPath approval — click More info → Run anyway", what each fix changes and how Undo works, how to suggest list changes (`lists/process-lists.json` PR).
- [ ] **Step 4:** Tag `v0.1.0` on the user's GitHub repo (user creates the repo and pushes); verify release has installer + `latest.json`; install on a clean PC; v0.1.1 tag → app offers update.
- [ ] **Step 5:** Commit `chore: release pipeline`.
- [ ] **Step 6:** Apply to SignPath Foundation (user action; needs the public repo).
