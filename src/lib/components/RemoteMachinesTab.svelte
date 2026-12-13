<script lang="ts">
  /**
   * The Settings page of the machines this computer runs sessions on. At
   * its head, whether Chord's relay is on for the account and, when not,
   * why. Then the account's other machines through the relay, by name,
   * each online, asleep, offline or not letting itself be opened, greyed
   * when it cannot be; a project here on a machine no longer in the
   * account; and every paired machine and ssh host a project is on. Each
   * row has its dot, how it is reached, the Chord it runs, what runs
   * there, and where its Chord stands against this app. What needs doing
   * opens under its row: Restart for an update waiting, the command to
   * run there for a machine too old, with Update there for one through the
   * account, which asks first, and Try again. The last row opens the
   * Remote dialog.
   *
   * At the foot, signed in to the account, this machine: the switch that
   * lets the account's other machines open it, which asks first in the
   * row since it lets them run commands here; once on, whether to keep the
   * machine awake while one is attached; and the machines attached now,
   * each with Disconnect.
   */
  import { onMount } from "svelte";
  import { core, type RelayMachine, type RemoteHosts } from "$lib/core";
  import { agoWords } from "$lib/elsewhere.svelte";
  import { chordAccount, loadMachines, openSetUp, seenWords } from "$lib/chordAccount.svelte";
  import { machines, restartingOn, stateOf, updateCommands, type UpdateLine } from "$lib/machines.svelte";
  import { askRestart, blockedOn, machineName, reconnect, tryNow, whatRuns } from "$lib/reconnect.svelte";
  import { hostOf, openRemote } from "$lib/remote.svelte";
  import { CHORD, isRelayHost } from "$lib/remotePath";
  import { lookAgain, platformWord, relay } from "$lib/relay.svelte";
  import {
    attachedLine,
    attachedName,
    disconnect,
    hosting,
    setKeepAwake,
    setOpen,
    thisKind,
    thisName,
  } from "$lib/hosting.svelte";
  import { closeSettings, openChordAccount } from "$lib/settings.svelte";
  import { workspace, projectLabel } from "$lib/workspace.svelte";
  import UpdateCommand from "$lib/components/UpdateCommand.svelte";
  import Switch from "$lib/components/Switch.svelte";
  import Icon from "$lib/components/conversation/Icon.svelte";

  let hosts = $state<RemoteHosts>({ configured: [], saved: [] });
  onMount(() => {
    // This machine's name in the account, for the group at the foot.
    if (chordAccount.overview.signedIn && chordAccount.machines === null) void loadMachines();
    core()
      .remoteHosts()
      .then((answer) => (hosts = answer))
      .catch(() => {});
  });

  let now = $state(Date.now());
  $effect(() => {
    const timer = setInterval(() => (now = Date.now()), 30_000);
    return () => clearInterval(timer);
  });

  let signedIn = $derived(chordAccount.overview.signedIn);
  let connectedRelay = $derived(relay.standing.state === "connected");

  let paired = $derived(new Set(hosts.saved.map((saved) => saved.target)));

  /** The host each machine through the relay is reached as, where it said
      which machine it is. */
  function relayHost(machine: RelayMachine): string | null {
    return machine.machine === null ? null : `${CHORD}${machine.machine}`;
  }

  let relayHosts = $derived(new Set(relay.machines.map(relayHost).filter((host) => host !== null)));

  /** The projects here on a machine the account no longer lists, by host,
      while the relay is connected and so the list is whole. */
  let gone = $derived(
    connectedRelay
      ? Array.from(
          workspace.open.reduce((by, project) => {
            const host = hostOf(project.path);
            if (host === null || !isRelayHost(host) || relayHosts.has(host)) return by;
            by.set(host, [...(by.get(host) ?? []), project.path]);
            return by;
          }, new Map<string, string[]>()),
        )
      : [],
  );

  /** The hosts the projects are on, then the other paired machines, once
      each, but those the relay rows above already show. */
  let listed = $derived(
    Array.from(
      new Set([
        ...workspace.open.map((project) => hostOf(project.path)).filter((host) => host !== null),
        ...hosts.saved.map((saved) => saved.target),
      ]),
    ).filter((host) => !(connectedRelay && isRelayHost(host))),
  );

  let ssh = $derived(listed.some((host) => !isRelayHost(host)));

  /** Connected: this run heard its daemon, which took the hello, and the
      connection is up. */
  function connected(host: string): boolean {
    const heard = machines.heard[host];
    return heard !== undefined && heard.refused === null && reconnect.hosts[host] === undefined && !restartingOn(host);
  }

  function how(host: string): string {
    if (isRelayHost(host)) return "through your account";
    return paired.has(host) ? "paired" : "ssh";
  }

  function line(host: string): string {
    const heard = machines.heard[host];
    if (connected(host)) {
      const runs = whatRuns(host);
      return ["Connected", how(host), `Chord ${heard!.version}`, ...(runs === null ? [] : [runs])].join(" · ");
    }
    const lead = isRelayHost(host) ? "Through your account" : paired.has(host) ? "Paired" : "ssh";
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

  /** A machine the relay reaches: whether its dot is lit, its line, its
      word, and what opens under it. */
  type Through = {
    live: boolean;
    dim: boolean;
    line: string;
    word: Word;
    need: "waiting" | "restart" | "update" | "newer" | "closed" | null;
  };

  function seenLower(machine: RelayMachine): string | null {
    const seen = seenWords(machine.lastSeen, now);
    return seen === "Active now" ? null : `${seen[0].toLowerCase()}${seen.slice(1)}`;
  }

  function through(machine: RelayMachine): Through {
    const host = relayHost(machine);
    const platform = platformWord(machine.platform);
    const version = machine.chordVersion === "" ? null : `Chord ${machine.chordVersion}`;
    const parts = (...all: (string | null)[]) => all.filter((part) => part !== null).join(" · ");
    switch (machine.state) {
      case "asleep":
      case "offline": {
        const said = machine.state === "asleep" ? "Asleep" : "Offline";
        return {
          live: false,
          dim: false,
          line: parts(said, "through your account", platform, seenLower(machine)),
          word: { text: said, tone: null },
          need: null,
        };
      }
      case "closed":
        return {
          live: false,
          dim: true,
          line: parts("In your account", platform, "doesn't let other machines open it"),
          word: { text: "Not open", tone: null },
          need: "closed",
        };
      case "update":
        return {
          live: true,
          dim: false,
          line: parts("Online", "through your account", platform, version),
          word: { text: "Too old", tone: "bad" },
          need: "update",
        };
      case "app_update":
        return {
          live: true,
          dim: false,
          line: parts("Online", "through your account", platform, version),
          word: { text: "Newer than this app", tone: "bad" },
          need: "newer",
        };
      default: {
        const heard = host === null ? false : machines.heard[host] !== undefined;
        const runs = host === null ? null : whatRuns(host);
        const said = heard && host !== null ? word(host) : { text: "Up to date", tone: null };
        return {
          live: true,
          dim: false,
          line: parts("Online", "through your account", platform, version, runs),
          word: said.text === "Not connected" ? { text: "Up to date", tone: null } : said,
          need: heard && host !== null ? need(host) : null,
        };
      }
    }
  }

  /** The command that updates Chord on a machine through the relay. Where
      Homebrew put it there, it says to run Homebrew's instead. */
  const RELAY_UPDATE: UpdateLine[] = [{ label: null, command: "chord-remote update" }];

  /** The head's word and line, by where the relay stands. */
  let head = $derived.by((): { word: string; line: string; tone: "bad" | null } => {
    const who = chordAccount.overview.login;
    const detail = relay.standing.detail?.trim() ?? "";
    switch (relay.standing.state) {
      case "connected":
        return {
          word: "On",
          line: `${who === null ? "Signed in" : `Signed in as ${who}`}. Each machine signed in to it is listed here, with whether it lets others open it.`,
          tone: null,
        };
      case "signed_out":
        return {
          word: "Off",
          line: "Sign in to your Chord account here to open your other machines through it.",
          tone: null,
        };
      case "off":
        return { word: "Off", line: "Opening machines through the account is not on for your account yet.", tone: null };
      case "blocked":
        return {
          word: "Paused",
          line: "Opening machines through the account is paused for your account." + (detail === "" ? "" : ` ${detail}`),
          tone: "bad",
        };
      case "upgrade":
        return { word: "Update Chord", line: "This app is too old to open machines through your account.", tone: "bad" };
      case "unavailable":
      case "waiting":
        return {
          word: "Not reached",
          line: "Chord's relay can't be reached now; it is tried again." + (detail === "" ? "" : ` ${detail}`),
          tone: null,
        };
      default:
        return { word: "Connecting", line: "Reaching Chord's relay for your account.", tone: null };
    }
  });

  /** The machine through the account whose Update there is being asked,
      the one updating, and what came of each, by device. */
  let updateAsk = $state<string | null>(null);
  let updatingOn = $state<string | null>(null);
  let updateSaid = $state<Record<string, { text: string; bad: boolean }>>({});

  async function updateThere(device: string, name: string) {
    updateAsk = null;
    updatingOn = device;
    delete updateSaid[device];
    try {
      const said = await core().relayUpdate(device);
      updateSaid[device] =
        said.updated !== undefined
          ? { text: `Updated to Chord ${said.updated}. ${name} restarts on it and is listed again once it is back.`, bad: false }
          : {
              text: `${name} already runs the latest chord-remote of its channel${said.current === undefined ? "" : `, ${said.current}`}. Where it was installed another way, run the command there.`,
              bad: false,
            };
    } catch (error) {
      updateSaid[device] = { text: String(error).replace(/^Error: /, ""), bad: true };
    } finally {
      updatingOn = null;
    }
  }

  /** The switch asks first before it lets other machines in, and stays
      off until the ask is answered; pressed again, it closes the ask. */
  let asking = $state(false);

  function flip(next: boolean) {
    if (next) {
      asking = !asking;
      hosting.error = null;
      return;
    }
    asking = false;
    void setOpen(false);
  }

  async function turnOn() {
    await setOpen(true);
    if (hosting.open) asking = false;
  }

  function addMachine() {
    closeSettings();
    void openRemote();
  }

  let kind = $derived(thisKind());
</script>

<section data-testid="settings-machines">
  <p class="s-lede">
    The machines in your Chord account, opened through it end to end encrypted: Chord's relay passes what they say and
    cannot read it.{#if ssh}{" "}Machines paired with a token or reached over your ssh are listed too.{/if}{#if machines.app !== null}{` This app is Chord ${machines.app}.`}{/if}
  </p>

  <div class="s-grp">
    <div class="s-card">
      <div class="s-row" data-testid="relay-head" data-state={relay.standing.state}>
        <span class="s-name"><span>Through your Chord account</span><small>{head.line}</small></span>
        <div class="s-ctl">
          {#if relay.standing.state === "signed_out"}
            <button class="s-btn" onclick={signedIn ? openSetUp : openChordAccount} data-testid="relay-head-account"
              >Chord account…</button
            >
          {:else}
            <span class="s-value {head.tone ?? ''}" data-testid="relay-head-word">{head.word}</span>
          {/if}
        </div>
      </div>
    </div>
  </div>

  <div class="s-grp">
    <div class="s-card">
      {#each relay.machines as machine (machine.device)}
        {@const told = through(machine)}
        {@const host = relayHost(machine)}
        {@const name = machine.name ?? "Unnamed machine"}
        {@const heard = host === null ? undefined : machines.heard[host]}
        <div
          class="s-wrap"
          class:dim={told.dim}
          data-testid="machine-row"
          data-device={machine.device}
          data-host={host}
          data-state={machine.state}
        >
          <div class="s-row">
            <span class="s-name"
              ><span class="nm"><span class="dot" class:live={told.live} aria-hidden="true"></span>{name}</span><small
                data-testid="machine-line">{told.line}</small
              ></span
            >
            <div class="s-ctl">
              <span class="s-value {told.word.tone ?? ''}" data-testid="machine-state">{told.word.text}</span>
            </div>
          </div>
          {#if told.need !== null}
            <div class="inset" data-testid="machine-inset">
              {#if told.need === "closed"}
                <span
                  >To open it from here, turn it on there: Settings › Remote machines › Let your other machines open this
                  one.</span
                >
              {:else if told.need === "update"}
                {@const said = updateSaid[machine.device]}
                <span
                  >It runs Chord {machine.chordVersion}, too old for this app. Update it there from here, or run this on {name},
                  then Try again:</span
                >
                <UpdateCommand commands={RELAY_UPDATE} />
                {#if updateAsk === machine.device}
                  <div class="ask" data-testid="machine-update-ask">
                    <span
                      ><b>Update Chord on {name}?</b> It puts the latest chord-remote there and restarts it, which stops the sessions
                      and terminals running there; their conversations come back.</span
                    >
                    <div class="s-line">
                      <span class="grow"></span>
                      <button class="s-btn" onclick={() => (updateAsk = null)} data-testid="machine-update-cancel">Cancel</button>
                      <button
                        class="s-btn pri"
                        onclick={() => void updateThere(machine.device, name)}
                        data-testid="machine-update-confirm">Update</button
                      >
                    </div>
                  </div>
                {:else}
                  <div class="s-line">
                    <span class="grow" class:bad={said?.bad} role={said?.bad ? "alert" : undefined} data-testid="machine-update-said"
                      >{updatingOn === machine.device ? `Updating ${name}…` : (said?.text ?? "")}</span
                    >
                    <button
                      class="s-btn"
                      onclick={() => (updateAsk = machine.device)}
                      disabled={updatingOn !== null}
                      data-testid="machine-update">Update there…</button
                    >
                    <button class="s-btn" onclick={() => void lookAgain()} data-testid="machine-try">Try again</button>
                  </div>
                {/if}
              {:else if told.need === "newer"}
                <div class="s-line">
                  <span class="grow">{name} runs a newer Chord than this app. Update Chord here to use it.</span>
                  <button class="s-btn" onclick={() => void lookAgain()} data-testid="machine-try">Try again</button>
                </div>
              {:else if host !== null && (told.need === "waiting" || told.need === "restart")}
                <div class="s-line">
                  <span class="grow"
                    >{told.need === "waiting"
                      ? `Chord ${heard?.waiting} is there. It updates by itself once nothing runs; Restart stops what runs now, and the conversations come back.`
                      : `It runs Chord ${heard?.version}, too old for this app; ${heard?.waiting} is there and starts on Restart.`}</span
                  >
                  <button class="s-btn" onclick={() => askRestart(host)} data-testid="machine-restart">Restart…</button>
                </div>
              {/if}
            </div>
          {/if}
        </div>
      {/each}
      {#each gone as [host, paths] (host)}
        {@const names = paths.map(projectLabel)}
        <div class="s-wrap dim" data-testid="machine-row" data-host={host} data-state="gone">
          <div class="s-row">
            <span class="s-name"
              ><span class="nm"><span class="dot" aria-hidden="true"></span>{machineName(host)}</span><small
                data-testid="machine-line"
                >No longer in your account · {names.length === 1
                  ? `the project ${names[0]} here is on it`
                  : `${names.length} projects here are on it`}</small
              ></span
            >
            <div class="s-ctl"><span class="s-value" data-testid="machine-state">Signed out</span></div>
          </div>
          <div class="inset" data-testid="machine-inset">
            <span
              >It was signed out or removed. Run <code>chord-remote sign-in</code> there to open it again, or close {names.length ===
              1
                ? names[0]
                : "its projects"} in the sessions pane.</span
            >
          </div>
        </div>
      {/each}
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
        <span class="s-name"><span class="s-plus"><Icon name="plus" size={12} /></span>Open a project on another machine…</span>
      </button>
    </div>
  </div>

  {#if signedIn}
    <div class="s-grp" data-testid="this-machine">
      <div class="s-head">
        <h3 class="s-title">This machine</h3>
        {#if thisName() !== null}<span class="s-hint" data-testid="this-machine-name">{thisName()}</span>{/if}
      </div>
      <div class="s-card">
        <div class="s-row">
          <span class="s-name"
            ><span id="host-open-label">Let your other machines open this one</span><small data-testid="host-open-line"
              >{hosting.open
                ? `On. Your other machines can start sessions here while Chord runs on this ${kind}.`
                : `Off. Your other machines can't open this ${kind}. They can still be opened from here.`}</small
            ></span
          >
          <div class="s-ctl">
            <Switch
              on={hosting.open}
              onchange={flip}
              busy={hosting.changing}
              disabled={hosting.changing}
              labelledby="host-open-label"
              testid="host-open"
            />
          </div>
        </div>
        {#if asking && !hosting.open}
          <div class="s-inset" data-testid="host-open-ask">
            <p>
              <b>Let your other machines open this {kind}?</b> Any machine signed in to your Chord account can then start
              sessions here, run commands and read and change files, as you can at this keyboard. It is reached only while
              Chord runs here and the {kind} is awake. You can close a machine's connection here at any time.
            </p>
            {#if hosting.error !== null}<p class="bad" role="alert" data-testid="host-open-error">{hosting.error}</p>{/if}
            <div class="s-line">
              <span class="grow"></span>
              <button class="s-btn" onclick={() => ((asking = false), (hosting.error = null))} data-testid="host-open-cancel"
                >Cancel</button
              >
              <button class="s-btn pri" onclick={() => void turnOn()} disabled={hosting.changing} data-testid="host-open-confirm"
                >Turn on</button
              >
            </div>
          </div>
        {/if}
        {#if hosting.open}
          <div class="s-row">
            <span class="s-name"
              ><span id="host-awake-label">Keep this {kind} awake while a machine is attached</span><small
                data-testid="host-awake-line"
                >{hosting.keepAwake
                  ? `On: the ${kind} stays awake while a machine is attached, and sleeps as it would once none is.`
                  : `Off: the ${kind} sleeps as it would, and the machine attached is told it is asleep.`}</small
              ></span
            >
            <div class="s-ctl">
              <Switch
                on={hosting.keepAwake}
                onchange={(on) => void setKeepAwake(on)}
                labelledby="host-awake-label"
                testid="host-awake"
              />
            </div>
          </div>
        {/if}
      </div>
      {#if hosting.error !== null && !asking}<p class="s-after bad" role="alert" data-testid="host-error">{hosting.error}</p>{/if}
    </div>

    {#if hosting.attached.length > 0}
      <div class="s-grp" data-testid="attached-now">
        <div class="s-head">
          <h3 class="s-title">Attached now</h3>
          <span class="s-hint">Through your account</span>
        </div>
        <div class="s-card">
          {#each hosting.attached as one (one.device)}
            <div class="s-row" data-testid="attached-row" data-device={one.device}>
              <span class="s-name"
                ><span class="nm"><span class="dot live" aria-hidden="true"></span>{attachedName(one.device)}</span><small
                  data-testid="attached-line">{attachedLine(one)}</small
                ></span
              >
              <div class="s-ctl">
                <button class="s-btn" onclick={() => void disconnect(one.device)} data-testid="attached-disconnect"
                  >Disconnect</button
                >
              </div>
            </div>
          {/each}
        </div>
      </div>
    {/if}
  {/if}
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

  .nm + small {
    padding-left: calc(var(--dot, 7px) + 7px);
  }

  .s-value.warn {
    color: var(--ansi-yellow);
  }

  .s-value.bad,
  .bad {
    color: var(--del);
  }

  /* A machine that cannot be opened from here is greyed. */
  .dim .s-name {
    opacity: 0.55;
  }

  .dim .s-value {
    opacity: 0.7;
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
  .ask {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .ask b {
    color: var(--ink);
    font-weight: 600;
  }

  .inset code {
    font: 11.5px var(--mono);
  }

  .grow {
    flex: 1;
    min-width: 0;
  }
</style>
