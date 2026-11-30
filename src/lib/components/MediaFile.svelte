<script lang="ts">
  import { untrack } from "svelte";
  import { load, type Loaded } from "$lib/media.svelte";
  import { core } from "$lib/core";
  import { fences, namesWeb, renderDiagram } from "$lib/mermaid";
  import MediaPage from "$lib/components/MediaPage.svelte";

  /**
   * One file rendered for the viewer, read where it is: an image at width,
   * a PDF in its own frame, a document rendered, a page in a frame of its
   * own, a diagram drawn. The file is read again whenever `reload` changes,
   * and what is shown is replaced only when the file differs, so an edit
   * shows as it is now and an unchanged image stays still. A file that is
   * gone shows the copy kept of it, or says it is gone.
   *
   * A document's images from the web are held back until the user loads
   * them, one at a time or all at once, and a diagram that names the web
   * until they draw it. What they allowed lasts while this view shows the
   * same file, by address and by diagram source, so the file drawn again
   * after a change keeps what was allowed and holds back any new address.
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

  /** What the user allowed, for the file it was allowed for: the addresses
      of images on the web, and the sources of diagrams that name it. */
  let allowance = $state({ path: "", images: new Set<string>(), diagrams: new Set<string>() });
  let images = $derived(allowance.path === path ? allowance.images : new Set<string>());
  let diagrams = $derived(allowance.path === path ? allowance.diagrams : new Set<string>());

  function allowImages(addresses: string[]) {
    allowance = { path, images: new Set([...images, ...addresses]), diagrams };
  }

  function allowDiagram(source: string) {
    allowance = { path, images, diagrams: new Set([...diagrams, source]) };
  }

  let documentElement = $state<HTMLElement>();

  let loaded = $state<(Loaded & { from?: string }) | null>(null);

  /** The diagram drawn, when the file is one: the SVG, or why not. */
  let drawn = $state<{ svg: string } | { error: string } | null>(null);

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

  /** A diagram file that names the web, held back until the user draws it. */
  let diagramHeld = $derived(
    loaded !== null && "diagram" in loaded && namesWeb(loaded.diagram) && !diagrams.has(loaded.diagram),
  );

  $effect(() => {
    const now = loaded;
    if (now === null || !("diagram" in now) || diagramHeld) return;
    let current = true;
    void renderDiagram(now.diagram).then((picture) => {
      if (current) drawn = picture;
    });
    return () => {
      current = false;
    };
  });

  /** Where the keyboard goes once the document is drawn again after a
      Load pressed from it: the placeholder at that place among those left,
      or the document when none is. */
  let refocus: number | null = null;

  $effect(() => {
    void loaded;
    const at = refocus;
    if (at === null || documentElement === undefined) return;
    refocus = null;
    const left = documentElement.querySelectorAll<HTMLElement>("button.held-load");
    (left[Math.min(at, left.length - 1)] ?? documentElement).focus();
  });

  /** Loads held images: the placeholder's button at `at` among the
      document's was pressed, or Load all when `at` is null. The keyboard
      stays where it was: on the placeholder that took the pressed one's
      place, or on the document. */
  function loadHeld(addresses: string[], at: number | null) {
    if (at !== null && documentElement?.contains(document.activeElement)) refocus = at;
    allowImages(addresses);
  }

  /** A held image's Load loads its addresses. A link in a rendered
      document opens outside, never in this window. */
  function onDocumentClick(e: MouseEvent) {
    const target = e.target as HTMLElement | null;
    const button = target?.closest<HTMLElement>("button.held-load");
    const box = button?.closest<HTMLElement>("[data-held]");
    if (button && box && documentElement?.contains(box)) {
      e.preventDefault();
      const addresses = JSON.parse(box.dataset.held ?? "[]") as unknown;
      if (!Array.isArray(addresses)) return;
      const at = [...documentElement.querySelectorAll("button.held-load")].indexOf(button);
      loadHeld(addresses.filter((one): one is string => typeof one === "string"), at);
      return;
    }
    const anchor = target?.closest("a");
    if (anchor === null || anchor === undefined) return;
    e.preventDefault();
    const href = anchor.getAttribute("href") ?? "";
    if (/^https?:\/\//.test(href)) core().openUrl(href).catch(() => {});
  }
</script>

{#if loaded === null}
  <p class="empty">Reading…</p>
{:else if "gone" in loaded}
  <p class="empty" data-testid="media-gone">This file is gone</p>
{:else if "error" in loaded}
  <p class="empty" data-testid="media-error">{loaded.error}</p>
{:else if "html" in loaded}
  {#if loaded.held.length > 1}
    {@const all = loaded.held}
    <p class="held-all" data-testid="held-all">
      <span class="held-head">Not loaded</span>
      <span>{all.length} images from the web</span>
      <button type="button" class="held-load" onclick={() => loadHeld(all, null)} data-testid="held-load-all"
        >Load all</button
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
    use:fences={{ html: loaded.html, allowed: diagrams, allow: allowDiagram }}
    data-testid="media-document"
  >
    {@html loaded.html}
  </div>
{:else if "page" in loaded}
  <MediaPage html={loaded.page} title={alt} page={loaded.from ?? path} {again} />
{:else if "diagram" in loaded}
  {#if diagramHeld}
    {@const source = loaded.diagram}
    <pre class="source">{source}</pre>
    <div class="held" role="group" aria-label="Diagram not drawn" data-testid="held-diagram">
      <span class="held-head">Not drawn</span>
      <span class="held-what">The diagram above names an address on the web, which drawing it could load</span>
      <button
        type="button"
        class="held-load"
        aria-label="Draw the diagram"
        onclick={() => allowDiagram(source)}
        data-testid="held-draw">Draw</button
      >
    </div>
  {:else if drawn === null}
    <p class="empty">Drawing…</p>
  {:else if "error" in drawn}
    <p class="empty" data-testid="media-error">{drawn.error}</p>
  {:else}
    <figure class="diagram" data-testid="media-diagram">{@html drawn.svg}</figure>
  {/if}
{:else if loaded.mime === "application/pdf"}
  <embed src={loaded.url} type="application/pdf" title={alt} />
{:else}
  <img src={loaded.url} {alt} />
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

  /* An image or a diagram held back: a quiet note in the image's place, in
     the look of what a presented page lists as not loaded. */
  .held,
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

  .document :global(.held-diagram) {
    display: grid;
    margin: -0.5em 0 0.9em;
  }

  .source {
    margin: 0 0 8px;
    padding: 10px 12px;
    font-family: var(--mono);
    font-size: 12px;
    background: var(--surface-2);
    border: 1px solid var(--rule);
    overflow-x: auto;
  }

  .diagram,
  .document :global(figure.diagram) {
    margin: 0;
    overflow: auto;
  }

  .diagram :global(svg),
  .document :global(figure.diagram svg) {
    max-width: 100%;
    height: auto;
  }
</style>
