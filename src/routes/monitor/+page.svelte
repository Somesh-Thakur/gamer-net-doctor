<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { onDestroy } from "svelte";
  import Spark from "$lib/Spark.svelte";
  import type { Access, History, MonitorEvent, Report, Sample, Series, Snapshot } from "$lib/state.svelte";

  let access = $state<Access | null>(null);
  let snap = $state<Snapshot | null>(null);
  let recReport = $state<Report | null>(null);
  let dismissed = $state<string | null>(null);
  let error = $state<string | null>(null);
  let note = $state<string | null>(null);
  let busy = $state(false);

  const unlisten: (() => void)[] = [];
  onDestroy(() => unlisten.forEach((u) => u()));

  async function init() {
    access = await invoke<Access>("monitor_access");
    if (access !== "Ready") return;
    snap = await invoke<Snapshot | null>("monitor_snapshot");
    unlisten.push(await listen<Snapshot>("monitor-tick", (e) => (snap = e.payload)));
    unlisten.push(await listen<Report>("monitor-recording", (e) => (recReport = e.payload)));
    unlisten.push(await listen<string>("monitor-error", (e) => (error = e.payload)));
  }
  init();

  async function setup() {
    busy = true; error = null;
    try { await invoke("monitor_setup"); access = "SignOutPending"; }
    catch (e) { error = String(e); } finally { busy = false; }
  }
  async function justThisTime() {
    error = null;
    try { await invoke("monitor_restart_admin"); } catch (e) { error = String(e); }
  }
  async function record() {
    error = null;
    try {
      const r = await invoke<Report | null>("monitor_record", { on: !snap?.recording });
      if (r) recReport = r;
      if (snap) snap.recording = !snap.recording;
    } catch (e) { error = String(e); }
  }
  async function exportSession() {
    error = null;
    try { note = await invoke<string>("monitor_export_session"); } catch (e) { error = String(e); }
  }
  const openFolder = (path: string) => invoke("monitor_open_folder", { path }).catch((e) => (error = String(e)));
  const pick = (pid: number) => invoke("monitor_pick", { pid });

  const fmt = (v: number | null | undefined, d = 0) => (v == null ? "—" : v.toFixed(d));
  const clock = (s: number) => `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
  function stats(h: Series) {
    const v = h.filter((x): x is number => x != null);
    return v.length ? { min: Math.min(...v), avg: v.reduce((a, b) => a + b, 0) / v.length, max: Math.max(...v) } : null;
  }

  type Tile = { label: string; unit: string; d: number; v: (s: Sample) => number | null; h: (h: History) => Series };
  const tiles: Tile[] = [
    { label: "CPU", unit: "%", d: 0, v: (s) => s.cpu_pct, h: (h) => h.cpu },
    { label: "CPU clock", unit: "GHz", d: 2, v: (s) => s.cpu_ghz, h: (h) => h.ghz },
    { label: "GPU", unit: "%", d: 0, v: (s) => s.gpu_pct, h: (h) => h.gpu },
    { label: "GPU clock", unit: "MHz", d: 0, v: (s) => s.gpu_mhz, h: (h) => h.gpu_mhz },
    { label: "GPU temperature", unit: "°C", d: 0, v: (s) => s.gpu_temp_c, h: (h) => h.gpu_temp },
    { label: "GPU power", unit: "% of max", d: 0, v: (s) => s.gpu_power_pct, h: (h) => h.gpu_power },
    { label: "GPU fan", unit: "RPM", d: 0, v: (s) => s.fan_rpm, h: (h) => h.fan },
    { label: "VRAM used", unit: "MB", d: 0, v: (s) => s.vram_used_mb, h: (h) => h.vram },
    { label: "RAM used", unit: "MB", d: 0, v: (s) => s.ram_used_mb, h: (h) => h.ram },
  ];

  let report = $derived(recReport ?? (snap?.report && snap.report.started !== dismissed ? snap.report : null));
  let pingHistory = $derived(snap ? [...snap.history.server, ...snap.history.gateway] : []);
  const FPS_HELP = "FPS counts the frames the game hands to Windows (the same thing PresentMon measures). 1% low and 0.1% low are the average FPS of the slowest 1% and 0.1% of frames in the last 10 seconds.";
</script>

<section>
  <div class="head">
    <h1>Game monitor</h1>
    {#if snap?.game}
      <button class="btn" class:rec={snap.recording} onclick={record}>{snap.recording ? "Stop recording" : "Record"}</button>
    {/if}
  </div>

  {#if error}<p class="err" role="alert">{error}</p>{/if}

  {#if access === "NeedsSetup"}
    <div class="card glass">
      <h2>One-time setup</h2>
      <p>Game monitor needs permission to read frame timings from Windows. Set it up once and it won't ask again.</p>
      <div class="row">
        <button class="btn" onclick={setup} disabled={busy}>{busy ? "Waiting for Windows…" : "Set up (recommended)"}</button>
        <button class="btn ghost" onclick={justThisTime}>Just this time</button>
      </div>
      <p class="muted small">Set up adds you to the Windows "Performance Log Users" group, which takes effect after you sign out and back in. Just this time restarts the app as admin.</p>
    </div>
  {:else if access === "SignOutPending"}
    <div class="card glass">
      <h2>Almost done</h2>
      <p>Sign out of Windows and back in to finish setup, then open Game monitor again.</p>
      <button class="btn ghost" onclick={justThisTime}>Use it now as admin instead</button>
    </div>
  {:else if access === "Ready" && !snap}
    <p class="muted">Starting the monitor…</p>
  {:else if snap?.error}
    <div class="card glass">
      <h2>Game monitor couldn't start</h2>
      <p>{snap.error}</p>
      <button class="btn ghost" onclick={justThisTime}>Run as admin this time</button>
    </div>
  {:else if snap}
    {#if report}
      <div class="card glass report">
        <div class="head">
          <h2>{report === recReport ? "Recording" : "Session"}: {report.game}</h2>
          <button class="btn ghost small" onclick={() => (report === recReport ? (recReport = null) : (dismissed = report.started))}>Close</button>
        </div>
        <p class="muted small">{report.started.replace(/ (\d\d)-(\d\d)$/, " $1:$2")} · Duration {clock(report.secs)}</p>
        <dl class="stats">
          <div><dt>Average FPS</dt><dd>{fmt(report.stats.fps)}</dd></div>
          <div><dt>1% low</dt><dd>{fmt(report.stats.low1)}</dd></div>
          <div><dt>0.1% low</dt><dd>{fmt(report.stats.low01)}</dd></div>
          <div><dt>Min / max</dt><dd>{fmt(report.stats.min_fps)} / {fmt(report.stats.max_fps)}</dd></div>
          <div><dt>Steady frames</dt><dd>{fmt(report.stats.stability_pct)}%</dd></div>
        </dl>
        {@render eventList(report.events, "No ping spikes or FPS drops.")}
        <div class="row">
          {#if report.folder}
            <button class="btn ghost small" onclick={() => openFolder(report.folder!)}>Open folder</button>
            <span class="muted small">Saved as CSV in {report.folder}</span>
          {:else if note}
            <button class="btn ghost small" onclick={() => openFolder(note!)}>Open folder</button>
            <span class="muted small">Saved as CSV in {note}</span>
          {:else}
            <button class="btn ghost small" onclick={exportSession}>Export CSV</button>
          {/if}
        </div>
      </div>
    {/if}

    {#if snap.game}
      <div class="top glass">
        <div class="fps" title={FPS_HELP}>
          <span class="big">{fmt(snap.live?.fps)}</span><span class="unit">FPS</span>
          <div class="lows">
            <span>1% low <b>{fmt(snap.live?.low1)}</b></span>
            <span>0.1% low <b>{fmt(snap.live?.low01)}</b></span>
          </div>
        </div>
        <div class="ft">
          <div class="ftlabel muted small">Frame time, last 10 s (ms)</div>
          <Spark series={[{ values: snap.frame_ms_10s, color: "var(--action-hi)" }]} label="Frame time graph" height={90} zero />
        </div>
        <label class="game small">
          <span class="muted">Game</span>
          <select onchange={(e) => pick(Number(e.currentTarget.value))}>
            {#each snap.presenting as [pid, name] (pid)}
              <option value={pid} selected={name === snap.game}>{name}</option>
            {/each}
            {#if !snap.presenting.some(([, n]) => n === snap?.game)}<option selected>{snap.game}</option>{/if}
          </select>
        </label>
      </div>
    {:else}
      <p class="muted">Start a game. Monitoring begins automatically.</p>
    {/if}

    <div class="tiles">
      {#each tiles as t (t.label)}
        {@const v = t.v(snap.sample)}
        {@const s = stats(t.h(snap.history))}
        <div class="tile glass" title={v == null ? "Your PC doesn't report this" : undefined}>
          <div class="muted small">{t.label}</div>
          <div class="val">{fmt(v, t.d)}<span class="unit">{v == null ? "" : t.unit}</span></div>
          <Spark series={[{ values: t.h(snap.history) }]} label="{t.label}, last 60 seconds" />
          <div class="mma muted">{s ? `min ${s.min.toFixed(t.d)} · avg ${s.avg.toFixed(t.d)} · max ${s.max.toFixed(t.d)}` : "—"}</div>
        </div>
      {/each}
      <div class="tile glass">
        <div class="muted small">CPU cores</div>
        <div class="cores" aria-label="Per-core CPU usage">
          {#each snap.sample.cores_pct as c, i (i)}<span style="height: {Math.max(4, c)}%" title="Core {i + 1}: {c.toFixed(0)}%"></span>{/each}
        </div>
        {#if snap.sample.vram_total_mb}<div class="mma muted">VRAM total {(snap.sample.vram_total_mb / 1024).toFixed(1)} GB</div>{/if}
      </div>
    </div>

    <div class="net glass">
      <div class="head">
        <h2>Connection</h2>
        <div class="legend small"><span class="srv">Game server {fmt(snap.server_ms)} ms</span><span class="gw">Router {fmt(snap.gateway_ms)} ms</span></div>
      </div>
      <Spark series={[{ values: snap.history.server, color: "var(--good)" }, { values: snap.history.gateway, color: "var(--action-hi)" }]} label="Ping to game server and router, last 60 seconds" height={70} zero />
      <div class="muted small">Jitter {fmt(snap.net.jitter_ms, 1)} ms · Packet loss {fmt(snap.net.loss_pct)}%{pingHistory.every((v) => v == null) ? " · waiting for replies" : ""}</div>
    </div>

    {#if snap.game}
      <div class="glass card">
        <h2>Spikes and drops</h2>
        {@render eventList([...snap.events].reverse(), "Nothing yet. Each ping spike and FPS drop shows here with what caused it.")}
      </div>
    {/if}
  {/if}
</section>

{#snippet eventList(events: MonitorEvent[], empty: string)}
  {#if events.length}
    <ul class="events">
      {#each events as e (e.t + e.kind)}
        <li>
          <span class="t muted">{clock(e.t)}</span>
          <span class="kind" class:drop={e.kind === "FpsDrop"}>{e.kind === "FpsDrop" ? "FPS drop" : "Ping spike"}</span>
          <span><b>{e.cause}</b>{#if e.evidence}<span class="muted"> · {e.evidence}</span>{/if}</span>
        </li>
      {/each}
    </ul>
  {:else}
    <p class="muted small">{empty}</p>
  {/if}
{/snippet}

<style>
  section { display: flex; flex-direction: column; gap: 1.1rem; }
  p { margin: 0; max-width: 62ch; }
  h2 { font-size: 1.15rem; }
  .head { display: flex; align-items: center; justify-content: space-between; gap: 1rem; }
  .row { display: flex; align-items: center; gap: 0.75rem; flex-wrap: wrap; }
  .small { font-size: 0.88rem; }
  .btn.small { padding: 0.35rem 0.9rem; font-size: 0.9rem; }
  .btn.rec { background: var(--bad); }
  .err { color: var(--bad); }
  .card { padding: 1.1rem 1.25rem; display: flex; flex-direction: column; gap: 0.75rem; }
  .report { border-color: var(--action); }
  .stats { display: grid; grid-template-columns: repeat(auto-fit, minmax(120px, 1fr)); gap: 0.75rem; margin: 0; }
  .stats dt { color: var(--muted); font-size: 0.85rem; }
  .stats dd { margin: 0; font-family: var(--display); font-weight: 600; font-size: 1.5rem; font-variant-numeric: tabular-nums; }

  .top { display: grid; grid-template-columns: auto 1fr; grid-template-rows: auto auto; gap: 0.5rem 1.5rem; padding: 1rem 1.25rem; align-items: center; }
  .fps { grid-row: span 2; }
  .big { font-family: var(--display); font-weight: 600; font-size: 3.6rem; line-height: 1; font-variant-numeric: tabular-nums; }
  .unit { color: var(--muted); font-size: 0.9rem; margin-left: 0.3rem; }
  .lows { display: flex; flex-direction: column; color: var(--muted); font-size: 0.9rem; margin-top: 0.35rem; }
  .lows b { color: var(--text); font-family: var(--display); font-variant-numeric: tabular-nums; }
  .ftlabel { margin-bottom: 0.2rem; }
  .game { display: flex; align-items: center; gap: 0.5rem; justify-self: end; }
  select { background: var(--base); color: var(--text); border: 1px solid var(--line); border-radius: 8px; padding: 0.3rem 0.5rem; font: inherit; }

  .tiles { display: grid; grid-template-columns: repeat(auto-fill, minmax(190px, 1fr)); gap: 0.75rem; }
  .tile { padding: 0.75rem 0.9rem; display: flex; flex-direction: column; gap: 0.3rem; }
  .val { font-family: var(--display); font-weight: 600; font-size: 1.6rem; font-variant-numeric: tabular-nums; }
  .mma { font-size: 0.78rem; font-variant-numeric: tabular-nums; }
  .cores { display: flex; align-items: flex-end; gap: 3px; height: 64px; }
  .cores span { flex: 1; background: var(--good); border-radius: 2px 2px 0 0; opacity: 0.85; }

  .net { padding: 1rem 1.25rem; display: flex; flex-direction: column; gap: 0.5rem; }
  .legend { display: flex; gap: 1rem; }
  .legend span::before { content: ""; display: inline-block; width: 10px; height: 3px; border-radius: 2px; margin-right: 0.4rem; vertical-align: middle; }
  .srv::before { background: var(--good); } .gw::before { background: var(--action-hi); }

  .events { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 0.4rem; }
  .events li { display: grid; grid-template-columns: 3.2rem 6.5rem 1fr; gap: 0.5rem; align-items: baseline; }
  .t { font-variant-numeric: tabular-nums; }
  .kind { color: var(--warn); font-size: 0.85rem; }
  .kind.drop { color: var(--bad); }
  @media (max-width: 760px) { .top { grid-template-columns: 1fr; } .fps { grid-row: auto; } .game { justify-self: start; } }
</style>
