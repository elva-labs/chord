<script lang="ts">
  import { fromAction } from "svelte/attachments";
  import { resolvedTheme } from "$lib/themePaint.svelte";
  import { pageProtection, pageThumbnail } from "../nativePage";
  import { drawFences } from "../drawFences";
  import { contents, pageExcerpt, dataUrl, kind, type Copy, type Files, type Presented } from "../presentations";
  let { files, id, file, online }: { files: Files; id: string; file: Presented; online: boolean } = $props();
  const viewing = $derived(files.viewing);
  let target: HTMLSpanElement;
  let visible = $state(false);
  let copy = $state.raw<Copy | null>(null);
  $effect(() => {
    const observer = new IntersectionObserver(entries => visible = entries[entries.length - 1].isIntersecting,
      { rootMargin: "140px 0px" });
    observer.observe(target);
    return () => observer.disconnect();
  });
  $effect(() => {
    if (!visible || file.kind === "unsupported") {
      copy = null;
      return;
    }
    if ($viewing) return;
    const controller = new AbortController();
    void files.open(id, file, online, controller.signal, value => copy = value, true).catch(() => {});
    return () => controller.abort();
  });
  let protectedView = $state(pageProtection());
  $effect(() => {
    if (!visible || file.kind !== "page") return;
    const update = () => protectedView = pageProtection();
    window.addEventListener("chord-page-ready", update);
    update();
    return () => window.removeEventListener("chord-page-ready", update);
  });
  const page = $derived(copy && file.kind === "page" && protectedView ? pageThumbnail(contents(copy)) : null);
  function scale(frame: HTMLIFrameElement) {
    const parent = frame.parentElement!;
    const observer = new ResizeObserver(([{contentRect}]) => {
      const ratio = contentRect.width / 800;
      if (!ratio) return;
      frame.style.height = Math.max(600, Math.ceil(contentRect.height / ratio)) + "px";
      frame.style.transform = "scale(" + ratio + ")";
    });
    observer.observe(parent);
    return () => observer.disconnect();
  }
  function preview(node: HTMLElement) {
    return { destroy: drawFences(node, resolvedTheme() === "dark") };
  }
</script>

<span bind:this={target} aria-hidden="true">
  {#if copy && file.kind === "image"}
    <img alt="" src={dataUrl(copy)} />
  {:else if copy && file.kind === "diagram"}
    {#key resolvedTheme()}
      <span class="diagram" {@attach fromAction(preview)}><pre hidden><code class="language-mermaid">{contents(copy)}</code></pre>Diagram</span>
    {/key}
  {:else if copy && file.kind === "page"}
    {#if page?.poster}
      <img alt="" data-testid="page-preview" src={page.poster} />
    {:else if page?.frame}
      {#key page.frame}
        <iframe data-testid="page-preview" title="Page preview" aria-hidden="true" tabindex="-1" inert sandbox=""
          {@attach scale} srcdoc={page.frame} onload={event => event.currentTarget.classList.add("loaded")}></iframe>
      {/key}
    {:else}
      <span class="paper" data-testid="page-preview">{pageExcerpt(copy) || file.name || "Mockup"}</span>
    {/if}
  {:else if copy}
    <span class="paper">{contents(copy).slice(0, 420).replace(/^#+ /gm, "")}</span>
  {:else if kind(file) === "Video"}<b>▶</b>
  {:else}{kind(file)}{/if}
</span>

<style>
  span { position: relative; display: grid; place-items: center; min-width: 0; height: 100%; overflow: hidden; background: var(--surface-2); color: var(--quiet-ink); font-size: 12px; }
  img, b, .paper { width: 100%; height: 100%; }
  iframe { position: absolute; top: 0; left: 0; width: 800px; height: 800px; border: 0; transform-origin: top left; pointer-events: none; opacity: 0; background: white; color-scheme: light; }
  iframe:global(.loaded) { opacity: 1; }
  img { background: white; object-fit: cover; object-position: top; min-height: 0; }
  b { display: grid; place-items: center; background: #23302f; color: white; font-size: 18px; }
  .diagram { width: 100%; }
  .diagram:has(:global(img)) { font-size: 0; grid-template-rows: 100%; }
  .diagram :global(img) { max-width: 100%; height: 100%; object-fit: contain; }
  .paper { display: block; padding: 7%; white-space: pre-wrap; overflow-wrap: anywhere; color: var(--ink); font: var(--paper, 10px)/1.5 var(--sans); }
  .paper::first-line { font-weight: bold; font-size: 1.2em; }
</style>
