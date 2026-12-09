<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import SignalPath, { type Hop } from "$lib/SignalPath.svelte";
  import Trace from "$lib/Trace.svelte";
  import { app, goodToGame, type QuickResult, type RegionPing } from "$lib/state.svelte";

  type Progress = { phase: "ping" | "download" | "upload"; pct: number; live_mbps: number | null };
  let running = $state(false);
  let phase = $state<Progress["phase"] | null>(null);
  let pct = $state(0);
  let trace = $state<number[]>([]);
  let error = $state<string | null>(null);

  const phaseText = { ping: "Checking ping", download: "Testing download", upload: "Testing upload" };

  async function start() {
    running = true; error = null; trace = []; app.quick = null;
    const un = await listen<Progress>("quick-progress", (e) => {
      if (e.payload.phase !== phase) trace = [];
      phase = e.payload.phase; pct = e.payload.pct;
      if (e.payload.live_mbps != null) trace = [...trace, e.payload.live_mbps];
    });
    try {
      app.quick = await invoke<QuickResult>("quick_test");
      app.myRegion = (await invoke<RegionPing | null>("my_region_ping")) ?? app.myRegion;
    } catch (e) {
      error = String(e);
    } finally {
      un(); running = false; phase = null;
    }
  }

  let q = $derived(app.quick);
  let hops = $derived.by((): Hop[] => {
    if (running) return [
      { label: "Your PC", state: "testing" }, { label: "WiFi and router", state: "testing" },
      { label: "Internet", state: "testing" }, { label: "Game server", state: "idle", detail: app.myRegion?.name ?? "Pick a region" },
    ];
    if (!q) return [
      { label: "Your PC", state: "idle" }, { label: "WiFi and router", state: "idle" },
      { label: "Internet", state: "idle" }, { label: "Game server", state: "idle", detail: "Pick a region" },
    ];
    const gw = q.gateway_loss_pct;
    const r = app.myRegion;
    return [
      { label: "Your PC", state: "good" },
      gw == null
        ? { label: "WiFi and router", state: "unknown", detail: "Router doesn't answer ping" }
        : { label: "WiFi and router", state: gw > 1 ? "bad" : "good", detail: gw > 1 ? `${gw.toFixed(0)}% packets lost` : "OK" },
      { label: "Internet", state: q.loss_pct > 1 ? "bad" : q.idle_ping_ms >= 100 || q.jitter_ms >= 10 ? "warn" : "good" },
      r?.median_ms != null
        ? { label: "Game server", state: r.median_ms < 60 ? "good" : r.median_ms < 120 ? "warn" : "bad", detail: `${r.name} · ${r.median_ms.toFixed(0)} ms` }
        : { label: "Game server", state: "idle", detail: "Pick a region" },
    ];
  });

  const fmt = (n: number, d = 0) => n.toFixed(d);
</script>

<section class="home">
  <h1>
    {#if running}{phase ? phaseText[phase] : "Starting"}…
    {:else if error}{error}
    {:else if q}{goodToGame(q) ? "Ready to play" : "Your connection has problems"}
    {:else}Check your connection before you play{/if}
  </h1>
  {#if q && !running && !goodToGame(q)}
    <p class="muted">The deep scan finds out why and fixes what it can.</p>
  {:else if !q && !running}
    <p class="muted">Tests speed, ping, packet loss and lag under load. Takes about 25 seconds.</p>
  {/if}

  <div class="path"><SignalPath {hops} /></div>

  {#if running && (phase === "download" || phase === "upload")}
    <Trace samples={trace} label={`${phase === "download" ? "Download" : "Upload"} ${fmt(trace.at(-1) ?? 0)} Mbps · ${pct}%`} />
  {/if}

  {#if q}
    <dl class="readings">
      <div><dt>Download</dt><dd>{fmt(q.down_mbps)}<small>Mbps</small></dd></div>
      <div><dt>Upload</dt><dd>{fmt(q.up_mbps)}<small>Mbps</small></dd></div>
      <div><dt>Ping</dt><dd class:warn={q.idle_ping_ms >= 60}>{fmt(q.idle_ping_ms)}<small>ms</small></dd></div>
      <div><dt>Jitter</dt><dd class:warn={q.jitter_ms >= 10}>{fmt(q.jitter_ms, 1)}<small>ms</small></dd></div>
      <div><dt>Packet loss</dt><dd class:bad={q.loss_pct >= 1}>{fmt(q.loss_pct, 1)}<small>%</small></dd></div>
      <div><dt>Lag under load</dt><dd class:warn={q.grade === "C"} class:bad={q.grade === "D" || q.grade === "F"}>{q.grade}<small>+{fmt(q.loaded_ping_ms - q.idle_ping_ms)} ms</small></dd></div>
    </dl>
  {/if}

  <div class="actions">
    <button class="btn" onclick={start} disabled={running}>{q || error ? "Test again" : "Start test"}</button>
    {#if q && !running && !goodToGame(q)}<a class="btn ghost" href="/scan">Run deep scan</a>{/if}
  </div>
</section>

<style>
  .home { display: flex; flex-direction: column; gap: 1.75rem; }
  h1 { font-size: 2.6rem; max-width: 20ch; }
  h1 + p { margin-top: -1rem; }
  .path { padding: 1.5rem 0 0.5rem; }
  .readings { display: grid; grid-template-columns: repeat(6, 1fr); margin: 0; border-top: 1px solid var(--line); border-bottom: 1px solid var(--line); }
  .readings div { padding: 1rem 0.75rem 1rem 0; }
  .readings div + div { padding-left: 0.75rem; border-left: 1px solid var(--line); }
  dt { color: var(--muted); font-size: 0.9rem; }
  dd { margin: 0; font-family: var(--display); font-weight: 600; font-size: 2rem; font-variant-numeric: tabular-nums; }
  dd small { font-size: 0.85rem; color: var(--muted); margin-left: 0.25rem; font-weight: 500; }
  dd.warn { color: var(--warn); } dd.bad { color: var(--bad); }
  .actions { display: flex; gap: 0.75rem; }
  a.btn { text-decoration: none; }
  @media (max-width: 900px) { .readings { grid-template-columns: repeat(3, 1fr); } }
</style>
