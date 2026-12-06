<script lang="ts">
  import type { Team } from "$lib/core";
  import { flowOf, STEP_NAMES } from "$lib/teamFlow";
  import Icon from "./conversation/Icon.svelte";

  /**
   * A team's flow as it reads before it is picked: each step with who does
   * it and the model it starts on, the approvals under the step whose
   * result they approve, and who else the lead can call. It only shows;
   * the team is changed in Settings.
   */
  interface Props {
    team: Team;
    /** The team's name over the rows. */
    named?: boolean;
    testid?: string;
  }

  let { team, named = true, testid = "team-flow" }: Props = $props();

  let flow = $derived(flowOf(team));
</script>

<div class="flow" data-testid={testid} data-team={team.name}>
  {#if named}<p class="name" data-testid="{testid}-name">{team.name}</p>{/if}
  <div class="rows">
    {#each flow.rows as row, at (at)}
      <div class="row" class:gate={row.step === "approves"} class:todo={row.step === "hand"} data-step={row.step} data-testid="{testid}-row">
        <span class="node" aria-hidden="true"
          >{#if row.step === "approves"}<Icon name="shield" size={12} />{:else}<i class="dot" class:open={row.step === "hand"}></i>{/if}</span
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
</div>

<style>
  .flow {
    --ring: var(--flow-bg, var(--paint-surface));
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
    position: relative;
    display: grid;
    grid-template-columns: 18px 62px minmax(0, 1fr);
    column-gap: 10px;
    align-items: center;
    min-height: 24px;
    padding: 1px 0;
  }

  .row.gate {
    min-height: 22px;
  }

  /* The line the steps hang on, from the first row's middle to the last's. */
  .node {
    align-self: stretch;
    display: grid;
    place-items: center;
    color: var(--ink-3);
  }

  .node::before {
    content: "";
    position: absolute;
    left: 8.5px;
    top: 0;
    bottom: 0;
    width: 1px;
    background: var(--rule-strong);
  }

  .row:first-child .node::before {
    top: 50%;
  }

  .row:last-child .node::before {
    bottom: 50%;
  }

  .node > :global(*) {
    position: relative;
    z-index: 1;
  }

  .node :global(svg) {
    background: var(--ring);
    box-shadow: 0 0 0 2px var(--ring);
  }

  .dot {
    width: 9px;
    height: 9px;
    border-radius: 50%;
    background: var(--ink-2);
    box-shadow: 0 0 0 3px var(--ring);
  }

  .dot.open {
    background: var(--ring);
    box-shadow:
      inset 0 0 0 1.5px var(--ink-3),
      0 0 0 3px var(--ring);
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

  .who {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  code {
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
</style>
