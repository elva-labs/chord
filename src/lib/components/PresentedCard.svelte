<script lang="ts">
  import { load, type Loaded, type MediaItem } from "$lib/media.svelte";
  import { showMedia } from "$lib/files.svelte";
  import Icon from "./conversation/Icon.svelte";
  let { item }: { item: MediaItem } = $props();
  let preview = $state<Loaded | null>(null);
  let file = $derived(item.files[0] ?? "");
  let name = $derived(file.split(/[\\/]/).at(-1) ?? file);
  let kind = $derived(/\.html?$/i.test(file) ? "HTML page" : /\.md$/i.test(file) ? "Markdown" : /\.pdf$/i.test(file) ? "PDF" : /\.(png|jpe?g|gif|webp|svg)$/i.test(file) ? "Image" : "Document");
  $effect(() => {
    item.at;
    let alive = true;
    void load(file, item.project, () => !alive).then(found => { if (alive) preview = found; });
    return () => { alive = false; };
  });
  let page = $derived(preview && "page" in preview ? `<meta http-equiv="Content-Security-Policy" content="default-src 'none';style-src 'unsafe-inline';img-src data:">${preview.page}` : null);
</script>
<div class="presented-card" data-testid="presented-card">
  <div class="thumbnail" aria-hidden="true" inert>
    {#if preview && "url" in preview && preview.mime.startsWith("image/")}<img src={preview.url} alt=""/>
    {:else if page}<iframe title="Presented page thumbnail" sandbox="" srcdoc={page} tabindex="-1"></iframe>
    {:else}<Icon name="page-text" size={26}/>{/if}
  </div>
  <div class="words"><b>{name}</b><span>Presented · {kind}</span></div>
  <button onclick={() => showMedia(item)} data-testid="presented-open">Open</button>
</div>
<style>
  .presented-card { display: flex; align-items: center; gap: 12px; margin: 10px 0 2px; padding: 9px 10px; border: 1px solid var(--rule); border-radius: 10px; background: var(--surface-2); font: 13px/1.4 var(--chrome); }
  .thumbnail { flex: none; width: 76px; height: 50px; border-radius: 6px; border: 1px solid var(--rule); background: var(--surface); overflow: hidden; display: grid; place-items: center; color: var(--ink-3); position: relative; }
  .thumbnail img { width: 100%; height: 100%; object-fit: cover; }
  iframe { position: absolute; width: 380px; height: 250px; transform: scale(.2); transform-origin: top left; border: 0; pointer-events: none; left: 0; top: 0; }
  .words { flex: 1; min-width: 0; }
  b { display: block; color: var(--ink); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-weight: 600; }
  .words span { display: block; color: var(--ink-3); font-size: calc(12px * var(--text-scale, 1)); }
  button { flex: none; height: 26px; padding: 0 10px; border-radius: 7px; border: 1px solid var(--rule-strong); background: none; color: var(--ink); font: inherit; cursor: pointer; }
  button:hover { background: var(--surface-2); }
</style>
