<script lang="ts">
  /**
   * A page of the phone app: the whole screen, drawn under the system's
   * bars and padded clear of them by the insets the system reports. The
   * page scrolls as a whole when its content is taller than the screen.
   */
  import type { Snippet } from "svelte";

  let { testid, children }: { testid: string; children: Snippet } = $props();
</script>

<main data-testid={testid}>
  {@render children()}
</main>

<style>
  main {
    display: flex;
    flex-direction: column;
    min-height: 100vh;
    min-height: 100dvh;
    padding: calc(var(--inset-top) + 24px) calc(var(--inset-right) + 24px) calc(var(--inset-bottom) + 24px)
      calc(var(--inset-left) + 24px);
    background: var(--bg);
    color: var(--ink);
  }
</style>
