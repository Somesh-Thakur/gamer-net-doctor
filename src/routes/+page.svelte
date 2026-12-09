<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import SignalPath, { type Hop } from "$lib/SignalPath.svelte";
  import Trace from "$lib/Trace.svelte";
  import { app, goodToGame, type QuickResult, type RegionPing } from "$lib/state.svelte";

  type Phase = "ping" | "download" | "upload";
  type Progress = { phase: Phase; pct: number; live_mbps: number | null; ping_ms: number | null };
  let running = $state(false);
  let phase = $state<Phase | null>(null);
  let error = $state<string | null>(null);
  // Kept across tests so the last download trace stays on screen.
  let down = $state<number[]>([]);
  let downSpikes = $state<boolean[]>([]);
  let up = $state<number[]>([]);
  let idlePings: number[] = [];

  // A lag spike = ping under load at least 30 ms above idle (where grade B turns into C).
  const SPIKE_MS = 30;
  const median = (a: number[]) => { const s = [...a].sort((x, y) => x - y); return s.length ? s[Math.floor(s.length / 2)] : 0; };

  async function start() {
    running = true; error = null; down = []; downSpikes = []; up = []; idlePings = []; app.quick = null;
    const un = await listen<Progress>("quick-progress", ({ payload: p }) => {
      phase = p.phase;
      if (p.phase === "ping" && p.ping_ms != null) idlePings.push(p.ping_ms);
      if (p.phase === "download" && p.live_mbps != null) {
        down = [...down, p.live_mbps];
        downSpikes = [...downSpikes, p.ping_ms != null && idlePings.length > 0 && p.ping_ms - median(idlePings) >= SPIKE_MS];
      }
      if (p.phase === "upload" && p.live_mbps != null) up = [...up, p.live_mbps];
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
  let showingUp = $derived(running && phase === "upload");
  let samples = $derived(showingUp ? up : down);
  let big = $derived(running ? (samples.at(-1) ?? 0) : (q?.down_mbps ?? null));
  let bigLabel = $derived(
    running ? (phase === "ping" ? "Checking ping" : phase === "upload" ? "Upload, live" : "Download, live") : q ? "Download" : "Speed",
  );
  let spikeCount = $derived(downSpikes.filter(Boolean).length);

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
        ? { label: "Game server", state: r.median_ms < 60 ? "good" : r.median_ms < 120 ? "warn" : "bad", detail: `${r.name}, ${r.median_ms.toFixed(0)} ms` }
        : { label: "Game server", state: "idle", detail: "Pick a region" },
    ];
  });

  const fmt = (n: number, d = 0) => n.toFixed(d);
  const steps: { id: Phase; label: string }[] = [
    { id: "ping", label: "Ping and packet loss" }, { id: "download", label: "Download" }, { id: "upload", label: "Upload" },
  ];
  const order = { ping: 0, download: 1, upload: 2 };
</script>

