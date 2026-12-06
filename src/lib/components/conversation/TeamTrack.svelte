<script lang="ts">
  import type { Team } from "$lib/core";
  import { trackOf } from "$lib/teamFlow";
  import TeamFlow from "../TeamFlow.svelte";
  import Icon from "./Icon.svelte";

  /**
   * The team a new session will lead, over the composer before the first
   * message: its flow as one line, Plan and who plans, the approvals of the
   * plan, Build and who builds, the approvals of the change, Hand over.
   * Opened, it is the team's flow row by row.
   */
  interface Props {
    team: Team;
  }

  let { team }: Props = $props();

  let open = $state(false);
  let stops = $derived(trackOf(team));
</script>

<div class="tbox" class:open data-testid="team-track">
  <button
    type="button"
    class="toggle"
    aria-expanded={open}
    aria-label="{team.name}: {open ? 'hide' : 'show'} its flow"
    onclick={() => (open = !open)}
    title={open ? "Hide the team's flow" : "Show the team's flow"}
    data-testid="team-track-toggle"
  >
    <span class="track">
      {#each stops as stop, at (at)}
        {#if at > 0}<i class="ln" aria-hidden="true"></i>{/if}
        {#if stop.kind === "step"}
          <span class="s" data-testid="team-track-stop">{stop.name}{#if stop.who !== null}<em>{stop.who}</em>{/if}</span>
        {:else}
          <span class="s g" title="{stop.count} {stop.count === 1 ? 'approval' : 'approvals'}" data-testid="team-track-stop"
            ><Icon name="shield" size={12} />{stop.count}</span
          >
        {/if}
      {/each}
    </span>
    <span class="tg"><Icon name={open ? "down" : "upc"} size={12} /></span>
  </button>
  {#if open}
    <div class="flow"><TeamFlow {team} named={false} testid="team-track-flow" /></div>
  {/if}
</div>

<style>
  .tbox {
    position: relative;
    max-width: 740px;
    margin: 0 auto 6px;
    border-radius: calc(var(--radius) + 5px);
    background: var(--clear-surface);
    box-shadow: inset 0 0 0 1px var(--divider, var(--rule));
    font-family: var(--chrome);
  }

  .tbox.open .toggle {
    border-bottom: 1px solid var(--divider, var(--rule));
    border-radius: calc(var(--radius) + 5px) calc(var(--radius) + 5px) 0 0;
  }

  .toggle {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
    padding: 6px 10px 6px 8px;
    border: 0;
    border-radius: calc(var(--radius) + 5px);
    background: none;
    font: inherit;
    font-size: var(--conv-meta);
    letter-spacing: normal;
    text-transform: none;
    color: var(--ink-2);
    white-space: nowrap;
    text-align: left;
    cursor: pointer;
  }

  .track {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    overflow: hidden;
  }

  .s {
    flex: none;
    display: inline-flex;
    align-items: center;
    gap: 4px;
    height: 20px;
    padding: 0 8px;
    border-radius: calc(var(--radius) * 4);
    box-shadow: inset 0 0 0 1px var(--rule);
    font-size: var(--label-size);
    letter-spacing: var(--label-track-fine);
    text-transform: var(--label-case);
    color: var(--ink-3);
    font-variant-numeric: tabular-nums;
  }

  .s.g {
    padding: 0 7px 0 5px;
  }

  .s em {
    font-style: normal;
    color: var(--ink-2);
    text-transform: none;
    letter-spacing: 0;
  }

  .ln {
    flex: none;
    width: 8px;
    height: 1px;
    background: var(--rule-strong);
  }

  .tg {
    flex: none;
    color: var(--ink-3);
  }

  .flow {
    --flow-bg: var(--clear-surface);
    padding: 6px 12px 8px;
  }
</style>
