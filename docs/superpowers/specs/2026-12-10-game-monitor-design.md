# Game monitor: design

## Intent

A new **Game monitor** section that watches the PC and the connection while you play, at the level of detail pros expect from MSI Afterburner's monitoring. For every stutter it says what most likely caused it: an app on the PC, the WiFi or router, the internet provider, or the PC itself (GPU or CPU maxed out, VRAM full).

**Why:** a gamer's lag is either the network or the PC. Today the app only checks the network. Putting FPS and hardware load next to ping lets it answer "was that stutter my internet or my PC?", which no free tool does in one place. It must stay as easy as the rest of the app: no setup screens full of options and no extra programs.

**Who:** gamers, plus people who benchmark and want trustworthy FPS, 1% low and 0.1% low numbers and raw data to export.

## Goals

- Live view of FPS, frame time, 1% low and 0.1% low for the game being played.
- Live graphs with min, average and max for:
  - CPU: total and per-core usage, and effective clock in GHz.
  - GPU: usage, clock, temperature, power, fan and VRAM used against total.
  - RAM used.
- Live ping to the router (the default gateway) and to the game server region, with jitter and packet loss.
- Every ping spike and FPS drop listed with a plain-English cause, or "couldn't tell".
- A **Record** button for benchmark runs. On stop it shows a summary (average FPS, 1% low, 0.1% low, min, max and frame-time stability) and saves CSV files.
- When the game closes, a session report: the same summary plus the list of spikes, drops and causes.

## Non-goals (v1)

- No CPU temperature: it needs a kernel driver.
- No in-game overlay. The monitor lives inside the app window.
- No overclocking, fan control or tuning. Afterburner does that; we only measure.
- No history across sessions inside the app. The CSV export is the history.
- No comparing runs side by side.
- No auto-clipping or recording video.

## Anti-goals (a failure even if it "works")

- **Showing a number that isn't measured.** If a value can't be read on this PC, show "—". Never estimate, interpolate across gaps, or fill from typical values.
- **Injecting anything into a game process, or loading a kernel driver.** Both risk anti-cheat trouble and Defender warnings.
- **The monitor itself costing noticeable performance.** Budget: under 1% CPU and under 80 MB RAM for the backend while monitoring. The UI redraws at most 4 times a second.
- **FPS that disagrees with PresentMon,** Intel's open-source frame-time tool that benchmark reviewers rely on (see Accuracy).

## Constraints

- Windows 10 and 11, 64-bit. Tauri 2 with SvelteKit, matching the existing app.
- Everything is read from Windows itself, with no vendor SDKs and no extra programs shipped:
  - **Frames:** ETW events (Event Tracing for Windows). The app already uses ETW through `ferrisetw` in `netusage.rs`.
  - **Most other metrics:** Windows performance counters (PDH), the same source Task Manager uses.
  - **GPU temperature, power, fan and clocks:** the graphics-kernel adapter query `D3DKMTQueryAdapterInfo`, with perf-data types for the adapter and its nodes. This is what Task Manager uses, and it works on NVIDIA, AMD and Intel with a WDDM 2.4+ driver.
- ETW sessions need either admin rights or membership in the Windows **Performance Log Users** group (built-in group SID S-1-5-32-559). The app must not show a UAC prompt every time monitoring starts.
- Look and feel follow the existing glass UI: `src/app.css` tokens, the floating dock, the existing `Trace.svelte` graph style.

## Approaches considered

1. **All in our own Rust code (chosen).** ETW for frames, PDH counters, D3DKMT for GPU sensors. Light, nothing extra ships, and it reads the same events PresentMon reads. Its cost: we own the frame maths, so it must be validated against PresentMon.
2. **Bundle PresentMon for FPS, our code for the rest.** FPS parity is proven, but it means a second program running next to the game, parsing its output, and more weight. Rejected.
3. **LibreHardwareMonitor library.** It has the most sensors, but needs .NET and the WinRing0 kernel driver that Defender flags as vulnerable. Rejected.

