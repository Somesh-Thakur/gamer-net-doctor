<script lang="ts">
  // Live throughput trace; amber ticks mark samples where ping spiked under load.
  let { samples, spikes = [], label }: { samples: number[]; spikes?: boolean[]; label: string } = $props();
  const W = 600, H = 100, PAD = 6;
  let max = $derived(Math.max(...samples, 1) * 1.1);
  const x = (i: number, n: number) => (n < 2 ? 0 : (i / (n - 1)) * W);
  const y = (v: number) => H - PAD - (v / max) * (H - PAD * 2);
  let line = $derived(samples.length < 2 ? "" : samples.map((v, i) => `${x(i, samples.length)},${y(v)}`).join(" "));
  let area = $derived(line ? `0,${H} ${line} ${W},${H}` : "");
  let ticks = $derived(spikes.map((s, i) => (s ? x(i, samples.length) : null)).filter((v): v is number => v != null));
</script>

<svg viewBox="0 0 {W} {H}" preserveAspectRatio="none" role="img" aria-label={label}>
  <defs>
    <linearGradient id="fill" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="var(--good)" stop-opacity="0.28" />
      <stop offset="1" stop-color="var(--good)" stop-opacity="0" />
    </linearGradient>
  </defs>
  {#each [0.25, 0.5, 0.75] as g}<line class="grid" x1="0" x2={W} y1={H * g} y2={H * g} />{/each}
  {#if area}<polygon points={area} fill="url(#fill)" />{/if}
  {#if line}<polyline points={line} />{/if}
  {#each ticks as t}<line class="spike" x1={t} x2={t} y1={H} y2={H - 16} />{/each}
</svg>

<style>
  svg { width: 100%; height: 100px; display: block; overflow: visible; }
  .grid { stroke: var(--line); stroke-width: 1; vector-effect: non-scaling-stroke; stroke-dasharray: 2 6; }
  polyline { fill: none; stroke: var(--good); stroke-width: 2.25; vector-effect: non-scaling-stroke; stroke-linejoin: round; stroke-linecap: round; }
  .spike { stroke: var(--warn); stroke-width: 3; vector-effect: non-scaling-stroke; stroke-linecap: round; }
</style>
