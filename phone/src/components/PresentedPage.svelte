<script lang="ts">
  import { untrack } from "svelte";
  import { pageProtection, canRunPages, markPage, pageMessages, startPage, staticPage } from "../nativePage";
  import { pageIsDark } from "../screen.svelte";
  import { pageAssets } from "../pageAssets";
  import type { Files, Presented, Swipe } from "../presentations";

  import { beforeLock, type Position } from "../place.svelte";
  let { shown, drawn, point, html, files, id, file, online, swipe }: {
    /** The page is up. */
    shown: () => void;
    /** What it holds is on screen. */
    drawn: () => void;
    point: Position;
    html: string; files: Files; id: string; file: Presented; online: boolean; swipe: Swipe;
  } = $props();
  let frame: HTMLIFrameElement;
  let link = $state(false);
  let missed = $state(false);
  let unavailable = $state(false);
  let stopped = $state(false);
  let retry = $state(false);
  const supported = canRunPages();
  let protectedView = $state(pageProtection());
  $effect(() => {
    const update = () => protectedView = pageProtection();
    window.addEventListener("chord-page-ready", update);
    update();
    return () => window.removeEventListener("chord-page-ready", update);
  });
  $effect(() => {
    if (!protectedView) return;
    const source = html;
    const clear = supported && markPage(JSON.stringify([id,file.index]), retry);
    link = unavailable = missed = false;
    stopped = !clear;
    frame.onload = null;
    if (!clear) {
      frame.setAttribute("sandbox", "");
      frame.onload = () => {
        shown();
        requestAnimationFrame(() => requestAnimationFrame(drawn));
      };
      frame.srcdoc = staticPage(source);
      return;
    }
    let port: MessagePort | undefined;
    let late: ReturnType<typeof setTimeout> | undefined;
    const assets = pageAssets(files, id, untrack(() => file), false,
      (data, transfer) => port?.postMessage(data, transfer ?? []), any => unavailable = any);
    $effect(() => assets.connect(online));
    const location = untrack(() => point);
    // Only the latest place of a frame is kept.
    let latest: { x: number; y: number; scale: number } | undefined;
    const settle = () => {
      if (latest) Object.assign(location, latest);
      latest = undefined;
    };
    const receive = pageMessages(assets, swipe, () => missed = true, () => link = true, place => {
      if (!latest) requestAnimationFrame(settle);
      latest = place;
      if (document.hidden) settle();
    }, drawn);
    const stopReading = beforeLock(settle);
    const stop = startPage(frame, source, channel => {
      port = channel;
      port.onmessage = receive;
      port.postMessage({dark:pageIsDark(document.documentElement.dataset.theme ?? null, matchMedia("(prefers-color-scheme: dark)").matches)});
      const { scale, x, y } = location;
      if (scale !== 1 || x || y) port.postMessage({ restore: { scale, x, y } });
      // A page that ends the app from here on opens with its scripts off.
      shown();
      // One whose scripts keep it from telling is shown as far as it came.
      late = setTimeout(drawn, 10_000);
    });
    frame.removeAttribute("srcdoc");
    return () => {
      clearTimeout(late);
      stop();
      stopReading();
      port?.close();
      assets.stop();
      clear();
    };
  });
</script>

<iframe bind:this={frame} title={file.name ?? "Mockup"} data-testid="presented-page" sandbox="allow-scripts" referrerpolicy="no-referrer"></iframe>
{#if protectedView === false}
  <small role="status">This page can’t be shown because network restrictions failed.</small>
{:else if protectedView === undefined}
  <small role="status">Waiting for the web view’s network restrictions.</small>
{:else if stopped}
  <small role="status">
    {#if supported}
      Page scripts are off after an interrupted opening.
      <button onclick={() => retry = true}>Run scripts</button>
    {:else}
      Page scripts are off on this WebView.
    {/if}
  </small>
{:else if link}
  <small role="status">This link goes nowhere here.</small>
{:else if missed || unavailable}
  <small role="status">Some files couldn’t be loaded.</small>
{/if}

<style>
  iframe { flex: 1; min-height: 0; width: 100%; border: 0; background: white; }
  /* They show over the picture a page opens on. */
  small { position: relative; z-index: 1; padding: 6px 12px; color: var(--quiet-ink); background: var(--surface-2); font-size: 13px; }
  button { color: var(--accent); background: transparent; border: 0; min-height: 44px; font: inherit; }
</style>