The user chose 1 on the condition that FPS is real and checked against PresentMon, and that anything unavailable shows "—".

## Decided parts of the how

### Access to ETW without a UAC prompt each time

- **First time** the user opens Game monitor without access, show one card: "Game monitor needs permission to read frame timings from Windows. This is a one-time setup." It has two buttons:
  - **Set up (recommended):** uses the existing elevated helper (`elevate.rs`, new mode `--join-perf-log-users`) to add the current user to Performance Log Users. Then it tells them it takes effect after they sign out and back in.
  - **Just this time:** restarts the app elevated, with a flag that opens straight to Game monitor.
- **Checking for access:** the process is elevated, or its token is in S-1-5-32-559. Use `CheckTokenMembership`.
- **No streaming between processes.** With access, the normal app process runs the ETW sessions itself.

### When monitoring runs (user's decision)

- Automatically, the whole time the app is open, including minimised, once ETW access exists. No Start button.
- One long-lived backend service starts with the app. It idles cheaply (sensors and pings every second, ETW sessions open) until a game presents frames, then a session starts.
- The performance budget (under 1% CPU, under 80 MB RAM) applies the whole time the app is open.
- The session report is waiting on the Monitor page when the user returns.
- The user must leave the app open while playing; there is no tray icon in v1.

### What counts as "the game"

- Auto-pick the process that is presenting frames and lives in a known game folder (`games::game_dirs()`), or failing that, the process presenting the most frames.
- A small picker lets the user switch to another presenting process.
- A session starts when the chosen process starts presenting frames and ends 5 s after it exits.

### Frame data

- FPS is application-presented FPS: one frame per Present call by the game process, the same thing PresentMon calls `MsBetweenPresents`.
- The builder must cover:
  - DirectX 9 to 12 through DXGI and D3D9.
  - Games that present without DXGI (Vulkan and OpenGL), via graphics-kernel (DxgKrnl) present events.
- Frame generation (such as DLSS Frame Generation) is out of scope. The UI tooltip says FPS counts frames the game presents.
- **Definitions (shown in a tooltip):**
  - **FPS:** 1000 ÷ the average frame time over the window.
  - **1% low and 0.1% low:** the average FPS of the slowest 1% and 0.1% of frames in the window. The live view uses a rolling 10 s window; summaries use the whole run.
  - **Frame-time stability:** the share of frames within ±20% of the median frame time.
- **A drop** is a 1 s window whose FPS is below 70% of the session's median FPS.

### Sensors

- Sampled once per second.
- **CPU:**
  - Usage: total and per core.
  - Effective clock: `% Processor Performance` × base clock, the way Task Manager does it. `sysinfo` reports the base clock on Windows, so it must not be used for GHz.
- **GPU:**
  - Usage: the busiest engine type (3D, compute, copy and so on) from `GPU Engine` counters, for the chosen game's GPU.
  - VRAM used: `GPU Adapter Memory` counters. VRAM total: the adapter description.
  - Temperature, power, fan and clocks: D3DKMT adapter and node perf data. *(Builder-check call)* Windows reports power as a share of the card's maximum, not watts, so the tile and CSV show **power as % of max**, never watts. Fan shows RPM where the driver reports it, otherwise "—".
  - On laptops with two GPUs, show the GPU the game renders on.
- **RAM:** used and total.
- Any value a counter or query can't give shows "—" for the whole session. It is never guessed.

### Network

- Every second, one ICMP ping to the default gateway (`icmp::default_gateway()`) and one to the game server, using `icmp::ping`:
  - **Game server:** the region set in Regions, or 1.1.1.1 if none is set.
- Jitter and packet loss are computed over a rolling 30 s window.
- Per-process network bytes come from the existing Kernel-Network ETW provider (`netusage.rs`), running continuously while monitoring and summed per second.
- **A ping spike** is a server ping ≥ 30 ms above the session's median server ping, the same rule the speed test uses.

### Cause rules (first match wins)

