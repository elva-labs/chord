<script lang="ts">
  import type { Snippet } from "svelte";
  import { dataUrl, title, type Files, type Presentation } from "../presentations";
  import MediaScreen from "./MediaScreen.svelte";
  import PresentedFile from "./PresentedFile.svelte";

  let { retry, reason, row, files, online, loading = false, place, subtitle, close, dock }: {
    retry?: () => void; reason: string; row?: Presentation | null; loading?: boolean; files: Files; online: boolean; place: string; subtitle: string;
    close: () => void; dock?: Snippet;
  } = $props();
  $effect(() => {
    const active = files.viewing;
    active.set(true);
    return () => active.set(false);
  });
  let index = $state(0);
  const total = $derived(row?.files.length ?? 0);
  function step(by: number) {
    if (!total) return;
    index = Math.max(0, Math.min(total - 1, index + by));
  }
  function key(e: KeyboardEvent) {
    if (e.target instanceof Element && e.target.closest("dialog") !== page.closest("dialog")) return;
    if (e.defaultPrevented || (e.target instanceof Element && e.target.closest("[data-testid=presentation-sheet]")) || e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement) return;
    if (e.key === "ArrowRight") step(1);
    if (e.key === "ArrowLeft") step(-1);
  }
  let page: HTMLDivElement;
  let start: PointerEvent | null = null;
  let offset = $state(0);
  const adjacent = $derived(offset ? row?.files[index - Math.sign(offset)] : undefined);
  const still = $derived(row && adjacent?.kind === "image" ? files.previewOf(row.id, adjacent.index) : null);
  function settle(from: number) {
    start = null;
    offset = 0;
    if (from && !matchMedia("(prefers-reduced-motion: reduce)").matches) {
      page.animate([{ transform: `translateX(${from}px)` }, { transform: "none" }], {
        duration: 210, easing: "cubic-bezier(.2,.8,.2,1)",
      });
    }
  }
  function down(e: PointerEvent) {
    const target = e.target as Element;
    if (!e.isPrimary || target.closest('button, pre, table, a, [data-scale]:not([data-scale="1"])') ||
        target.closest("dialog") !== page.closest("dialog")) return settle(offset);
    start = e;
  }
  function move(e: PointerEvent) {
    if (!start || start.pointerId !== e.pointerId) return;
    const dx = e.clientX - start.clientX;
    if (Math.abs(dx) <= Math.abs(e.clientY - start.clientY)) return;
    offset = (dx > 0 ? index === 0 : index === total - 1) ? dx / 4 : dx;
  }
  function up(e: PointerEvent) {
    if (!start || start.pointerId !== e.pointerId) return;
    const dx = e.clientX - start.clientX;
    const before = index;
    if (Math.abs(dx) > Math.max(48, 1.5 * Math.abs(e.clientY - start.clientY))) step(dx < 0 ? 1 : -1);
    settle(offset + (index - before) * page.clientWidth);
  }
</script>

<svelte:window onkeydown={key} />
<MediaScreen title={row ? title(row) : "Presented files"} {subtitle} {close} count={total > 1 ? `${index + 1} of ${total}` : undefined}>
  <div class="stage" role="group" aria-label="Presented files" onpointerdown={down} onpointerup={up} onpointermove={move} onpointercancel={() => settle(offset)}>
    {#if adjacent}
      <div aria-hidden="true" class="adjacent" style:transform={`translateX(calc(${offset}px + ${offset > 0 ? -100 : 100}%))`}>
        {#if still}<img alt="" src={dataUrl(still)} />{:else}{adjacent.name}{/if}
      </div>
    {/if}
    <div class="page" bind:this={page} style:transform={offset ? `translateX(${offset}px)` : undefined}>
      {#if retry}
        <p role="alert">Couldn’t load the presentation.<button onclick={retry}>Try again</button></p>
      {:else if loading || !row}
        <p role="status">{loading ? "Loading…" : reason}</p>
      {:else}
        {#key index}
          <PresentedFile {reason} {row} file={row.files[index]} {files} {online} {place} {step} />
        {/key}
      {/if}
    </div>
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
  p { margin: auto; padding: 14px; text-align: center; overflow-wrap: anywhere; }
  p button { width: 100%; color: var(--accent); font: inherit; }
  .adjacent { position: absolute; inset: 0; display: grid; place-items: center; overflow: hidden; pointer-events: none; color: var(--quiet-ink); }
  .adjacent img { width: 100%; height: 100%; min-height: 0; object-fit: contain; }
  .page { display: flex; flex-direction: column; min-height: 0; flex: 1; }
  .stage { overflow: hidden; touch-action: pan-y; flex: 1; min-height: 0; display: flex; flex-direction: column; position: relative; background: var(--surface); }
  nav { position: absolute; bottom: 0; left: 50%; transform: translateX(-50%); display: flex; max-width: 100%; overflow-x: auto; }
  button { flex: none; width: 24px; height: 44px; padding: 0; background: transparent; border: 0; display: grid; place-items: center; }
  button::before { content: ""; width: 7px; height: 7px; background: color-mix(in srgb, var(--ink) 25%, var(--surface)); box-shadow: 0 0 0 1px var(--surface); border-radius: 50%; }
  button:first-child:nth-last-child(2)::before { translate: 5px; }
  button:first-child + button:last-child::before { translate: -5px; }
  button[aria-current]::before { background: var(--ink); }
</style>
