<script lang="ts">
  import { untrack } from "svelte";
  import { fromAction } from "svelte/attachments";
  import ZoomImage from "./ZoomImage.svelte";
  import MediaScreen from "./MediaScreen.svelte";
  import { painted } from "../painted";
  import { drawFences } from "../drawFences";
  import { drawDocument, type ProjectImage } from "$lib/markdown";
  import { resolvedTheme } from "$lib/themePaint.svelte";
  import { core } from "../core";
  import { dataUrl, relativeImage, type Files, type Presented } from "../presentations";

  import { beforeLock, Zoom, type Position } from "../place.svelte";
  let { reached, drawn: up, point, step, text, diagram, files, id, file, online }: {
    /** How far the document has come: shown is with its pictures. */
    reached: (state: "opening" | "waiting" | "shown") => void;
    /** Its text is on screen. */
    drawn: () => void;
    point: Position;
    step?: (by: number) => void; text: string; diagram: boolean; files: Files; id: string; file: Presented; online: boolean;
  } = $props();
  let article: HTMLElement;
  let zoom = $state.raw<HTMLImageElement | null>(null);
  let standalone = $state.raw<HTMLImageElement | null>(null);
  function render(source: string, images: Map<string, ProjectImage>) {
    if (source.length <= 512 * 1024 && !/^(?:[ 	]*>[ 	]*){64}|^[ 	]{128}/m.test(source)) {
      try { return drawDocument(source, images); } catch { /* Display the original text. */ }
    }
    return { html: null, wanted: [] };
  }
  const drawn = $derived(diagram ? { html: "", wanted: [] } : render(text, new Map()));
  const retained = $derived({ source: text, images: new Map<string, ProjectImage>(), bytes: 0 });
  $effect(() => { void text; loaded = null; });
  let loaded = $state<string | null>(null);
  const html = $derived(loaded ?? drawn.html);
  const dark = $derived(resolvedTheme() === "dark");

  $effect(() => {
    const controller = new AbortController();
    const state = retained;
    const images = state.images;
    const source = text;
    const paths = new Map<string, string[]>();
    for (const src of drawn.wanted) {
      const path = relativeImage(src);
      if (!path) continue;
      const names = paths.get(path);
      if (names) names.push(src);
      else if (paths.size < 64) paths.set(path, [src]);
    }

    // Display cache hits while other images are still being checked.
    let frame: number | undefined;
    const reads: Promise<void>[] = [];

    for (const [path, names] of paths) {
      reads.push(files.open(id, file, online, controller.signal, copy => {
        const size = atob(copy.data).length;
        const total = state.bytes - (images.get(names[0])?.size ?? 0) + size;
        if (total > 16 * 1024 * 1024) return;
        state.bytes = total;
        const image = { src: dataUrl(copy), size };
        for (const name of names) images.set(name, image);
        // On disk before the picture is drawn.
        reached("opening");
        arriving = true;
        frame ??= requestAnimationFrame(() => {
          frame = undefined;
          arriving = false;
          loaded = render(source, images).html;
        });
      }, false, path).then(() => {}, () => { /* Keep the image’s alt text on refusal. */ }));
    }
    read = arriving = false;
    void Promise.all(reads).then(() => new Promise(requestAnimationFrame)).then(() => {
      if (!controller.signal.aborted) read = true;
    });
    return () => {
      controller.abort();
      if (frame !== undefined) cancelAnimationFrame(frame);
    };
  });

  $effect(() => {
    void html;
    void text;
    standalone = null;
    fenced = false;
    article.querySelectorAll("img").forEach(img => { img.tabIndex = 0; img.setAttribute("role", "button"); });
    return drawFences(article, dark, diagram ? image => standalone = image : undefined, () => fenced = true);
  });

  $effect(() => { untrack(up); });

  // A picture or a diagram in it can still end the page once the text shows.
  let read = $state(false);
  let fenced = $state(false);
  /** A picture has come and is not in the text yet. */
  let arriving = $state(false);
  $effect(() => {
    if (diagram && standalone) return;
    // The text shows while a picture has yet to arrive, and there is
    // nothing left on the phone that could end the page.
    if (fenced && !arriving) return painted([...article.querySelectorAll("img")], () => reached(read ? "shown" : "waiting"));
  });

  // A diagram occupies its code block's place until it finishes drawing.
  function pictures() {
    return [...article.querySelectorAll("img, pre > code.language-mermaid")];
  }
  function enlarge(image: HTMLImageElement) {
    point.inline = pictures().indexOf(image);
    point.detail = new Zoom();
    zoom = image;
  }
  $effect(() => {
    const index = point.inline;
    if (index === undefined || zoom) return;
    const find = () => {
      const image = pictures()[index];
      if (image instanceof HTMLImageElement) zoom = image;
    };
    find();
    const observer = new MutationObserver(find);
    observer.observe(article, { childList: true, subtree: true });
    return () => observer.disconnect();
  });

  function remember(node: HTMLElement) {
    if (diagram || !node.isConnected || !node.clientHeight) return;
    point.y = node.scrollTop;
    point.x = node.scrollLeft;
  }
  // The gate can close before the browser delivers the last scroll event.
  $effect(() => beforeLock(() => remember(article)));

  function links(node: HTMLElement) {
    if (!diagram) {
      node.scrollTop = point.y;
      node.scrollLeft = point.x;
    }
    function open(event: MouseEvent) {
      if (event.target instanceof HTMLImageElement && !diagram) {
        event.preventDefault();
        enlarge(event.target);
        return;
      }
      const link = (event.target as Element).closest("a");
      if (!link) return;
      event.preventDefault();
      const href = link.getAttribute("href") ?? "";
      if (href.startsWith("#")) {
        let target;
        try { target = decodeURIComponent(href.slice(1)).toLowerCase(); } catch { return; }
        for (const heading of node.querySelectorAll("h1,h2,h3,h4,h5,h6")) {
          const slug = heading.textContent.trim().toLowerCase().replace(/[^\p{L}\p{N} _-]/gu, "").replace(/ +/g, "-");
          if (slug === target) { heading.scrollIntoView(); break; }
        }
      }
      if (/^mailto:/i.test(href) || /^https?:\/\//i.test(href)) void core().openUrl(href).catch(() => {});
    }
    function key(event: KeyboardEvent) {
      if (event.target instanceof HTMLImageElement && ["Enter"," "].includes(event.key)) {
        event.preventDefault();
        enlarge(event.target);
      }
    }
    node.addEventListener("click", open);
    node.addEventListener("keydown", key);
    return { destroy() { node.removeEventListener("click", open); node.removeEventListener("keydown", key); } };
  }
</script>

<article bind:this={article} onscroll={event => remember(event.currentTarget)} {@attach fromAction(links)} data-testid="presented-document" class={{ diagram, hidden: !!standalone }}>
  {#key dark}
    {#if diagram}{#key text}<pre><code class="language-mermaid">{text}</code></pre>{/key}
    {:else if html !== null}{#key html}<div>{@html html}</div>{/key}
    {:else}<pre class="plain">{text}</pre>{/if}
  {/key}
</article>
{#if standalone}
  <div class="zoom" data-zoom><ZoomImage {point} src={standalone.src} alt={standalone.alt} shown={() => reached("shown")} {step} diagram /></div>
{/if}
{#if point.inline !== undefined}
  <MediaScreen title={zoom?.alt || "Image"} subtitle={file.name ?? ""} close={() => { point.inline = undefined; zoom = null; }}>
    {#if zoom}
      <div class="zoom" data-zoom><ZoomImage point={point.detail} src={zoom.src} alt={zoom.alt} /></div>
    {:else}
      <p role="status">Image unavailable.</p>
    {/if}
  </MediaScreen>
{/if}

<style>
  .zoom { flex: 1; min-height: 0; }
  article.hidden { display: none; }
  article .plain { white-space: pre-wrap; }
  article { touch-action: pan-y; flex: 1; min-height: 0; overflow: auto; padding: 18px 20px 52px; font-size: 15px; line-height: 1.5; overflow-wrap: anywhere; }
  article :global(:is(h1,h2,h3,h4)) { line-height: 1.3; font-size: 1.12em; margin: 1em 0 .5em; }
  article :global(h1) { font-size: 1.35em; }
  article :global(> div > :first-child) { margin-top: 0; }
  article :global(p) { margin: .65em 0; }
  article :global(a) { color: var(--accent); }
  article :global(img) { display: block; max-width: 100%; height: auto; margin: 10px auto; }
  article :global(:is(pre,table)) { display: block; max-width: 100%; overflow: auto; }
  article :global(pre:has(> code.language-mermaid:not([data-failed]))) { min-height: 150px; font-size: 0; }
  article :global(pre:has(> code.language-mermaid:not([data-failed]))::before) { content: "Drawing diagram…"; font-size: 14px; }
  article :global(pre) { padding: 10px; background: var(--surface-2); }
  article :global(.held) { color: var(--quiet-ink); }
  article :global(.held > :not(.held-what)) { display: none; }
  .diagram { display: grid; place-items: center; grid-template-columns: minmax(0,1fr); }
</style>
