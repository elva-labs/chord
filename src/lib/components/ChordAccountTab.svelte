<script lang="ts">
  import { onDestroy } from "svelte";
  import {
    MOST_STYLE_KIB,
    PART_NAMES,
    cancelSignIn,
    cardLine,
    chordAccount,
    loadMachines,
    machineLine,
    dismissMet,
    installOffered,
    newerParts,
    openJoining,
    openSetUp,
    removeMachine,
    said,
    setPart,
    signIn,
    signOut,
    updateChord,
  } from "$lib/chordAccount.svelte";
  import type { AccountMachine, AccountSyncPart } from "$lib/core";
  import Switch from "./Switch.svelte";
  import AccountGlyph from "./AccountGlyph.svelte";
  import AccountPicture from "./AccountPicture.svelte";
  import AccountWaitingList from "./AccountWaitingList.svelte";
  import AccountRequests from "./AccountRequests.svelte";
  import AccountKeyGroup from "./AccountKeyGroup.svelte";
  import { KIND_NAMES, pluginName } from "$lib/accountChanges";

  /**
   * The Settings page of the Chord account: the account card, the
   * machines asking to join, the changes from other machines waiting for a
   * yes, what syncs, the names merged from two machines, the account's
   * machines and the account key. Signed out it is the
   * card alone, with the way to sign in. A state with more to it than a
   * line, such as a sign-in that ran out, opens under the card with its
   * way out, unless a row further down already says it. Sign out and
   * removing a machine each ask first, in the row they start from. A call
   * that fails says so beside what started it.
   */

  const PARTS: { part: AccountSyncPart; line: string }[] = [
    { part: "look", line: "Theme, palette, fonts and background" },
    {
      part: "agentsAndPreferences",
      line: "Agents, teams, workflows and settings. What changes an agent waits for your yes on each machine.",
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

  let signedIn = $derived(overview.signedIn);
  /** The parts a newer Chord saved are said on their rows, with the
      update, so the card does not say it again. */
  let saidOnRows = $derived(told.state === "update" && newer.length > 0 && overview.keys === "held");
  let more = $derived(told.body !== null && told.state !== "approve" && !saidOnRows);
  let cardError = $derived(
    chordAccount.error?.at === "signIn" || chordAccount.error?.at === "signOut" ? chordAccount.error.text : null,
  );
  let switchError = $derived(chordAccount.error?.at === "switch" ? chordAccount.error.text : null);
  let metError = $derived(chordAccount.error?.at === "met" ? chordAccount.error.text : null);
  // The machines are read whenever the page shows a signed-in account.
  $effect(() => {
    if (signedIn) void loadMachines();
  });

  // A question left open goes with the page.
  onDestroy(() => {
    chordAccount.signOutAsked = false;
    chordAccount.keyNotKept = false;
  });

  function machineName(machine: AccountMachine): string {
    return machine.label ?? "Unnamed machine";
  }

  async function remove(id: string) {
    removing = null;
    await removeMachine(id);
  }

  let machines = $derived(chordAccount.machines ?? []);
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
                <button class="s-btn pri" onclick={openSetUp} data-testid="chord-account-set-up">Set up</button>
                <button
                  class="s-btn"
                  onclick={() => (chordAccount.signOutAsked = true)}
                  data-testid="chord-account-more-sign-out">Sign out</button
                >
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

  {#if overview.signedIn}
    <AccountRequests {now} />
    <AccountWaitingList {now} />
  {/if}

  {#if overview.signedIn && overview.keys === "held"}
    <div class="s-grp" data-testid="chord-account-syncs">
      <div class="s-head">
        <h3 class="s-title">What syncs</h3>
        <span class="s-hint">To your other machines</span>
      </div>
      <div class="s-card">
        {#each PARTS as { part, line } (part)}
          {@const readOnly = newer.includes(part)}
          <div class="s-row top" data-testid="sync-part" data-part={part} data-read-only={readOnly ? "true" : null}>
            <span class="s-name">
              <span class="part" id="sync-part-{part}"
                >{PART_NAMES[part]}{#if readOnly}<span class="tag" data-testid="sync-part-read-only"
                    ><AccountGlyph name="lock" size={11} />Read only</span
                  >{/if}</span
              >
              <small>{line}</small>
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
      </div>
      {#if switchError !== null}
        <p class="s-after bad" role="alert" data-testid="chord-account-switch-error">{switchError}</p>
      {:else}
        <p class="s-after" data-testid="chord-account-locked">
          All of it is locked on this machine before it leaves. Chord's server cannot read it.
        </p>
      {/if}
    </div>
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
        <h3 class="s-title">Machines</h3>
        {#if chordAccount.machines !== null}
          <span class="s-hint" data-testid="machines-count"
            >{machines.length} on this account</span
          >
        {/if}
      </div>
      <div class="s-card">
        {#each machines as machine (machine.id)}
          <div
            class="s-row"
            data-testid="machine-row"
            data-machine={machine.id}
            data-current={machine.current ? "true" : null}
          >
            <span class="who">
              <span class="laptop"><AccountGlyph name="laptop" size={14} /></span>
              <span class="s-name"
                ><span class="machine-name"
                  >{machineName(machine)}{#if machine.current}<span class="this" data-testid="machine-this"
                      >This machine</span
                    >{/if}</span
                ><small>{machineLine(machine, now)}</small></span
              >
            </span>
            {#if !machine.current}
              <div class="s-ctl">
                <button
                  class="s-btn"
                  onclick={() => (removing = machine.id)}
                  disabled={removing === machine.id}
                  data-testid="machine-remove">Remove</button
                >
              </div>
            {/if}
          </div>
          {#if removing === machine.id}
            <div class="s-inset" data-testid="machine-remove-ask">
              <p>
                <b>Remove {machineName(machine)}?</b> It is signed out and gets nothing more from your account. What it
                has already downloaded stays readable on it. If it was lost or stolen, make a new account key as well.
              </p>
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
        {#if chordAccount.machines === null}
          <div class="s-empty" data-testid="machines-reading">Reading the machines</div>
        {/if}
      </div>
      {#if chordAccount.machinesError !== null}
        <p class="s-after bad" data-testid="machines-error">{chordAccount.machinesError}</p>
      {/if}
    </div>
  {/if}

  {#if overview.signedIn && overview.keys === "held"}
    <AccountKeyGroup {now} />
  {/if}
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
    gap: 8px;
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
    color: var(--on-accent, var(--surface));
  }
</style>
