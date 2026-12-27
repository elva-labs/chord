<script lang="ts">
  import { fromAction } from "svelte/attachments";
  import { untrack } from "svelte";
  import { blobOf, load, type Loaded } from "$lib/media.svelte";
  import { heldFrom } from "$lib/markdown";
  import { core } from "$lib/core";
  import { fences, renderDiagram, type Diagram } from "$lib/mermaid";
  import MediaPage from "$lib/components/MediaPage.svelte";
  import { openImageMenu } from "$lib/imageMenu.svelte";

  /**
   * One file rendered for the viewer, read where it is: an image at width,
   * a PDF in its own frame, a document rendered, a page in a frame of its
   * own, a diagram drawn. The file is read again whenever `reload` changes,
   * and what is shown is replaced only when the file differs, so an edit
   * shows as it is now and an unchanged image stays still. A file that is
   * gone shows the copy kept of it, or says it is gone.
   *
   * A document's images from the web are held back until the user loads
   * them, one at a time or all at once. What they allowed lasts while this
   * view shows the same file, by address, so the file drawn again after a
   * change keeps what was allowed and holds back any new address; it is
   * forgotten once the view shows another file. A diagram is laid out where
   * nothing can be fetched and shown as a picture (see `renderDiagram`), so
   * it is never held.
   */

  interface Props {
    /** The file, absolute, on the machine the project is on. */
    path: string;
    /** What an image is called when it cannot be shown. */
    alt: string;
    /** The copy to show when the file is gone. */
    copy?: string | null;
    /** The project the file is in, on the same machine: a document draws
        the images it names in it. */
    root?: string | null;
    /** Changes when the file may have: a later call for it, or the
        working tree moving under it. */
    reload?: string;
    /** Changes each time the file is presented, or read again in the
        file viewer. A page is then drawn afresh and the files it loads read
        anew, even when the page itself is the same, so screenshots made
        again under the same names show. */
    again?: string;
    /** Told whether what is shown is the copy, each time that is drawn. */
    onshown?: (kept: boolean) => void;
  }

  let { path, alt, copy = null, root = null, reload = "", again = "", onshown }: Props = $props();

  /** The addresses of images on the web the user allowed, for the file
      they were allowed in. */
  let allowance = $state({ path: "", images: new Set<string>() });
  let images = $derived(allowance.path === path ? allowance.images : new Set<string>());

  // Another file forgets what was allowed in the last one, so coming back
  // to it holds its images again.
  $effect(() => {
    const now = path;
    untrack(() => {
      if (allowance.path !== now) allowance = { path: now, images: new Set() };
    });
  });

  function allowImages(addresses: string[]) {
    allowance = { path, images: new Set([...images, ...addresses]) };
  }

  let documentElement = $state<HTMLElement>();

  let loaded = $state<(Loaded & { from?: string }) | null>(null);

  /** The diagram drawn, when the file is one: its picture, or why not. */
  let drawn = $state.raw<Diagram | null>(null);

  /** Which read is the current one: a slow read of an earlier state must
      not land over a newer one, and stops reading a document's images. */
  let read = 0;

  $effect(() => {
    const file = path;
    const project = root;
    const kept = copy;
    const allowed = images;
    reload;
    const current = ++read;
    void load(file, project, () => current !== read, kept, allowed).then((result) => {
      if (current !== read) return;
      const before = untrack(() => loaded);
      if (before !== null && JSON.stringify(before) === JSON.stringify(result)) return;
      loaded = result;
      drawn = null;
      onshown?.(result.from !== undefined);
    });
  });

  $effect(() => {
    const now = loaded;
    if (now === null || !("diagram" in now)) return;
    let current = true;
    void renderDiagram(now.diagram).then((picture) => {
      if (current) drawn = picture;
    });
    return () => {
      current = false;
    };
  });

  /** A PDF is embedded from a `blob:` address of its bytes, the only kind
      of address the window lets an embedded object load, and one that
      markup in a document cannot make. */
  let pdf = $state<string | null>(null);

  $effect(() => {
    const now = loaded;
    if (now === null || !("url" in now) || now.mime !== "application/pdf") return;
    const address = URL.createObjectURL(blobOf(now.url));
    pdf = address;
    return () => {
      URL.revokeObjectURL(address);
      pdf = null;
    };
  });

  /** Where the keyboard goes once the document is drawn again after a
      Load or Load all pressed with it: the placeholder at that place among
      those left, or the document when none is or Load all was pressed. */
  let refocus: number | "document" | null = null;

  $effect(() => {
    void loaded;
    const at = refocus;
    if (at === null || documentElement === undefined) return;
    refocus = null;
    const left = documentElement.querySelectorAll<HTMLElement>("button.held-load");
    const next = at === "document" ? undefined : left[Math.min(at, left.length - 1)];
    (next ?? documentElement).focus();
  });

  /** Loads held images: the placeholder's button at `at` among the
      document's was pressed, or Load all when `at` is null. When the
      keyboard was on what was pressed it stays in the document: on the
      placeholder that took the pressed one's place, or on the document
      itself. */
  function loadHeld(addresses: string[], at: number | null, from: HTMLElement) {
    if (document.activeElement === from) refocus = at ?? "document";
    allowImages(addresses);
  }

  /** A right-click on an image file opens the app's own menu in place of
      the webview's, which cannot save or copy what it shows. */
  function imageMenu(e: MouseEvent, url: string, file: string) {
    e.preventDefault();
    openImageMenu(file, url, e.clientX, e.clientY);
  }

  /** A link in a rendered document opens outside, never in this
      window. */
  function openLink(e: MouseEvent) {
    const anchor = (e.target as Element | null)?.closest("a");
    if (anchor === null || anchor === undefined) return;
    e.preventDefault();
    const href = anchor.getAttribute("href") ?? "";
    if (/^https?:\/\//.test(href)) core().openUrl(href).catch(() => {});
  }

  /** A held image's Load loads its addresses. */
  function onDocumentClick(e: MouseEvent) {
    const target = e.target as HTMLElement | null;
    const button = target?.closest<HTMLElement>("button.held-load");
    const box = button?.closest<HTMLElement>("[data-held]");
    if (button && box && documentElement?.contains(box)) {
      e.preventDefault();
      const addresses = JSON.parse(box.dataset.held ?? "[]") as unknown;
      if (!Array.isArray(addresses)) return;
      const at = [...documentElement.querySelectorAll("button.held-load")].indexOf(button);
      loadHeld(addresses.filter((one): one is string => typeof one === "string"), at, button);
      return;
    }
    openLink(e);
  }
</script>

{#if loaded === null}
  <p class="empty">Reading…</p>
{:else if "gone" in loaded}
  <p class="empty" data-testid="media-gone">This file is gone</p>
{:else if "error" in loaded}
  <p class="empty" data-testid="media-error">{loaded.error}</p>
{:else if "html" in loaded}
  {const html = $derived(loaded.html)}
  {#if loaded.held.length > 1}
    {const all = $derived(loaded.held)}
    {const from = $derived(heldFrom(all))}
    <p class="held-all" data-testid="held-all">
      <span class="held-head">Not loaded</span>
      <span class="held-from">{from}</span>
      <button
        type="button"
        class="held-load"
        aria-label="Load all {from}"
        onclick={(e) => loadHeld(all, null, e.currentTarget)}
        data-testid="held-load-all">Load all</button
      >
    </p>
  {/if}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="document"
    bind:this={documentElement}
    tabindex="-1"
    onclick={onDocumentClick}
    {@attach fromAction(fences, () => html)}
    data-testid="media-document"
  >
    {@html html}
  </div>
{:else if "page" in loaded}
  <MediaPage html={loaded.page} title={alt} page={loaded.from ?? path} {again} {root} />
{:else if "diagram" in loaded}
  {#if drawn === null}
    <p class="empty">Drawing…</p>
  {:else if "error" in drawn}
    <p class="empty" data-testid="media-error">{drawn.error}</p>
  {:else}
    <figure class="diagram" data-testid="media-diagram"><img src={drawn.src} alt={drawn.alt} /></figure>
  {/if}
{:else if loaded.mime === "application/pdf"}
  {#if pdf !== null}
    <embed src={pdf} type="application/pdf" title={alt} />
  {/if}
{:else}
  {const shown = $derived(loaded)}
  <img src={shown.url} {alt} oncontextmenu={(e) => imageMenu(e, shown.url, shown.from ?? path)} data-testid="media-image" />
{/if}

<style>
  img {
    max-width: 100%;
    height: auto;
    border: 1px solid var(--rule);
    border-radius: var(--radius);
    background: var(--bg);
  }

  embed {
    width: 100%;
    height: 70vh;
    border: 1px solid var(--rule);
    border-radius: var(--radius);
  }

  .empty {
    margin: 0;
    font-size: 12.5px;
    color: var(--ink-3);
  }

  /* A block of its own, so an image floated left or right stays inside. */
  .document {
    display: flow-root;
    padding: 4px 0;
    font-size: 13.5px;
    line-height: 1.6;
    color: var(--ink);
    overflow-wrap: anywhere;
  }

  .document :global(h1),
  .document :global(h2),
  .document :global(h3),
  .document :global(h4) {
    line-height: 1.25;
    margin: 1.2em 0 0.5em;
    font-family: inherit;
    font-size: 1.15em;
    letter-spacing: 0;
    text-transform: none;
    color: var(--ink);
    white-space: normal;
  }

  .document :global(h1) {
    font-size: 1.5em;
    margin-top: 0.2em;
  }

  .document :global(h2) {
    font-size: 1.25em;
  }

  .document :global(p),
  .document :global(ul),
  .document :global(ol),
  .document :global(blockquote),
  .document :global(table) {
    margin: 0 0 0.9em;
  }

  .document :global(pre),
  .document :global(code) {
    font-family: var(--mono);
    font-size: 12px;
  }

  .document :global(pre) {
    padding: 10px 12px;
    background: var(--surface-2);
    border: 1px solid var(--rule);
    overflow-x: auto;
    margin: 0 0 0.9em;
  }

  .document :global(code) {
    background: var(--surface-2);
    padding: 1px 4px;
  }

  .document :global(pre code) {
    background: none;
    padding: 0;
  }

  .document :global(blockquote) {
    border-left: 3px solid var(--rule-strong);
    padding-left: 12px;
    color: var(--ink-2);
  }

  /* A table lays its columns out by their words, not by their letters:
     the document wraps anywhere so a long path never widens it, but a
     cell given that freedom is squeezed to one letter a line. A table
     wider than the document scrolls sideways on its own. */
  .document :global(table) {
    border-collapse: collapse;
    display: block;
    max-width: 100%;
    overflow-x: auto;
    overflow-wrap: normal;
  }

  .document :global(th),
  .document :global(td) {
    border: 1px solid var(--rule);
    padding: 4px 8px;
    text-align: left;
  }

  .document :global(a) {
    color: var(--accent);
  }

  /* An image is never wider than the document, and one given a width
     draws in its own proportions, so narrowing it to fit never stretches
     it. */
  .document :global(img) {
    max-width: 100%;
  }

  .document :global(img[width]) {
    height: auto;
  }

  .document:focus {
    outline: none;
  }

  /* An image held back: a quiet note in the image's place, in
     the look of what a presented page lists as not loaded. */
  .document :global(.held),
  .held-all {
    display: inline-grid;
    grid-template-columns: auto minmax(0, 1fr) auto;
    align-items: baseline;
    gap: 2px 8px;
    max-width: 100%;
    box-sizing: border-box;
    margin: 0;
    padding: 6px 10px;
    border: 1px dashed var(--rule-strong);
    border-radius: var(--radius);
    font-size: 12.5px;
    line-height: 1.5;
    color: var(--ink-2);
    vertical-align: middle;
    text-align: left;
  }

  .held-all {
    display: grid;
    border-style: solid;
    border-color: var(--rule);
    margin-bottom: 8px;
  }

  .held-head,
  .document :global(.held-head) {
    font-family: var(--chrome);
    font-size: 10.5px;
    letter-spacing: var(--label-track-tight);
    text-transform: var(--label-case);
    font-weight: 500;
    color: var(--ink-3);
  }

  .document :global(.held-what strong) {
    font-weight: 600;
    color: var(--ink);
  }

  /* Each address on a line of its own under the rest, in full. */
  .document :global(code.held-address) {
    grid-column: 1 / -1;
    padding: 0;
    background: none;
    font-size: 11.5px;
    color: var(--ink);
    overflow-wrap: anywhere;
  }

  .held-all .held-from {
    overflow-wrap: anywhere;
  }

  .held-load,
  .document :global(.held-load) {
    grid-row: 1;
    grid-column: 3;
    font-family: var(--chrome);
    font-size: var(--btn-size);
    font-weight: var(--btn-weight);
    letter-spacing: var(--label-track-tight);
    text-transform: var(--label-case);
    padding: 2px 8px;
    border: 1px solid var(--rule);
    border-radius: var(--radius);
    background: none;
    color: var(--ink-3);
    cursor: pointer;
  }

  .held-load:hover,
  .document :global(.held-load:hover) {
    color: var(--accent);
    border-color: var(--accent);
  }

  .diagram,
  .document :global(figure.diagram) {
    margin: 0;
    overflow: auto;
  }

  .diagram img,
  .document :global(figure.diagram img) {
    max-width: 100%;
    height: auto;
    border: 0;
    border-radius: 0;
    background: none;
  }
</style>
