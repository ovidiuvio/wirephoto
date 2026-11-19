<script lang="ts">
  import { ic, type IconName } from '../lib/icons';

  let {
    name,
    size = 16,
    duo = false,
    stroke,
    fill = false,
    class: cls = '',
    label,
  }: { name: IconName; size?: number; duo?: boolean; stroke?: number; fill?: boolean; class?: string; label?: string } = $props();

  // The duotone shape: `<name>F` when there is one, else the outline itself.
  const fillPath = $derived(duo ? ((ic as Record<string, string>)[name + 'F'] ?? ic[name]) : null);
  const sz = $derived(size === 20 ? 'i20' : size === 14 ? 'i14' : size === 12 ? 'i12' : '');
</script>

<svg
  class="i {sz} {cls}"
  viewBox="0 0 24 24"
  width={size}
  height={size}
  style:stroke-width={stroke}
  style:fill={fill ? 'currentColor' : undefined}
  style:stroke={fill ? 'none' : undefined}
  aria-hidden={label ? undefined : 'true'}
  aria-label={label}
  role={label ? 'img' : undefined}
>
  {#if fillPath}<path class="du" d={fillPath} />{/if}
  <path d={ic[name]} />
</svg>
