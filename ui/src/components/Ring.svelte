<script lang="ts">
  // The progress ring (2.6): 16–20 px, a 2 px track in --bg-elevated, the accent arc.
  let { pct, size = 20 }: { pct: number; size?: number } = $props();
  const r = 7;
  const c = 2 * Math.PI * r;
</script>

<svg width={size} height={size} viewBox="0 0 20 20" aria-hidden="true">
  <circle cx="10" cy="10" r={r} fill="none" stroke="#3a3a3c" stroke-width="2" />
  <circle
    cx="10" cy="10" r={r} fill="none" stroke="var(--accent)" stroke-width="2" stroke-linecap="round"
    stroke-dasharray="{(c * Math.max(0, Math.min(100, pct))) / 100} {c}" transform="rotate(-90 10 10)"
  />
</svg>
