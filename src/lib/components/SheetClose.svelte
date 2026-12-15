<script lang="ts">
  /** The × that closes a dialog drawn in the settings' look, as Escape does. */
  let { onclick, testid }: { onclick: () => void; testid: string } = $props();
</script>

<button class="s-x" {onclick} aria-label="Close" title="Close (Esc)" data-testid={testid}>
  <svg viewBox="0 0 12 12" width="12" height="12" aria-hidden="true"
    ><path d="M2.5 2.5l7 7m0-7l-7 7" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" /></svg
  >
</button>
