<script lang="ts">
  import { onDestroy, untrack } from "svelte";
  import {
    MOST_STYLE_KIB,
    PART_NAMES,
    accountProjectRows,
    cancelSignIn,
    cardLine,
    chordAccount,
    loadMachines,
    countMachines,
    isPhone,
    machineLine,
    phonesToRemoveWith,
    dismissMet,
    installOffered,
    newKeyAfterRemoval,
    newerParts,
    openJoining,
    openSetUp,
    projectIdentityWhyCopy,
    removeMachine,
    said,
    setPart,
    setProjectSync,
    PROJECT_OFF_LINE,
    signIn,
    signOut,
    updateChord,
  } from "$lib/chordAccount.svelte";
  import { refreshProject, workspace } from "$lib/workspace.svelte";
  import { core, type AccountMachine, type AccountSyncPart } from "$lib/core";
  import Icon from "$lib/components/conversation/Icon.svelte";
  import Switch from "./Switch.svelte";
  import InfoTip from "./InfoTip.svelte";
  import AccountGlyph from "./AccountGlyph.svelte";
  import AccountPicture from "./AccountPicture.svelte";
  import AccountWaitingList from "./AccountWaitingList.svelte";
  import AccountAddPhone from "./AccountAddPhone.svelte";
  import AccountPhoneAsks from "./AccountPhoneAsks.svelte";
  import AccountRequests from "./AccountRequests.svelte";
  import AccountKeyGroup from "./AccountKeyGroup.svelte";
  import AccountStorageGroup from "./AccountStorageGroup.svelte";
  import AccountYourData from "./AccountYourData.svelte";
  import {
    askEverywhere,
    cancelEverywhere,
    deletedRead,
    leaving,
    signOutEverywhere,
  } from "$lib/accountLeaving.svelte";
  import { KIND_NAMES, listWords, pluginName } from "$lib/accountChanges";
  import { relay } from "$lib/relay.svelte";
  import { hosting } from "$lib/hosting.svelte";
  import { openRemoteMachines } from "$lib/settings.svelte";

  /**
   * The Settings page of the Chord account: the account card, the
   * machines asking to join, the changes from other machines waiting for a
   * yes, what syncs, the names merged from two machines, the account's
   * machines and phones with adding a phone and signing every one out, the account key, and the
   * account's data with its export and deletion, then the links to the
   * account's terms and privacy page. Signed out it is the card alone,
   * with the way to sign in, and after a deletion a line saying so. A state with more to it than a
   * line, such as a sign-in that ran out, opens under the card with its
   * way out, unless a row further down already says it. Sign out and
   * removing a machine each ask first, in the row they start from. A call
   * that fails says so beside what started it.
   */

  const PARTS: { part: AccountSyncPart; tip: string }[] = [
    { part: "look", tip: "Theme, palette, fonts and background" },
    {
      part: "agentsAndPreferences",
      tip: "Agents, teams, workflows and settings. What changes an agent waits for your yes on each machine.",
    },
    {
      part: "sessions",
      tip: "Sessions, notes, conversations and work in progress for projects that sync. One switch for this machine.",
    },
  ];

  let now = $state(Date.now());
  $effect(() => {
    const timer = setInterval(() => (now = Date.now()), 30_000);
    return () => clearInterval(timer);
  });

  let overview = $derived(chordAccount.overview);
  let told = $derived(said(overview, now));
  let newer = $derived(newerParts(overview));
  /** The machine whose removal is being asked about. */
  let removing = $state<string | null>(null);
  /** Whether the "Projects that sync" fold is expanded. */
  let projectsOpen = $state(false);

  let signedIn = $derived(overview.signedIn);
  let keysHeld = $derived(overview.keys === "held");
  let projectRows = $derived(accountProjectRows(workspace.open, overview));
  let syncedProjectCount = $derived(projectRows.filter((row) => row.sync).length);
  let sessionsReadOnly = $derived(newer.includes("sessions"));
  let projectsDisabledReason = $derived(
    sessionsReadOnly
      ? "Update Chord to change which projects sync."
      : !overview.switches.sessions
        ? "Turn Sessions on above to change which projects sync."
        : null,
  );
  /** The parts a newer Chord saved are said on their rows, with the
      update, so the card does not say it again. */
  let saidOnRows = $derived(told.state === "update" && newer.length > 0 && overview.keys === "held");
  let more = $derived(told.body !== null && told.state !== "approve" && told.state !== "phone" && !saidOnRows);
  let cardError = $derived(
    chordAccount.error?.at === "signIn" || chordAccount.error?.at === "signOut" ? chordAccount.error.text : null,
  );
  let switchError = $derived(chordAccount.error?.at === "switch" ? chordAccount.error.text : null);
  let metError = $derived(chordAccount.error?.at === "met" ? chordAccount.error.text : null);
  // The machines are read whenever the page shows a signed-in account.
  $effect(() => {
    if (signedIn) void loadMachines();
  });
  // Refresh open projects' git remote identities once when viewing sync settings.
  $effect(() => {
    if (!signedIn || !keysHeld) return;
    const paths = untrack(() => workspace.open.map((project) => project.path));
    for (const path of paths) void refreshProject(path);
  });

  // A question left open goes with the page.
  onDestroy(() => {
    chordAccount.signOutAsked = false;
    chordAccount.keyNotKept = false;
    chordAccount.removedUnsigned = [];
    cancelEverywhere();
    deletedRead();
  });

  /** The question before signing every machine out, by how many there are. */
  function everywhereQuestion(): string {
    const count = devices.length;
    if (count === 1) return "Sign out this machine?";
    if (phones.length > 0) return `Sign out ${countMachines(devices, " and ")}?`;
    if (count > 1) return `Sign out all ${count} machines?`;
    return "Sign out every machine?";
  }

  /** What signing every machine out does, by how many there are. */
  function everywhereBody(): string {
    if (phones.length > 0)
      return `Each machine stops syncing until you sign in on it again with GitHub, and keeps your account key. ${
        phones.length === 1 ? "The phone is" : "The phones are"
      } removed from your account, and ${phones.length === 1 ? "comes" : "come"} back when added again from a machine. What is on any of them stays.`;
    if (devices.length === 1)
      return "It stops syncing until you sign in again with GitHub. Nothing is removed from it, and it keeps your account key, so signing in again needs no approval.";
    return "Each stops syncing until you sign in on it again with GitHub. Nothing is removed from any of them, and each keeps your account key, so signing in again needs no approval.";
  }

  /** Where one of the account's own pages is, under the issuer. */
  function pageUrl(page: "terms" | "privacy"): string {
    return `${overview.pages.replace(/\/*$/, "/")}${page}`;
  }

  /** Opens one of the account's own pages in the system's browser. */
  function openPage(event: MouseEvent, page: "terms" | "privacy") {
    event.preventDefault();
    void core()
      .openUrl(pageUrl(page))
      .catch(() => {});
  }


  /** Whether a machine can be opened from the others, where that is
      known: this one by its own switch, another as the relay lists it. */
  function openWords(machine: AccountMachine): string | null {
    if (isPhone(machine.platform)) return null;
    if (machine.current) return hosting.open ? "Lets your other machines open it" : "Doesn't let other machines open it";
    const listed = relay.machines.find((one) => one.device === machine.id);
    if (listed === undefined) return null;
    if (listed.looking || listed.state === "looking") return "Looking for this machine…";
    if (listed.state === "offline") return "Offline";
    return listed.state === "closed" ? "Doesn't let other machines open it" : "Can be opened from here";
  }

  function machineName(machine: AccountMachine): string {
    return machine.label ?? (isPhone(machine.platform) ? "Unnamed phone" : "Unnamed machine");
  }

  /** The phones ticked to go with the machine being removed. */
  let removingToo = $state<string[]>([]);

  function askRemove(id: string) {
    removing = id;
    removingToo = [];
  }

  function tick(id: string, on: boolean) {
    removingToo = on ? [...removingToo, id] : removingToo.filter((one) => one !== id);
  }

  async function remove(id: string) {
    removing = null;
    await removeMachine(id, removingToo);
  }

  /** Which machine added a phone, as its line in a removal says. */
  function addedByWords(phone: AccountMachine): string {
    const by = devices.find((one) => one.id === phone.addedBy);
    return by === undefined ? "Added by a machine no longer on your account" : `Added by ${machineName(by)}`;
  }

  let devices = $derived(chordAccount.machines ?? []);
  let machines = $derived(devices.filter((one) => !isPhone(one.platform)));
  let phones = $derived(devices.filter((one) => isPhone(one.platform)));
  /** Signed out everywhere, the card says to sign in again, and the steps
      that need the account wait until then. */
  let live = $derived(overview.signedIn && overview.signedOutEverywhere === null);
  let everywhereOpen = $derived(leaving.everywhereAsked || leaving.everywhereUnknown);
