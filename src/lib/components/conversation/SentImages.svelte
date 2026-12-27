<script lang="ts">
  import type { IntegratedImage } from "$lib/core";
  import { getContext } from "svelte";
  import { HISTORY_IMAGE_POLICY, type HistoryImagePolicy } from "$lib/historyImages";
  import ImageOf from "./ImageOf.svelte";

  interface Props {
    /** The images a message carried, in the order they were attached. */
    images: readonly IntegratedImage[];
    /** Opens one at full size in the viewer, by its source and the name it
        is shown under. Without it the images are drawn but not pressed. */
    onOpen?: (picture: { src: string; caption: string }) => void;
  }

  const Tile = getContext<HistoryImagePolicy | undefined>(HISTORY_IMAGE_POLICY)?.tile;
  let { images, onOpen }: Props = $props();

  /** The source of each image drawn, by its place, once it can be. */
  let sources = $state<(string | null)[]>([]);
</script>

<div class={["images", { desktop: !Tile }]}>
  {#each images as image, at (at)}
    {const name = $derived(`Open image ${at + 1} of ${images.length}`)}
    {#if image.data === "" && image.ref === undefined}
      <span class="gone" data-testid="sent-image-gone">Image {at + 1} is no longer available</span>
    {:else if Tile}
      {#key image.picture?.id ?? image}<Tile {image} {name} />{/key}
    {:else if onOpen === undefined}
      <ImageOf {image} alt="Attached image {at + 1}" bind:src={sources[at]} />
    {:else}
      <!-- Walked with the thread's other controls: the arrows reach it. -->
      <button
        class="thumb"
        tabindex="-1"
        data-thread-item
        aria-label={name}
        title={name}
        disabled={!sources[at]}
        onclick={() => {
          const src = sources[at];
          if (src) onOpen({ src, caption: images.length === 1 ? "Sent image" : `Sent image ${at + 1} of ${images.length}` });
        }}
        data-testid="sent-image"><ImageOf {image} alt="" bind:src={sources[at]} /></button
      >
    {/if}
  {/each}
</div>

<style>
  .images {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin-bottom: 6px;
  }

  .desktop :global(img) {
    display: block;
    max-width: 160px;
    max-height: 120px;
    border-radius: var(--radius-sm);
    object-fit: cover;
  }

  .thumb {
    --image-frame-width: 160px;
    --image-frame-height: 120px;
    padding: 0;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    cursor: pointer;
  }

  .thumb:hover :global(img) {
    opacity: 0.85;
  }

  .gone {
    align-self: center;
    font-size: var(--conv-fine);
    color: var(--ink-3);
  }
</style>
