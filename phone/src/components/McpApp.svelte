<script lang="ts">
  import Plain from "$lib/components/conversation/Plain.svelte";
  import type { AppView } from "$lib/conversation.svelte";

  let { app }: { app: AppView; result: string; row: string } = $props();
</script>

<div data-testid="app-text">
  {#if !app.token}
    This app is no longer running.
  {:else}
    <Plain text={app.name} />{#if !app.presented}{" · "}<Plain text={app.server} />{/if}{" · "}Open it on your computer
  {/if}
</div>

<style>
  div { font-size: var(--conv-small); color: var(--ink-2); overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
</style>
