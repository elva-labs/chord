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
  let address = $state("");
  let tall = false;
  let bottom = false;
  let relay = false;
  let point = {x:0,y:0};
  let wake = () => {};
  let velocity = 0;
  let lastMove = 0;
  let momentum = 0;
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
    dy = 0;
    let backoff = 200;
    let idle = 0;
    let pulling = false;
    wake = () => {
      if (!here || pulling) return;
      clearTimeout(timer);
      timer = setTimeout(pull, 0);
    };
    edge = false;

    async function pull() {
      if (!here || pulling) return;
      pulling = true;
      const delta = Math.round(dy);
      dy -= delta;
      if (delta) pending = performance.now();
      try {
        const reply = await source.browser({...request,...point,dy:delta});
        if (!here) return;
        if (reply.state === "part") throw Error("Incomplete picture");
        if (reply.state === "closed") {
          status = "closed";
          edge = false;
          return;
        }
        if (reply.state === "stalled") throw Error("Capture interrupted");
        if (reply.state === "frame") {
          let {jpeg,more} = reply;
          while (more) {
            const part = await source.browser({...request,offset:jpeg.length});
            if (!here) return;
            if (part.state !== "part" || !part.jpeg || jpeg.length > 256*1024)
              throw Error("Incomplete picture");
            jpeg += part.jpeg;
            more = part.more;
          }
          const image = new Image();
          image.src = "data:image/jpeg;base64," + jpeg;
          await image.decode();
          if (!here) return;
          const offset = top + crop - reply.top;
          crop = reply.tall && tall ? Math.max(0, Math.min(request.height, offset)) : 0;
          top = reply.top;
          address = reply.address;
          bottom = reply.bottom;
          relay = !reply.direct;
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
        idle = reply.state === "waiting" && !pending ? Math.min(idle+1,6) : 0;
        if (reply.state === "frame") backoff = 200;
        timer = setTimeout(pull, Math.round(dy) ? 0 : idle ? 20 * 2**idle : 16);
      } catch (error) {
        if (!here) return;
        edge = false;
        const reason = String((error as {message?:unknown})?.message ?? error);
        if (/unknown method|no such method|unavailable on this computer|unsupported method/i.test(reason)) {
          status = "still";
          return;
        }
        status = "retry";
        request.visit = crypto.getRandomValues(new Uint32Array(1))[0];
        timer = setTimeout(pull,backoff);
        backoff = Math.min(5000,backoff*2);
      } finally {
        pulling = false;
      }
    }
    untrack(() => void pull());
    return () => {
      here = false;
      cancelAnimationFrame(momentum);
      clearTimeout(timer);
      void source.browser({...request, stop:true}).catch(() => {});
    };
  });

  function scroll(delta: number) {
    if (!streaming || !delta || !Number.isFinite(delta)) return;
    if (!tall) {
      dy = Math.max(-height, Math.min(height, dy + delta));
      edge = relay && !(bottom && delta > 0);
      wake();
      return;
    }
    crop = Math.max(0, Math.min(height, crop + delta));
    if (edge) return;
    if ((crop === height && !bottom) || (crop === 0 && delta < 0 && top > 0)) {
      dy = crop === height ? height : -Math.min(height,top);
      edge = true;
      wake();
    }
  }

  function locate(event: MouseEvent) {
    const rect = stage.getBoundingClientRect();
    point = {x:Math.max(0, Math.round(event.clientX-rect.left)),
      y:Math.max(0, Math.round(event.clientY-rect.top+crop))};
  }
  function down(event: PointerEvent) {
    if (!event.isPrimary) return;
    cancelAnimationFrame(momentum);
    stage.setPointerCapture(event.pointerId);
    locate(event);
    finger = event.clientY;
    velocity = 0;
    lastMove = event.timeStamp;
  }
  function move(event: PointerEvent) {
    if (!event.isPrimary || finger === null) return;
    const distance = finger - event.clientY;
    velocity = distance / Math.max(8,event.timeStamp-lastMove);
    lastMove = event.timeStamp;
    scroll(distance);
    finger = event.clientY;
  }
  function up(event: PointerEvent) {
    if (!event.isPrimary || finger === null) return;
    finger = null;
    if (event.pointerType !== "touch" || event.timeStamp-lastMove>100) return;
    let then = performance.now();
    function glide(now:number) {
      const dt = Math.min(40,Math.max(0,now-then));
      then = now;
      velocity *= Math.exp(-dt/240);
      if (Math.abs(velocity)<0.04 || !streaming || (edge && tall)) return;
      scroll(velocity*dt);
      momentum = requestAnimationFrame(glide);
    }
    momentum = requestAnimationFrame(glide);
  }
</script>

<svelte:document onvisibilitychange={() => hidden = document.hidden} />
<MediaScreen title={address || (row.browser ?? "")} subtitle={streaming ? "Streaming from " + place : "From " + place + ", " + time} {close}>
  <div class="page" role="group" aria-label="Browser page" bind:this={stage} bind:clientWidth={width} bind:clientHeight={height}
    onpointerdown={down} onpointermove={move} onpointerup={up} onpointercancel={() => finger = null}
    onwheel={event => {locate(event); scroll(event.deltaY);}}>
    {#if live || still}
      <img data-testid="browser-picture" src={live || still} alt={row.caption ?? "Page"} onload={shown}
        draggable="false" style:transform={`translateY(${-crop}px)`} />
    {/if}
    {#if edge || status === "retry" || status === "opening" || status === "offline"}
      <span role="status">Waiting for the computer</span>
    {/if}
  </div>
  {#if status === "closed" || status === "still"}
    <footer role="status">{status === "closed" ? "This page is closed on " + place + "." : "Live viewing is unavailable."}
      {#if !live}This is how it looked at {time}.{/if}</footer>
  {/if}
</MediaScreen>

<style>
  .page { position:relative; flex:1; min-height:0; overflow:hidden; touch-action:none; user-select:none; background:var(--surface); }
  img { display:block; width:100%; pointer-events:none; }
  span { position:absolute; top:50%; left:50%; transform:translate(-50%,-50%); background:var(--surface); padding:7px 14px; border-radius:12px; box-shadow:0 1px 6px #0005; white-space:nowrap; font-size:14px; }
  footer { position:absolute; bottom:0; width:100%; background:var(--deep); padding:12px 14px; border-top:1px solid var(--rule); font-size:14px; color:var(--quiet-ink); }
</style>
