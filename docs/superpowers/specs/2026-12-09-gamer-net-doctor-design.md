# Gamer Net Doctor — Design

Working name: "Gamer Net Doctor" (folder: Gamers Republic). Name is a placeholder, not decided.

## Intent and why

Speed-test tools tell a gamer *how* slow their connection is, never *why*, and never what to do.
Two moments this app is for:

1. **Slow download** — Steam/Epic download crawls. The user wants to know: is it my PC, my WiFi, my router, or my ISP/plan?
2. **Laggy competitive game** — ping is high, spiky, or the game rubber-bands. The user wants to know what is causing it.

The app runs a test, then a **deep scan** that lists every problem it finds, each marked either
**"We can fix this"** (one click fixes all of these) or **"You can fix this"** (plain-language advice).
It also has a **pre-game cleanup**: find apps eating CPU/RAM/network and stop them with one click.

Free, no income — so everything it depends on must be free (no paid APIs, servers, or services).

## Goals

- Normal speed test (download, upload, ping) that looks good.
- Gamer-relevant metrics: jitter, packet loss, **latency under load (bufferbloat)**, ping to real game regions.
- Deep scan that explains the cause in plain words and splits problems into auto-fixable vs. user advice.
- One "Fix all" button for the auto-fixable ones, with **Undo**.
- Pre-game resource scan + one-click stop of non-essential apps, with confirmation.
- Looks like a gaming app (user's explicit priority — chose Tauri over lighter native UI for this).
- Light on resources: nothing running when the window is closed; no background service.

## Non-goals

- No accounts, login, cloud, telemetry, ads.
- No own servers.
- No "registry tweak packs" (TCP auto-tuning hacks, Nagle toggles, etc.). They do little or nothing on modern Windows; including them would be selling snake oil.
- No VPN / traffic routing / "game booster" network tunnels.
- No driver installs or router logins (v1).
- Windows only (10 and 11).

## Anti-goals (failure even if it "works")

- Claiming to fix something it didn't. Every auto-fix must be real and its effect measurable by a re-test.
- Killing a system process or losing a user's unsaved work.
- Changing settings the user can't get back.
- Being a resource hog itself while a game runs.

## Constraints

- Rust backend, Tauri 2 frontend (user's choice).
- All dependencies free and open source; all external endpoints free.
- Must run without admin for scanning; fixes that need admin ask for elevation at fix time (UAC prompt), not at launch.

## Approaches considered

| | Tauri (Rust + web UI) | Pure Rust UI (egui/Slint) | Tray + popup |
|---|---|---|---|
| Look | Best, easy to make flashy | Plainer | Minimal |
| RAM while open | ~60–100 MB (WebView2) | ~15–30 MB | ~5–15 MB |
| Effort for polish | Lowest | Medium | Low, unimpressive |

**Picked: Tauri.** User wants it to look good and believes gamers expect that. Trade-off accepted: higher RAM while the window is open. Mitigation: closing the window exits the app (no tray resident in v1).

## How it works

### Architecture

- `src-tauri/` — Rust. Modules: `speedtest`, `latency`, `wifi`, `diagnose`, `fixes`, `cleanup`. Exposed to UI as Tauri commands; progress streamed with Tauri events.
- `ui/` — frontend (builder's call on framework; lean toward Svelte + Vite for small bundle).
- Elevated actions: app relaunches itself with `runas` and a `--apply-fixes <json>` argument; that elevated instance applies fixes, writes results, exits. Keeps the main UI unelevated.

### 1. Speed test (free)

- Use Cloudflare's public speed endpoints: `https://speed.cloudflare.com/__down?bytes=N` and `__up` (POST). Several parallel connections, ramping size, report Mbps.
- Ping/jitter: repeated small requests to the same host; jitter = mean absolute difference of consecutive samples.
- **Bufferbloat:** measure ping while download is saturating. Grade A–F by added latency (e.g. <30 ms A … >400 ms F).
- Packet loss: ICMP echo (Windows `IcmpSendEcho` via `windows` crate — works without admin) to gateway and to an internet host, ~100 pings.
- Risk to verify: Cloudflare's terms for these endpoints for third-party apps. Fallback: M-Lab NDT7 (free, open, built for this).

### 2. Game-region ping

- Steam publishes its relay network: `https://api.steampowered.com/ISteamApps/GetSDRConfig/v1/?appid=730`. Gives relay IPs per region (e.g. Mumbai, Singapore, Frankfurt).
- Ping a few relays per region, show a region table. User picks "my region" once; remembered.
- Risk to verify: whether relays answer ICMP. If not, use UDP to the listed port ranges or fall back to the region's Cloudflare/AWS endpoints.

### 3. Deep scan — checks

Each check returns: status (ok/warn/bad), plain explanation, and either an auto-fix or advice.
Where the problem sits is the key output: **PC → WiFi → Router → ISP**.

| Check | How (Windows API) | Result type |
|---|---|---|
| Connected via WiFi vs Ethernet | `GetAdaptersAddresses` | Advice: "Ethernet removes most lag" |
| Signal strength (RSSI/quality) | `WlanQueryInterface` (wlanapi) | Advice: move closer / router placement |
| Band 2.4 vs 5/6 GHz | `WlanQueryInterface` channel → band | Advice: switch to 5 GHz network if visible |
| Channel congestion | `WlanGetNetworkBssList` — count networks on same/overlapping channel | Advice: change router channel (how-to) |
| Link speed vs measured speed | adapter link speed vs speed test | Locates bottleneck: WiFi link vs ISP |
| Gateway ping/loss vs internet ping/loss | ICMP | Loss to gateway = WiFi/router; loss only beyond = ISP |
| Bufferbloat grade | speed test | Advice: enable SQM/QoS on router, or auto-fix via pausing background downloads |
| Background bandwidth hogs | per-process connections (see below) | Auto-fix: stop/pause app (with confirm) |
| Windows Update / Delivery Optimization downloading | service state + process | Auto-fix: pause updates (Windows' own pause, 1 week) |
| OneDrive/Dropbox/Google Drive syncing | process present + network use | Auto-fix: pause/close (confirm) |
| WiFi adapter power saving | adapter power management setting | Auto-fix: disable (admin) |
| Windows power plan on battery saver | `powercfg` / API | Auto-fix: switch to Balanced/High performance |
| Slow / failing DNS | time DNS lookups vs 1.1.1.1 / 8.8.8.8 | Auto-fix: set DNS to fastest (admin), Undo restores |
| Stale DNS cache | — | Auto-fix: flush (`DnsFlushResolverCache`) |
| Plan is the limit | measured ≈ stable max and link is much faster | Advice: "your PC gets your full plan; it's your ISP plan" |
| Old WiFi driver | driver date via SetupAPI | Advice: update from vendor (link) |

Per-process network use: Windows doesn't expose it cheaply. Builder's call between `GetPerTcpConnectionEStats` (admin, per connection) and ETW kernel network events (e.g. `ferrisetw`). Requirement: identify top 5 network-using processes over a ~5 s window.

### 4. Fixes and Undo

- Every auto-fix records the previous value to `%APPDATA%\<app>\undo.json` before changing it.
- "Undo all" restores everything recorded.
- After "Fix all", automatically re-run the relevant tests and show before/after. This is what proves the fix was real.
- Closing apps: never automatic — always listed with checkboxes, user confirms.

### 5. Pre-game cleanup

- `sysinfo` crate: top processes by CPU and RAM, plus network hogs from §3.
- **Never-touch list:** Windows system processes, security software, drivers' processes, the running game, anti-cheat (Vanguard, EAC, BattlEye), Discord voice (user likely wants it).
- **Suggested-to-close list:** known heavy non-essentials (updaters, cloud sync, browsers, launchers not in use). Unknown processes shown but unchecked by default.
- Closing: polite close first (`WM_CLOSE` to windows), force-kill only if the user clicks again. Prevents unsaved-work loss.

### 6. UI screens

1. **Home:** big "Test" button. Results: download, upload, ping, jitter, loss, bufferbloat grade, and a verdict line ("Good to game" / "Problems found").
2. **Deep scan:** list grouped by "We can fix" and "You can fix", each with one-line cause. "Fix all" button.
3. **Before/after** after fixing.
4. **Pre-game cleanup:** process list with checkboxes, "Free up resources".
5. **Game regions:** ping table.

Dark gaming aesthetic. Exact visual design left to the builder (frontend-design pass recommended).

### 7. Distribution

- **Source is public on GitHub (user's decision).** License: MIT (author's call).
- Tauri bundler → NSIS installer, published on GitHub Releases. Free.
- Auto-update: Tauri updater plugin reading the latest release's `latest.json` from GitHub Releases.
- Code signing: apply to SignPath Foundation (free for open source). Until approved, SmartScreen warns on first runs; README explains this.
- Process lists (never-touch, suggested-to-close, game/anti-cheat names) live as JSON in the repo. The app bundles a copy and refreshes from the repo's raw file URL at most once a day; on failure it uses the bundled copy. Fixing a bad entry needs no new release.
- CI: GitHub Actions (free for public repos) builds and attaches the installer on each tag.

## Decisions after review (author's calls, marked for the user to check)

- **Location permission (call):** On Windows 11 24H2+, WLAN signal/channel/nearby-network data needs Location access. First deep scan shows a one-screen explanation and opens `ms-settings:privacy-location`. If denied, WiFi checks show "needs Location access" instead of silently disappearing; all other checks still run.
- **Fix catalog rule (call):** A fix is offered only when a measured symptom points to it (e.g. DNS switch only if DNS lookups are measurably slow; adapter power-saving only if periodic ping spikes are seen). Flush DNS and power-plan are bundled silently with related fixes, not sold as standalone fixes.
- **Windows Update (call):** No undocumented registry pausing. If Windows Update / Delivery Optimization is downloading, it is shown under "You can fix" with a button opening `ms-settings:windowsupdate` where the user clicks Pause.
- **Honest before/after (call):** If a re-test shows no improvement, say so plainly: "Fixes applied, but your speed didn't change — the cause is likely <next suspect>."
- **Detecting games and launchers (call):** Read Steam (`libraryfolders.vdf` + `appmanifest_*.acf`) and Epic (`Manifests\*.item`) install folders. Any process whose exe lives in a game install folder, any fullscreen foreground app, and the never-touch list are never offered for closing. Launchers are suggested only when no game from them is running.
- **Admin for scanning (user's decision):** Quick Test never needs admin; Deep Scan asks UAC once to measure per-process bandwidth, and if declined it still lists which apps have active connections (without byte counts).

## Left to the builder

- Frontend framework and visual design.
- Per-process network measurement method (§3).
- Exact bufferbloat grade thresholds and speed-test parallelism.
- Fallbacks if Cloudflare or Steam relay ICMP don't work as assumed.
- Final app name.
