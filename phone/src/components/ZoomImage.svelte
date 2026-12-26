<script lang="ts">
  let { src, alt, step, failed }: {
    src: string; alt: string; step?: (by: number) => void; failed?: () => void;
  } = $props();
  let box: HTMLDivElement;
  let swipe: PointerEvent | null = null;
  let picture: HTMLImageElement;
  let scale = $state(1);
  let x = $state(0);
  let y = $state(0);
  const pointers = new Map<number, PointerEvent>();

  function down(event: PointerEvent) {
    if (pointers.size >= 2 || (event.target as Element).closest("button")) return;
    if (pointers.size || scale > 1) swipe = null;
    else swipe = event;
    box.setPointerCapture(event.pointerId);
    pointers.set(event.pointerId, event);
  }

  function gesture() {
    const [a, b = a] = pointers.values();
    const rect = box.getBoundingClientRect();
    return {
      x: (a.clientX + b.clientX - 2 * rect.left - box.clientWidth) / 2,
      y: (a.clientY + b.clientY - 2 * rect.top - box.clientHeight) / 2,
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
    const fit = Math.min(box.clientWidth / naturalWidth, box.clientHeight / naturalHeight);
    const limit = (value: number, pixels: number, viewport: number) => {
      const bound = Math.max(0, (pixels * fit * zoom - viewport) / 2);
      return Math.max(-bound, Math.min(bound, value));
    };
    x = limit(after.x + (x - before.x) * zoom / scale, naturalWidth, box.clientWidth);
    y = limit(after.y + (y - before.y) * zoom / scale, naturalHeight, box.clientHeight);
    scale = zoom;
  }

  function up(event: PointerEvent) {
    if (!swipe || swipe.pointerId !== event.pointerId) return;
    const dx = event.clientX - swipe.clientX;
    if (Math.abs(dx) > Math.max(48, 1.5 * Math.abs(event.clientY - swipe.clientY))) step?.(dx < 0 ? 1 : -1);
    swipe = null;
  }
</script>

<div bind:this={box} role="group" aria-label={alt} onpointerdown={down} onpointermove={move} onpointerup={up}
  onlostpointercapture={(event) => pointers.delete(event.pointerId)}>
  <img bind:this={picture} {src} {alt} onerror={failed} draggable="false" style:transform={`translate(${x}px, ${y}px) scale(${scale})`} />
</div>

<style>
  div { width: 100%; height: 100%; overflow: hidden; touch-action: none; user-select: none; -webkit-touch-callout: none; }
  img { display: block; width: 100%; height: 100%; max-width: none; max-height: none; object-fit: contain; pointer-events: none; }
</style>
