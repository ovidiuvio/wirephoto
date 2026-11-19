<script lang="ts">
  import { initials, tint } from '../lib/format';
  let { name, size = 26 }: { name: string; size?: number } = $props();
</script>

<span class="avatar" style:width="{size}px" style:height="{size}px" style:border-radius="{size / 2}px" style:font-size="{Math.max(7, Math.round(size * 0.38))}px" style:background={tint(name)}>{initials(name)}</span>
