<script lang="ts">
  import type { Snippet } from "svelte";
  import { title, type Files, type Presentation } from "../presentations";
  import MediaScreen from "./MediaScreen.svelte";
  import PresentedFile from "./PresentedFile.svelte";

  let { row, files, online, loading = false, place, subtitle, close, dock }: {
    row?: Presentation | null; loading?: boolean; files: Files; online: boolean; place: string; subtitle: string;
    close: () => void; dock?: Snippet;
  } = $props();
  let index = $state(0);
  const total = $derived(row?.files.length ?? 0);
  function step(by: number) {
    index = Math.max(0, Math.min(total - 1, index + by));
  }
  function key(e: KeyboardEvent) {
    if (e.defaultPrevented || (e.target instanceof Element && e.target.closest("[data-testid=presentation-sheet]")) || e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement) return;
    if (e.key === "ArrowRight") step(1);
    if (e.key === "ArrowLeft") step(-1);
  }
  let start: PointerEvent | null = null;
  function down(e: PointerEvent) {
    start = e.isPrimary && !(e.target as Element).closest("button, pre, table, a, [data-zoom]") ? e : null;
  }
  function up(e: PointerEvent) {
    if (!start || start.pointerId !== e.pointerId) return;
    const dx = e.clientX - start.clientX;
    if (Math.abs(dx) > Math.max(48, 1.5 * Math.abs(e.clientY - start.clientY))) step(dx < 0 ? 1 : -1);
    start = null;
  }
</script>

<svelte:window onkeydown={key} />
<MediaScreen title={row ? title(row) : "Presented files"} {subtitle} {close} count={total > 1 ? `${index + 1} of ${total}` : undefined}>
  <div class="stage" role="group" aria-label="Presented files" onpointerdown={down} onpointerup={up}>
    {#if loading || !row}
      <p role="status">{loading ? "Loading…" : `The files are on ${place} and open here when it wakes.`}</p>
    {:else}
      {#key index}
        <PresentedFile {row} file={row.files[index]} {files} {online} {place} {step} />
      {/key}
    {/if}
    {#if row && total > 1}
      <nav aria-label="Choose file">
        {#each row.files as file, i}
          <button aria-label={`Show ${file.name ?? "file"}, ${i+1} of ${total}`} aria-current={index === i ? "true" : undefined}
            data-testid="choose-file" onclick={() => index = i}></button>
        {/each}
      </nav>
    {/if}
  </div>
  {@render dock?.()}
</MediaScreen>

<style>
  .stage { touch-action: pan-y; flex: 1; min-height: 0; display: flex; flex-direction: column; position: relative; background: var(--surface); }
  p { margin: auto; padding: 14px; text-align: center; overflow-wrap: anywhere; }
  nav { position: absolute; bottom: 0; left: 50%; transform: translateX(-50%); display: flex; max-width: 100%; overflow-x: auto; }
  button { flex: none; width: 24px; height: 44px; padding: 0; background: transparent; border: 0; display: grid; place-items: center; }
  button::before { content: ""; width: 7px; height: 7px; background: color-mix(in srgb, var(--ink) 25%, var(--surface)); box-shadow: 0 0 0 1px var(--surface); border-radius: 50%; }
  button:first-child:nth-last-child(2)::before { translate: 5px; }
  button:first-child + button:last-child::before { translate: -5px; }
  button[aria-current]::before { background: var(--ink); }
</style>
