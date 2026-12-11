<script lang="ts">
  /**
   * The Settings page of the machines this computer runs sessions on:
   * every paired machine and every ssh host a project is on, each with its
   * dot, how it is reached, the Chord it runs, what runs there, and where
   * its Chord stands against this app. What needs doing opens under its
   * row: Restart for an update waiting, the command to run there for a
   * machine too old, and Try again. A machine not connected says what it
   * was last seen with. The last row opens the Remote dialog.
   */
  import { onMount } from "svelte";
  import { core, type RemoteHosts } from "$lib/core";
  import { agoWords } from "$lib/elsewhere.svelte";
  import { machines, restartingOn, stateOf, updateCommands } from "$lib/machines.svelte";
  import { askRestart, blockedOn, machineName, reconnect, tryNow, whatRuns } from "$lib/reconnect.svelte";
  import { hostOf, openRemote } from "$lib/remote.svelte";
  import { closeSettings } from "$lib/settings.svelte";
  import { workspace } from "$lib/workspace.svelte";
  import UpdateCommand from "$lib/components/UpdateCommand.svelte";
  import Icon from "$lib/components/conversation/Icon.svelte";

  let hosts = $state<RemoteHosts>({ configured: [], saved: [] });
  onMount(() => {
    core()
      .remoteHosts()
      .then((answer) => (hosts = answer))
      .catch(() => {});
  });

  let paired = $derived(new Set(hosts.saved.map((saved) => saved.target)));

  /** The hosts the projects are on, then the other paired machines, once
      each. */
  let listed = $derived(
    Array.from(
      new Set([
        ...workspace.open.map((project) => hostOf(project.path)).filter((host) => host !== null),
        ...hosts.saved.map((saved) => saved.target),
      ]),
    ),
  );

  /** Connected: this run heard its daemon, which took the hello, and the
      connection is up. */
  function connected(host: string): boolean {
    const heard = machines.heard[host];
    return heard !== undefined && heard.refused === null && reconnect.hosts[host] === undefined && !restartingOn(host);
  }

  function line(host: string): string {
    const how = paired.has(host) ? "paired" : "ssh";
    const heard = machines.heard[host];
    if (connected(host)) {
      const runs = whatRuns(host);
      return ["Connected", how, `Chord ${heard!.version}`, ...(runs === null ? [] : [runs])].join(" · ");
    }
    const lead = how === "paired" ? "Paired" : "ssh";
    if (heard !== undefined) {
      const blocked = blockedOn(host);
      const keeps = (blocked === "restart" || blocked === "update") && whatRuns(host) !== null;
      return [lead, `Chord ${heard.version}`, ...(keeps ? ["sessions keep running there"] : [])].join(" · ");
    }
    const seen = machines.seen[host];
    return seen === undefined ? lead : `${lead} · last seen with Chord ${seen.version}, ${agoWords(seen.at)}`;
  }

  type Word = { text: string; tone: "warn" | "bad" | null };

  function word(host: string): Word {
    if (restartingOn(host)) return { text: "Restarting", tone: null };
    const blocked = blockedOn(host);
    if (blocked === "newer") return { text: "Newer than this app", tone: "bad" };
    if (blocked !== null) return { text: "Too old", tone: "bad" };
    if (!connected(host)) return { text: "Not connected", tone: null };
    return stateOf(host) === "waiting" ? { text: "Update waiting", tone: "warn" } : { text: "Up to date", tone: null };
  }

  /** What opens under the row, where something needs doing. */
  function need(host: string): "waiting" | "restart" | "update" | "newer" | null {
    if (restartingOn(host)) return null;
    const blocked = blockedOn(host);
    if (blocked !== null) return blocked;
    return connected(host) && stateOf(host) === "waiting" ? "waiting" : null;
  }

  function addMachine() {
    closeSettings();
    void openRemote();
  }
</script>

<section data-testid="settings-machines">
  <p class="s-lede">
    The machines this computer runs sessions on: paired with a token, or reached over your ssh.{#if machines.app !== null}{` This app is Chord ${machines.app}.`}{/if}
  </p>
  <div class="s-grp">
    <div class="s-card">
      {#each listed as host (host)}
        {@const said = word(host)}
        {@const needs = need(host)}
        {@const name = machineName(host)}
        {@const heard = machines.heard[host]}
        <div class="s-wrap" data-testid="machine-row" data-host={host}>
          <div class="s-row">
            <span class="s-name"
              ><span class="nm"
                ><span class="dot" class:live={connected(host)} aria-hidden="true"></span>{name}</span
              ><small data-testid="machine-line">{line(host)}</small></span
            >
            <div class="s-ctl">
              <span class="s-value {said.tone ?? ''}" data-testid="machine-state">{said.text}</span>
            </div>
          </div>
          {#if needs !== null}
            <div class="inset" data-testid="machine-inset">
              {#if needs === "waiting" || needs === "restart"}
                <div class="s-line">
                  <span class="grow"
                    >{needs === "waiting"
                      ? `Chord ${heard?.waiting} is there. It updates by itself once nothing runs; Restart stops what runs now, and the conversations come back.`
                      : `It runs Chord ${heard?.version}, too old for this app; ${heard?.waiting} is there and starts on Restart.`}</span
                  >
                  <button class="s-btn" onclick={() => askRestart(host)} data-testid="machine-restart">Restart…</button>
                </div>
              {:else if needs === "update"}
                <span>Run this on {name} to update it, then Try again:</span>
                <UpdateCommand commands={updateCommands(host)} />
                <div class="s-line">
                  <span class="grow"></span>
                  <button class="s-btn" onclick={() => void tryNow(host)} data-testid="machine-try">Try again</button>
                </div>
              {:else}
                <div class="s-line">
                  <span class="grow">{name} runs a newer Chord than this app. Update Chord here to use it.</span>
                  <button class="s-btn" onclick={() => void tryNow(host)} data-testid="machine-try">Try again</button>
                </div>
              {/if}
            </div>
          {/if}
        </div>
      {/each}
      <button class="s-row s-add" onclick={addMachine} data-testid="machine-add">
        <span class="s-name"><span class="s-plus"><Icon name="plus" size={12} /></span>Connect to a machine…</span>
      </button>
    </div>
  </div>
</section>

<style>
  .nm {
    display: flex;
    align-items: center;
    gap: 7px;
  }

  .dot {
    flex: none;
    width: var(--dot, 7px);
    height: var(--dot, 7px);
    border-radius: 50%;
    background: color-mix(in srgb, var(--ink-3) 70%, transparent);
  }

  .dot.live {
    background: var(--add);
  }

  .s-name small {
    padding-left: calc(var(--dot, 7px) + 7px);
  }

  .s-value.warn {
    color: var(--ansi-yellow);
  }

  .s-value.bad {
    color: var(--del);
  }

  /* What a row opened, under its name. */
  .inset {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 0 14px 12px calc(14px + var(--dot, 7px) + 7px);
    font-family: var(--chrome);
    font-size: 12.5px;
    line-height: 1.5;
    color: var(--ink-2);
  }

  .grow {
    flex: 1;
    min-width: 0;
  }
</style>