| Event | Check | Verdict |
|---|---|---|
| Ping spike | The gateway ping also spiked (≥ 30 ms above its median), or the gateway ping was lost | "Your WiFi or router" |
| Ping spike | Another process moved more than 1 MB in that second | "<app> was using your internet" |
| Ping spike | Otherwise | "Your internet provider or the game server" |
| FPS drop | GPU usage ≥ 97% | "Your GPU was maxed out" |
| FPS drop | VRAM used ≥ 95% of total | "Your graphics memory was full" |
| FPS drop | Another process used ≥ 15% of total CPU | "<app> was using your CPU" |
| FPS drop | Any CPU core ≥ 95% | "Your CPU was maxed out" |
| FPS drop | Otherwise | "Couldn't tell" |

Each verdict shows its evidence, for example "GPU 99%, game at 41 FPS (usual 92)", so pros can judge it themselves.

### UI

- **Navigation:** a new dock item, Monitor, and a new route `src/routes/monitor`.
- **Top:**
  - A large live FPS number with the 1% and 0.1% lows.
  - A frame-time graph of the last 10 s, with spikes visible.
  - The Record button.
- **Middle:** a grid of metric tiles. Each has a big current value, a 60 s sparkline in the `Trace.svelte` style, min/avg/max, and "—" when unavailable.
- **Network panel:** two ping lines (router and server) on one graph, with jitter and loss.
- **Events list:** spikes and drops, newest first, each with time, cause and evidence.
- **After a session or recording:** the report shows in place, with Export CSV buttons.

### Export (CSV)

- **`frames.csv`:** one row per frame, with seconds since start and frame time in ms. Same idea as PresentMon's per-frame output, so pros can load it into the tools they already use.
- **`sensors.csv`:** one row per second, one column per metric, empty where unavailable.
- **`events.csv`:** one row per spike or drop: time, kind, cause, evidence.
- *(Builder-check calls)*
  - **Where files go:** Record saves straight to `Documents\Gamer Net Doctor\<game> <date time>\` with no dialog, then shows an Open folder button. The session report's Export button saves the same way.
  - **When Record works:** it needs a detected game, and it stops by itself when the game exits.
  - **Frame storage:** every frame time of the session is kept, at 4 bytes each, in memory. That's about 17 MB for 4 hours at 300 FPS, inside the budget. So session reports have an exact 0.1% low and a full `frames.csv`.

### Accuracy (release gate)

- During development, run Game monitor and PresentMon side by side on the same game sessions:
  - at least one DX11 game, one DX12 game and one Vulkan game;
  - the user's games: **Resident Evil 2** (run it once in DX11 and once in DX12), **Valorant** (DX11) and **R.E.P.O.** (DX11). For Vulkan, the user installs a free Vulkan game before the gate: **Counter-Strike 2** with the `-vulkan` launch option, or **Dota 2** set to Vulkan;
  - the user plays each run while both tools record;
  - each 60 s or longer, with a stable and an unstable scene.
- *(Builder-check call)* Align the two frame series by timestamp and compare only the frames both tools captured. Then compute FPS, 1% low and 0.1% low from both series with our formulas. The release ships only when our numbers are within 1% of PresentMon's on every run.
- PresentMon is a development tool only and is never shipped.
- The frame maths (FPS, lows, stability, drop and spike detection, cause rules) gets unit tests with fixed frame-time and sample fixtures.

## Early risk to test first

- `netusage.rs` says the Kernel-Network provider needs admin. Check early whether Performance Log Users membership is enough for both the Kernel-Network and the present-event providers. If it isn't, the setup card's recommendation changes.

## Left to the builder

- Exact ETW providers, event IDs and fields for the present paths, and how to match present events to processes and swap chains.
- Ring-buffer sizes, threading, and how samples reach the UI (Tauri events or polling).
- The PDH counter paths and instance matching for "the game's GPU".
- Visual details of tiles and graphs within the existing design system.
- How the picker lists presenting processes.
- Whether the restart-as-admin path reuses existing elevation code or `ShellExecute` with `runas` directly.
