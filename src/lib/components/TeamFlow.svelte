<script lang="ts">
  import type { Team } from "$lib/core";
  import { flowOf, leadWords, STEP_NAMES } from "$lib/teamFlow";
  import Icon from "./conversation/Icon.svelte";

  /**
   * A team's flow as it reads before it is picked: each step with who does
   * it and the model it starts on, the approvals under the step whose
   * result they approve, and who else the lead can call. It only shows;
   * the team is changed in Settings. Under its name, one line says whom
   * the person talks to. Picked in a session already under way, lines
   * under the rows say what picking the team does there.
   */
  interface Props {
    team: Team;
    /** The team's name over the rows, and whom the person talks to. */
    named?: boolean;
    /** What picking it does, a line each, under the rows. */
    notes?: string[];
    testid?: string;
  }

  let { team, named = true, notes = [], testid = "team-flow" }: Props = $props();

  let flow = $derived(flowOf(team));
</script>

<div class="flow" data-testid={testid} data-team={team.name}>
  {#if named}
    <p class="name" data-testid="{testid}-name">{team.name}</p>
    <p class="also says" data-testid="{testid}-says">{leadWords(team)}</p>
  {/if}
  <div class="rows">
    {#each flow.rows as row, at (at)}
      <div class={["row", { gate: row.step === "approves", todo: row.step === "hand" }]} data-step={row.step} data-testid="{testid}-row">
        <span class="node" aria-hidden="true"
          >{#if row.step === "approves"}<Icon name="shield" size={12} />{:else}<i class={["dot", { open: row.step === "hand" }]}></i>{/if}</span
        >
        <span class="step">{STEP_NAMES[row.step]}</span>
        <span class="who"
          >{row.who}{#if row.model !== null}{" · "}{row.model}{/if}{#each row.touches as glob (glob)}<code
              >{glob}</code
            >{/each}</span
        >
      </div>
    {/each}
  </div>
  {#if flow.also.length > 0}
    <p class="also" data-testid="{testid}-also">Can also call {flow.also.join(", ")}</p>
  {/if}
  {#each notes as note, at (at)}
    <p class="also note" data-testid="{testid}-note">{note}</p>
  {/each}
</div>

<style>
  .flow {
    font-family: var(--chrome);
    font-size: 12px;
    color: var(--ink-2);
  }

  .name {
    margin: 0 0 6px;
    font-size: 12.5px;
    font-weight: 600;
    color: var(--ink);
  }

  .rows {
    display: flex;
    flex-direction: column;
  }

  .row {
    --clear: 7px;
    position: relative;
    display: grid;
    grid-template-columns: 18px 62px minmax(0, 1fr);
    column-gap: 10px;
    align-items: center;
    min-height: 24px;
    padding: 1px 0;
  }

  .row.gate {
    --clear: 8px;
    min-height: 22px;
  }

  /* The line the steps hang on, from the first row's middle to the last's.
     It stops short of each node rather than passing under it, so a node
     needs no fill to hide it and reads on any ground. */
  .node {
    align-self: stretch;
    display: grid;
    place-items: center;
    color: var(--ink-3);
  }

  .node::before,
  .node::after {
    content: "";
    position: absolute;
    left: 8.5px;
    width: 1px;
    background: var(--rule-strong);
  }

  .node::before {
    top: 0;
    bottom: calc(50% + var(--clear));
  }

  .node::after {
    top: calc(50% + var(--clear));
    bottom: 0;
  }

  .row:first-child .node::before,
  .row:last-child .node::after {
    display: none;
  }

  .dot {
    box-sizing: border-box;
    width: 9px;
    height: 9px;
    border-radius: 50%;
    background: var(--ink-2);
  }

  .dot.open {
    border: 1.5px solid var(--ink-3);
    background: none;
  }

  .step {
    font-weight: 600;
    color: var(--ink);
    white-space: nowrap;
    letter-spacing: var(--label-track-fine);
    text-transform: var(--label-case);
  }

  :global(:root:not([data-look="modern"])) .step {
    font-size: 10px;
    font-weight: normal;
  }

  .gate .step,
  .todo .step {
    font-weight: 400;
    color: var(--ink-3);
  }

  /* Who, the model and the paths wrap rather than cut, so each can be
     read however narrow the flow stands. */
  .who {
    min-width: 0;
    padding: 3px 0;
    line-height: 1.35;
    overflow-wrap: anywhere;
  }

  code {
    display: inline-block;
    max-width: 100%;
    box-sizing: border-box;
    margin-left: 6px;
    padding: 1px 4px;
    border-radius: var(--radius-sm);
    background: var(--surface);
    font-family: var(--mono);
    font-size: 11px;
    color: var(--ink-2);
  }

  .also {
    margin: 6px 0 0;
    padding-top: 6px;
    border-top: 1px solid var(--divider, var(--rule));
    font-size: 11.5px;
    color: var(--ink-3);
  }

  .says {
    margin: 0 0 8px;
  }

  .note {
    margin-top: 8px;
    padding-top: 7px;
  }

  .note + .note {
    margin-top: 3px;
    padding-top: 0;
    border-top: 0;
  }
</style>
