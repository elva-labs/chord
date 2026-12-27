<script lang="ts">
  import { description, title, type Files, type Presentation } from "../presentations";
  import Preview from "./PresentationPreview.svelte";
  let { row, files, online, open, compact = false }: {
    row: Presentation; files: Files; online: boolean; open: () => void; compact?: boolean;
  } = $props();
  function when(at: number) {
    const date = new Date(at);
    const today = date.toDateString() === new Date().toDateString();
    return date.toLocaleString([], { ...(today ? {} : { month: "short", day: "numeric" }), hour: "numeric", minute: "2-digit" });
  }
  const unsupported = $derived(row.files.every(file => file.kind === "unsupported"));
</script>

<button class={{ compact }} data-testid={compact ? "media-row" : "presentation-card"} disabled={unsupported} onclick={open}>
  <span class="previews" aria-hidden="true">
    {#each row.files.slice(0, compact ? 1 : 2) as file (row.id + ":" + file.index)}
      <Preview {files} {file} {online} id={row.id} />
    {/each}
  </span>
  <span class="label">
    <span dir="auto">{title(row)}</span>
    <small>{description(row)}{#if unsupported}{" · Open on the computer"}{/if}{#if compact}{" · "}{when(row.at)}{/if}</small>
  </span>
</button>

<style>
  button { display: block; width: 100%; min-width: 0; text-align: start; padding: 0; border: 0; background: transparent; color: var(--ink); font: inherit; line-height: 1.45; overflow: hidden; }
  button:not(.compact) { border-radius: var(--card-radius); border: 1px solid var(--rule-strong); }
  .previews { display: grid; grid-auto-flow: column; grid-auto-columns: minmax(0, 1fr); grid-template-rows: 100%; height: clamp(128px, 40vw, 180px); gap: 1px; background: var(--rule); border-bottom: 1px solid var(--rule); }
  .label { display: block; min-width: 0; padding: 8px 11px 9px; overflow-wrap: anywhere; }
  small { display: block; font-size: 13px; color: var(--quiet-ink); }
  .compact { display: flex; align-items: center; padding: 11px 14px; gap: 12px; }
  .compact:not(:first-child) { border-top: 1px solid var(--rule); }
  .compact .label { padding: 0; }
  .compact .previews { flex: none; width: 62px; height: 62px; border-radius: var(--radius); overflow: hidden; box-shadow: 0 0 0 1px var(--rule-strong); --paper: 7px; }
</style>
