<script lang="ts">
  import { Stalled, contents, dataUrl, description, kind, title, type PageRead, type Swipe, type Copy, type Files, type Presentation, type Presented } from "../presentations";
  import ZoomImage from "./ZoomImage.svelte";
  import Page from "./PresentedPage.svelte";
  import Document from "./PresentedDocument.svelte";

  import { untrack, type Snippet } from "svelte";
  import type { Position } from "../place.svelte";
  let { gone, reached, point, swipe, reason, row, file, files, online, place, step }: {
    /** The way on where the file cannot come back. */
    gone?: Snippet;
    reached: (state: "opening" | "waiting" | "shown") => void;
    point: Position;
    swipe: Swipe; reason?: string; row: Presentation; file: Presented; files: Files; online: boolean; place: string; step: (by: number) => void;
  } = $props();
  let copy = $state.raw<Copy | null>(null);
  let placeholder = $state(false);
  let smallParts = $state(false);
  let stalled = false;
  let checked = $state(false);
  let failed = $state(false);
  let attempt = $state(0);
  const read: PageRead = {};
  $effect(() => {
    if (file.kind === "page") return files.onResume(() => {
      if (read.prefix) attempt++;
    });
  });
  const many = $derived(row.files.length > 1);
  const what = $derived(many ? description(row).replace(/^\d+ /, "") : kind(file).toLowerCase());

  const drawn = $derived(!!copy && (online || !placeholder));
  const waits = $derived(file.kind === "unsupported" || (!drawn && (failed || checked)));
  const shown = () => { if (!placeholder) reached("shown"); };
  // Before the reads below begin.
  $effect(() => {
    const state = waits ? "waiting" : "opening";
    untrack(() => reached(state));
  });

  $effect(() => {
    void attempt;
    if (file.kind === "unsupported") return;
    const controller = new AbortController();
    // Reading the document at offset zero resets its resource allowance.
    // Until that check completes, its images can still open from disk.
    checked = false;
    failed = false;
    let decoding: Promise<void> | undefined;
    let version = 0;
    void files.open(row.id, file, online, controller.signal, (value, temporary) => {
      const current = ++version;
      if (!temporary && placeholder) {
        const image = new Image();
        image.src = dataUrl(value);
        decoding = image.decode().then(() => {
          if (controller.signal.aborted || current !== version) return;
          placeholder = false;
          copy = value;
        }).catch(() => {
          if (controller.signal.aborted || current !== version) return;
          copy = null;
          failed = true;
        });
      } else {
        placeholder = !!temporary;
        copy = value;
      }
    }, false, undefined, smallParts, read)
      .then(async () => {
        await decoding;
        if (!controller.signal.aborted) checked = true;
      })
      .catch(async error => {
        await decoding;
        if (controller.signal.aborted) return;
        stalled = error instanceof Stalled;
        if (placeholder) copy = null;
        failed = true;
      });
    return () => controller.abort();
  });
</script>

{#if file.kind === "unsupported"}
  <div class="notice">Open on the computer</div>
{:else if copy && drawn}
  {#if copy.changed}<small role="status">This file has changed since it was presented.</small>{/if}
  {#if failed}<small role="status">Couldn’t check the saved copy.</small>{/if}
  {#if file.kind === "image"}
    <div data-zoom>
      <ZoomImage {point} src={dataUrl(copy)} alt={file.name ?? title(row)} {step} shown={placeholder ? undefined : shown} failed={() => { copy = null; failed = true; }} />
      {#if placeholder}<small class="loading" role="status">Loading…</small>{/if}
    </div>
  {:else if file.kind === "page"}
    <Page {shown} {point} html={contents(copy)} {files} id={row.id} {file} online={online && checked} {swipe} />
  {:else}
    <Document reached={state => { if (!placeholder) reached(state); }} {point} text={contents(copy)} {step} diagram={file.kind === "diagram"} {files} id={row.id} {file} online={online && checked} />
  {/if}
{:else if !online}
  <div class="notice" role="status">
    {#if reason && !reason.includes(" is asleep.")}<strong>{reason}</strong>{:else}
    <strong>{place} is asleep</strong>
    <small>The {what} {many ? "are" : "is"} on {place}, and {many ? "open" : "opens"} here when it wakes.</small>{/if}
    {@render gone?.()}
  </div>
{:else if failed}
  <div class="notice" role="alert">Couldn’t open this file.<button onclick={() => { if (stalled) smallParts = true; attempt++; }}>Try again</button></div>
{:else}
  <div class="notice" role="status">Loading…</div>
{/if}

<style>
  .loading { position: absolute; top: 12px; left: 50%; transform: translateX(-50%); border-radius: var(--radius); pointer-events: none; }
  [data-zoom] { position: relative; flex: 1; min-height: 0; background: var(--surface-2); }
  .notice { min-height: 0; overflow-y: auto; flex: 1; display: flex; flex-direction: column; align-items: center; justify-content: safe center; padding: 0 30px 40px; text-align: center; gap: 6px; touch-action: pan-y; overflow-wrap: anywhere; }
  small { padding: 6px 12px; color: var(--quiet-ink); background: var(--surface-2); font-size: 13px; overflow-wrap: anywhere; }
  .notice small { background: transparent; padding: 0; font-size: 14px; }
  button { color: var(--accent); background: transparent; border: 0; min-height: 48px; font: inherit; }
</style>
