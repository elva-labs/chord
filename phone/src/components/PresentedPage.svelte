<script lang="ts">
  import { untrack } from "svelte";
  import { opaqueFrame } from "../opaqueFrame";
  import { pageAssets } from "../pageAssets";
  import type { Files, Presented, Swipe } from "../presentations";
  import paint from "../pagePaint.js?url&no-inline";

  let { html, files, id, file, online, swipe }: {
    html: string; files: Files; id: string; file: Presented; online: boolean; swipe: Swipe;
  } = $props();
  let frame: HTMLIFrameElement;
  let missed = $state(false);
  let unavailable = $state(false);
  let stopped = $state(false);
  $effect(() => {
    const source = html;
    const send = (data: object) => frame.contentWindow?.postMessage(data, "*");
    const assets = pageAssets(files, id, untrack(() => file), false, send, any => unavailable = any);
    // Recheck the drawing's files without restarting the interpreter.
    $effect(() => assets.connect(online));
    unavailable = missed = stopped = false;
    let worker: Worker | undefined;
    let disposed = false;
    let watchdog: ReturnType<typeof setTimeout>;
    function stop() {
      clearTimeout(watchdog);
      worker?.terminate();
      if (!disposed) stopped = true;
      disposed = true;
    }
    function receive(event: MessageEvent) {
      if (!frame.contentWindow || event.source !== frame.contentWindow) return;
      const data = event.data;
      if (Number.isFinite(data.dx) && Number.isFinite(data.dy)) swipe(data.dx, data.dy, data.end === true);
      else if (data.event) worker?.postMessage(data.event);
      else if (data.miss) missed = true;
      else if (typeof data.url === "string") assets.ask(data.url,data.sheet);
    }
    window.addEventListener("message", receive);
    frame.onload = () => {
      frame.onload = null;
      watchdog = setTimeout(stop, 8000);
      // Bundle the trusted worker and interpreter together. Starting it
      // from a blob avoids resolving worker imports on an app scheme.
      void import("../page.worker.ts?worker&inline").then(({default: Runtime}) => {
        if (disposed) return;
        worker = new Runtime();
        worker.onerror = stop;
        worker.onmessage = ({ data }) => {
          clearTimeout(watchdog);
          if (data.failed) stop();
          else send(data);
        };
        worker.postMessage({ html: source, width: frame.clientWidth, height: frame.clientHeight });
      }).catch(stop);
    };
    opaqueFrame(frame,[paint]);
    return () => {
      disposed = true;
      frame.onload = null;
      window.removeEventListener("message",receive);
      assets.stop();
      clearTimeout(watchdog);
      worker?.terminate();
    };
  });
</script>

<iframe bind:this={frame} title={file.name ?? "Mockup"} data-testid="presented-page" sandbox="allow-scripts"></iframe>
{#if stopped || missed || unavailable}
  <small role="status">{stopped ? "Page scripts stopped." : "Some files couldn’t be loaded."}</small>
{/if}

<style>
  iframe { flex: 1; min-height: 0; width: 100%; border: 0; background: white; }
  small { padding: 6px 12px; color: var(--quiet-ink); background: var(--surface-2); font-size: 13px; }
</style>
