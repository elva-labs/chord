<script lang="ts">
  import { Stalled, contents, dataUrl, description, kind, title, type PageRead, type Swipe, type Copy, type Files, type Presentation, type Presented } from "../presentations";
  import ZoomImage from "./ZoomImage.svelte";
  import Page from "./PresentedPage.svelte";
  import Document from "./PresentedDocument.svelte";
  import Opening from "./PresentedOpening.svelte";
  import { rowFade } from "$lib/motion";

  import { untrack, type Snippet } from "svelte";
  import type { Position } from "../place.svelte";
  let { gone, reached, begun, arriving, point, swipe, reason, row, file, files, online, place, step }: {
    /** The way on where the file cannot come back. */
    gone?: Snippet;
    reached: (state: "opening" | "waiting" | "shown") => void;
    /** There is something to look at. */
    begun: () => void;
    /** How much of the file is here while it is on its way, as a share, and
        whether more is coming now. */
    arriving: (line: { share: number; quiet: boolean } | null) => void;
    point: Position;
    swipe: Swipe; reason?: string; row: Presentation; file: Presented; files: Files; online: boolean; place: string; step: (by: number) => void;
  } = $props();
  let copy = $state.raw<Copy | null>(null);
  /** What the card shows of it. It is never the file. */
  let picture = $state.raw<Copy | undefined>(untrack(() =>
    file.kind === "image" || file.kind === "page" ? files.previewOf(row.id, file.index) : undefined));
  /** The file itself is on screen. */
  let drawn = $state(false);
  let received = $state(0);
  let total = $state(0);
  /** The furthest the line has come. */
  let share = $state(0);
  /** The file comes in more than one part, so there is a way to show. */
  let parts = $state(false);
  let slow = $state(false);
  let said = $state("");
  let smallParts = $state(false);
  let stalled = false;
  let checked = $state(false);
  let failed = $state(false);
  let attempt = $state(0);
  const read: PageRead = {};
  $effect(() => {
    if (file.kind !== "unsupported") return files.onResume(() => {
      if (read.prefix) attempt++;
    });
  });
  const many = $derived(row.files.length > 1);
  const what = $derived(many ? description(row).replace(/^\d+ /, "") : kind(file).toLowerCase());

  const waits = $derived(file.kind === "unsupported" || (!copy && (failed || checked)));
  const stands = $derived(copy ? "opening" : !online ? "lost" : failed ? "failed" : "opening");
  const shown = () => reached("shown");
  // Before the reads below begin.
  $effect(() => {
    const state = waits ? "waiting" : "opening";
    untrack(() => reached(state));
  });
  $effect(() => { if (drawn || file.kind === "unsupported") begun(); });
  $effect(() => arriving(!drawn && parts && stands !== "failed" ? { share, quiet: stands === "lost" } : null));

  const name = $derived(file.name ?? title(row));
  $effect(() => {
    if (file.kind === "unsupported") return;
    // One that opens at once is heard as the viewer itself.
    const say = setTimeout(() => { if (!drawn) said = `Opening ${name}`; }, 300);
    const amount = setTimeout(() => slow = true, 1000);
    return () => { clearTimeout(say); clearTimeout(amount); };
  });
  $effect(() => {
    if (drawn && untrack(() => said)) said = `${name} is open`;
  });

  $effect(() => {
    void attempt;
    if (file.kind === "unsupported") return;
    const controller = new AbortController();
    // Reading the document at offset zero resets its resource allowance.
    // Until that check completes, its images can still open from disk.
    checked = false;
    failed = false;
    void files.open(row.id, file, online, controller.signal, (value, preview) => {
      if (preview) picture = value;
      else copy = value;
    }, false, undefined, smallParts, read, (here, all) => {
      received = here;
      total = all;
      share = Math.max(share, here / all);
      if (here < all) parts = true;
    })
      .then(() => { if (!controller.signal.aborted) checked = true; })
      .catch(async error => {
        stalled = error instanceof Stalled;
        // A dropped connection fails its reads a moment before it is known
        // to be gone.
        if (!stalled) await new Promise(resolve => setTimeout(resolve, 400));
        if (!controller.signal.aborted) failed = true;
      });
    return () => controller.abort();
  });
  const waiting = $derived(reason && !reason.includes(" is asleep.") ? { head: reason }
    : { head: `${place} is asleep`, words: `The ${what} ${many ? "are" : "is"} on ${place}, and ${many ? "open" : "opens"} here when it wakes.` });
  const noun = $derived({ page: "page", image: "image", document: "document", diagram: "diagram", unsupported: "file" }[file.kind]);
</script>

{#if file.kind === "unsupported"}
  <div class="notice">Open on the computer</div>
{:else}
  <span class="sr-only" aria-live="polite" data-testid="presented-said">{said}</span>
  {#if copy?.changed}<small role="status">This file has changed since it was presented.</small>{/if}
  {#if copy && failed}<small role="status">Couldn’t check the saved copy.</small>{/if}
  <div class="file">
    {#if copy}
      {#if file.kind === "image"}
        <div data-zoom>
          <ZoomImage {point} src={dataUrl(copy)} alt={file.name ?? title(row)} {step} shown={() => { drawn = true; shown(); }} failed={() => { copy = null; drawn = false; failed = true; }} />
        </div>
      {:else if file.kind === "page"}
        <Page {shown} drawn={() => drawn = true} {point} html={contents(copy)} {files} id={row.id} {file} online={online && checked} {swipe} />
      {:else}
        <Document drawn={() => drawn = true} {reached} {point} text={contents(copy)} {step} diagram={file.kind === "diagram"} {files} id={row.id} {file} online={online && checked} />
      {/if}
    {/if}
    {#if !drawn}
      <div class="over" data-opening out:rowFade>
        <Opening {file} {picture} {point} {stands} {slow} {place} what={noun} {many} {waiting} {gone} {begun}
          amount={copy ? null : { received, total: total || file.size }}
          again={() => { if (stalled) smallParts = true; attempt++; }} />
      </div>
    {/if}
  </div>
{/if}

<style>
  .sr-only { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); }
  .file { position: relative; flex: 1; min-height: 0; display: flex; flex-direction: column; }
  .over { position: absolute; inset: 0; }
  /* The file has the taps while its picture fades. */
  .over:global([inert]) { pointer-events: none; }
  [data-zoom] { position: relative; flex: 1; min-height: 0; background: var(--surface); }
  .notice { min-height: 0; overflow-y: auto; flex: 1; display: flex; flex-direction: column; align-items: center; justify-content: safe center; padding: 0 30px 40px; text-align: center; gap: 6px; touch-action: pan-y; overflow-wrap: anywhere; }
  small { padding: 6px 12px; color: var(--quiet-ink); background: var(--surface-2); font-size: 13px; overflow-wrap: anywhere; }
</style>
