<script lang="ts">
  import ChoiceSheet from "./ChoiceSheet.svelte";

  let { project, agent, computer, close, accept }: {
    project: string; agent: string; computer: string; close: () => void; accept: () => void;
  } = $props();
</script>

<ChoiceSheet title={`Trust ${project} in ${agent}?`} choices={[]} testid="trust-project"
  confirm={{ detail: `Settings in this folder can run hooks and MCP servers on ${computer}. Trust it if you know who wrote it.`, cancel: "Not now", accept: "Trust and start" }}
  onClose={close} onPick={accept} />
