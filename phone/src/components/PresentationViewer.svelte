<script lang="ts">
  import { untrack, type Snippet } from "svelte";
  import { dataUrl, pageExcerpt, title, type Files, type Presentation } from "../presentations";
  import type { Place } from "../place.svelte";
  import { rowFade } from "$lib/motion";
  import BrowserPage from "./BrowserPage.svelte";
  import MediaScreen from "./MediaScreen.svelte";
  import PresentedFile from "./PresentedFile.svelte";

  let { page: visit, gone, retry, reason, row, files, online, loading = false, place, subtitle, close, dock }: {
    page: Place; /** The way on where the presentation cannot come back. */ gone?: Snippet; retry?: () => void; reason: string; row?: Presentation | null; loading?: boolean; files: Files; online: boolean; place: string; subtitle: string;
    close: () => void; dock?: Snippet;
  } = $props();
  $effect(() => {
    const active = files.viewing;
    active.set(true);
    return () => active.set(false);
  });
  // Media omits unavailable files without renumbering the rest.
  const index = $derived(row?.files.findIndex(file => file.index === visit.index) ?? -1);
  const total = $derived(row?.files.length ?? 0);
  // Without its row nothing of the file is read.
  $effect(() => {
    if (!row?.files[index]) untrack(() => visit.reached("waiting"));
  });
  function step(by: number) {
    if (!row || !total) return;
    const next = Math.max(0, Math.min(total - 1, index + by));
    if (next !== index) visit.choose(row.files[next].index);
  }
  function key(e: KeyboardEvent) {
    if (!page) return;
    if (e.target instanceof Element && e.target.closest("dialog") !== page.closest("dialog")) return;
    if (e.defaultPrevented || (e.target instanceof Element && e.target.closest("[data-testid=presentation-sheet]")) || e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement) return;
    if (e.key === "ArrowRight") step(1);
    if (e.key === "ArrowLeft") step(-1);
  }
  let page: HTMLDivElement | undefined = $state();
  let start: PointerEvent | null = null;
  let offset = $state(0);
  // A page takes a few frames to lay out its picture. One that takes longer
  // is not waited for.
  let held = $state(true);
  $effect(() => {
    if (!row?.files[index]) held = false;
    const late = setTimeout(() => held = false, 150);
    return () => clearTimeout(late);
  });
  let line = $state.raw<{ share: number; quiet: boolean } | null>(null);
  const adjacent = $derived(offset ? row?.files[index - Math.sign(offset)] : undefined);
  const still = $derived(row && adjacent ? files.previewOf(row.id, adjacent.index) : null);
  function settle(from: number) {
    start = null;
    offset = 0;
    if (page && from && !matchMedia("(prefers-reduced-motion: reduce)").matches) {
      page.animate([{ transform: `translateX(${from}px)` }, { transform: "none" }], {
        duration: 210, easing: "cubic-bezier(.2,.8,.2,1)",
      });
    }
  }
  function down(e: PointerEvent) {
    const target = e.target as Element;
    if (!page || !e.isPrimary || target.closest('button, pre, table, a, [data-scale]:not([data-scale="1"])') ||
        target.closest("dialog") !== page.closest("dialog")) return settle(offset);
    start = e;
    // The picture a file opens on can go while a finger is on it.
    if (target.closest("[data-opening]")) (e.currentTarget as Element).setPointerCapture(e.pointerId);
  }
  // A page reports screen distances from its opaque frame. Everything
  // else reports pointer distances here in the stationary stage.
  function swipe(dx: number, dy: number, end: boolean) {
    if (!page) return;
    if (!end) {
      if (Math.abs(dx) <= Math.abs(dy)) return;
      offset = (dx > 0 ? index === 0 : index === total - 1) ? dx / 4 : dx;
      return;
    }
    const before = index;
    if (Math.abs(dx) > Math.max(48, 1.5 * Math.abs(dy))) step(dx < 0 ? 1 : -1);
    settle(offset + (index - before) * page.clientWidth);
  }
  function pointer(e: PointerEvent, end: boolean) {
    if (!start || start.pointerId !== e.pointerId) return;
    swipe(e.clientX - start.clientX, e.clientY - start.clientY, end);
  }
</script>