</script>

<section data-testid="settings-chord-account">
  {#if !overview.signedIn}
    <p class="s-lede">
      Keeps your look, agents and preferences on every machine you use, encrypted on this machine before they are
      sent.
    </p>
  {/if}

  <div class="s-grp">
    <div class="s-card" data-testid="chord-account-card" data-state={told.state}>
      {#if told.state === "loading" || told.state === "noKeychain"}
        <div class="s-row who-row">
          <span class="who">
            <span class="person"><AccountGlyph name="person" size={30} /></span>
            <span class="s-name"
              ><span data-testid="chord-account-name">{told.state === "loading" ? "Chord account" : "Not signed in"}</span
              ><small data-testid="chord-account-line"
                >{told.state === "loading" ? "Reading the account on this machine." : `${told.line}. ${told.body}`}</small
              ></span
            >
          </span>
        </div>
      {:else if !overview.signedIn}
        <div class="s-row who-row">
          <span class="who">
            <span class="person"><AccountGlyph name="person" size={30} /></span>
            <span class="s-name"
              ><span data-testid="chord-account-name">{overview.signingIn ? "Signing in" : "Not signed in"}</span
              >{#if overview.signingIn}<small>Finish signing in with GitHub in your browser.</small>{/if}</span
            >
          </span>
          <div class="s-ctl">
            {#if overview.signingIn}
              <button class="s-btn" onclick={() => void cancelSignIn()} data-testid="chord-account-cancel"
                >Cancel</button
              >
            {:else}
              <button class="s-btn" onclick={() => void signIn()} data-testid="chord-account-sign-in"
                ><AccountGlyph name="github" size={13} /><span class="gap">Sign in with GitHub</span></button
              >
            {/if}
          </div>
        </div>
      {:else}
        <div class="s-row who-row">
          <span class="who">
            <AccountPicture
              login={overview.login}
              name={overview.name}
              picture={overview.picture}
              size={32}
              testid="chord-account-picture"
            />
            <span class="s-name"
              ><span data-testid="chord-account-name">{overview.name ?? overview.login}</span><small
                data-testid="chord-account-login">{overview.login} on GitHub</small
              ></span
            >
          </span>
          <div class="s-ctl">
            <span class="state" data-tone={told.tone} data-testid="chord-account-state"
              >{#if told.icon !== "none"}<span class="ic {told.icon}"><AccountGlyph name={told.icon} size={13} /></span
                >{/if}{cardLine(told)}</span
            >
            <button
              class="s-btn"
              onclick={() => (chordAccount.signOutAsked = true)}
              disabled={chordAccount.signOutAsked || chordAccount.signingOut}
              data-testid="chord-account-sign-out">Sign out</button
            >
          </div>
        </div>
        {#if chordAccount.signOutAsked}
          <div class="s-inset" data-testid="chord-account-sign-out-ask">
            <p>
              <b>Sign out on this machine?</b> Syncing stops here. Your settings and sessions stay on this machine as
              they are, and your account keeps its copy.
            </p>
            <div class="s-line end">
              <button
                class="s-btn"
                onclick={() => (chordAccount.signOutAsked = false)}
                data-testid="chord-account-sign-out-cancel">Cancel</button
              >
              <button
                class="s-btn pri"
                onclick={() => void signOut()}
                disabled={chordAccount.signingOut}
                data-testid="chord-account-sign-out-confirm">Sign out</button
              >
            </div>
          </div>
        {:else if chordAccount.keyNotKept}
          <div class="s-inset" data-testid="chord-account-key-not-kept">
            <p>
              <b>Not signed out.</b> Your account key exists only on this machine, so signing out would lose it. Sign in
              on another machine first, so the key is kept there too, then sign out here again.
            </p>
            <div class="s-line end">
              <button class="s-btn" onclick={() => (chordAccount.keyNotKept = false)} data-testid="chord-account-key-ok"
                >Stay signed in</button
              >
              <button
                class="s-btn pri"
                onclick={() => void signOut()}
                disabled={chordAccount.signingOut}
                data-testid="chord-account-key-retry">Try again</button
              >
            </div>
          </div>
        {:else if more}
          <div class="s-inset" data-testid="chord-account-more">
            <p>{told.body}</p>
            {#if told.action === "signInAgain"}
              <button class="s-btn pri" onclick={() => void signIn()} data-testid="chord-account-sign-in-again"
                ><AccountGlyph name="github" size={13} /><span class="gap">Sign in again</span></button
              >
            {:else if told.action === "cancel"}
              <button class="s-btn" onclick={() => void cancelSignIn()} data-testid="chord-account-cancel">Cancel</button>
            {:else if told.action === "update"}
              <button class="s-btn pri" onclick={updateChord} data-testid="chord-account-update">Update Chord</button>
            {:else if told.action === "choose"}
              <button class="s-btn pri" onclick={openJoining} data-testid="chord-account-choose">Choose</button>
            {:else if told.action === "setUp"}
              <div class="s-line">
                <button
                  class="s-btn"
                  onclick={() => (chordAccount.signOutAsked = true)}
                  data-testid="chord-account-more-sign-out">Sign out</button
                >
                <button class="s-btn pri" onclick={openSetUp} data-testid="chord-account-set-up">Set up</button>
              </div>
            {:else if told.action === "saveKey"}
              <button class="s-btn pri" onclick={openSetUp} data-testid="chord-account-save-key">Save your key</button>
            {:else if told.action === "signOut"}
              <button
                class="s-btn"
                onclick={() => (chordAccount.signOutAsked = true)}
                data-testid="chord-account-more-sign-out">Sign out</button
              >
            {/if}
          </div>
        {/if}
      {/if}
    </div>
    {#if cardError !== null}
      <p class="s-after bad" role="alert" data-testid="chord-account-error">{cardError}</p>
    {/if}
  </div>

  {#if !overview.signedIn && leaving.deleted}
    <div class="s-grp">
      <div class="s-card">
        <div class="s-row" data-testid="chord-account-deleted">
          <span class="who">
            <span class="ok"><AccountGlyph name="check" size={14} /></span>
            <span class="s-name"
              ><span>Your Chord account is deleted</span><small
                >Everything stored on it is removed. This machine is signed out, and its settings and sessions stay as
                they are.{#if leaving.deletedUncleared}
                  Its key and sign-in could not be removed from this machine's keychain; they open nothing now.{/if}</small
              ></span
            >
          </span>
          <div class="s-ctl">
            <button class="s-quiet" onclick={deletedRead} data-testid="chord-account-deleted-ok">OK</button>
          </div>
        </div>
      </div>
    </div>
  {/if}

  {#if overview.signedIn}
    <AccountRequests {now} />
    <AccountWaitingList {now} />
  {/if}

  {#if overview.signedIn && overview.keys === "held"}
    <div class="s-grp" data-testid="chord-account-syncs">
      <div class="s-head">
        <span class="title-with-tip">
          <h3 class="s-title">What syncs</h3>
          <InfoTip
            text="All of it is encrypted here before it leaves. Chord's server cannot read it."
            label="About encryption"
            testid="chord-account-locked-info"
          />
        </span>
        <span class="s-hint">To your other machines</span>
      </div>
      <div class="s-card">
        {#each PARTS as { part, tip } (part)}
          {@const readOnly = newer.includes(part)}
          <div class="s-row top" data-testid="sync-part" data-part={part} data-read-only={readOnly ? "true" : null}>
            <span class="s-name">
              <span class="part" id="sync-part-{part}"
                >{PART_NAMES[part]}<InfoTip
                  text={tip}
                  label="About syncing {PART_NAMES[part]}"
                  testid="sync-part-info-{part}"
                />{#if readOnly}<span class="tag" data-testid="sync-part-read-only"
                    ><AccountGlyph name="lock" size={11} />Read only</span
                  >{/if}</span
              >
              {#if readOnly}
                <small class="warn" data-testid="sync-part-newer"
                  >Saved by a newer Chord on another machine. Update this machine to change {part === "look"
                    ? "it"
                    : "them"} here.</small
                >
              {/if}
              {#if part === "look" && overview.styleTooLarge}
                <small class="warn" data-testid="sync-style-too-large"
                  >Your custom style sheet is over {MOST_STYLE_KIB} KiB, so it stays on this machine. Your other machines
                  get the rest of the look without it. Make ~/.chord/user.css smaller to sync it too.</small
                >
              {/if}
            </span>
            <div class="s-ctl">
              {#if readOnly}
                <button class="s-btn pri" onclick={updateChord} data-testid="sync-part-update">Update Chord</button>
              {/if}
              <Switch
                on={overview.switches[part]}
                onchange={(on) => void setPart(part, on)}
                disabled={readOnly}
                labelledby="sync-part-{part}"
                testid="sync-part-switch"
              />
            </div>
          </div>
        {/each}
        <button
          type="button"
          class="s-row s-fold"
          aria-expanded={projectsOpen}
          onclick={() => (projectsOpen = !projectsOpen)}
          data-testid="sync-projects-fold"
        >
          <span class="s-name">
            <span class="s-chev" class:rot={projectsOpen} aria-hidden="true"><Icon name="chev" size={12} /></span>
            <span>Projects that sync</span>
          </span>
          <span class="s-ctl">
            <span class="s-value" data-testid="sync-projects-count"
              >{projectRows.length === 0 ? "None" : `${syncedProjectCount} of ${projectRows.length}`}</span
            >
          </span>
        </button>
        {#if projectsOpen}
          <div class="s-subs" data-testid="sync-projects-list">
            {#if projectRows.length === 0}
              <div class="s-row muted-row" data-testid="sync-projects-empty">
                <span class="s-name"><small>Open a project with a git remote to sync it.</small></span>
              </div>
            {:else}
              {#if projectsDisabledReason !== null}
                <div class="s-row muted-row" data-testid="sync-projects-disabled-reason">
                  <span class="s-name"
                    ><small
                      id="sync-projects-disabled-reason"
                      class:warn={sessionsReadOnly}>{projectsDisabledReason}</small
                    ></span
                  >
                </div>
              {/if}
              {#each projectRows as row, index (row.key)}
                {@const hasRemote = row.identity !== null}
                {@const disabled = !hasRemote || !overview.switches.sessions || sessionsReadOnly}
                {@const whyCopy = hasRemote ? null : projectIdentityWhyCopy(row.identityWhy)}
                {@const describedby = !hasRemote
                  ? `sync-project-why-${index}`
                  : projectsDisabledReason !== null
                    ? "sync-projects-disabled-reason"
                    : undefined}
                <div
                  class="s-row"
                  data-testid="sync-project-row"
                  data-project={row.display ?? row.name}
                  data-synced={row.sync ? "true" : "false"}
                  data-no-remote={hasRemote ? null : "true"}
                >
                  <span class="s-name proj" class:muted={!hasRemote}>
                    <span id="sync-project-{index}">{row.name}</span>
                    {#if row.sync && row.display !== null}
                      <small data-testid="sync-project-sub">{row.display}</small>
                    {:else if hasRemote}
                      <small data-testid="sync-project-sub">Off</small>
                    {:else if whyCopy !== null}
                      <small id="sync-project-why-{index}" class="why-inline" data-testid="sync-project-sub"
                        ><span>{whyCopy.line.replace(/\.$/, "")}</span><InfoTip
                          text={whyCopy.tip}
                          label="Why {row.name} cannot sync"
                          size={13}
                          testid="sync-project-why-info"
                        /></small
                      >
                    {/if}
                  </span>
                  <div class="s-ctl">
                    <Switch
                      on={row.sync}
                      onchange={(on) => {
                        if (row.identity !== null) void setProjectSync(row.identity, row.name, on);
                      }}
                      {disabled}
                      labelledby="sync-project-{index}"
                      {describedby}
                      testid="sync-project-switch"
                    />
                  </div>
                </div>
              {/each}
              {#if syncedProjectCount > 0}
                <div class="s-row muted-row" data-testid="sync-projects-off-line">
                  <span class="s-name"><small>{PROJECT_OFF_LINE}</small></span>
                </div>
              {/if}
            {/if}
          </div>
        {/if}
      </div>
      {#if switchError !== null}
        <p class="s-after bad" role="alert" data-testid="chord-account-switch-error">{switchError}</p>
      {/if}
    </div>

    <AccountStorageGroup {now} />
  {/if}

  {#if overview.signedIn && overview.met.length > 0}
    <div class="s-grp" data-testid="account-met">
      <div class="s-head">
        <h3 class="s-title">Merged from two machines</h3>
        <span class="s-hint">Made apart, kept as one</span>
      </div>
      <div class="s-card">
        {#each overview.met as met (`${met.kind}:${met.id}`)}
          <div class="s-row" data-testid="met-row" data-kind={met.kind}>
            <span class="who">
              <span class="ic info"><AccountGlyph name="info" size={14} /></span>
              <span class="s-name"
                ><span
                  >{met.name}<span class="kind">{KIND_NAMES[met.kind] ?? met.kind}</span></span
                ><small
                  >Made on two machines apart, and merged into one. Where both changed the same part, the newer one
                  is kept.</small
                ></span
              >
            </span>
            <div class="s-ctl">
              <button class="s-quiet" onclick={() => void dismissMet(met.kind, met.id)} data-testid="met-dismiss"
                >OK</button
              >
            </div>
          </div>
        {/each}
      </div>
      {#if metError !== null}
        <p class="s-after bad" role="alert" data-testid="account-met-error">{metError}</p>
      {/if}
    </div>
  {/if}

  {#if overview.signedIn && overview.offeredPlugins.length > 0}
    <div class="s-grp" data-testid="account-offered">
      <div class="s-head">
        <h3 class="s-title">On your other machines</h3>
        <span class="s-hint">Plugins to install by hand</span>
      </div>
      <div class="s-card">
        {#each overview.offeredPlugins as plugin (plugin.id)}
          <div class="s-row" data-testid="offered-plugin" data-plugin={plugin.id}>
            <span class="s-name"
              ><span>{pluginName(plugin.id)}</span>
              {#if plugin.location !== null}
                <small class="where">{plugin.location}{plugin.reference === null ? "" : ` at ${plugin.reference}`}</small>
              {:else}
                <small data-testid="offered-not-found"
                  >{plugin.id} is not found where Chord can fetch it. Install it from where you got it.</small
                >
              {/if}</span
            >
            {#if plugin.location !== null}
              <div class="s-ctl">
                <button
                  class="s-btn"
                  disabled={chordAccount.installing !== null}
                  onclick={() => void installOffered(plugin)}
                  data-testid="offered-install"
                  >{chordAccount.installing === plugin.id ? "Installing" : "Install"}</button
                >
              </div>
            {/if}
          </div>
        {/each}
      </div>
      {#if chordAccount.installError !== null}
        <p class="s-after bad" data-testid="offered-error">{chordAccount.installError}</p>
      {:else}
        <p class="s-after">Turned on elsewhere and not installed here. Plugins run code of their own, so each is yours to add.</p>
      {/if}
    </div>
  {/if}

  {#if overview.signedIn}
    <div class="s-grp" data-testid="chord-account-machines">
      <div class="s-head">
        <h3 class="s-title">Your machines</h3>
        {#if chordAccount.machines !== null}
          <span class="s-hint" data-testid="machines-count"
            >{countMachines(devices)}</span
          >
        {/if}
      </div>
      <div class="s-card">
        {#if live}
          <AccountPhoneAsks {now} />
        {/if}
        {#each [...machines, ...phones] as machine (machine.id)}
          {@const added = phonesToRemoveWith(machine, devices)}
          <div
            class="s-row"
            data-testid="machine-row"
            data-machine={machine.id}
            data-current={machine.current ? "true" : null}
            data-phone={isPhone(machine.platform) ? "true" : null}
          >
            <span class="who">
              <span class="laptop"><AccountGlyph name={isPhone(machine.platform) ? "phone" : "laptop"} size={14} /></span>
              <span class="s-name"
                ><span class="machine-name"
                  >{machineName(machine)}{#if machine.current}<span class="this" data-testid="machine-this"
                      >This machine</span
                    >{/if}</span
                ><small
                  >{machineLine(machine, now)}{#if openWords(machine) !== null}<span data-testid="machine-open"
                      >{` · ${openWords(machine)}`}</span
                    >{/if}</small
                ></span
              >
            </span>
            {#if !machine.current}
              <div class="s-ctl">
                <button
                  class="s-btn"
                  onclick={() => askRemove(machine.id)}
                  disabled={removing === machine.id}
                  data-testid="machine-remove">Remove</button
                >
              </div>
            {/if}
          </div>
          {#if removing === machine.id}
            <div class="s-inset" data-testid="machine-remove-ask">
              <p>
                <b>Remove {machineName(machine)}?</b> It is signed out and gets nothing more from your account, and its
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
                        onchange={(event) => tick(phone.id, event.currentTarget.checked)}
                      />
                      <span>{machineName(phone)}<small>{addedByWords(phone)}</small></span>
                    </label>
                  {/each}
                </fieldset>
              {/if}
              <div class="s-line end">
                <button class="s-btn" onclick={() => (removing = null)} data-testid="machine-remove-cancel"
                  >Cancel</button
                >
                <button class="s-btn danger" onclick={() => void remove(machine.id)} data-testid="machine-remove-confirm"
                  >Remove</button
                >
              </div>
            </div>
          {/if}
        {/each}
        {#if chordAccount.removedUnsigned.length > 0}
          {@const several = chordAccount.removedUnsigned.length > 1}
          <div class="s-inset" role="status" data-testid="machine-removed-unsigned">
            <p class="alone">
              <b>{listWords(chordAccount.removedUnsigned.map(machineName))}</b>
              {several ? "were" : "was"} removed without a signed statement: your other machines learn of
              {several ? "them" : "it"} from the account only.
              <button class="inline-link" onclick={newKeyAfterRemoval} data-testid="machine-removed-new-key"
                >Make a new account key</button
              >
              to keep {several ? "them" : "it"} out.
            </p>
          </div>
        {/if}
        {#if chordAccount.machines === null}
          <div class="s-empty" data-testid="machines-reading">Reading the machines</div>
        {/if}
        {#if live && keysHeld}
          <AccountAddPhone />
        {/if}
        {#if live}
          <div class="s-row" data-testid="account-everywhere">
            <span class="s-name"
              ><span>Sign out everywhere</span><small
                >Signs out every machine{phones.length > 0 ? " and phone" : ""}, this one too.</small
              ></span
            >
            <div class="s-ctl">
              <button
                class="s-btn"
                onclick={askEverywhere}
                disabled={everywhereOpen || leaving.everywhereBusy}
                data-testid="account-everywhere-open">Sign out everywhere</button
              >
            </div>
          </div>
          {#if everywhereOpen}
            <div class="s-inset" data-testid="account-everywhere-ask" data-unknown={leaving.everywhereUnknown ? "true" : null}>
              {#if leaving.everywhereUnknown}
                <p data-testid="account-everywhere-unknown">
                  <b>No answer came.</b> It is not known whether every machine was signed out. Nothing changed on this
                  machine and syncing goes on. Try again to find out.
                </p>
              {:else}
                <p>
                  <b>{everywhereQuestion()}</b>
                  {everywhereBody()}
                </p>
              {/if}
              <div class="s-line">
                <span class="push"></span>
                <button class="s-btn" onclick={cancelEverywhere} data-testid="account-everywhere-cancel">Cancel</button>
                <button
                  class="s-btn danger"
                  onclick={() => void signOutEverywhere()}
                  disabled={leaving.everywhereBusy}
                  data-testid="account-everywhere-confirm"
                  >{leaving.everywhereUnknown ? "Try again" : "Sign out everywhere"}</button
                >
              </div>
            </div>
          {/if}
        {/if}
      </div>
      {#if leaving.everywhereError !== null}
        <p class="s-after bad" role="alert" data-testid="account-everywhere-error">{leaving.everywhereError}</p>
      {:else if leaving.everywhereUncleared && overview.signedOutEverywhere !== null}
        <p class="s-after" data-testid="account-everywhere-uncleared">
          This machine's sign-in could not be removed from its keychain. The account refuses it now.
        </p>
      {:else if chordAccount.machinesError !== null}
        <p class="s-after bad" data-testid="machines-error">{chordAccount.machinesError}</p>
      {/if}
      {#if live && overview.phone?.status === "open"}
        <p class="s-after" data-testid="phone-after">
          The code only lets a phone ask; nothing gets in until you add it here.
        </p>
      {/if}
      <p class="s-after" data-testid="machines-remote">
        Opening these machines, and letting them open this one, is in <button
          class="inline-link"
          onclick={openRemoteMachines}
          data-testid="machines-remote-link">Remote machines</button
        >.
      </p>
    </div>
  {/if}

  {#if overview.signedIn && overview.keys === "held"}
    <AccountKeyGroup {now} />
  {/if}

  {#if live}
    <AccountYourData />
  {/if}

  <p class="s-after pages" data-testid="chord-account-pages">
    <a href={pageUrl("terms")} onclick={(event) => openPage(event, "terms")} data-testid="chord-account-terms"
      >Terms</a
    >
    <a href={pageUrl("privacy")} onclick={(event) => openPage(event, "privacy")} data-testid="chord-account-privacy"
      >Privacy</a
    >
  </p>
</section>

<style>
  .who-row {
    min-height: 58px;
  }

  .who {
    display: flex;
    align-items: center;
    gap: 12px;
    min-width: 0;
  }

  .who .s-name > span:first-child {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .person,
  .laptop {
    display: inline-flex;
    flex: none;
    color: var(--ink-3);
  }

  .gap {
    margin-left: 7px;
  }

  .ok {
    display: inline-flex;
    flex: none;
    color: var(--add);
  }

  .push {
    flex: 1;
  }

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

  .pages {
    display: flex;
    gap: 14px;
    margin-top: 10px;
  }

  .pages a {
    color: var(--ink-3);
    text-decoration: underline;
    text-underline-offset: 2px;
  }

  .pages a:hover {
    color: var(--ink-2);
  }

  .state {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    min-width: 0;
    font-size: 12.5px;
    color: var(--ink-3);
    white-space: nowrap;
  }

  .state[data-tone="warn"] {
    color: var(--dormant);
  }

  .state[data-tone="accent"] {
    color: var(--accent);
  }

  .ic {
    display: inline-flex;
  }

  .ic.check {
    color: var(--add);
  }

  .ic.turning {
    color: var(--accent);
  }

  .ic.info {
    flex: none;
    color: var(--accent);
  }

  .kind {
    display: inline-flex;
    align-items: center;
    height: 17px;
    margin-left: 8px;
    padding: 0 5px;
    border: 1px solid var(--rule-strong, var(--rule));
    border-radius: var(--radius-tag, 4px);
    font-size: 10.5px;
    vertical-align: 1px;
    color: var(--ink-3);
  }

  small.where {
    font-family: var(--mono);
    font-size: 11.5px;
    overflow-wrap: anywhere;
  }

  .s-line.end {
    justify-content: flex-end;
  }

  .part,
  .machine-name {
    display: inline-flex;
    align-items: center;
    gap: 5px;
  }

  .title-with-tip {
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }

  .proj > span:first-child {
    font-weight: 500;
  }

  .proj.muted > span:first-child {
    color: var(--ink-3);
  }

  .why-inline {
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }

  .muted-row {
    min-height: 36px;
  }

  .tag {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    height: 18px;
    padding: 0 6px;
    border-radius: var(--radius-tag, 4px);
    background: color-mix(in srgb, var(--dormant) 16%, transparent);
    font-size: 11px;
    color: var(--dormant);
  }

  .this {
    display: inline-flex;
    align-items: center;
    height: 18px;
    padding: 0 6px;
    border-radius: var(--radius-tag, 4px);
    background: var(--accent-soft);
    font-size: 11px;
    color: var(--accent);
  }

  small.warn {
    margin-top: 2px;
    color: var(--dormant);
  }

  .s-btn.danger,
  .s-btn.danger:hover:not(:disabled) {
    border-color: transparent;
    background: var(--del);
    color: var(--surface);
  }
</style>
