<script lang="ts">
  import { drawFences } from "../drawFences";
  import { drawDocument, type ProjectImage } from "$lib/markdown";
  import { resolvedTheme } from "$lib/themePaint.svelte";
  import { core } from "../core";
  import { dataUrl, type Files, type Presented } from "../presentations";

  let { text, diagram, files, id, file, online }: {
    text: string; diagram: boolean; files: Files; id: string; file: Presented; online: boolean;
  } = $props();
  let article: HTMLElement;
  const drawn = $derived(diagram ? { html: "", wanted: [] } : drawDocument(text, new Map()));
  let loaded = $state<string | null>(null);
  const html = $derived(loaded ?? drawn.html);
  const dark = $derived(resolvedTheme() === "dark");

  $effect(() => {
    loaded = null;
    const controller = new AbortController();
    const images = new Map<string, ProjectImage>();
    const source = text;
    const requests = drawn.wanted.slice(0, 64).map(async src => {
      const path = decodeURIComponent(src).replace(/^\.\//, "");
      if (!path || path.length > 1024 || /[:\\%]/.test(path) || path.split("/").some(part => !part || part.startsWith("."))) return;
      await files.open(id, file, online, controller.signal, copy => {
        images.set(src, { src: dataUrl(copy), size: atob(copy.data).length });
      }, false, path);
    });
    void Promise.allSettled(requests).then(() => {
      if (!controller.signal.aborted && images.size) loaded = drawDocument(source, images).html;
    });
    return () => controller.abort();
  });

  $effect(() => {
    void html;
    void text;
    return drawFences(article, dark);
  });

  function links(node: HTMLElement) {
    function open(event: MouseEvent) {
      const link = (event.target as Element).closest("a");
      if (!link) return;
      event.preventDefault();
      const href = link.getAttribute("href") ?? "";
      if (/^https?:\/\//i.test(href)) void core().openUrl(href).catch(() => {});
    }
    node.addEventListener("click", open);
    return { destroy: () => node.removeEventListener("click", open) };
  }
</script>

<article bind:this={article} use:links data-testid="presented-document" class:diagram>
  {#key dark}
    {#if diagram}{#key text}<pre><code class="language-mermaid">{text}</code></pre>{/key}
    {:else}{@html html}{/if}
  {/key}
</article>

<style>
  article { flex: 1; min-height: 0; overflow: auto; padding: 18px 20px 52px; font-size: 15px; line-height: 1.5; overflow-wrap: anywhere; }
  article :global(:is(h1,h2,h3,h4)) { line-height: 1.3; font-size: 1.12em; margin: 1em 0 .5em; }
  article :global(h1) { font-size: 1.35em; }
  article :global(> :first-child) { margin-top: 0; }
  article :global(p) { margin: .65em 0; }
  article :global(a) { color: var(--accent); }
  article :global(img) { display: block; max-width: 100%; height: auto; margin: 10px auto; }
  article :global(:is(pre,table)) { display: block; max-width: 100%; overflow: auto; }
  article :global(pre) { padding: 10px; background: var(--surface-2); }
  article :global(.held) { color: var(--quiet-ink); }
  article :global(.held > :not(.held-what)) { display: none; }
  .diagram { display: grid; place-items: center; grid-template-columns: minmax(0,1fr); }
</style>
