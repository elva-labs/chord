<script lang="ts">
  /**
   * The Settings page of the machines this computer runs sessions on. At
   * its head, whether Chord's relay is on for the account and, when not,
   * why. Then the account's other machines through the relay, by name,
   * each online, asleep, offline or not letting itself be opened, greyed
   * when it cannot be; a project here on a machine no longer in the
   * account; and, while the relay is away, the machines projects here are
   * on. Each row has its dot, how it is reached, the Chord it runs, what
   * runs there, and where its Chord stands against this app. A machine
   * through the account has Rename, which turns its name into a field as
   * this machine's does at the foot. A machine of the same name as this
   * one reads "the other" before it, and its line says it has this
   * machine's name and to rename it. What needs
   * doing opens under its row: Restart for an update waiting, the command
   * to run there for a machine too old, with Update there, which asks
   * first, and Try again. A machine through the account on an older
   * release than this app offers the same Update there. A desktop, which
   * updates itself as an app, says to update Chord there instead, from
   * when it is known to be one: it said so as it was opened, or as it
   * refused Update there.
   * The last row opens the machine picker.
   *
   * At the foot, signed in to the account, this machine: its name in the
   * account, which Rename turns into a field with the name chosen, where
   * Return or a click away keeps a new name and Escape leaves it as it
   * was; the switch that
   * lets the account's other machines open it, which asks first in the
   * row since it lets them run commands here; once on, whether to keep the
   * machine awake while one is attached; and the machines attached now,
   * each with Disconnect.
   */
  import { onMount, tick, untrack } from "svelte";
  import { core, type RelayMachine } from "$lib/core";
  import { agoWords } from "$lib/elsewhere.svelte";
  import { chordAccount, loadMachines, openSetUp, seenWords, thisMachineName } from "$lib/chordAccount.svelte";
  import {
    cancelRename,
    closeUnlisted,
    failedOn,
    keepRename,
    leaveRename,
    renaming,
    renamingOn,
    resetRename,
    startRename,
  } from "$lib/machineRename.svelte";
  import { isDesktop, learnDesktop, machines, restartingOn, stateOf, updateCommands, type UpdateLine } from "$lib/machines.svelte";
  import { askRestart, blockedOn, machineName, reconnect, tryNow, updatingThere, whatRuns } from "$lib/reconnect.svelte";
  import { hostOf, openRemote } from "$lib/remote.svelte";
  import { CHORD } from "$lib/remotePath";
  import { isVersion, olderThan } from "$lib/version";
  import { apart, lookAgain, platformWord, readRelay, relay, sameAsThis, standingWords } from "$lib/relay.svelte";
  import {
    attachedLine,
    attachedName,
    disconnect,
    hosting,
    setKeepAwake,
    setOpen,
    thisKind,
  } from "$lib/hosting.svelte";
  import { closeSettings, openChordAccount } from "$lib/settings.svelte";
  import { workspace, projectLabel } from "$lib/workspace.svelte";
  import UpdateCommand from "$lib/components/UpdateCommand.svelte";
  import HostOpenAsk from "./HostOpenAsk.svelte";
  import Switch from "$lib/components/Switch.svelte";
  import Icon from "$lib/components/conversation/Icon.svelte";

  onMount(() => {
    // This machine's name in the account, for the group at the foot.
    if (chordAccount.overview.signedIn && chordAccount.machines === null) void loadMachines();
    // The machines as the account lists them now, so a name changed on
    // another machine shows here.
    void readRelay();
    // The name's field starts closed each time the page opens.
    resetRename();
  });

  let now = $state(Date.now());
  $effect(() => {
    const timer = setInterval(() => (now = Date.now()), 30_000);
    return () => clearInterval(timer);
  });

  let signedIn = $derived(chordAccount.overview.signedIn);
  let connectedRelay = $derived(relay.standing.state === "connected");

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
            if (host === null || relayHosts.has(host)) return by;
            by.set(host, [...(by.get(host) ?? []), project.path]);
            return by;
          }, new Map<string, string[]>()),
        )
      : [],
  );

  /** The hosts the projects are on, once each, while the relay is not
      connected and so lists none above. */
  let listed = $derived(
    connectedRelay
      ? []
      : Array.from(new Set(workspace.open.map((project) => hostOf(project.path)).filter((host) => host !== null))),
  );

  /** Connected: this run heard its daemon, which took the hello, and the
      connection is up. */
  function connected(host: string): boolean {
    const heard = machines.heard[host];
    return heard !== undefined && heard.refused === null && reconnect.hosts[host] === undefined && !restartingOn(host);
  }

  function line(host: string): string {
    const heard = machines.heard[host];
    if (connected(host)) {
      const runs = whatRuns(host);
      return ["Connected", "through your account", `Chord ${heard!.version}`, ...(runs === null ? [] : [runs])].join(" · ");
    }
    const lead = "Through your account";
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
      word, none where its version cannot be held against this app's, and
      what opens under it. */
  type Through = {
    live: boolean;
    dim: boolean;
    line: string;
    word: Word | null;
    need: "waiting" | "restart" | "update" | "behind" | "desktop" | "newer" | "closed" | null;
  };

  function seenLower(machine: RelayMachine): string | null {
    const seen = seenWords(machine.lastSeen, now);
    return seen === "Active now" ? null : `${seen[0].toLowerCase()}${seen.slice(1)}`;
  }

  function through(machine: RelayMachine): Through {
    const host = relayHost(machine);
    const platform = platformWord(machine.platform);
    const version = machine.chordVersion === "" ? null : `Chord ${machine.chordVersion}`;
    const desktop = isDesktop(machine.device, host);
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
          need: desktop ? "desktop" : "update",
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
        const heard = host === null ? undefined : machines.heard[host];
        const runs = host === null ? null : whatRuns(host);
        const line = parts("Online", "through your account", platform, version, runs);
        // What its hello said, where it says more than that it connects.
        if (heard !== undefined && host !== null) {
          const said = word(host);
          if (said.text !== "Not connected" && said.text !== "Up to date") {
            const needs = need(host);
            return { live: true, dim: false, line, word: said, need: needs === "update" && desktop ? "desktop" : needs };
          }
        }
        if (olderThan(machine.chordVersion, machines.app)) {
          return {
            live: true,
            dim: false,
            line,
            word: { text: "Update available", tone: "warn" },
            need: desktop ? "desktop" : "behind",
          };
        }
        if (!isVersion(machine.chordVersion) || !isVersion(machines.app)) {
          return { live: true, dim: false, line, word: null, need: null };
        }
        return { live: true, dim: false, line, word: { text: "Up to date", tone: null }, need: null };
      }
    }
  }

  /** A machine's line, which says so where its name is the same as this
      machine's, that being why it reads "the other" before its name, and
      that renaming it tells them apart. */
  function lineOf(machine: RelayMachine, told: Through): string {
    if (machine.name === null || !sameAsThis(machine.name)) return told.line;
    const parts = told.line.split(" · ");
    parts.splice(1, 0, `same name as this ${kind}, rename it to tell them apart`);
    return parts.join(" · ");
  }

  /** The command that updates Chord on a machine through the relay. Where
      Homebrew put it there, it says to run Homebrew's instead. */
  const RELAY_UPDATE: UpdateLine[] = [{ label: null, command: "chord-remote update" }];

  let head = $derived(standingWords(chordAccount.overview.login));

  /** The machine through the account whose Update there is being asked,
      the one updating, and what came of each, by device. */
  let updateAsk = $state<string | null>(null);
  let updatingOn = $state<string | null>(null);
  let updateSaid = $state<Record<string, { text: string; bad: boolean }>>({});

  async function updateThere(device: string, name: string) {
    updateAsk = null;
    updatingOn = device;
    delete updateSaid[device];
    const machine = relay.machines.find((one) => one.device === device)?.machine ?? null;
    const updated = machine === null ? null : updatingThere(`${CHORD}${machine}`);
    try {
      const said = await core().relayUpdate(device);
      if (said.desktop === true) {
        learnDesktop(device, true);
        return;
      }
      if (said.updated !== undefined) updated?.(said.updated);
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

  function addMachine() {
    closeSettings();
    void openRemote();
  }

  let kind = $derived(thisKind());

  /** Rename, this machine's and each other machine's by device, which
      takes the focus back once its field closes from the keyboard. */
  let renameButton: HTMLButtonElement | undefined = $state();
  let renameButtons: Record<string, HTMLButtonElement | undefined> = $state({});

  async function focusRename(device: string | null) {
    await tick();
    (device === null ? renameButton : renameButtons[device])?.focus();
  }

  /** What a name refused is worded for: this machine's kind, as "Mac",
      or "machine" for another. */
  function kindOf(device: string | null): string {
    return device === null ? kind : "machine";
  }

  /** The field takes the focus with the whole name chosen, so typing
      replaces it. */
  function chosen(node: HTMLInputElement) {
    node.focus();
    node.select();
  }

  /** Whether the row of the field open is no longer drawn: another
      machine's goes while the relay is not connected, this machine's once
      it is signed out. */
  function renamingRowGone(): boolean {
    const device = renaming.device;
    if (device === null) return !signedIn;
    return !relay.machines.some((machine) => machine.device === device);
  }

  /** The device ids of the machines listed, in their order as last
      drawn. */
  let order: string[] = [];
  /** The rows are being drawn in a new order: the field's row moves, and
      a browser that takes the focus from a field it moves says so as a
      blur, which is no click away. */
  let moving = false;
  let nameInput: HTMLInputElement | undefined = $state();

  // Before the rows are drawn again: a field whose row leaves the list
  // closes without sending, and one whose row moves keeps its focus.
  $effect.pre(() => {
    const listed = relay.machines.map((machine) => machine.device);
    const here = signedIn;
    untrack(() => {
      closeUnlisted(listed, here);
      const moved = listed.length !== order.length || listed.some((device, i) => device !== order[i]);
      order = listed;
      if (!moved || !renaming.open || renaming.device === null) return;
      moving = true;
      void tick().then(() => {
        if (renaming.open && nameInput !== undefined && document.activeElement !== nameInput) nameInput.focus();
        setTimeout(() => (moving = false));
      });
    });
  });

  /** The field losing focus: a click away keeps the name typed, a row
      moved or gone does not. */
  function onNameBlur() {
    if (moving) return;
    void leaveRename(kindOf(renaming.device), renamingRowGone());
  }

  /** Return keeps the name typed and Escape leaves it as it was, without
      closing Settings. */
  async function onNameKey(e: KeyboardEvent) {
    if (e.isComposing) return;
    const device = renaming.device;
    if (e.key === "Enter") {
      e.preventDefault();
      if (await keepRename(kindOf(device))) await focusRename(device);
    } else if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      if (renaming.saving) return;
      cancelRename();
      await focusRename(device);
    }
  }
</script>

{#snippet nameField(label: string)}
  <input
    class="s-field name-field"
    class:refused={renaming.error !== null}
    type="text"
    bind:value={renaming.draft}
    oninput={() => (renaming.error = null)}
    onkeydown={onNameKey}
    onblur={onNameBlur}
    bind:this={nameInput}
    readonly={renaming.saving}
    aria-busy={renaming.saving}
    spellcheck="false"
    autocomplete="off"
    use:chosen
    aria-label={label}
    aria-invalid={renaming.error !== null}
    aria-describedby="machine-name-line"
    data-testid="machine-name-field"
  />
{/snippet}

{#snippet nameLine()}
  {#if renaming.error !== null}
    <small id="machine-name-line" class="bad" role="alert" data-testid="machine-name-error">{renaming.error}</small>
  {:else}
    <small id="machine-name-line" data-testid="machine-name-line"
      >{renaming.saving ? "Renaming…" : "Return keeps it, Escape leaves it as it was"}</small
    >
  {/if}
{/snippet}

<section data-testid="settings-machines">
  <p class="s-lede">
    The machines in your Chord account, opened through it end to end encrypted: Chord's relay passes what they say and
    cannot read it.{#if machines.app !== null}{` This app is Chord ${machines.app}.`}{/if}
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
        {@const name = machine.name === null ? "Unnamed machine" : apart(machine.name)}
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
            {#if renamingOn(machine.device)}
              <span class="s-name naming"
                ><span class="nm"
                  ><span class="dot" class:live={told.live} aria-hidden="true"></span>{@render nameField(
                    `${name}'s name`,
                  )}</span
                >{@render nameLine()}</span
              >
            {:else}
              {@const failed = failedOn(machine.device)}
              <span class="s-name"
                ><span class="nm"><span class="dot" class:live={told.live} aria-hidden="true"></span>{name}</span
                >{#if failed !== null}<small class="bad" role="alert" data-testid="machine-row-error">{failed}</small
                  >{:else}<small data-testid="machine-line">{lineOf(machine, told)}</small>{/if}</span
              >
              <div class="s-ctl">
                {#if told.word !== null}
                  <span class="s-value {told.word.tone ?? ''}" data-testid="machine-state">{told.word.text}</span>
                {/if}
                <button
                  class="s-btn"
                  bind:this={renameButtons[machine.device]}
                  onclick={() => startRename(machine.device, machine.name ?? "")}
                  aria-label={`Rename ${name}`}
                  data-testid="machine-row-rename">Rename</button
                >
              </div>
            {/if}
          </div>
          {#if told.need !== null}
            <div class="inset" data-testid="machine-inset">
              {#if told.need === "closed"}
                <span
                  >To open it from here, turn it on there: Settings › Remote machines › Let your other machines open this
                  one.</span
                >
              {:else if told.need === "update" || told.need === "behind"}
                {@const said = updateSaid[machine.device]}
                <span
                  >{told.need === "update"
                    ? `It runs Chord ${machine.chordVersion}, too old for this app.`
                    : `It runs Chord ${machine.chordVersion}, older than this app's ${machines.app}.`} Update it there from here,
                  or run this on {name}, then Try again:</span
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
              {:else if told.need === "desktop"}
                {@const tooOld = told.word?.text === "Too old"}
                <div class="s-line">
                  <span class="grow" data-testid="machine-desktop"
                    >It runs Chord {machine.chordVersion}, {tooOld ? "too old for this app" : `older than this app's ${machines.app}`}.
                    {name} runs the desktop app, which updates itself: update Chord on {name}.</span
                  >
                  {#if tooOld}
                    <button class="s-btn" onclick={() => void lookAgain()} data-testid="machine-try">Try again</button>
                  {/if}
                </div>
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
      </div>
      <div class="s-card">
        <div class="s-row" data-testid="this-machine-row">
          <span class="s-name" class:naming={renamingOn(null)}>
            {#if renamingOn(null)}
              {@render nameField(`This ${kind}'s name`)}
              {@render nameLine()}
            {:else}
              {@const failed = failedOn(null)}
              <span data-testid="this-machine-name">{thisMachineName()}</span>{#if failed !== null}<small
                  class="bad"
                  role="alert"
                  data-testid="machine-row-error">{failed}</small
                >{:else}<small data-testid="machine-name-line">Your other machines know this {kind} by this name</small
                >{/if}
            {/if}
          </span>
          {#if !renamingOn(null)}
            <div class="s-ctl">
              <button
                class="s-btn"
                bind:this={renameButton}
                onclick={() => startRename()}
                aria-label={`Rename ${thisMachineName()}`}
                data-testid="machine-rename"
                >Rename</button
              >
            </div>
          {/if}
        </div>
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
          <HostOpenAsk cancel={() => (asking = false)} done={() => (asking = false)} />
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

  /* A machine that cannot be opened from here is greyed, its name field
     aside. */
  .dim .s-name:not(.naming) {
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

  /* This machine's name, being changed: a field of a steady width,
     whatever it holds. */
  .naming {
    flex: 1;
  }

  .name-field {
    width: min(100%, 300px);
  }

  .name-field.refused {
    border-color: var(--del);
  }

  .grow {
    flex: 1;
    min-width: 0;
  }
</style>
