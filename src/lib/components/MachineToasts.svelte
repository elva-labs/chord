<script lang="ts">
  /**
   * What the window says of a machine's Chord, once per machine, at the
   * window's top right under the panes' heads: an update waiting there, a
   * daemon too old for this app or newer than it, and the restart while it
   * runs. Drawn as the hooks offer is, one card per machine, stacked. Later
   * puts one away until what it says changes; one goes by itself once what
   * it says is no longer true.
   */
  import AskCard from "$lib/components/AskCard.svelte";
  import AskChoices, { type AskChoice } from "$lib/components/AskChoices.svelte";
  import MachineTag from "$lib/components/MachineTag.svelte";
  import OffWord from "$lib/components/OffWord.svelte";
  import UpdateCommand from "$lib/components/UpdateCommand.svelte";
  import { machines, putAway, putToastAway, restartingOn, stateOf, updateCommands } from "$lib/machines.svelte";
  import { askRestart, blockedOn, machineName, reconnect, runningOn, tryNow, whatRuns } from "$lib/reconnect.svelte";
  import { atStart } from "$lib/relay.svelte";
  import { openRemoteMachines } from "$lib/settings.svelte";

  type Kind = "waiting" | "restart" | "update" | "newer" | "restarting";

  /** The machines with something to say, in the order they were heard. */
  let shown = $derived(
    Object.keys({ ...machines.heard, ...machines.restarting }).flatMap((host): { host: string; kind: Kind }[] => {
      if (restartingOn(host)) return [{ host, kind: "restarting" }];
      if (putAway(host)) return [];
      const state = stateOf(host);
      if (state === "waiting" && reconnect.hosts[host] === undefined) return [{ host, kind: "waiting" }];
      const blocked = blockedOn(host);
      return blocked === null ? [] : [{ host, kind: blocked }];
    }),
  );

  /** "runs" for one, "run" for several. */
  function verb(what: string, one: string, many: string): string {
    return /^1 /.test(what) && !what.includes(" and ") ? one : many;
  }

  function title(host: string, kind: Kind): string {
    const name = machineName(host);
    if (kind === "waiting") return `Update waiting on ${name}`;
    if (kind === "restarting") return `Restarting Chord on ${name}`;
    if (kind === "restart") return `${atStart(name)} needs a restart`;
    if (kind === "update") return `Chord on ${name} is too old`;
    return `${atStart(name)} runs a newer Chord`;
  }

  function factOf(host: string, kind: Kind): string {
    const name = machineName(host);
    const heard = machines.heard[host];
    const version = heard?.version ?? "";
    const waiting = heard?.waiting ?? "";
    if (kind === "waiting") {
      const runs = whatRuns(host);
      return runs === null
        ? `Chord ${waiting} is there. It updates by itself once nothing runs there.`
        : `Chord ${waiting} is there. ${runs} ${verb(runs, "runs", "run")} on ${version} until ${verb(runs, "it ends", "they end")}, then it updates by itself.`;
    }
    if (kind === "restart") {
      const runs = runningOn(host);
      const keep =
        runs === null ? "" : ` Its ${runs.what} ${verb(runs.what, "keeps", "keep")} running meanwhile.`;
      return `It runs Chord ${version}, too old for this app; ${waiting} is there and starts on Restart.${keep}`;
    }
    if (kind === "update") return `${atStart(name)} has Chord ${version}, too old for this app. Run this on ${name} to update it:`;
    return `${atStart(name)} runs Chord ${version}, newer than this app. Update Chord here to use it.`;
  }

  /** What stops, said while it does. */
  function progress(host: string): string {
    const restart = machines.restarting[host];
    if (restart === undefined) return "";
    const parts = [
      restart.sessions > 0 ? `${restart.sessions} ${restart.sessions === 1 ? "session" : "sessions"}` : null,
      restart.shells > 0 ? `${restart.shells} ${restart.shells === 1 ? "shell" : "shells"}` : null,
    ].filter((part) => part !== null);
    return parts.length === 0 ? `Starting Chord ${restart.to}` : `Stopping ${parts.join(" and ")}`;
  }

  function choices(host: string, kind: Kind): AskChoice[] {
    const later: AskChoice = {
      id: "later",
      label: "Later",
      testid: "machine-toast-later",
      quiet: true,
      run: () => putToastAway(host),
    };
    if (kind === "waiting" || kind === "restart")
      return [
        { id: "restart", label: "Restart…", testid: "machine-toast-restart", run: () => askRestart(host) },
        later,
      ];
    return [{ id: "try", label: "Try again", testid: "machine-toast-try", run: () => void tryNow(host) }, later];
  }
</script>

{#if shown.length > 0}
  <div class="toasts" data-testid="machine-toasts">
    {#each shown as { host, kind } (host)}
      <div class="toast" data-card data-host={host} data-kind={kind}>
        <AskCard
          variant="offer"
          role="status"
          aria-labelledby="machine-toast-what-{host}"
          whatId="machine-toast-what-{host}"
          factId="machine-toast-fact-{host}"
          data-testid="machine-toast"
        >
          {#snippet what()}<b>{title(host, kind)}</b>{/snippet}
          {#snippet aside()}<MachineTag name={machineName(host)} testid="machine-toast-tag" />{/snippet}
          {#snippet fact()}{#if kind === "restarting"}<OffWord turning text={progress(host)} testid="machine-toast-progress" />{:else}{factOf(host, kind)}{/if}{/snippet}
          {#if kind === "update"}
            <UpdateCommand commands={updateCommands(host)} />
          {/if}
          {#snippet actions()}
            {#if kind !== "restarting"}
              <div class="acts">
                <AskChoices choices={choices(host, kind)} describedby="machine-toast-fact-{host}" />
                <button class="where" onclick={openRemoteMachines} data-testid="machine-toast-settings">In Settings</button>
              </div>
            {/if}
          {/snippet}
        </AskCard>
      </div>
    {/each}
  </div>
{/if}

<style>
  /* Over the window's top right, under the panes' heads, above the panes
     and under the dialogs. */
  .toasts {
    position: fixed;
    top: calc(var(--frame-pad-top, 0px) + var(--head-height) + 8px);
    right: calc(var(--frame-pad, 0px) + 12px);
    z-index: 15;
    display: flex;
    flex-direction: column;
    gap: 8px;
    width: min(360px, calc(100vw - 32px));
  }

  .toast > :global(.ask-card) {
    box-shadow:
      inset 0 0 0 1px var(--rule-strong),
      0 14px 34px -20px rgb(0 0 0 / 0.5);
  }

  :global(:root[data-cards]) .toast > :global(.ask-card) {
    background: var(--paint-surface);
  }

  .acts {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .acts > :global(.choices) {
    flex: 1;
    min-width: 0;
  }

  .where {
    flex: none;
    padding: 0;
    border: 0;
    background: none;
    font-family: var(--chrome);
    font-size: var(--label-size);
    letter-spacing: var(--label-track-tight);
    text-transform: var(--label-case);
    color: var(--ink-3);
    cursor: pointer;
  }

  .where:hover {
    color: var(--ink);
  }
</style>
