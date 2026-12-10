<script lang="ts">
  // Small line graph. `null` = not measured: the line breaks there, it is never drawn as 0.
  type Line = { values: (number | null)[]; color?: string };
  // `zero`: axis starts at 0 (frame times, ping). Otherwise it fits the data, like Afterburner's graphs.
  let { series, label, height = 44, zero = false }: { series: Line[]; label: string; height?: number; zero?: boolean } = $props();
  const W = 300, PAD = 3;
  let all = $derived(series.flatMap((s) => s.values.filter((v): v is number => v != null)));
  let lo = $derived(zero || !all.length ? 0 : Math.min(...all));
  let hi = $derived(all.length ? Math.max(...all) : 1);
  let span = $derived(zero ? Math.max(hi, 1) * 1.1 : Math.max(hi - lo, Math.abs(hi) * 0.02, 0.01) * 1.2);
  let base = $derived(zero ? 0 : lo - span * 0.08);
  function segments(values: (number | null)[]): string[] {
    const n = values.length, out: string[] = [];
    let cur: string[] = [];
    values.forEach((v, i) => {
      if (v == null) { if (cur.length) out.push(cur.join(" ")); cur = []; return; }
      cur.push(`${n < 2 ? 0 : (i / (n - 1)) * W},${height - PAD - ((v - base) / span) * (height - PAD * 2)}`);
    });
    if (cur.length) out.push(cur.join(" "));
    return out;
  }
</script>

<svg viewBox="0 0 {W} {height}" preserveAspectRatio="none" role="img" aria-label={label} style="height: {height}px">
  {#each series as s}
    {#each segments(s.values) as pts}
      {#if pts.includes(" ")}<polyline points={pts} style="stroke: {s.color ?? 'var(--good)'}" />
      {:else}<circle cx={pts.split(",")[0]} cy={pts.split(",")[1]} r="1.5" style="fill: {s.color ?? 'var(--good)'}" />{/if}
    {/each}
  {/each}
</svg>

<style>
  svg { width: 100%; display: block; overflow: visible; }
  polyline { fill: none; stroke-width: 1.75; vector-effect: non-scaling-stroke; stroke-linejoin: round; stroke-linecap: round; }
</style>
