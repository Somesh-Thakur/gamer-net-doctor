<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { openUrl } from "@tauri-apps/plugin-opener";
  import SignalPath, { type Hop, type HopState } from "$lib/SignalPath.svelte";
  import { app, fixOf, type ApplyReport, type DeepScanResult, type Finding, type QuickResult, type Where } from "$lib/state.svelte";

  type Phase = "idle" | "scanning" | "results" | "fixing" | "after";
  let phase = $state<Phase>("idle");
  let step = $state<"apps" | "pc" | "speed" | null>(null);
  let speedPct = $state(0);
  let result = $state<DeepScanResult | null>(null);
  let picked = $state<Record<string, boolean>>({});
  let report = $state<ApplyReport | null>(null);
  let after = $state<QuickResult | null>(null);
  let error = $state<string | null>(null);
  let undoMsg = $state<string | null>(null);
  // Undo stays reachable whenever changes are recorded, even after a restart or a failed re-test.
  let canUndo = $state(false);
  const refreshUndo = async () => { canUndo = await invoke<boolean>("can_undo").catch(() => false); };
  refreshUndo();

  const steps = [
    { id: "apps", label: "Checking which apps use your internet", note: "Windows asks for permission so we can measure each app" },
    { id: "pc", label: "Checking WiFi, DNS and Windows settings" },
    { id: "speed", label: "Testing speed, ping and lag under load" },
  ] as const;

  async function scan() {
    phase = "scanning"; error = null; report = null; after = null; undoMsg = null;
    const un1 = await listen<typeof step>("scan-step", (e) => (step = e.payload));
    const un2 = await listen<{ pct: number; phase: string }>("quick-progress", (e) => {
      const base = { ping: 0, download: 20, upload: 70 }[e.payload.phase] ?? 0;
      const span = { ping: 20, download: 50, upload: 30 }[e.payload.phase] ?? 0;
      speedPct = Math.round(base + (span * e.payload.pct) / 100);
    });
    try {
      result = await invoke<DeepScanResult>("deep_scan");
      app.quick = result.quick;
      picked = Object.fromEntries(result.findings.filter((f) => f.action.kind === "Fix").map((f) => [f.id, f.preselect]));
      phase = "results";
    } catch (e) {
      error = String(e); phase = "idle";
    } finally { un1(); un2(); step = null; speedPct = 0; }
  }

  let fixable = $derived((result?.findings ?? []).filter((f) => f.action.kind === "Fix"));
  let advice = $derived((result?.findings ?? []).filter((f) => f.action.kind === "Advice"));
  let problems = $derived((result?.findings ?? []).filter((f) => f.severity !== "Info"));
  let chosen = $derived(fixable.filter((f) => picked[f.id]));

  async function fixAll() {
    phase = "fixing"; error = null; report = null;
    try {
      report = await invoke<ApplyReport>("fix_all", { fixes: chosen.map((f) => fixOf(f.action)) });
      after = await invoke<QuickResult>("quick_test");
      app.quick = after;
      phase = "after";
    } catch (e) {
      const msg = String(e) === "cancelled, nothing changed" ? "You said no to the Windows permission prompt, so nothing was changed." : String(e);
      error = report ? `Fixes applied, but the speed test afterwards failed: ${msg}. If your connection got worse, use Undo below.` : msg;
      phase = "results";
    }
    await refreshUndo();
  }

  async function undo() {
    try {
      const r = await invoke<ApplyReport>("undo_all");
      undoMsg = r.failed.length ? `Couldn't undo: ${r.failed.map((f) => f[1]).join("; ")}` : r.applied.length ? r.applied.join(". ") + "." : "Nothing to undo.";
    } catch (e) {
      undoMsg = String(e) === "cancelled, nothing changed" ? "You said no to the Windows permission prompt, so nothing was undone." : String(e);
    }
    await refreshUndo();
  }

  const rank: Record<string, number> = { Bad: 3, Warn: 2, Info: 0 };
  function hopState(where: Where): HopState {
    if (!result) return phase === "scanning" ? "testing" : "idle";
    const worst = Math.max(0, ...result.findings.filter((f) => f.location === where).map((f) => rank[f.severity]));
    return worst === 3 ? "bad" : worst === 2 ? "warn" : "good";
  }
  let hops = $derived<Hop[]>([
    { label: "Your PC", state: hopState("Pc") },
    { label: "WiFi", state: hopState("Wifi") },
    { label: "Router", state: hopState("Router") },
    { label: "Internet provider", state: hopState("Isp") },
  ]);

  // Before/after: improved if any key metric moved ≥10% the right way.
  type Row = { label: string; unit: string; before: number; after: number; higherIsBetter: boolean };
  let rows = $derived.by((): Row[] => {
    if (!result || !after) return [];
    const b = result.quick, a = after;
    return [
      { label: "Download", unit: "Mbps", before: b.down_mbps, after: a.down_mbps, higherIsBetter: true },
      { label: "Upload", unit: "Mbps", before: b.up_mbps, after: a.up_mbps, higherIsBetter: true },
      { label: "Ping", unit: "ms", before: b.idle_ping_ms, after: a.idle_ping_ms, higherIsBetter: false },
      { label: "Jitter", unit: "ms", before: b.jitter_ms, after: a.jitter_ms, higherIsBetter: false },
      { label: "Lag under load", unit: "ms", before: b.loaded_ping_ms - b.idle_ping_ms, after: a.loaded_ping_ms - a.idle_ping_ms, higherIsBetter: false },
    ];
  });
  const better = (r: Row) => (r.higherIsBetter ? r.after >= r.before * 1.1 : r.after <= r.before * 0.9 && r.before - r.after >= 2);
  let improved = $derived(rows.some(better));
  let nextSuspect = $derived(advice.find((f) => f.severity !== "Info")?.title);
