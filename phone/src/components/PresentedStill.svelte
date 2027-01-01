<script lang="ts">
  import { untrack } from "svelte";
  import { canRunPages, pageProtection, startPage, staticStill } from "../nativePage";
  import { dataUrl, type Copy } from "../presentations";
  import type { Zoom } from "../place.svelte";

  /** The picture of a file where the file itself will be: an image fitted
      as the viewer fits it, a page's `html` laid out as the page is. */
  let { copy, html, point, drawn }: {
    copy: Copy; html: string | null; point: Zoom;
    /** It is on screen. */
    drawn: () => void;
  } = $props();
  const pages = canRunPages();

  function page(frame: HTMLIFrameElement) {
    const source = html!;
    if (!pages) {
      frame.onload = drawn;
      frame.setAttribute("sandbox", "");
      frame.srcdoc = staticStill(source);
      return;
    }
    let port: MessagePort | undefined;
    const stop = startPage(frame, source, channel => {
      port = channel;
      port.onmessage = ({ data }) => { if (data?.drawn === true) drawn(); };
      const { scale, x, y } = untrack(() => point);
      if (scale !== 1 || x || y) port.postMessage({ restore: { scale, x, y } });
    }, true);
    return () => { stop(); port?.close(); };
  }
</script>

{#if html === null}
  <img alt="" src={dataUrl(copy)} draggable="false" onload={drawn} style:transform={`translate(${point.x}px, ${point.y}px) scale(${point.scale})`} />
{:else if pageProtection()}
  {#key html}
    <iframe {@attach page} title="Preview" tabindex="-1" inert referrerpolicy="no-referrer" sandbox=""></iframe>
  {/key}
{/if}

<style>
  img, iframe { display: block; width: 100%; height: 100%; border: 0; pointer-events: none; }
  img { object-fit: contain; }
  iframe { background: white; color-scheme: light; }
</style>
