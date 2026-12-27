<script lang="ts">
  import type { Job } from "../projects.svelte";
  let { job, away = false, cancel }: { job: Job; away?: boolean; cancel?: () => void } = $props();
</script>

<button data-testid="clone-progress" class={{ away, listed: !!cancel }} disabled={away || !cancel} onclick={cancel}>
  Cloning{cancel ? "" : " " + job.name}, {job.percent}%{away ? " when last seen" : ""}
  <span><i style:width={job.percent + "%"}></i></span>
</button>

<style>
  button { flex: none; width: 100%; padding: 8px 4px; background: none; border: 0; color: var(--ink-2); font: inherit; font-size: 13.5px; text-align: left; overflow-wrap: anywhere; opacity: 1; }
  .listed { padding: 4px 10px 10px 30px; min-height: 48px; }
  .away { opacity: .62; }
  span { display: block; height: 4px; margin-top: 6px; border-radius: 2px; background: var(--rule-strong); overflow: hidden; }
  i { display: block; height: 100%; background: var(--accent); }
</style>
