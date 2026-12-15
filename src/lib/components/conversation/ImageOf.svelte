<script lang="ts">
  import type { IntegratedImage } from "$lib/core";
  import { apart, whole } from "$lib/historyImages";

  /**
   * An image a message carried, drawn. One that came apart from its
   * history is read when it comes within a screen of the view, and stands
   * as an empty frame of its size until then; it is read once while it is
   * drawn, and let go of with it. One that cannot be read says so.
   */

  interface Props {
    image: IntegratedImage;
    alt: string;
    /** The image's source once it can be drawn, null before. */
    src?: string | null;
  }

  let { image, alt, src = $bindable() }: Props = $props();

  /** What was read, for the image it was read for. */
  let read = $state.raw<{ of: IntegratedImage; src: string } | null>(null);
  let unread = $state.raw<IntegratedImage | null>(null);
  let frame = $state<HTMLElement | null>(null);

  let shown = $derived(
    !apart(image) ? `data:${image.mediaType};base64,${image.data}` : read?.of === image ? read.src : null,
  );
  let failed = $derived(unread === image);

  $effect(() => {
    src = shown;
  });

  $effect(() => {
    const now = image;
    const at = frame;
    if (!apart(now) || at === null) return;
    let current = true;
    const load = () => {
      void whole(now).then(
        (found) => {
          if (current) read = { of: now, src: `data:${found.mediaType};base64,${found.data}` };
        },
        () => {
          if (current) unread = now;
        },
      );
    };
    const seen =
      typeof IntersectionObserver === "undefined"
        ? null
        : new IntersectionObserver(
            (entries) => {
              if (!entries.some((entry) => entry.isIntersecting)) return;
              seen?.disconnect();
              load();
            },
            { rootMargin: "100% 0px" },
          );
    if (seen === null) load();
    else seen.observe(at);
    return () => {
      current = false;
      seen?.disconnect();
    };
  });
</script>

{#if shown !== null}
  <img src={shown} {alt} />
{:else if failed}
  <span class="frame failed" role="img" aria-label={alt === "" ? "Could not be read" : `${alt} could not be read`} data-testid="image-unread"
    >Could not be read</span
  >
{:else}
  <span class="frame" role="img" aria-label={alt} aria-busy="true" bind:this={frame} data-testid="image-reading"></span>
{/if}

<style>
  .frame {
    display: grid;
    place-items: center;
    width: var(--image-frame-width, 120px);
    height: var(--image-frame-height, 90px);
    border-radius: var(--radius-sm);
    background: var(--surface-2);
    box-shadow: inset 0 0 0 1px var(--rule);
    padding: 4px;
    box-sizing: border-box;
    text-align: center;
    font-size: var(--conv-fine);
    color: var(--ink-3);
  }
</style>
