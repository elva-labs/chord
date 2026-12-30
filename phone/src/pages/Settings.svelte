<script lang="ts">
  import { ownSheet, placeOf, rememberScroll } from "../place.svelte";
  /** Account details and the phone's name, over the sessions list. */
  import { onMount, tick } from 'svelte';
  import AccountGlyph from '$lib/components/AccountGlyph.svelte';
  import Chevron from '$lib/components/Chevron.svelte';
  import PushedBar from '../pairing/PushedBar.svelte';
  import { phone } from '../phone';
  import { offers, platformWords } from '../platform';
  import manifest from "../../../package.json";
  import { display, following } from "../sessions.svelte";
  import { theme } from '../../../src/lib/themePaint.svelte';
  import ProfilePicture from '../components/ProfilePicture.svelte';
  import { hints, hintsOn, setHintsOn } from '../hints.svelte';
  import { localPermission } from '../direct.svelte';
  import { noticeSystem } from '../notifications.svelte';
  import { accountCopy, addedDate, computersOf, computerSummary, profilePicture, refreshSettings, renamePhone, signOutPhone } from '../settings.svelte';
  import { covered, push } from '../route.svelte';
  const page = placeOf();
  ownSheet(page, "confirming");
  ownSheet(page, "rename");
  ownSheet(page, "machines");
  const says = platformWords();
  const source = phone();
  const status = accountCopy;
  const self = $derived(status.data?.devices.find(d => d.current));
  // Which computers are there is kept; how they are is only ever live.
  const list = $derived(display.list(following.list));
  const computers = $derived(computersOf(status.data?.devices ?? [], list?.machines ?? [], device => list === null || display.unknown(device)));
  const summary = $derived(status.data ? computerSummary(computers) : status.refreshing ? 'Loading…' : 'Not loaded yet');
  const picture = $derived(profilePicture(status.data?.picture));
  const who = $derived(status.data?.name ?? status.data?.login);
  const failed = $derived(status.error ?? (status.stale && (status.data ? 'Could not refresh.' : status.stale)));
  let dialog = $state<HTMLDivElement | null>(null);
  function close() {
    confirm = false;
    renaming = false;
    machines = false;
  }
  let confirm = $state(page.confirming);
  let renaming = $state(page.rename !== undefined);
  let machines = $state(page.machines);
  let name = $state(page.rename ?? '');
  $effect(() => {
    page.confirming = confirm;
    page.rename = renaming ? name : undefined;
    page.machines = machines;
  });
  // The dialog shares the system back gesture and restores its opener.
  $effect(() => {
    if (!confirm && !renaming && !machines) return;
    const from = document.activeElement;
    const uncover = covered(close);
    void tick().then(() => dialog?.querySelector<HTMLElement>('input,button')?.focus());
    return () => {
      uncover();
      if (from instanceof HTMLElement && from.isConnected) from.focus();
    };
  });
  const denied = () => noticeSystem()?.enabled === false;
  const local = localPermission();
  onMount(local.follow);
  let blocked = $state(denied());
  function refreshPermission() {
    blocked = denied();
  }
  $effect(() => {
    if (!status.data?.notifications) return;
    refreshPermission();
    window.addEventListener("chord-notifications", refreshPermission);
    return () => window.removeEventListener("chord-notifications", refreshPermission);
  });
  onMount(() => {
    status.error = null;
    void refreshSettings(source);
  });
  /** Keeps keyboard focus in the open dialog. */
  function pressed(event: KeyboardEvent) {
    if (!dialog) return;
    if (event.key === 'Escape') {
      event.preventDefault();
      close();
    }
    if (event.key === 'Tab') {
      const options = [...dialog.querySelectorAll<HTMLElement>('button:not(:disabled),input')];
      const at = options.indexOf(document.activeElement as HTMLElement);
      event.preventDefault();
      options[(at + (event.shiftKey ? -1 : 1) + options.length) % options.length]?.focus();
    }
  }
</script>
<svelte:window onkeydown={pressed} />

