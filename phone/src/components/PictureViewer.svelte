<script lang="ts">
  import { onMount } from "svelte";
  import Icon from "$lib/components/conversation/Icon.svelte";
  import { demo, strip } from "../demo/demo.svelte";
  import Strip from "../demo/Strip.svelte";
  import { endDemo } from "../pairing.svelte";
  import { covered } from "../route.svelte";

  let { src, status, close }: { src: string; status: string | null; close: () => void } = $props();
  let dialog: HTMLDialogElement;
  let picture: HTMLImageElement;
  let scale = $state(1);
  let x = $state(0);
  let y = $state(0);
  const pointers = new Map<number, PointerEvent>();

  onMount(() => {
    const uncover = covered(close);
    dialog.showModal();
    strip.inDialog = demo() !== null;
    return () => {
      strip.inDialog = false;
      dialog.close();
      uncover();
    };
  });

  function down(event: PointerEvent) {
    if (pointers.size >= 2 || (event.target as Element).closest("button")) return;
    dialog.setPointerCapture(event.pointerId);
    pointers.set(event.pointerId, event);
  }

  function gesture() {
    const [a, b = a] = pointers.values();
    return {
      x: (a.clientX + b.clientX - dialog.clientWidth) / 2,
      y: (a.clientY + b.clientY - dialog.clientHeight) / 2,
      distance: Math.max(1, Math.hypot(a.clientX - b.clientX, a.clientY - b.clientY)),
    };
  }

  function move(event: PointerEvent) {
    if (!pointers.has(event.pointerId)) return;
    const before = gesture();
    pointers.set(event.pointerId, event);
    const after = gesture();
    const zoom = Math.max(1, Math.min(8, scale * after.distance / before.distance));
    // Only the visible picture can be panned, excluding its letterbox.
    const { naturalWidth, naturalHeight } = picture;
    if (!naturalWidth || !naturalHeight) return;
    const fit = Math.min(dialog.clientWidth / naturalWidth, dialog.clientHeight / naturalHeight);
    const limit = (value: number, pixels: number, viewport: number) => {
      const bound = Math.max(0, (pixels * fit * zoom - viewport) / 2);
      return Math.max(-bound, Math.min(bound, value));
    };
    x = limit(after.x + (x - before.x) * zoom / scale, naturalWidth, dialog.clientWidth);
    y = limit(after.y + (y - before.y) * zoom / scale, naturalHeight, dialog.clientHeight);
    scale = zoom;
  }
</script>

<dialog bind:this={dialog} aria-label="Sent image" data-testid="picture-viewer"
  oncancel={(event) => { event.preventDefault(); close(); }}
  onpointerdown={down} onpointermove={move} onlostpointercapture={(event) => pointers.delete(event.pointerId)}>
  <img bind:this={picture} {src} alt="Full size attachment" draggable="false" style:transform={`translate(${x}px, ${y}px) scale(${scale})`} />
  <button aria-label="Close image" onclick={close} data-testid="close-image"><Icon name="x" size={22} /></button>
  {#if demo()}<Strip leave={endDemo} />{/if}
  {#if status}<p role="status">{status}</p>{/if}
</dialog>

<style>
  dialog {
    position: fixed;
    inset: 0;
    width: 100%;
    height: 100%;
    max-width: none;
    max-height: none;
    padding: 0;
    margin: 0;
    border: 0;
    overflow: hidden;
    background: #101113;
    color: white;
    touch-action: none;
    user-select: none;
    -webkit-touch-callout: none;
  }
  dialog img {
    display: block;
    width: 100%;
    height: 100%;
    max-width: none;
    max-height: none;
    object-fit: contain;
    pointer-events: none;
  }
  button, p {
    position: absolute;
    background: #17181bd9;
    color: white;
    border-radius: 24px;
  }
  button {
    display: grid;
    place-items: center;
    top: calc(var(--inset-top) + 10px);
    right: calc(var(--inset-right) + 12px);
    width: 48px;
    height: 48px;
    border: 1px solid #ffffff36;
  }
  p {
    bottom: calc(var(--inset-bottom) + 12px);
    left: 50%;
    transform: translateX(-50%);
    width: max-content;
    max-width: 90%;
    padding: 8px 14px;
    font-size: 13px;
  }
</style>
