<script lang="ts">
  /**
   * The drawn chevron a fold turns: pointing right while folded, down while
   * open, in a cell as wide as the glyph. It takes its colour from where it
   * stands.
   */
  import Icon from "$lib/components/conversation/Icon.svelte";

  interface Props {
    open: boolean;
    size?: number;
    /** Whether it turns over a moment rather than at once. A row in a
        long list turns at once: WebKit lays the whole list out again on
        every frame of a turn. */
    turns?: boolean;
  }

  let { open, size = 12, turns = true }: Props = $props();
</script>

<span class="chevron" class:open class:turns style:width="{size}px" aria-hidden="true"
  ><Icon name="chev" {size} /></span
>

<style>
  .chevron {
    flex: none;
    display: grid;
    place-items: center;
  }

  .chevron :global(svg) {
    stroke-width: 1.6;
  }

  .chevron.turns :global(svg) {
    transition: transform 0.14s ease-out;
  }

  .chevron.open :global(svg) {
    transform: rotate(90deg);
  }

  @media (prefers-reduced-motion: reduce) {
    .chevron.turns :global(svg) {
      transition: none;
    }
  }
</style>
