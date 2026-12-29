<script lang="ts">
  import { Zoom } from "../place.svelte";
  import { painted } from "../painted";
  const local = new Zoom();
  let { point = local, src, alt, diagram = false, failed, shown }: {
    point?: Zoom; diagram?: boolean; src: string; alt: string; step?: (by: number) => void; failed?: () => void;
    /** The picture is on screen. */
    shown?: () => void;
  } = $props();
  let box: HTMLDivElement;

  let picture: HTMLImageElement;

  $effect(() => {
    void src;
    if (!shown) return;
    return painted([picture], shown);
  });

  const pointers = new Map<number, PointerEvent>();

  function down(event: PointerEvent) {
    if (pointers.size >= 2 || (event.target as Element).closest("button")) return;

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
    const { scale, x, y } = point;
    const zoom = Math.max(1, Math.min(8, scale * after.distance / before.distance));
    // Only the visible picture can be panned, excluding its letterbox.
    const { naturalWidth, naturalHeight } = picture;
    if (!naturalWidth || !naturalHeight) return;
    const fit = Math.min(box.clientWidth / naturalWidth, box.clientHeight / naturalHeight);
    const limit = (value: number, pixels: number, viewport: number) => {
      const bound = Math.max(0, (pixels * fit * zoom - viewport) / 2);
      return Math.max(-bound, Math.min(bound, value));
    };
    point.x = limit(after.x + (x - before.x) * zoom / scale, naturalWidth, box.clientWidth);
    point.y = limit(after.y + (y - before.y) * zoom / scale, naturalHeight, box.clientHeight);
    point.scale = zoom;
  }

</script>

<div bind:this={box} data-scale={point.scale} role="group" aria-label={alt} onpointerdown={down} onpointermove={move}
  onlostpointercapture={(event) => pointers.delete(event.pointerId)}>
  <img data-testid={diagram ? "presented-diagram" : undefined} bind:this={picture} {src} {alt} onerror={failed} draggable="false" style:transform={`translate(${point.x}px, ${point.y}px) scale(${point.scale})`} />
</div>

<style>
  div { width: 100%; height: 100%; overflow: hidden; touch-action: none; user-select: none; -webkit-touch-callout: none; }
  img { display: block; width: 100%; height: 100%; max-width: none; max-height: none; object-fit: contain; pointer-events: none; }
</style>
