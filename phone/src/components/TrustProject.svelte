<script lang="ts">
  import ChoiceSheet from "./ChoiceSheet.svelte";

  /** `place` is where a folder that was picked lies. `has` names what a folder that was there before has for the agent, and
      is absent for a folder the phone had made. */
  let { project, place, agent, computer, has, scope, changed, close, accept }: {
    project: string; place?: string; agent: string; computer: string; has?: string[]; scope?: string; changed?: boolean; close: () => void; accept: () => void;
  } = $props();
  const detail = $derived(!has ? `Settings in this folder can run hooks and MCP servers on ${computer}. Trust it if you know who wrote it.`
    : !has.length ? `Settings in this folder can run hooks and MCP servers on ${computer}. It has none now. Trust it if you know who wrote what is in it.`
    : changed ? "This folder’s settings or instructions for agents have changed. It now has:"
    : "This folder has its own settings or instructions for agents:");
</script>

<ChoiceSheet title={`Trust ${project} in ${agent}?`} choices={[]} testid="trust-project"
  confirm={{ place: place && `In ${place} on ${computer}.`, detail, items: has, scope, cancel: "Not now", accept: "Trust and start",
    after: has?.length ? `Settings can run hooks and MCP servers on ${computer} as soon as the session starts, and instructions tell the agent what to do. Trust it if you know who wrote them.` : undefined }}
  onClose={close} onPick={accept} />
