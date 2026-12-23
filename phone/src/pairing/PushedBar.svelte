<script lang="ts">
  /**
   * The top bar of a screen pushed over Welcome: the way back and the
   * screen's name. Back goes back in the page's history, as the system's
   * back gesture does.
   */
  import Icon from "$lib/components/conversation/Icon.svelte";
  import { back } from "../route.svelte";

  let { title }: { title: string } = $props();
</script>

<header class="top">
  <button class="ib" aria-label="Back" data-testid="back" onclick={back}><Icon name="up" size={20} /></button>
  <b class="tt">{title}</b>
</header>

<style>
  .top {
    flex: none;
    display: flex;
    align-items: center;
    gap: 4px;
    min-height: 52px;
    padding: var(--inset-top) calc(var(--inset-right) + 8px) 0 calc(var(--inset-left) + 6px);
    background: var(--bg);
    color: var(--ink);
  }

  .ib {
    flex: none;
    width: 40px;
    height: 40px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border: 0;
    border-radius: 50%;
    background: none;
    color: var(--ink);
  }

  /* On an iPhone it takes presses over 48 pixels each way. */
  :global(:root[data-platform="iphone"]) .ib {
    position: relative;
  }

  :global(:root[data-platform="iphone"]) .ib::after {
    content: "";
    position: absolute;
    inset: -4px;
  }

  .ib :global(svg) {
    transform: rotate(-90deg);
  }

  .tt {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 17px;
    font-weight: 600;
  }
</style>
