<script lang="ts">
  export type HopState = "idle" | "testing" | "good" | "warn" | "bad" | "unknown";
  export type Hop = { label: string; detail?: string; state: HopState };
  let { hops }: { hops: Hop[] } = $props();
  const word: Record<HopState, string> = {
    idle: "Not tested", testing: "Testing", good: "OK", warn: "Minor issue", bad: "Problem", unknown: "Can't check",
  };
</script>

<ol class="path" aria-label="Where your connection goes">
  {#each hops as h, i}
    <li class={h.state}>
      <span class="node" aria-hidden="true"></span>
      <span class="label">{h.label}</span>
      <span class="detail">{h.detail ?? word[h.state]}</span>
      {#if i < hops.length - 1}<span class="wire" aria-hidden="true"></span>{/if}
    </li>
  {/each}
</ol>

<style>
  .path { list-style: none; display: grid; grid-auto-flow: column; grid-auto-columns: 1fr; padding: 0; margin: 0; }
  li { position: relative; display: flex; flex-direction: column; gap: 0.15rem; --c: var(--line); }
  .node { width: 18px; height: 18px; border-radius: 50%; border: 3px solid var(--c); background: var(--base); position: relative; z-index: 1; margin-bottom: 0.6rem; }
  .wire { position: absolute; top: 8px; left: 18px; right: 0; height: 2px; background: var(--c); }
  .label { font-family: var(--display); font-weight: 600; }
  .detail { color: var(--muted); font-size: 0.9rem; }
  .good { --c: var(--good); } .warn { --c: var(--warn); } .bad { --c: var(--bad); }
  .testing { --c: var(--action); }
  .testing .node { animation: pulse 1s ease-in-out infinite; }
  .good .node, .warn .node, .bad .node { background: var(--c); }
  @keyframes pulse { 50% { box-shadow: 0 0 0 6px rgb(124 92 255 / 0.25); } }
</style>
