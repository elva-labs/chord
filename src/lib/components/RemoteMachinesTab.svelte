<script lang="ts">
  import { fromAction } from "svelte/attachments";
  import { machineLists } from "$lib/machineLists.svelte";
  import { activityLine } from "$lib/machineActivity";
  import InfoTip from "./InfoTip.svelte";
  import { agoWords as accountAgo, ACCOUNT_SHOWN, answersShown, countMachines, isPhone, machineLine, newKeyAfterRemoval, phonesToRemoveWith, removeMachine } from "$lib/chordAccount.svelte";
  import { listWords } from "$lib/accountChanges";
  import { adding, answerInRow, closeAdding, phoneAsking, rowsAsking, seat } from "$lib/addingMachine.svelte";
  import { keptFocus, reveal } from "$lib/keptFocus";
  import AccountAnswerRow from "./AccountAnswerRow.svelte";
  import AccountGlyph from "./AccountGlyph.svelte";
  import AccountPhoneAsks from "./AccountPhoneAsks.svelte";
  import AddMachineRows from "./AddMachineRows.svelte";
  import { onMount, tick, untrack } from "svelte";
  import { type AccountMachine, type RelayMachine } from "$lib/core";
  import { agoWords } from "$lib/elsewhere.svelte";
  import { cancelSignIn, chordAccount, loadMachines, openSetUp, said, signIn, seenWords, thisMachineName } from "$lib/chordAccount.svelte";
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
  import { SIGN_IN, isDesktop, machines, restartingOn, stateOf, updateCommands, type UpdateLine } from "$lib/machines.svelte";
  import { askRestart, blockedOn, machineName, reconnect, tryNow, updateMachine, whatRuns } from "$lib/reconnect.svelte";
  import { hostOf } from "$lib/remote.svelte";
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
  import { openChordAccount } from "$lib/settings.svelte";
  import { workspace, projectLabel } from "$lib/workspace.svelte";
  import UpdateCommand from "$lib/components/UpdateCommand.svelte";
  import HostOpenAsk from "./HostOpenAsk.svelte";
  import Switch from "$lib/components/Switch.svelte";

  onMount(() => {
    // The machines as the account lists them now, so a name changed on
    // another machine shows here.
    void readRelay();
    // The name's field starts closed each time the page opens.
    resetRename();
    return () => { chordAccount.removedUnsigned = []; };
  });

  let now = $state(Date.now());
  $effect(() => {
    const timer = setInterval(() => (now = Date.now()), 30_000);
    return () => clearInterval(timer);
  });

  let overview = $derived(chordAccount.overview);
  let signedIn = $derived(overview.signedIn && overview.signedOutEverywhere === null);
  let phoneStatus = $derived(overview.phone?.status);
  // The rows start closed each time the page opens, unless a phone's code
  // is out.
  untrack(() => {
    const out = phoneStatus === "open" || phoneStatus === "expired" || phoneStatus === "unsupported";
    adding.shown = out;
    adding.open = out ? "phone" : null;
    adding.folded = [];
  });

  $effect(() => {
    if (signedIn) void loadMachines();
  });

  let devices = $derived(signedIn ? chordAccount.machines ?? [] : []);
  let current = $derived(devices.find(one => one.current));
  let byId = $derived(new Map(devices.map(one => [one.id, one])));
  let lists = $derived(new Map(machineLists.machines.map(one => [one.device, one])));

  // The account still lists devices while discovery is unavailable. Phones
  // have no session list and their relay state describes no hosting ability.
  let others = $derived.by(() => {
    const rows = new Map([...relay.machines, ...relay.phones].map(one => [one.device, one]));
    for (const [id, row] of rows) {
      const list = lists.get(id);
      if (row.state === "online" && list && list.state !== "connecting") {
        rows.set(id, { ...row, state: list.state, lastSeen: list.lastSeen || row.lastSeen });
      }
    }
    for (const one of devices) {
      if (one.current || rows.has(one.id)) continue;
      const list = lists.get(one.id);
      rows.set(one.id, {
        device: one.id, machine: list?.machine ?? null, name: one.label, platform: one.platform,
        chordVersion: one.version, lastSeen: one.lastSeen, choosable: false,
        state: !list || list.state === "connecting" ? "looking" : list.state,
      });
    }
    if (current) rows.delete(current.id);
    return [...rows.values()].sort((a, b) => Number(isPhone(a.platform)) - Number(isPhone(b.platform)));
  });

  let removing = $state<string | null>(null);
  function deviceName(machine: AccountMachine): string {
    return machine.label ?? (isPhone(machine.platform) ? "Unnamed phone" : "Unnamed machine");
  }

  /** The phones ticked to go with the machine being removed. */
  let removingToo = $state<string[]>([]);

  let removeButtons: Record<string, HTMLButtonElement | undefined> = $state({});

  async function cancelRemove() {
    const id = removing;
    removing = null;
    await tick();
    if (id) removeButtons[id]?.focus();
  }

  function confirmRemoval(node: HTMLElement) {
    node.querySelector<HTMLButtonElement>("[data-testid=machine-remove-cancel]")?.focus();
    function key(event: KeyboardEvent) {
      if (event.key !== "Escape") return;
      event.stopPropagation();
      event.preventDefault();
      void cancelRemove();
    }
    node.addEventListener("keydown", key);
    return { destroy: () => node.removeEventListener("keydown", key) };
  }

  function askRemove(id: string) {
    removing = id;
    removingToo = [];
  }

  function tickPhone(id: string, on: boolean) {
    removingToo = on ? [...removingToo, id] : removingToo.filter((one) => one !== id);
  }

  async function remove(id: string) {
    removing = null;
    await removeMachine(id, removingToo);
    await readRelay();
  }

  /** Which machine added a phone, as its line in a removal says. */
  function addedByWords(phone: AccountMachine): string {
    const by = devices.find((one) => one.id === phone.addedBy);
    return by === undefined ? "Added by a machine no longer on your account" : `Added by ${deviceName(by)}`;
  }

  let connectedRelay = $derived(relay.standing.state === "connected");

  /** The host each machine through the relay is reached as, where it said
      which machine it is. */
  function relayHost(machine: RelayMachine): string | null {
    return machine.machine === null ? null : `${CHORD}${machine.machine}`;
  }

  let relayHosts = $derived(new Set(others.map(relayHost).filter((host) => host !== null)));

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

  /** Project hosts without a matching account row while the relay is away. */
  let listed = $derived(
    connectedRelay
      ? []
      : [...new Set(workspace.open.map(project => hostOf(project.path)).filter((host): host is string => host !== null && !relayHosts.has(host)))],
  );

  /** Machines cannot be opened through the account. */
  let relayOff = $derived(relay.standing.state === "off");

  // Before the rows are drawn: a question has its row.
  $effect.pre(() => {
    const told = overview;
    const off = relayOff;
    untrack(() => seat(told, off));
  });

  /** The account's key is here and saved, which adding needs. */
  let ready = $derived(overview.keys === "held" && !overview.keyUnshown);
  let listEmpty = $derived(others.length === 0 && gone.length === 0 && listed.length === 0);
  let reading = $derived(!chordAccount.machines && listEmpty && !chordAccount.machinesError);
  let asks = $derived(rowsAsking(overview).size > 0);
  let rowsShown = $derived(asks || (ready && !reading && (listEmpty || adding.shown)));
  let ended = $derived(answersShown().filter((one) => !answerInRow(one)));
  let phoneEnded = $derived(
    phoneStatus !== undefined && !phoneAsking(overview.phone) && !["open", "expired", "unsupported"].includes(phoneStatus),
  );

  /** What was let in from here, by pairing: once it is in the account the
      rows close, and the list has it. */
  let letIn: string[] = [];
  $effect.pre(() => {
    const { answers, phone } = overview;
    untrack(() => {
      const joined = answers.some((one) => one.state === "joined" && letIn.includes(one.pairing));
      const added = phone?.status === "added" && letIn.includes(phone.pairing);
      letIn = [
        ...answers.filter((one) => one.state === "waiting").map((one) => one.pairing),
        ...(phoneAsking(phone) ? [phone!.pairing] : []),
      ];
      if (joined || added) closeAdding();
    });
  });

  /** Why nothing can be added yet, and where to go on. */
  let first = $derived.by((): { title: string; line: string; button: string | null; act: () => void } => {
    const what = "a computer, a server or a phone can be added.";
    const then = `Then ${what}`;
    if (overview.keyUnshown) return { title: "Save your account key first", line: then, button: "Set up…", act: openSetUp };
    if (overview.keys === "notHere" || overview.keys === "changed") return { title: "Set up this machine first", line: then, button: "Set up…", act: openSetUp };
    if (overview.keys === "gone" || overview.keysError !== null)
      return { title: "Your account is not set up on this machine", line: `Once it is, ${what}`, button: "Chord account…", act: openChordAccount };
    return { title: "Setting up this machine", line: then, button: null, act: () => {} };
  });

  /** Where the focus goes once what had it is gone: the row it was in, or
      the nearest that adds. */
  let section: HTMLElement | undefined = $state();
  function nextFocus(mark: string): HTMLElement | null {
    const find = (id: string) => section?.querySelector<HTMLElement>(`[data-testid="${id}"]:enabled`) ?? null;
    return (
      find(`add-${mark}`) ??
      find("add-device") ??
      find("add-computer") ??
      find("machines-sign-in") ??
      find("machines-sign-in-cancel") ??
      find("add-first")
    );
  }

  let account = $derived(said(overview, now));
  let signInError = $derived(chordAccount.error?.at === "signIn" ? chordAccount.error.text : null);

  let showOthers = $derived(signedIn || others.length || gone.length || listed.length);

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
    if (!machine.lastSeen) return null;
    const seen = seenWords(machine.lastSeen, now);
    return seen === "Active now" ? null : `${seen[0].toLowerCase()}${seen.slice(1)}`;
  }

  function through(machine: RelayMachine): Through {
    const host = relayHost(machine);
    const platform = machine.platform === "macos" || machine.platform === "darwin" ? "macOS" : platformWord(machine.platform);
    const desktop = isDesktop(machine.device, host);
    const parts = (...all: (string | null)[]) => all.filter((part) => part !== null).join(" · ");
    const list = lists.get(machine.device);
    if (!connectedRelay) {
      const last = Math.max(machine.lastSeen, byId.get(machine.device)?.lastSeen ?? 0, list?.lastSeen ?? 0);
      const seen = last ? `last seen ${accountAgo(last * 1000, now)}` : "Last seen unknown";
      return { live: false, dim: false, line: parts(platform, seen), word: null, need: null };
    }
    if (isPhone(machine.platform)) {
      const seen = seenWords(byId.get(machine.device)?.lastSeen ?? machine.lastSeen, now);
      return { live: seen === "Active now", dim: false, line: parts(platform ?? "Phone", seen.replace("Last seen", "seen")), word: null, need: null };
    }
    if (machine.looking || machine.state === "looking") {
      const status = "Looking for this machine…";
      return { live: false, dim: false, line: parts(platform, status), word: null, need: null };
    }
    switch (machine.state) {
      case "asleep":
      case "offline": {
        const said = machine.state === "asleep" ? "Asleep" : "Offline";
        return {
          live: false,
          dim: false,
          line: parts(platform, seenLower(machine)),
          word: { text: said, tone: null },
          need: null,
        };
      }
      case "closed":
        return {
          live: false,
          dim: true,
          line: parts(platform),
          word: { text: "Not open", tone: null },
          need: "closed",
        };
      case "update":
        return {
          live: true,
          dim: false,
          line: parts(platform),
          word: { text: "Too old", tone: "bad" },
          need: desktop ? "desktop" : "update",
        };
      case "app_update":
        return {
          live: true,
          dim: false,
          line: parts(platform),
          word: { text: "Newer than this app", tone: "bad" },
          need: "newer",
        };
      default: {
        const heard = host === null ? undefined : machines.heard[host];
        const runs = host === null ? null : whatRuns(host);
        const line = parts(platform, list ? activityLine(list) : runs ?? "Online");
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
    const parts = told.line.split(" · ");
    if (machine.name !== null && sameAsThis(machine.name)) {
      parts.splice(1, 0, `same name as this ${kind}, rename it to tell them apart`);
    }
    const version = machine.chordVersion || byId.get(machine.device)?.version;
    if (version && version !== machines.app) parts.push(`Chord ${version}`);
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
    const machine = others.find((one) => one.device === device)?.machine ?? null;
    try {
      const said = await updateMachine(device, machine === null ? null : `${CHORD}${machine}`);
      if (said.desktop === true) return;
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
  $effect(() => {
    // A confirmation applies only to the account that opened it.
    void hosting.owner;
    asking = false;
  });

  function flip(next: boolean) {
    if (next) {
      asking = !asking;
      hosting.error = null;
      return;
    }
    asking = false;
    void setOpen(false);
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

  /** A field on a device that left the account closes without saving. */
  function renamingRowGone(): boolean {
    const device = renaming.device;
    if (device === null) return !signedIn;
    return !others.some((machine) => machine.device === device);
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
    const listed = others.map((machine) => machine.device);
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
    class={["s-field name-field", { refused: renaming.error !== null }]}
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
    {@attach fromAction(chosen)}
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

<section data-testid="settings-machines" bind:this={section} {@attach fromAction(keptFocus, () => nextFocus)}>
  {#if signedIn}
    <div class="s-grp" data-testid="this-machine">
      <div class="s-head">
        <h3 class="s-title">This {kind}</h3>
        {#if devices.length}
          <span class="s-hint">In your account · <span data-testid="machines-count">{countMachines(devices)}</span></span>
        {/if}
      </div>
      <div class="s-card">
        <div class="s-row" data-testid="this-machine-row">
          <span class={["s-name", { naming: renamingOn(null) }]}>
            {#if renamingOn(null)}
              {@render nameField(`This ${kind}'s name`)}
              {@render nameLine()}
            {:else}
              {const failed = $derived(failedOn(null))}
              <span data-testid="this-machine-name">{thisMachineName()}</span>{#if failed !== null}<small
                  class="bad"
                  role="alert"
                  data-testid="machine-row-error">{failed}</small
                >{:else}<small data-testid="machine-name-line">{current ? machineLine(current, now) : machines.app ? `Chord ${machines.app}` : ""}</small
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
            ><span id="host-open-label">Use this machine from my others</span><small data-testid="host-open-line"
              >Your other machines and phones can see its sessions, start work and run commands here</small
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

  {#if ACCOUNT_SHOWN && !signedIn}
    <div class="s-grp" data-keeps-focus="account">
      <div class="s-card">
        <div class="s-row" data-testid="relay-head" data-state={account.state}>
          <span class="s-name" role="status"
            >{#if overview.signingIn}Finish signing in with GitHub in your browser.{:else if account.state === "loading"}Reading
              the account on this machine.{:else if account.state === "noKeychain"}{account.line}. {account.body}{:else}Sign
              in to use your sessions from your phone and other computers, and to keep your settings on each.{/if}</span
          >
          <div class="s-ctl">
            {#if overview.signingIn}
              <button
                class="s-btn"
                onclick={() => void cancelSignIn()}
                data-testid="machines-sign-in-cancel">Cancel</button
              >
            {:else if account.state !== "loading" && account.state !== "noKeychain"}
              <button class="s-btn" onclick={() => void signIn()} data-testid="machines-sign-in"
                ><AccountGlyph name="github" size={13} /><span class="gap">Sign in with GitHub</span></button
              >
            {/if}
          </div>
        </div>
      </div>
      {#if signInError !== null && !overview.signingIn}
        <p class="s-after bad" role="alert" data-testid="machines-sign-in-error">{signInError}</p>
      {/if}
      {#if listed.length && machines.app}<p class="s-after">This app is Chord {machines.app}.</p>{/if}
    </div>
  {:else if !connectedRelay}
    <div class="s-grp">
      <div class="s-card">
        <div class="s-row" data-testid="relay-head" data-state={relay.standing.state}>
          <span class="s-name">{signedIn ? head.line : "Sign in to see your other machines and use their sessions here."}</span>
          <div class="s-ctl">
            {#if ACCOUNT_SHOWN && relay.standing.state === "signed_out"}
              <button class="s-btn" onclick={openSetUp} data-testid="relay-head-account">Chord account…</button>
            {:else}
              <span class="s-value {head.tone ?? ''}" data-testid="relay-head-word">{head.word}</span>
            {/if}
          </div>
        </div>
      </div>
      {#if !signedIn && listed.length && machines.app}<p class="s-after">This app is Chord {machines.app}.</p>{/if}
    </div>
  {/if}

  {#if showOthers}
    <div class="s-grp">
      <div class="s-head">
        <h3 class="s-title">Your other machines</h3>
      </div>
      <div class="s-card">
        {#if signedIn && reading}
          <div class="s-empty" data-testid="machines-reading">Reading the machines</div>
        {/if}
        {#each others as machine (machine.device)}
          {const device = $derived(byId.get(machine.device))}
          {const told = $derived(through(machine))}
          {const quiet = $derived(told.word?.text === "Up to date" && lists.has(machine.device))}
          {const detail = $derived(connectedRelay && device
            ? machineLine({ ...device, version: machine.chordVersion || device.version }, now)
            : [told.line, machine.chordVersion && `Chord ${machine.chordVersion}`].filter(Boolean).join(" · "))}
          {const host = $derived(relayHost(machine))}
          {const name = $derived(machine.name === null ? (isPhone(machine.platform) ? "Unnamed phone" : "Unnamed machine") : apart(machine.name))}
          {const heard = $derived(host === null ? undefined : machines.heard[host])}
          <div
            class={["s-wrap", { dim: told.dim }]}
            data-testid="machine-row"
            data-device={machine.device}
            data-machine={machine.device}
            data-phone={isPhone(machine.platform) ? "true" : null}
            data-host={host}
            data-state={machine.state}
          >
            <div class={["s-row", { device: !renamingOn(machine.device) }]}>
              {#if renamingOn(machine.device)}
                <span class="s-name naming"
                  ><span class="nm"
                    ><span class={["dot", { live: told.live }]} aria-hidden="true"></span>{@render nameField(
                      `${name}'s name`,
                    )}</span
                  >{@render nameLine()}</span
                >
              {:else}
                {const failed = $derived(failedOn(machine.device))}
                <span class="s-name"
                  ><span class="nm"><span class={["dot", { live: told.live }]} aria-hidden="true"></span><span class="label">{name}</span>
                    <InfoTip text={[name, detail, quiet ? told.word?.text : null].filter(Boolean).join(" · ")} label={`Details for ${name}`} tabindex={0} testid="machine-info" /></span
                  >{#if failed !== null}<small class="bad" role="alert" data-testid="machine-row-error">{failed}</small
                    >{:else}<small data-testid="machine-line">{lineOf(machine, told)}</small>{/if}</span
                >
                <div class="s-ctl">
                  {#if told.word !== null && !quiet}
                    <span class="s-value {told.word.tone ?? ''}" data-testid="machine-state">{told.word.text}</span>
                  {/if}
                  <button
                    class="s-btn"
                    bind:this={renameButtons[machine.device]}
                    onclick={() => startRename(machine.device, machine.name ?? "")}
                    aria-label={`Rename ${name}`}
                    data-testid="machine-row-rename">Rename</button
                  >
                  {#if device && !device.current}
                    <button class="s-btn" bind:this={removeButtons[machine.device]} onclick={() => askRemove(device.id)} disabled={removing === device.id}
                      aria-label={`Remove ${name}`} data-testid="machine-remove">Remove</button>
                  {/if}
                </div>
              {/if}
            </div>
            {#if device && removing === device.id}
              {const added = $derived(phonesToRemoveWith(device, devices))}
              <div class="s-inset" {@attach fromAction(confirmRemoval)} data-testid="machine-remove-ask">
                <p>
                  <b>Remove {name}?</b> It is signed out and gets nothing more from your account, and its
                  connections to your other machines through Chord's relay close at once. What it has already downloaded
                  stays readable on it. If it was lost or stolen, make a new account key as well.
                </p>
                {#if added.length > 0}
                  <fieldset class="added" data-testid="machine-remove-phones">
                    <legend
                      >{added.length === 1 ? "This phone stays" : "These phones stay"} on your account unless you remove
                      {added.length === 1 ? "it" : "them"} too. Remove any you do not know.</legend
                    >
                    {#each added as phone (phone.id)}
                      <label data-testid="machine-remove-phone" data-phone={phone.id}>
                        <input
                          type="checkbox"
                          checked={removingToo.includes(phone.id)}
                          onchange={(event) => tickPhone(phone.id, event.currentTarget.checked)}
                        />
                        <span>{deviceName(phone)}<small>{addedByWords(phone)}</small></span>
                      </label>
                    {/each}
                  </fieldset>
                {/if}
                <div class="s-line end">
                  <button class="s-btn" onclick={cancelRemove} data-testid="machine-remove-cancel"
                    >Cancel</button
                  >
                  <button class="s-btn danger" onclick={() => void remove(device.id)} data-testid="machine-remove-confirm"
                    >Remove</button
                  >
                </div>
              </div>
            {/if}
            {#if told.need !== null}
              <div class="inset" data-testid="machine-inset">
                {#if told.need === "closed"}
                  <span
                    >To open it from here, turn it on there: Settings › Your machines › Use this machine from my others.</span
                  >
                {:else if told.need === "update" || told.need === "behind"}
                  {const said = $derived(updateSaid[machine.device])}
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
                      <span class={["grow", { bad: said?.bad }]} role={said?.bad ? "alert" : undefined} data-testid="machine-update-said"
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
                  {const tooOld = $derived(told.word?.text === "Too old")}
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
          {const names = $derived(paths.map(projectLabel))}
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
                >It was signed out or removed. Run <code>{SIGN_IN}</code> there to open it again, or just <code>chord-remote sign-in</code> if Homebrew installed it. Or close {names.length ===
                1
                  ? names[0]
                  : "its projects"} in the sessions pane.</span
              >
            </div>
          </div>
        {/each}
        {#each listed as host (host)}
          {const said = $derived(word(host))}
          {const needs = $derived(need(host))}
          {const name = $derived(machineName(host))}
          {const heard = $derived(machines.heard[host])}
          <div class="s-wrap" data-testid="machine-row" data-host={host}>
            <div class="s-row">
              <span class="s-name"
                ><span class="nm"
                  ><span class={["dot", { live: connected(host) }]} aria-hidden="true"></span>{name}</span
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
        {#if chordAccount.removedUnsigned.length > 0}
          {const several = $derived(chordAccount.removedUnsigned.length > 1)}
          <div class="s-inset" role="status" data-testid="machine-removed-unsigned">
            <p class="alone">
              <b>{listWords(chordAccount.removedUnsigned.map(deviceName))}</b>
              {several ? "were" : "was"} removed without a signed statement: your other machines learn of
              {several ? "them" : "it"} from the account only.
              <button class="inline-link" onclick={() => { newKeyAfterRemoval(); openChordAccount(); }} data-testid="machine-removed-new-key"
                >Make a new account key</button
              >
              to keep {several ? "them" : "it"} out.
            </p>
          </div>
        {/if}
        {#if signedIn}
          {#if phoneEnded}
            <div class="s-wrap" data-keeps-focus="ended" {@attach fromAction(reveal)}><AccountPhoneAsks {now} /></div>
          {/if}
          {#each ended as answer (answer.pairing)}
            <div class="s-wrap" data-keeps-focus="ended" {@attach fromAction(reveal)}><AccountAnswerRow {answer} {now} /></div>
          {/each}
          {#if !ready}
            <div class="s-row" data-keeps-focus="first" data-testid="add-first-row">
              <span class="s-name" role="status"><span>{first.title}</span><small>{first.line}</small></span>
              {#if first.button !== null}
                <div class="s-ctl"><button class="s-btn" onclick={first.act} data-testid="add-first">{first.button}</button></div>
              {/if}
            </div>
          {:else if !listEmpty}
            <button
              class="s-row s-add"
              onclick={() => {
                if (asks) return;
                adding.shown = !rowsShown;
                adding.open = null;
              }}
              aria-expanded={rowsShown}
              aria-disabled={asks}
              data-keeps-focus="add"
              data-testid="add-device"
            >
              <span class="s-name">Add a computer, server or phone…</span>
            </button>
          {/if}
          {#if rowsShown}<AddMachineRows {now} off={relayOff} {ready} />{/if}
        {/if}
      </div>
      {#if chordAccount.machinesError !== null}
        <p class="s-after bad" role="alert" data-testid="machines-error">{chordAccount.machinesError}</p>
      {/if}
    </div>
  {/if}

  {#if connectedRelay && (signedIn || !ACCOUNT_SHOWN)}
    <p class="s-after" data-testid="relay-head" data-state="connected" title={head.line}>
      Through your Chord account · Relay <span data-testid="relay-head-word">{head.word}</span> · End-to-end encrypted
    </p>
  {/if}
</section>

<style>
  .gap { margin-left: 6px; }
  .s-add:not([aria-disabled="true"]) .s-name { color: var(--accent); }
  .label { overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
  .s-line.end { justify-content: flex-end; }
  .s-btn.danger { color: var(--del); }
  .added {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
    margin: 0 0 12px;
    padding: 0;
    border: 0;
  }

  .added legend {
    padding: 0 0 6px;
  }

  .added label {
    display: flex;
    align-items: flex-start;
    gap: 8px;
    color: var(--ink);
  }

  .added input {
    flex: none;
    margin: 2px 0 0;
    accent-color: var(--accent);
  }

  .added label span {
    display: flex;
    flex-direction: column;
  }

  .added small {
    font-size: 12px;
    color: var(--ink-3);
  }

  .s-inset p.alone {
    margin-bottom: 0;
  }

  .inline-link {
    padding: 0;
    border: 0;
    background: none;
    font: inherit;
    color: var(--accent);
    text-decoration: underline;
    text-underline-offset: 2px;
    cursor: pointer;
  }

  .nm {
    display: flex;
    align-items: center;
    gap: 7px;
  }

  /* At narrow widths the second line has the width of the whole row. */
  @media (max-width: 930px) {
    .device {
      display: grid;
      grid-template-columns: minmax(0, 1fr) auto;
      row-gap: 0;
    }
    .device .s-name { display: contents; }
    .device .s-ctl { grid-column: 2; grid-row: 1; max-width: none; }
    .device small { grid-column: 1 / -1; }
    .dim .device .s-name > * { opacity: 0.55; }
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