<svelte:window onkeydown={key} />
{#if row?.browser && row.files[index]}
  {#key row.id}
    <BrowserPage {row} {files} {place} {online} {close} shown={() => visit.reached("shown")} />
  {/key}
{:else}
<MediaScreen title={row ? title(row, index) : "Presented files"} {subtitle} {close} {held}
  filename={row?.files[index]?.name}
  count={total > 1 && index >= 0 ? `${index + 1} of ${total}` : undefined}>
  <div class="stage" role="group" aria-label="Presented files" onpointerdown={down} onpointerup={e => pointer(e, true)} onpointermove={e => pointer(e, false)} onpointercancel={() => settle(offset)}>
    {#if adjacent}
      <div aria-hidden="true" class="adjacent" style:transform={`translateX(calc(${offset}px + ${offset > 0 ? -100 : 100}%))`}>
        {#if still && adjacent.kind === "image"}
          <img alt="" src={dataUrl(still)} />
        {:else if still && adjacent.kind === "page"}
          <div class="excerpt">{pageExcerpt(still) || adjacent.name}</div>
        {:else}{adjacent.name}{/if}
      </div>
    {/if}
    <div class="page" bind:this={page} style:transform={offset ? `translateX(${offset}px)` : undefined}>
      {#if retry}
        <p role="alert">Couldn’t load the presentation.<button onclick={retry}>Try again</button></p>
      {:else if loading || !row}
        <div class="words"><p role="status">{loading ? "Loading…" : reason}</p>{#if !loading}{@render gone?.()}{/if}</div>
      {:else if !row.files[index]}
        <p role="alert">This file is no longer available.</p>
      {:else}
        {#key index}
          <PresentedFile begun={() => held = false} arriving={value => line = value} {gone} reached={state => visit.reached(state)} point={visit.point} {swipe} {reason} {row} file={row.files[index]} {files} {online} {place} {step} />
        {/key}
      {/if}
    </div>
    {#key index}
      {#if line}
        <div class={["line", { quiet: line.quiet }]} out:rowFade aria-hidden="true" data-testid="presented-line"><i style:transform={`scaleX(${line.share})`}></i></div>
      {/if}
    {/key}
    {#if row && total > 1}
      <nav aria-label="Choose file">
        {#each row.files as file, i}
          <button aria-label={`Show ${file.name ?? "file"}, ${i+1} of ${total}`} aria-current={index === i ? "true" : undefined}
            data-testid="choose-file" onclick={() => step(i - index)}></button>
        {/each}
      </nav>
    {/if}
  </div>
  {@render dock?.()}
</MediaScreen>
{/if}

<style>
  p { margin: auto; padding: 14px; text-align: center; overflow-wrap: anywhere; }
  .words { margin: auto; text-align: center; }
  p button { width: 100%; color: var(--accent); font: inherit; }
  .adjacent { position: absolute; inset: 0; display: grid; place-items: center; overflow: hidden; pointer-events: none; color: var(--quiet-ink); }
  .excerpt { padding: 18px; white-space: pre-wrap; overflow-wrap: anywhere; }
  .adjacent img { width: 100%; height: 100%; min-height: 0; object-fit: contain; }
  .page { display: flex; flex-direction: column; min-height: 0; flex: 1; }
  .stage { overflow: hidden; touch-action: pan-y; flex: 1; min-height: 0; display: flex; flex-direction: column; position: relative; background: var(--surface); }
  /* Along the lower edge of the title bar, which it stays at while the files
     are swiped. */
  .line { position: absolute; z-index: 1; inset: 0 0 auto; height: 2px; background: var(--deep); pointer-events: none; }
  .line i { display: block; height: 100%; background: var(--accent); transform-origin: left; transition: transform .2s ease-out, background-color .25s; }
  .line.quiet i { background: var(--quiet-ink); }
  @media (prefers-reduced-motion: reduce) { .line i { transition: none; } }
  nav { position: absolute; bottom: 0; left: 50%; transform: translateX(-50%); display: flex; max-width: 100%; overflow-x: auto; }
  button { flex: none; width: 24px; height: 44px; padding: 0; background: transparent; border: 0; display: grid; place-items: center; }
  button::before { content: ""; width: 7px; height: 7px; background: color-mix(in srgb, var(--ink) 25%, var(--surface)); box-shadow: 0 0 0 1px var(--surface); border-radius: 50%; }
  button:first-child:nth-last-child(2)::before { translate: 5px; }
  button:first-child + button:last-child::before { translate: -5px; }
  button[aria-current]::before { background: var(--ink); }
</style>
