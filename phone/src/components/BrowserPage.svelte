<script lang="ts">
  import { untrack } from "svelte";
  import { beforeLock } from "../place.svelte";
  import { dataUrl, type Files, type Presentation } from "../presentations";
  import MediaScreen from "./MediaScreen.svelte";

  let { row, files, place, online, close, shown }: {
    row: Presentation; files: Files; place: string; online: boolean;
    close: () => void; shown: () => void;
  } = $props();

  let stage: HTMLDivElement;
  let still = $state("");
  let live = $state("");
  let status = $state("opening");
  let crop = $state(0);
  let edge = $state(false);
  let hidden = $state(document.hidden);
  let height = $state(0);
  let width = $state(0);
  let tall = false;
  let top = 0;
  let dy = 0;
  let finger: number | null = null;
  let captured = $state<number>();
  let time = $derived(new Date(captured ?? row.at).toLocaleTimeString([], { hour:"2-digit", minute:"2-digit", hour12:false }));
  const streaming = $derived(status === "live");

  $effect(() => {
    const abort = new AbortController();
    void files.open(row.id, row.files[0], online, abort.signal, copy => {
      if (!abort.signal.aborted) still = dataUrl(copy);
    }).catch(() => {});
    return () => abort.abort();
  });

  $effect(() => {
    const unlock = beforeLock(() => hidden = true);
    const resume = files.onResume(() => hidden = document.hidden);
    return () => { unlock(); resume(); };
  });

  $effect(() => {
    if (!online || hidden || !width || !height) {
      status = "offline";
      return;
    }
    const source = files;
    const request = { id:row.id, visit:crypto.getRandomValues(new Uint32Array(1))[0],
      width:Math.round(width), height:Math.round(height) };
    let here = true;
    let timer: ReturnType<typeof setTimeout>;
    let pending = 0;
    status = "opening";
    dy = crop = top = 0;
    live = "";
    captured = undefined;
    edge = tall = false;

    async function pull() {
      if (!here) return;
      const delta = Math.round(dy);
      dy -= delta;
      if (delta) pending = performance.now();
      try {
        const reply = await source.browser({...request, dy:delta});
        if (!here) return;
        if (reply.state === "closed" || reply.state === "stalled") {
          status = reply.state;
          return;
        }
        if (reply.state === "frame") {
          const image = new Image();
          image.src = "data:image/jpeg;base64," + reply.jpeg;
          await image.decode();
          if (!here) return;
          const offset = top + crop - reply.top;
          crop = reply.tall && tall ? Math.max(0, Math.min(request.height, offset)) : 0;
          top = reply.top;
          tall = reply.tall;
          live = image.src;
          captured = Date.now();
          status = "live";
          pending = 0;
          edge = false;
        } else if (pending && performance.now() - pending > 1800) {
          edge = false;
          pending = 0;
        }
        timer = setTimeout(pull, reply.state === "waiting" ? 30 : 0);
      } catch {
        if (here) status = "still";
      }
    }
    untrack(() => void pull());
    return () => {
      here = false;
      clearTimeout(timer);
      void source.browser({...request, stop:true}).catch(() => {});
    };
  });

  function scroll(delta: number) {
    if (!streaming || edge || !delta || !Number.isFinite(delta)) return;
    if (!tall) {
      dy = Math.max(-height, Math.min(height, dy + delta));
      return;
    }
    crop = Math.max(0, Math.min(height, crop + delta));
    if (crop === height || (crop === 0 && delta < 0 && top > 0)) {
      dy = crop === height ? height : -Math.min(height,top);
      edge = true;
    }
  }
  function down(event: PointerEvent) {
    if (!event.isPrimary) return;
    stage.setPointerCapture(event.pointerId);
    finger = event.clientY;
  }
  function move(event: PointerEvent) {
    if (!event.isPrimary || finger === null) return;
    scroll(finger - event.clientY);
    finger = event.clientY;
  }
</script>

<svelte:document onvisibilitychange={() => hidden = document.hidden} />
<MediaScreen title={row.browser ?? ""} subtitle={streaming ? "Streaming from " + place : "From " + place + ", " + time} {close}>
  <div class="page" role="group" aria-label="Browser page" bind:this={stage} bind:clientWidth={width} bind:clientHeight={height}
    onpointerdown={down} onpointermove={move} onpointerup={() => finger = null} onpointercancel={() => finger = null}
    onwheel={event => scroll(event.deltaY)}>
    {#if live || still}
      <img data-testid="browser-picture" src={live || still} alt={row.caption ?? "Page"} onload={shown}
        draggable="false" style:transform={`translateY(${-crop}px)`} />
    {/if}
    {#if edge || status === "opening" || status === "offline"}
      <span role="status">Waiting for the computer</span>
    {/if}
  </div>
  {#if status === "closed" || status === "stalled" || status === "still"}
    <footer role="status">{status === "closed" ? "This page is closed on " + place + "." : status === "stalled" ? place + " stopped painting this page." : "Live viewing is unavailable."}
      {#if !live}This is how it looked at {time}.{/if}</footer>
  {/if}
</MediaScreen>

<style>
  .page { position:relative; flex:1; min-height:0; overflow:hidden; touch-action:none; user-select:none; background:var(--surface); }
  img { display:block; width:100%; pointer-events:none; }
  span { position:absolute; top:50%; left:50%; transform:translate(-50%,-50%); background:var(--surface); padding:7px 14px; border-radius:12px; box-shadow:0 1px 6px #0005; white-space:nowrap; font-size:14px; }
  footer { position:absolute; bottom:0; width:100%; background:var(--deep); padding:12px 14px; border-top:1px solid var(--rule); font-size:14px; color:var(--quiet-ink); }
</style>
