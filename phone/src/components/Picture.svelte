<script lang="ts">
  import { getContext } from "svelte";
  import type { IntegratedImage } from "../core";
  import { accountPhone, phone, words } from "../phone";
  import ImageOf from "$lib/components/conversation/ImageOf.svelte";
  import { HISTORY_IMAGE_POLICY, MissingHistoryImage, type HistoryImagePolicy } from "$lib/historyImages";
  import { pictureOf, UNSHOWABLE } from "../pictures";
  import { openPicture, type OpenPicture } from "../pictures";
  const show = getContext<OpenPicture>(openPicture);

  let { image, name }: { image: IntegratedImage; name: string } = $props();
  const policy = getContext<HistoryImagePolicy>(HISTORY_IMAGE_POLICY);
  const away = $derived(policy.unavailable(image));
  const size = $derived(image.picture);
  const ratio = $derived(size && size.height ? size.width / size.height : 4 / 3);
  const width = $derived(Math.min(160, Math.max(120, 140 * ratio)));
  const height = $derived(Math.min(140, Math.max(64, 160 / ratio)));
  let tile: HTMLButtonElement;
  let visible = $state(false);
  let thumbnail = $state<string | null>(null);
  /** Why the picture never comes, where that is known. */
  let lost = $state<string | null>(null);
  let retrying = $state(false);
  const notice = $derived(lost ?? away ?? (retrying ? "Trying again…" : null));

  $effect(() => {
    if (!size) return;
    const observer = new IntersectionObserver(entries => { visible = entries[entries.length - 1].isIntersecting; });
    observer.observe(tile);
    return () => observer.disconnect();
  });

  $effect(() => {
    if (!size || lost) return;
    if (!visible) {
      thumbnail = null;
      return;
    }
    if (thumbnail) return;
    const online = away === null;
    const scope = accountPhone(phone());
    const controller = new AbortController();
    const { signal } = controller;
    let timer: ReturnType<typeof setTimeout>;
    let delay = 1000;
    async function read() {
      try {
        const part = await pictureOf(scope, image, false, online, signal);
        if (!part || signal.aborted) return;
        const src = `data:${part.mediaType};base64,${part.data}`;
        thumbnail = src;
        retrying = false;
      } catch (error) {
        if (signal.aborted) return;
        if (error instanceof MissingHistoryImage) lost = "Gone from computer.";
        else if (words(error) === UNSHOWABLE) lost = "This image can’t be shown.";
        else {
          retrying = true;
          timer = setTimeout(read, delay);
          delay = Math.min(delay * 2, 60000);
        }
      }
    }
    void read();
    return () => { controller.abort(); clearTimeout(timer); };
  });

</script>

<button bind:this={tile} class="picture" aria-label={lost || !thumbnail ? notice ?? name : name} data-testid="sent-image"
  style:width={size ? `${width}px` : undefined} style:height={size ? `${height}px` : undefined}
  disabled={!thumbnail || lost !== null} onclick={() => thumbnail && show(image, thumbnail)}>
  {#if !size}
    <ImageOf {image} alt={name} bind:src={thumbnail} />
  {:else if thumbnail && !lost}
    <img src={thumbnail} alt={name} />
  {:else}
    <span data-testid={lost || retrying ? "image-unread" : away ? "image-away" : "image-reading"}>{notice ?? ""}</span>
  {/if}
</button>
<style>
  .picture {
    display: grid;
    place-items: center;
    border-radius: var(--radius-sm);
    background: var(--surface-2);
    color: var(--ink-3);
    font-size: var(--conv-fine);
    border: 0;
    padding: 0;
    overflow: hidden;
  }
  .picture :global(img) { display: block; object-fit: contain; max-width: 160px; max-height: 120px; }
  button.picture img { width: 100%; height: 100%; min-height: 0; object-fit: contain; max-height: 100%; }
  span { padding: 4px; line-height: 1.2; overflow-wrap: anywhere; }
</style>
