<script lang="ts">
  import { getContext } from "svelte";
  import type { IntegratedImage } from "$lib/core";
  import { apart, whole, MissingHistoryImage, HISTORY_IMAGE_POLICY, type HistoryImagePolicy } from "$lib/historyImages";

  /** A history image, read near the view. A phone retries while its
      computer is reachable and explains why no local image is available. */
  interface Props {
    image: IntegratedImage;
    alt: string;
    src?: string | null;
  }
  let { image, alt, src = $bindable() }: Props = $props();
  const policy = getContext<HistoryImagePolicy | undefined>(HISTORY_IMAGE_POLICY);
  let read = $state.raw<{ of: IntegratedImage; src: string } | null>(null);
  let unread = $state.raw<IntegratedImage | null>(null);
  let frame = $state<HTMLElement | null>(null);
  let visible = $state.raw<IntegratedImage | null>(null);
  let attempt = $state(0);
  let missing = $state.raw<IntegratedImage | null>(null);
  const failureText = $derived(missing === image ? "The conversation no longer holds this image." : policy ? "Could not load from the computer. Trying again…" : "Could not be read");
  const away = $derived(apart(image) ? policy?.unavailable(image) ?? null : null);
  const shown = $derived(!apart(image) ? `data:${image.mediaType};base64,${image.data}` : read?.of === image ? read.src : null);

  $effect(() => { src = shown; });
  $effect(() => {
    const now = image;
    const at = frame;
    if (!apart(now) || at === null) return;
    const seen = typeof IntersectionObserver === "undefined" ? null : new IntersectionObserver((entries) => {
      if (!entries.some((entry) => entry.isIntersecting)) return;
      visible = now;
      seen?.disconnect();
    }, { rootMargin: "100% 0px" });
    if (seen === null) visible = now;
    else seen.observe(at);
    return () => seen?.disconnect();
  });
  $effect(() => {
    const now = image;
    const tries = attempt;
    if (!apart(now) || visible !== now || away !== null || read?.of === now || missing === now) return;
    let current = true;
    let retry: ReturnType<typeof setTimeout> | undefined;
    void whole(now).then((found) => {
      if (current) read = { of: now, src: `data:${found.mediaType};base64,${found.data}` };
    }, (error: unknown) => {
      if (!current) return;
      unread = now;
      if (error instanceof MissingHistoryImage) missing = now;
      else if (policy) retry = setTimeout(() => { attempt += 1; }, Math.min(60_000, 1000 * 2 ** Math.min(tries, 6)));
    });
    return () => { current = false; clearTimeout(retry); };
  });
</script>

<span
  bind:this={frame}
  class:frame={shown === null}
  class:loaded={shown !== null}
  role={shown === null ? "img" : undefined}
  aria-label={shown !== null ? undefined : away ?? (unread === image ? (policy || missing === image ? failureText : alt === "" ? "Could not be read" : `${alt} could not be read`) : alt)}
  aria-busy={shown === null && away === null && unread !== image ? "true" : undefined}
  data-testid={shown !== null ? undefined : away !== null ? "image-away" : unread === image ? "image-unread" : "image-reading"}
>
  {#if shown !== null}
    <img src={shown} {alt} />
  {:else if away !== null}
    {away}
  {:else if unread === image}
    {failureText}
  {/if}
</span>

<style>
  .loaded { display: contents; }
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