</script>

<section>
  {#if phase === "idle"}
    <h1>Find out why your connection is slow or laggy</h1>
    <p class="muted">Takes about a minute. We look at your PC, WiFi, router and provider, then list what we can fix for you and what you can fix yourself.</p>
    {#if error}<p class="err" role="alert">{error}</p>{/if}
    <div><button class="btn" onclick={scan}>Start deep scan</button></div>
    <div class="glass pathbox"><SignalPath {hops} /></div>
    <ul class="checks">
      {#each steps as s}<li class="glass">{s.label}</li>{/each}
    </ul>

  {:else if phase === "scanning"}
    <h1>Scanning…</h1>
    <div class="glass pathbox"><SignalPath {hops} /></div>
    <ol class="steps">
      {#each steps as s, i}
        {@const at = steps.findIndex((x) => x.id === step)}
        <li class:done={at > i} class:now={at === i}>
          <span>{s.label}{s.id === "speed" && at === i ? ` · ${speedPct}%` : ""}</span>
          {#if "note" in s && at === i}<small class="muted">{s.note}</small>{/if}
        </li>
      {/each}
    </ol>

  {:else if result && (phase === "results" || phase === "fixing")}
    <h1>{problems.length === 0 ? "No problems found" : problems.length === 1 ? "Found 1 problem" : `Found ${problems.length} problems`}</h1>
    <SignalPath {hops} />
    {#if !result.net_bytes_known}<p class="muted">We couldn't measure how much data each app uses because Windows permission was declined.</p>{/if}
    {#if error}<p class="err" role="alert">{error}</p>{/if}

    {#if fixable.length}
      <h2>We can fix this</h2>
      <ul class="findings">
        {#each fixable as f (f.id)}
          <li class={f.severity}>
            <input type="checkbox" id={"f-" + f.id} bind:checked={picked[f.id]} disabled={phase === "fixing"} />
            <label for={"f-" + f.id}><strong>{f.title}</strong><span class="muted">{f.explain}</span></label>
          </li>
        {/each}
      </ul>
      <div><button class="btn" onclick={fixAll} disabled={phase === "fixing" || chosen.length === 0}>
        {phase === "fixing" ? "Fixing, then testing again…" : `Fix ${chosen.length} ${chosen.length === 1 ? "problem" : "problems"}`}
      </button></div>
    {/if}

    {#if advice.length}
      <h2>You can fix this</h2>
      <ul class="findings">
        {#each advice as f (f.id)}
          <li class={f.severity}>
            <div>
              <strong>{f.title}</strong><span class="muted">{f.explain}</span>
              {#if f.action.kind === "Advice"}
                <ol class="how">{#each f.action.steps as s}<li>{s}</li>{/each}</ol>
                {#if f.action.open}<button class="btn ghost small" onclick={() => f.action.kind === "Advice" && f.action.open && openUrl(f.action.open)}>Open settings</button>{/if}
              {/if}
            </div>
          </li>
        {/each}
      </ul>
    {/if}
    <div><button class="btn ghost" onclick={scan} disabled={phase === "fixing"}>Scan again</button></div>

  {:else if phase === "after" && result && after}
    <h1>{improved ? "Your connection got better" : "Fixes applied, but your speed didn't change"}</h1>
    {#if !improved && nextSuspect}<p class="muted">The main remaining cause is one only you can fix: {nextSuspect.toLowerCase()}. See the steps from your scan.</p>{/if}
    {#if report}
      <ul class="report">
        {#each report.applied as a}<li class="ok">{a}</li>{/each}
        {#each report.failed as [what, why]}<li class="no">{what}: {why}</li>{/each}
      </ul>
    {/if}
    <table>
      <thead><tr><th scope="col"></th><th scope="col">Before</th><th scope="col">After</th></tr></thead>
      <tbody>
        {#each rows as r}
          <tr><th scope="row">{r.label}</th><td>{r.before.toFixed(0)} {r.unit}</td><td class:up={better(r)}>{r.after.toFixed(0)} {r.unit}</td></tr>
        {/each}
      </tbody>
    </table>
    <div class="row">
      <button class="btn" onclick={scan}>Scan again</button>
    </div>
  {/if}

  {#if phase !== "scanning" && phase !== "fixing" && (canUndo || undoMsg)}
    <div class="undo">
      {#if phase === "results" && report}
        <ul class="report">
          {#each report.applied as a}<li class="ok">{a}</li>{/each}
          {#each report.failed as [what, why]}<li class="no">{what}: {why}</li>{/each}
        </ul>
      {/if}
      {#if undoMsg}<p role="status">{undoMsg}</p>{/if}
      {#if canUndo}
        <p class="muted">Changed something you want back? This restores your DNS, WiFi power and power plan settings as they were.</p>
        <div><button class="btn ghost" onclick={undo}>Undo all changes</button></div>
      {/if}
    </div>
  {/if}
</section>

<style>
  section { display: flex; flex-direction: column; gap: 1.25rem; }
  .pathbox { padding: 1.1rem 1.4rem; }
  .checks { list-style: none; margin: 0; padding: 0; display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 0.75rem; }
  .checks li { padding: 0.9rem 1.1rem; color: var(--muted); font-size: 0.95rem; }
  .undo { display: flex; flex-direction: column; gap: 0.75rem; border-top: 1px solid var(--line); padding-top: 1.25rem; }
  h2 { font-size: 1.3rem; margin-top: 0.75rem; }
  p { margin: 0; max-width: 64ch; }
  .err { color: var(--bad); }
  .steps { list-style: none; padding: 0; margin: 0; display: flex; flex-direction: column; gap: 0.6rem; }
  .steps li { color: var(--muted); display: flex; flex-direction: column; padding-left: 1.5rem; position: relative; }
  .steps li::before { content: ""; position: absolute; left: 0; top: 0.45rem; width: 10px; height: 10px; border-radius: 50%; border: 2px solid var(--line); }
  .steps li.now { color: var(--text); }
  .steps li.now::before { border-color: var(--action); background: var(--action); }
  .steps li.done::before { border-color: var(--good); background: var(--good); }
  .findings { list-style: none; padding: 0 1.1rem; margin: 0; background: var(--surface); border: 1px solid var(--line); border-radius: var(--radius); }
  .findings > li:last-child { border-bottom: 0; }
  .findings > li { display: flex; gap: 0.75rem; padding: 0.9rem 0 0.9rem 0.9rem; border-bottom: 1px solid var(--line); box-shadow: inset 3px 0 0 var(--c, var(--line)); }
  .findings > li.Bad { --c: var(--bad); } .findings > li.Warn { --c: var(--warn); } .findings > li.Info { --c: var(--muted); }
  .findings label, .findings > li > div { display: flex; flex-direction: column; gap: 0.15rem; cursor: pointer; }
  .findings > li > div { cursor: default; }
  input[type="checkbox"] { width: 1.1rem; height: 1.1rem; margin-top: 0.2rem; accent-color: var(--action); flex: none; }
  .how { margin: 0.4rem 0 0.6rem; padding-left: 1.2rem; }
  .small { padding: 0.35rem 0.8rem; font-size: 0.9rem; align-self: flex-start; }
  .report { margin: 0; padding-left: 1.2rem; }
  .report .ok::marker { color: var(--good); } .report .no { color: var(--warn); }
  table { border-collapse: separate; border-spacing: 0; font-variant-numeric: tabular-nums; max-width: 520px; width: 100%; background: var(--surface); border: 1px solid var(--line); border-radius: var(--radius); overflow: hidden; }
  tbody tr:last-child th, tbody tr:last-child td { border-bottom: 0; }
  th:first-child { padding-left: 1.1rem; }
  th, td { text-align: left; padding: 0.45rem 1.5rem 0.45rem 0; border-bottom: 1px solid var(--line); }
  thead th { color: var(--muted); font-weight: 500; font-size: 0.9rem; }
  td { font-family: var(--display); font-weight: 600; }
  td.up { color: var(--good); }
  .row { display: flex; gap: 0.75rem; }
</style>
