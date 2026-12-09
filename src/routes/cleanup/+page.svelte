<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";

  type Item = { exe: string; pids: number[]; cpu_pct: number; ram_mb: number; class: "Suggested" | "Other" };
  let items = $state<Item[] | null>(null);
  let picked = $state<Record<string, boolean>>({});
  let busy = $state(false);
  let stuck = $state<Item[]>([]);
  let message = $state<string | null>(null);

  async function scan() {
    busy = true; message = null; stuck = [];
    try {
      items = await invoke<Item[]>("cleanup_scan");
      picked = Object.fromEntries(items.map((i) => [i.exe, i.class === "Suggested"]));
    } finally { busy = false; }
  }

  let chosen = $derived((items ?? []).filter((i) => picked[i.exe]));
  let freed = $derived(chosen.reduce((s, i) => ({ cpu: s.cpu + i.cpu_pct, ram: s.ram + i.ram_mb }), { cpu: 0, ram: 0 }));

  async function close() {
    busy = true; message = null;
    try {
      const res = await invoke<[number, boolean][]>("cleanup_close", { pids: chosen.flatMap((i) => i.pids) });
      const open = new Set(res.filter(([, ok]) => !ok).map(([p]) => p));
      stuck = chosen.filter((i) => i.pids.some((p) => open.has(p)));
      const closed = chosen.length - stuck.length;
      message = stuck.length
        ? `Closed ${closed} of ${chosen.length} apps. ${stuck.map((s) => s.exe).join(", ")} didn't close; they may be asking to save your work.`
        : `Closed ${closed} apps.`;
      items = (items ?? []).filter((i) => !chosen.includes(i) || stuck.includes(i));
    } finally { busy = false; }
  }

  async function force() {
    busy = true;
    try {
      await invoke("cleanup_force", { pids: stuck.flatMap((i) => i.pids) });
      message = `Force closed ${stuck.map((s) => s.exe).join(", ")}.`;
      items = (items ?? []).filter((i) => !stuck.includes(i));
      stuck = [];
    } finally { busy = false; }
  }

  scan();
</script>

<section>
  <div class="head">
    <h1>Free up your PC before playing</h1>
    <div class="actions">
    {#if stuck.length}
      <button class="btn danger" onclick={force} disabled={busy}>Force close (unsaved work will be lost)</button>
    {:else if items?.length}
      <button class="btn" onclick={close} disabled={busy || chosen.length === 0}>
        {busy ? "Closing…" : `Close ${chosen.length} apps · frees ${freed.ram >= 1024 ? (freed.ram / 1024).toFixed(1) + " GB" : freed.ram + " MB"}`}
      </button>
    {/if}
    <button class="btn ghost" onclick={scan} disabled={busy}>Check again</button>
    </div>
  </div>
  <p class="muted">Apps we recommend closing are already ticked. Windows, drivers, anti-cheat, Discord, Steam and Epic games, and any game running fullscreen are never listed. Check the list if you play a windowed game from another launcher.</p>

  {#if items == null}
    <p>Checking what's running…</p>
  {:else if items.length === 0}
    <p>Nothing worth closing. Your PC is ready.</p>
  {:else}
    <table>
      <thead><tr><th scope="col"><span class="sr">Close</span></th><th scope="col">App</th><th scope="col">CPU</th><th scope="col">Memory</th><th scope="col"></th></tr></thead>
      <tbody>
        {#each items as i (i.exe)}
          <tr>
            <td><input type="checkbox" id={"c-" + i.exe} bind:checked={picked[i.exe]} /></td>
            <td><label for={"c-" + i.exe}>{i.exe.replace(/\.exe$/i, "")}</label>{#if i.pids.length > 1}<span class="muted procs">{i.pids.length} processes</span>{/if}</td>
            <td>{i.cpu_pct.toFixed(1)}%</td>
            <td>{i.ram_mb >= 1024 ? (i.ram_mb / 1024).toFixed(1) + " GB" : i.ram_mb + " MB"}</td>
            <td>{#if i.class === "Suggested"}<span class="tag">Recommended</span>{/if}</td>
          </tr>
        {/each}
      </tbody>
    </table>
  {/if}

  {#if message}<p role="status">{message}</p>{/if}

</section>

<style>
  section { display: flex; flex-direction: column; gap: 1.25rem; align-items: flex-start; }
  p { margin: 0; max-width: 62ch; }
  table { width: 100%; border-collapse: separate; border-spacing: 0; font-variant-numeric: tabular-nums; background: var(--surface); border: 1px solid var(--line); border-radius: var(--radius); overflow: hidden; }
  tbody tr:last-child td { border-bottom: 0; }
  tbody tr:hover td { background: rgb(255 255 255 / 0.03); }
  th:first-child, td:first-child { padding-left: 1.1rem; }
  th { text-align: left; color: var(--muted); font-weight: 500; font-size: 0.9rem; padding: 0.75rem 0.75rem 0.65rem 0; border-bottom: 1px solid var(--line); }
  td { padding: 0.75rem 0.75rem 0.65rem 0; border-bottom: 1px solid var(--line); }
  td:first-child { width: 2rem; }
  input[type="checkbox"] { width: 1.1rem; height: 1.1rem; accent-color: var(--action); }
  label { cursor: pointer; }
  .tag { color: var(--good); font-size: 0.85rem; }
  .head { display: flex; align-items: center; justify-content: space-between; gap: 1.5rem; width: 100%; flex-wrap: wrap; }
  .actions { display: flex; gap: 0.75rem; flex-wrap: wrap; }
  .procs { margin-left: 0.5rem; font-size: 0.9rem; }
  .btn.danger { background: var(--bad); color: #1a0d12; }
  .sr { position: absolute; width: 1px; height: 1px; overflow: hidden; clip: rect(0 0 0 0); }
</style>
