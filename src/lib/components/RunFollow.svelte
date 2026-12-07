<script lang="ts">
  import { untrack } from "svelte";
  import { followRun } from "$lib/runs.svelte";

  /** Follows a session's run for as long as it is drawn. Draws nothing. */
  let { sessionKey }: { sessionKey: string } = $props();

  $effect(() => {
    const key = sessionKey;
    return untrack(() => followRun(key));
  });
</script>
