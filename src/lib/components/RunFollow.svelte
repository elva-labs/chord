<script lang="ts">
  import { untrack } from "svelte";
  import { atWork, followRun, readRun, runs } from "$lib/runs.svelte";

  /**
   * Follows a session's run for as long as it is drawn, and reads it again
   * when a turn of any session in it begins or ends, as a change to the
   * files is not told. Draws nothing.
   */
  let { sessionKey }: { sessionKey: string } = $props();

  $effect(() => {
    const key = sessionKey;
    return untrack(() => followRun(key));
  });

  let working = $derived.by(() => {
    const run = runs.of[sessionKey];
    return run == null ? null : atWork(run);
  });
  let before: string | null = null;

  $effect(() => {
    const now = working;
    const key = sessionKey;
    if (before !== null && now !== null && now !== before) untrack(() => void readRun(key));
    before = now;
  });
</script>
