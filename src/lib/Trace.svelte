<script lang="ts">
  // Live throughput trace while a test runs.
  let { samples, label }: { samples: number[]; label: string } = $props();
  const W = 600, H = 90;
  let points = $derived.by(() => {
    if (samples.length < 2) return "";
    const max = Math.max(...samples, 1);
    return samples.map((v, i) => `${(i / (samples.length - 1)) * W},${H - (v / max) * (H - 6) - 3}`).join(" ");
  });
</script>

<figure>
  <svg viewBox="0 0 {W} {H}" preserveAspectRatio="none" role="img" aria-label={label}>
    <line x1="0" y1={H - 1} x2={W} y2={H - 1} />
    {#if points}<polyline points={points} />{/if}
  </svg>
  <figcaption class="muted">{label}</figcaption>
</figure>

<style>
  figure { margin: 0; }
  svg { width: 100%; height: 90px; display: block; }
  line { stroke: var(--line); stroke-width: 1; }
  polyline { fill: none; stroke: var(--action-hi); stroke-width: 2; vector-effect: non-scaling-stroke; stroke-linejoin: round; }
  figcaption { font-size: 0.9rem; margin-top: 0.25rem; }
</style>