<main {@attach rememberScroll} data-testid="settings" class="settings">
  <PushedBar title="Settings" />
  <div class={["set", { noted: failed }]}>
    <h3>Chord account</h3>
    <section data-card>
      <div class="row">
        <span class={["avatar", { waiting: !status.data }]} data-testid="settings-avatar">
          <ProfilePicture {picture}>
            {#snippet fallback()}{status.data ? (who ?? 'C').slice(0, 1) : ''}{/snippet}
          </ProfilePicture>
        </span>
        <span>
          <span class="one">{who ?? 'Chord account'}</span>
          <small class="one">{status.data ? status.data.login ?? 'Signed in' : status.refreshing ? 'Loading account…' : 'Not loaded yet'}</small>
        </span>
      </div>
      <button class="row" data-testid="settings-machines" onclick={() => machines = true}>
        <span>Machines<small class="one">{summary}</small></span>
        <span class="value">{status.data ? computers.length : ''}<Chevron open={false} size={14} /></span>
      </button>
    </section>
    <h3>This phone</h3>
    <section data-card>
      <button
        class="row"
        data-testid="rename-phone"
        disabled={!self}
        onclick={() => {
          name = self?.name ?? '';
          renaming = true;
        }}
      >
        <span>Name<small>How your machines list it</small></span>
        <span class="value"><bdi>{self?.name ?? (status.data ? 'This phone' : '…')}</bdi><Chevron open={false} size={14} /></span>
      </button>
      <div class="row">
        <span>
          Added
          <small class="one">
            {self ? addedDate(self.added) : '…'}{self?.addedBy ? `, from ${status.data?.devices.find(d => d.id === self.addedBy)?.name ?? 'a desktop'}` : ''}{self ? '.' : ''}
          </small>
          <small class="next">{says.keyKept}</small>
        </span>
      </div>
      {#if offers().notifications && status.data?.notifications !== null}
        {const choices = $derived(status.data?.notifications?.choices)}
        <button class="row" data-testid="settings-notifications" disabled={!status.data} onclick={()=>push({screen:"notifications"})}>
          <span>Notifications<small>Questions, permissions, finished turns</small></span>
          <span class="value">{!choices ? "" : !choices.on ? "Off" : blocked ? `Off in ${says.noticesIn}` : "On"}<Chevron open={false} size={14}/></span>
        </button>
      {/if}
      {#if local.state.denied}
        <button class="row" data-testid="settings-direct" onclick={() => window.ChordSystem?.allowDirect?.()}>
          <span>Direct connection<small>Connect straight to a Mac on the same network.</small></span>
          <span class="value">Off in Android<Chevron open={false} size={14} /></span>
        </button>
      {/if}
      <button class="row" role="switch" aria-label="Hints" aria-checked={hintsOn()} data-testid="settings-hints" disabled={!hints.known} onclick={() => setHintsOn(!hintsOn())}>
        <span>Hints<small>A line now and then about something Chord can do. Each shows once.</small></span>
        <i class={{ on: hintsOn() }}></i>
      </button>
    </section>
    <h3>Appearance <small>From your account</small></h3>
    <section data-card>
      <div class="row">
        <span>
          Look
          <small>
            {theme.look === "modern" ? "Modern" : "Terminal"}, {theme.palette},
            {theme.choice === "system" ? "light and dark with the system" : theme.choice}
          </small>
        </span>
      </div>
      <div class="row" data-testid="follow-desktop">
        <span>Follow the desktop<small>Changes made on a machine show here</small></span>
      </div>
    </section>
    <h3>Sign out</h3>
    <section data-card>
      <div class="row">
        <span>
          Sign out on this phone
          <small>Removes this phone and its key from your account. Your sessions go on on your machines.</small>
        </span>
        <button class="danger" data-testid="sign-out" disabled={status.busy} onclick={() => confirm = true}>Sign out</button>
      </div>
    </section>
    <p class="about">Chord {manifest.version} {says.madeFor}.</p>
  </div>
  {#if failed}
    <div class="notice" data-testid="settings-notice">
      <span role="alert">{failed}</span>
      <button disabled={status.refreshing} onclick={() => { status.error = null; void refreshSettings(source); }}>{status.refreshing ? 'Trying…' : 'Try again'}</button>
    </div>
  {/if}
  {#if confirm || renaming || machines}
    <div class="scrim"></div>
    <div
      bind:this={dialog}
      class="dialog"
      role="dialog"
      aria-modal="true"
      aria-label={confirm ? 'Sign out on this phone?' : renaming ? 'Phone name' : 'Machines'}
      tabindex="-1"
    >
      {#if confirm}
        <b>Sign out on this phone?</b>
        <p>This phone's key is removed from your account and from the phone. To come back, add it from a desktop again.</p>
        <footer>
          <button onclick={() => confirm = false}>Cancel</button>
          <button
            class="danger"
            disabled={status.busy}
            onclick={() => {
              confirm = false;
              void signOutPhone(source);
            }}
          >Sign out</button>
        </footer>
      {:else if renaming}
        <form onsubmit={(e) => {
          e.preventDefault();
          renaming = false;
          void renamePhone(source, name);
        }}>
          <label>Phone name<input data-testid="phone-name" bind:value={name} maxlength="100" required /></label>
          <footer>
            <button type="button" onclick={() => renaming = false}>Cancel</button>
            <button disabled={status.busy}>Save</button>
          </footer>
        </form>
      {:else}
        <b>Machines</b>
        {#each computers as computer (computer.id)}
          <div class="row" data-testid="settings-computer">
            <AccountGlyph name="laptop" size={20} />
            <bdi>{computer.name}</bdi>
            <small>{computer.state}</small>
          </div>
        {/each}
        <button onclick={() => machines = false}>Done</button>
      {/if}
    </div>
  {/if}
</main>

<style>

  .settings {
    min-height: 100dvh;
    color: var(--ink);
    background: var(--bg);
  }

  .set {
    padding: 0 calc(var(--inset-right) + 14px) calc(24px + var(--inset-bottom)) calc(var(--inset-left) + 14px);
  }

  .set.noted {
    padding-bottom: calc(96px + var(--inset-bottom));
  }

  /* Lies over the page's end, so a failure moves nothing. */
  .notice {
    position: fixed;
    z-index: 10;
    left: calc(var(--inset-left) + 14px);
    right: calc(var(--inset-right) + 14px);
    bottom: calc(12px + var(--inset-bottom));
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 6px 6px 14px;
    border-radius: var(--card-radius, 12px);
    background: var(--surface);
    box-shadow: var(--card-cast), inset 0 0 0 1px var(--rule-strong);
    color: var(--ink-2);
    font-size: 13.5px;
  }

  .notice span {
    flex: 1;
  }

  .notice button {
    flex: none;
    min-height: 40px;
    font-weight: 600;
    color: var(--ink);
  }

  /* One line whatever it says, so a row keeps its height. */
  .one {
    display: block;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  small.next {
    margin-top: 0;
  }

  .avatar.waiting {
    background: var(--rule);
  }

  h3 {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    margin: 20px 2px 8px;
    font-size: 14px;
    font-weight: 600;
    color: var(--ink);
  }

  section {
    border-radius: var(--card-radius, 12px);
    background: var(--paint-card, var(--surface));
    overflow: hidden;
    box-shadow: var(--card-cast);
  }

  .row {
    display: flex;
    width: 100%;
    gap: 12px;
    align-items: center;
    justify-content: space-between;
    min-height: 52px;
    padding: 9px 14px;
    text-align: left;
    border: 0;
    background: none;
    color: inherit;
    font-size: 15px;
  }

  .row + .row {
    border-top: 1px solid var(--rule);
  }

  .row > span:first-child:not(.avatar) {
    flex: 1;
    min-width: 0;
  }

  small {
    display: block;
    color: var(--ink-2);
    font-size: 13px;
    line-height: 1.4;
    margin-top: 3px;
  }

  i {
    flex: none;
    width: 40px;
    padding: 3px;
    border-radius: 16px;
    background: var(--rule-strong);
  }

  i::before {
    content: "";
    display: block;
    width: 18px;
    height: 18px;
    border-radius: 50%;
    background: white;
  }

  i.on {
    background: var(--accent);
  }

  i.on::before {
    margin-left: auto;
  }

  h3 small {
    font-size: 12px;
  }

  .avatar {
    display: flex;
    flex: none;
    align-items: center;
    justify-content: center;
    width: 44px;
    height: 44px;
    border-radius: 50%;
    overflow: hidden;
    color: white;
    background: var(--accent);
  }

  .avatar + span {
    flex: 1;
    min-width: 0;
  }

  button {
    cursor: pointer;
    font: inherit;
  }

  button:not(.row) {
    border: 0;
    border-radius: var(--radius, 7px);
    background: transparent;
    padding: 8px 12px;
    color: inherit;
  }

  button.danger {
    box-shadow: inset 0 0 0 1px var(--rule-strong);
    color: var(--del);
  }

  .danger {
    color: var(--del);
    white-space: nowrap;
  }

  .about {
    text-align: left;
    font-size: 12px;
    color: var(--ink-2);
    margin: 20px 2px;
  }

  .scrim {
    position: fixed;
    inset: 0;
    z-index: 20;
    background: rgb(0 0 0 / .32);
  }

  .dialog {
    border-radius: var(--card-radius, 12px);
    background: var(--surface);
    box-shadow: var(--card-cast);
    position: fixed;
    z-index: 21;
    top: 33%;
    left: calc(var(--inset-left) + 24px);
    right: calc(var(--inset-right) + 24px);
    padding: 20px 18px 14px;
  }

  .dialog b {
    font-size: 17px;
  }

  .dialog p {
    margin: 8px 0 14px;
    font-size: 14.5px;
    color: var(--ink-2);
  }

  footer {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }

  footer button {
    min-height: 40px;
    padding: 0 14px;
  }

  input {
    display: block;
    width: 100%;
    margin: 12px 0;
    padding: 10px;
    font: inherit;
  }

  /* A phone on its side: the dialog stands in the middle of what the
     keyboard leaves, and scrolls when that is less than it needs. */
  @media (max-height: 500px) {
    .dialog {
      top: calc(var(--inset-top) + 8px);
      bottom: calc(max(var(--inset-bottom), var(--inset-keyboard)) + 8px);
      height: fit-content;
      max-height: calc(100dvh - var(--inset-top) - max(var(--inset-bottom), var(--inset-keyboard)) - 16px);
      margin-block: auto;
      padding: 12px 18px 8px;
      overflow-y: auto;
    }

    .dialog input {
      margin: 6px 0;
    }
  }

  .value {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
</style>
