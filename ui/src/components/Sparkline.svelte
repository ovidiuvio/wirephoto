<script lang="ts">
  // A sparkline (2.6): a 1.5 px accent line, no axes, the last point a dot.
  let { values, height = 28, label }: { values: number[]; height?: number; label?: string } = $props();
  const pts = $derived.by(() => {
    const v = values.length > 1 ? values : [0, ...(values.length ? values : [0])];
    const max = Math.max(1e-9, ...v);
    return v.map((y, k) => [(k * 100) / (v.length - 1), height - 2 - (y * (height - 4)) / max] as const);
  });
  const last = $derived(pts[pts.length - 1]);
</script>

<svg class="spark" viewBox="0 0 100 {height}" preserveAspectRatio="none" style:height="{height}px" role={label ? 'img' : undefined} aria-label={label} aria-hidden={label ? undefined : 'true'}>
  <polyline points={pts.map((p) => p[0].toFixed(1) + ',' + p[1].toFixed(1)).join(' ')} />
  {#if last}<circle cx={last[0]} cy={last[1]} r="1.5" />{/if}
</svg>
