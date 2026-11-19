<script lang="ts">
  import Icon from './Icon.svelte';
  import { dismiss, hold, release, toasts } from '../lib/toast.svelte';

  async function act(run: () => void | Promise<void>) {
    dismiss();
    await run();
  }
</script>

<div class="toasts" aria-live="polite">
  {#if toasts.current}
    {@const t = toasts.current}
    {#key t.id}
      <div class="toast {t.kind}" role="status" onmouseenter={hold} onmouseleave={release}>
        <Icon name={t.kind === 'error' ? 'alert' : t.kind === 'info' ? 'info' : 'checkCircle'} />
        <div class="grow"><b>{t.title}</b>{#if t.message}<span class="msg">{t.message}</span>{/if}</div>
        {#if t.action2}<button class="act" type="button" onclick={() => act(t.action2!.run)}>{t.action2.label}</button>{/if}
        {#if t.action}<button class="act" type="button" onclick={() => act(t.action!.run)}>{t.action.label}</button>{/if}
      </div>
    {/key}
  {/if}
</div>
