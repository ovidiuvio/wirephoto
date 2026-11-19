<script lang="ts">
  import type { Snippet } from 'svelte';
  import Icon from './Icon.svelte';
  import type { IconName } from '../lib/icons';

  // A modal (2.5): 420 wide, or lith's two-part dialog (640–820 wide, an accent-tinted aside with an icon tile).
  let {
    title,
    onclose,
    width,
    aside,
    icon,
    asideTitle,
    children,
    label,
  }: {
    title?: string;
    onclose: () => void;
    width?: number;
    aside?: Snippet;
    icon?: IconName;
    asideTitle?: string;
    children: Snippet;
    label?: string;
  } = $props();

  let box: HTMLDivElement | undefined = $state();

  $effect(() => {
    const prev = document.activeElement as HTMLElement | null;
    // Focus the first field, else the dialog.
    queueMicrotask(() => {
      const f = box?.querySelector<HTMLElement>('input:not([type=hidden]), select, textarea, [data-autofocus]');
      (f || box)?.focus();
    });
    return () => prev?.focus?.();
  });

  function key(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.stopPropagation();
      e.preventDefault();
      onclose();
    }
    if (e.key === 'Tab' && box) {
      const all = [...box.querySelectorAll<HTMLElement>('button, [href], input, select, textarea, [tabindex]:not([tabindex="-1"])')].filter((x) => !x.hasAttribute('disabled'));
      if (!all.length) return;
      const first = all[0];
      const last = all[all.length - 1];
      if (e.shiftKey && document.activeElement === first) {
        last.focus();
        e.preventDefault();
      } else if (!e.shiftKey && document.activeElement === last) {
        first.focus();
        e.preventDefault();
      }
    }
  }
</script>

<div class="ov" role="presentation" onmousedown={(e) => { if (e.target === e.currentTarget) onclose(); }} onkeydown={key}>
  <div class="modal" class:split={!!aside} bind:this={box} role="dialog" aria-modal="true" aria-label={label || title || asideTitle} tabindex="-1" style:width={width ? width + 'px' : undefined}>
    {#if aside}
      <div class="aside">
        {#if icon}<div class="itile"><Icon name={icon} size={20} /></div>{/if}
        {#if asideTitle}<h3>{asideTitle}</h3>{/if}
        {@render aside()}
      </div>
    {/if}
    <div class="body">
      {#if title}
        <div class="head">
          <h2 class="ell">{title}</h2>
          <button class="mclose" type="button" aria-label="Close" onclick={onclose}><Icon name="x" size={14} /></button>
        </div>
      {/if}
      {@render children()}
    </div>
  </div>
</div>
