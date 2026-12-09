<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { app, type RegionPing } from "$lib/state.svelte";

  let rows = $state<RegionPing[] | null>(null);
  let loading = $state(false);

  async function load() {
    loading = true;
    try { rows = await invoke<RegionPing[]>("game_regions"); } finally { loading = false; }
  }
  async function pick(r: RegionPing) {
    await invoke("set_my_region", { code: r.code });
    app.myRegion = r;
  }
  const tone = (ms: number | null) => (ms == null ? "bad" : ms < 60 ? "good" : ms < 120 ? "warn" : "bad");
  load();
</script>

<section>
  <div class="head">
    <h1>Ping to game regions</h1>
    {#if rows}<button class="btn ghost" onclick={load} disabled={loading}>{loading ? "Pinging…" : "Ping again"}</button>{/if}
  </div>
  <p class="muted">Measured to Steam's relay servers, which many online games use. Pick the region you play on and the speed test will check it too.</p>

  {#if loading && !rows}
    <p>Pinging every region…</p>
  {:else if rows}
    <table>
      <thead><tr><th scope="col">Region</th><th scope="col">Ping</th><th scope="col">Packet loss</th><th></th></tr></thead>
      <tbody>
        {#each rows as r (r.code)}
          <tr class:mine={app.myRegion?.code === r.code}>
            <td>{r.name}</td>
            <td class={tone(r.median_ms)}>{r.median_ms == null ? "No reply" : `${r.median_ms.toFixed(0)} ms`}</td>
            <td>{r.loss_pct.toFixed(0)}%</td>
            <td>
              {#if app.myRegion?.code === r.code}<span class="muted">Your region</span>
              {:else}<button class="btn ghost small" onclick={() => pick(r)}>Set as my region</button>{/if}
            </td>
          </tr>
        {/each}
      </tbody>
    </table>
  {/if}
</section>

<style>
  section { display: flex; flex-direction: column; gap: 1.25rem; align-items: flex-start; }
  p { max-width: 62ch; margin: 0; }
  .head { display: flex; align-items: center; justify-content: space-between; gap: 1.5rem; width: 100%; }
  table { width: 100%; border-collapse: separate; border-spacing: 0; font-variant-numeric: tabular-nums; background: var(--surface); border: 1px solid var(--line); border-radius: var(--radius); overflow: hidden; }
  tbody tr:last-child td { border-bottom: 0; }
  tbody tr:hover td { background: rgb(255 255 255 / 0.03); }
  th:first-child, td:first-child { padding-left: 1.1rem; }
  th { text-align: left; color: var(--muted); font-weight: 500; font-size: 0.9rem; padding: 0.75rem 0.75rem 0.65rem 0; border-bottom: 1px solid var(--line); }
  td { padding: 0.55rem 0.75rem 0.55rem 0; border-bottom: 1px solid var(--line); }
  td:nth-child(2) { font-family: var(--display); font-weight: 600; }
  tr.mine td { background: rgb(124 92 255 / 0.1); }
  tr.mine td:first-child { box-shadow: inset 3px 0 0 var(--action); }
  .good { color: var(--good); } .warn { color: var(--warn); } .bad { color: var(--bad); }
  .small { padding: 0.35rem 0.8rem; font-size: 0.9rem; }
</style>