<section class="home">
  <div class="head">
    <div>
    <h1>
      {#if running}Testing your connection…
      {:else if error}{error}
      {:else if q}{goodToGame(q) ? "Ready to play" : "Your connection has problems"}
      {:else}Check your connection before you play{/if}
    </h1>
    {#if q && !running && !goodToGame(q)}
      <p class="muted">The deep scan finds out why and fixes what it can.</p>
    {:else if !q && !running}
      <p class="muted">Speed, ping, packet loss and lag under load. Takes about 25 seconds.</p>
    {/if}
    </div>
    <div class="actions">
      {#if q && !running && !goodToGame(q)}<a class="btn ghost" href="/scan">Run deep scan</a>{/if}
      <button class="btn" onclick={start} disabled={running}>{running ? "Testing…" : q || error ? "Test again" : "Start test"}</button>
    </div>
  </div>

  <div class="hero glass">
    <div class="live">
      <span class="k">{bigLabel}</span>
      {#if big != null && !(running && phase === "ping")}
        <div class="num" class:dim={running && samples.length === 0}>{fmt(big)}<small>Mbps</small></div>
      {:else if running}
        <div class="num dim">…</div>
      {:else}
        <div class="num dim">0<small>Mbps</small></div>
      {/if}
      <Trace {samples} spikes={showingUp ? [] : downSpikes} label={`${bigLabel} ${big != null ? fmt(big) : ""} Mbps`} />
      <p class="cap">
        {#if samples.length < 2 && !running}Press Start test to see your speed live.
        {:else if spikeCount > 0}Amber ticks mark {spikeCount === 1 ? "a moment" : "moments"} where your ping jumped {SPIKE_MS}+ ms while downloading: that's the lag you feel in game.
        {:else if !running && q}No lag spikes while downloading. Your connection stays steady under load.
        {:else}The green line is your speed. Amber ticks will mark any lag spikes.{/if}
      </p>
    </div>

    <div class="side">
      {#if running}
        <ol class="steps">
          {#each steps as s}
            <li class:now={phase === s.id} class:done={phase != null && order[phase] > order[s.id]}>{s.label}</li>
          {/each}
        </ol>
      {:else}
        <dl>
          <div><dt>Upload</dt><dd>{q ? fmt(q.up_mbps) : "--"}<small>Mbps</small></dd></div>
          <div><dt>Ping</dt><dd class:warn={q && q.idle_ping_ms >= 60}>{q ? fmt(q.idle_ping_ms) : "--"}<small>ms</small></dd></div>
          <div><dt>Jitter</dt><dd class:warn={q && q.jitter_ms >= 10}>{q ? fmt(q.jitter_ms, 1) : "--"}<small>ms</small></dd></div>
          <div><dt>Packet loss</dt><dd class:bad={q && q.loss_pct >= 1}>{q ? fmt(q.loss_pct, 1) : "--"}<small>%</small></dd></div>
          <div>
            <dt>Lag under load</dt>
            <dd class:good={q && (q.grade === "A" || q.grade === "B")} class:warn={q?.grade === "C"} class:bad={q?.grade === "D" || q?.grade === "F"}>
              {q ? q.grade : "--"}{#if q}<small>+{fmt(q.loaded_ping_ms - q.idle_ping_ms)} ms</small>{/if}
            </dd>
          </div>
        </dl>
      {/if}
    </div>
  </div>

  <div class="path glass"><SignalPath {hops} /></div>
</section>

<style>
  .home { display: flex; flex-direction: column; gap: 1.25rem; animation: rise 420ms cubic-bezier(0.2, 0.8, 0.2, 1) both; }
  .head { display: flex; align-items: flex-end; justify-content: space-between; gap: 1.5rem; }
  .head h1 { max-width: 30ch; }
  .head p { margin: 0.4rem 0 0; }
  .hero { display: grid; grid-template-columns: minmax(0, 1fr) 220px; overflow: hidden; }
  .live { padding: 1.2rem 1.6rem 1.1rem; }
  .k { color: var(--muted); font-size: 0.9rem; }
  .num {
    font-family: var(--display); font-weight: 600; font-size: clamp(4rem, 9vw, 6.2rem); line-height: 1;
    font-variant-numeric: tabular-nums; letter-spacing: -0.03em; margin: 0.15rem 0 0.6rem;
  }
  .num small { font-size: 1.15rem; color: var(--muted); font-weight: 500; letter-spacing: 0; margin-left: 0.5rem; }
  .num.dim { color: var(--muted); opacity: 0.5; }
  .cap { color: var(--muted); font-size: 0.9rem; margin: 0.7rem 0 0; max-width: 60ch; }

  .side { border-left: 1px solid var(--line); background: rgb(255 255 255 / 0.02); padding: 1.2rem 1.3rem; }
  dl { margin: 0; display: flex; flex-direction: column; gap: 0.7rem; }
  dt { color: var(--muted); font-size: 0.82rem; }
  dd { margin: 0; font-family: var(--display); font-weight: 600; font-size: 1.55rem; line-height: 1.15; font-variant-numeric: tabular-nums; }
  dd small { font-size: 0.8rem; color: var(--muted); margin-left: 0.3rem; font-weight: 500; }
  dd.good { color: var(--good); } dd.warn { color: var(--warn); } dd.bad { color: var(--bad); }

  .steps { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 1.1rem; }
  .steps li { position: relative; padding-left: 1.4rem; color: var(--muted); }
  .steps li::before { content: ""; position: absolute; left: 0; top: 0.42rem; width: 9px; height: 9px; border-radius: 50%; border: 2px solid var(--line); }
  .steps li.now { color: var(--text); }
  .steps li.now::before { border-color: var(--action); background: var(--action); animation: beat 1s ease-in-out infinite; }
  .steps li.done::before { border-color: var(--good); background: var(--good); }

  .path { padding: 1rem 1.4rem; }
  .actions { display: flex; gap: 0.75rem; flex-shrink: 0; }
  a.btn { text-decoration: none; }

  @keyframes rise { from { opacity: 0; transform: translateY(8px); } }
  @keyframes beat { 50% { box-shadow: 0 0 0 5px rgb(124 92 255 / 0.25); } }
  @media (max-width: 860px) { .hero { grid-template-columns: 1fr; } .side { border-left: 0; border-top: 1px solid var(--line); } }
</style>
