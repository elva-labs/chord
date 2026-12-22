<script lang="ts">
  import Plain from "$lib/components/conversation/Plain.svelte";
  import type { AppView } from "$lib/conversation.svelte";

  let { app, result }: { app: AppView; result: string; row: string } = $props();
</script>

<div data-testid="app-text">
  {#if !app.token}This app is no longer running.{:else}
  <Plain text={app.tool} /> · <Plain text={app.server} /> · Desktop app{#if result}{" · "}<Plain text={result.slice(0, 256)} />{/if}
  {/if}
</div>

<style>
  div { font-size: var(--conv-small); color: var(--ink-2); overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
</style>
