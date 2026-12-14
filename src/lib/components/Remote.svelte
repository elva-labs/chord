<script lang="ts">
  import { onMount, tick, untrack } from "svelte";
  import { coversBrowser } from "$lib/browser.svelte";
  import { returnFocus } from "$lib/layout.svelte";
  import {
    browse,
    choose,
    closeRemote,
    machineName,
    openMachine,
    parentOf,
    pathOn,
    remote,
  } from "$lib/remote.svelte";
  import { machines, updateCommands } from "$lib/machines.svelte";
  import { platformWord, relay, standingWords, stateWords } from "$lib/relay.svelte";
  import { chordAccount, openSetUp } from "$lib/chordAccount.svelte";
  import { openChordAccount } from "$lib/settings.svelte";
  import UpdateCommand from "$lib/components/UpdateCommand.svelte";

  /**
   * Reaching a machine. Over the workbench like the settings, and closed the
   * same ways. One of the account's machines is picked from a list, then a
   * folder on it. With no machine to list, it says why and what to do.
   */

  let dialog: HTMLDivElement;

  // The keyboard is taken on the way in and handed back on the way out,
  // whichever way the dialog closed.
  onMount(() => {
    dialog.focus();
    return returnFocus;
  });

  /** The keyboard goes to the first machine that can be picked, also when
      the list comes after the dialog, or to the button that signs in. */
  $effect(() => {
    void relay.machines;
    void relay.standing.state;
    untrack(() => {
      if (remote.step !== "pick" || document.activeElement !== dialog) return;
      const choice =
        dialog.querySelector<HTMLElement>("[data-testid='relay-machine']:not(:disabled)") ??
        dialog.querySelector<HTMLElement>("[data-testid='remote-account']");
      choice?.focus();
    });
  });

  /** Signing in is done in the account's own dialog or Settings page. */
  function toAccount() {
    closeRemote();
    if (chordAccount.overview.signedIn) openSetUp();
    else openChordAccount();
  }

  /** The clock the last-seen words are read against, moved on each time
      the list changes. */
  let now = $derived.by(() => {
    void relay.machines;
    return Date.now();
  });

  function onKeydown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      closeRemote();
    }
  }

  /** A button that goes busy drops the keyboard on the way, so Escape may
      arrive at the window rather than the dialog. It still closes. */
  function onWindowKeydown(e: KeyboardEvent) {
    if (e.key === "Escape" && !dialog.contains(e.target as Node)) closeRemote();
  }

  let up = $derived(remote.listing === null ? null : parentOf(remote.listing.path));

  /** When the latest Connect began. */
  let tried = $state(0);
  $effect(() => {
    if (remote.busy) untrack(() => (tried = Date.now()));
  });

  /** A machine whose Chord is too old for this app, with nothing newer
      there, as its daemon said while Connect tried it: the command to run
      there stands in place of the error. */
  let tooOld = $derived(
    remote.error === null
      ? null
      : (Object.values(machines.heard)
          .filter((heard) => heard.refused === "daemon" && heard.waiting === null && heard.at >= tried - 1_000)
          .sort((a, b) => b.at - a.at)[0] ?? null),
  );

  /** The folders are one stop, walked with the arrows. Going into one by
      keyboard keeps the keyboard in the list, on the first of the next. */
  let dirs = $state<HTMLDivElement | null>(null);

  /** Where the keyboard goes in a listing: its first folder, else the way
      up, else the button that opens the folder shown. */
  function first(): HTMLElement | null {
    return (
      dirs?.querySelector<HTMLElement>("[data-testid='remote-dir']:not(:disabled)") ??
      dirs?.querySelector<HTMLElement>('[role="option"]:not(:disabled)') ??
      dialog.querySelector<HTMLElement>("[data-testid='remote-open']")
    );
  }

  async function into(path: string) {
    const keyboard = dirs?.contains(document.activeElement) ?? false;
    await browse(path);
    if (!keyboard) return;
    await tick();
    first()?.focus();
  }

  // Connecting puts the folders in place of the machines, and the button the
  // keyboard was on goes with them: the keyboard goes to the folders.
  $effect(() => {
    if (dirs === null) return;
    untrack(() => {
      const holder = document.activeElement;
      if (holder !== null && holder !== dialog && dialog.contains(holder)) return;
      first()?.focus();
    });
  });
</script>

<svelte:window onkeydown={onWindowKeydown} />

{#snippet folder(up = false)}
  <svg class="folder" viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"
    >{#if up}<path d="M8 12.5v-9M4.5 7 8 3.5 11.5 7" />{:else}<path
        d="M2 4.5a1 1 0 0 1 1-1h3.2l1.5 1.7H13a1 1 0 0 1 1 1v5.3a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1z"
      />{/if}</svg
  >
{/snippet}

<!-- svelte-ignore a11y_click_events_have_key_events -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="scrim" onclick={closeRemote} use:coversBrowser data-testid="remote-scrim">
  <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div
    class="dialog s-dialog"
    data-card
    role="dialog"
    aria-modal="true"
    aria-labelledby="remote-title"
    tabindex="-1"
    bind:this={dialog}
    onclick={(e) => e.stopPropagation()}
    onkeydown={onKeydown}
    data-testid="remote"
  >
    <header>
      <h2 id="remote-title">
        {#if remote.step === "browse" && remote.target !== null}
          On {machineName(remote.target)}
        {:else}
          Open a project on another machine
        {/if}
      </h2>
      <button class="close" onclick={closeRemote} aria-label="Close" title="Close (Esc)" data-testid="remote-close">
        <svg viewBox="0 0 12 12" width="12" height="12" aria-hidden="true"
          ><path d="M2.5 2.5l7 7m0-7l-7 7" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" /></svg
        >
      </button>
    </header>

    <div class="body">
      {#if remote.step === "pick"}
        {#if relay.machines.length > 0}
          <p class="note">
            The machines in your Chord account that let others open them. Pick one, then a folder on it.
          </p>
          <div class="s-card machines" role="listbox" aria-label="Machines" data-testid="relay-machines">
            {#each relay.machines as machine (machine.device)}
              {@const platform = platformWord(machine.platform)}
              <!-- svelte-ignore a11y_role_has_required_aria_props -->
              <button
                class="machine"
                class:off={!machine.choosable}
                role="option"
                disabled={!machine.choosable || remote.busy}
                onclick={() => openMachine(machine.device)}
                data-testid="relay-machine"
                data-state={machine.state}
              >
                <span class="dot" class:on={machine.state !== "asleep" && machine.state !== "offline" && machine.state !== "closed"}></span>
                <span class="label"
                  ><span class="name">{machine.name ?? "Unnamed machine"}</span>{#if platform !== null}<span class="platform"
                      >{platform}</span
                    >{/if}</span
                >
                <span class="state">{stateWords(machine, now)}</span>
              </button>
            {/each}
          </div>
          <p class="note quiet">
            A machine is listed once it signs in to your account: on a server, run <code>chord-remote sign-in</code> there.
          </p>
        {:else if relay.standing.state === "connected"}
          <p class="note" data-testid="remote-none">
            No other machine is signed in to your Chord account. On a server, run <code>chord-remote sign-in</code> there. On
            a computer with Chord, sign in, then turn on Let your other machines open this one in Settings › Remote machines.
          </p>
        {:else}
          <p class="note" data-testid="remote-none">{standingWords(chordAccount.overview.login).line}</p>
          {#if relay.standing.state === "signed_out"}
            <div class="actions">
              <button class="s-btn pri" onclick={toAccount} data-testid="remote-account">Chord account…</button>
            </div>
          {/if}
        {/if}
      {:else if remote.listing !== null}
        <p class="path" data-testid="remote-path">{pathOn(remote.listing.path)}</p>
        <!-- No folder is ever chosen, so none says it is not, which a
             screen reader would read out on each. -->
        <div class="s-card dirs" role="listbox" aria-label="Folders" bind:this={dirs}>
          {#if up !== null}
            <!-- svelte-ignore a11y_role_has_required_aria_props -->
            <button class="dir up" role="option" onclick={() => into(up!)} disabled={remote.busy} data-testid="remote-up">
              {@render folder(true)}..
            </button>
          {/if}
          {#each remote.listing.dirs as dir (dir.path)}
            <!-- svelte-ignore a11y_role_has_required_aria_props -->
            <button class="dir" role="option" onclick={() => into(dir.path)} disabled={remote.busy} data-testid="remote-dir">
              {@render folder()}<span class="label">{dir.name}</span>
            </button>
          {:else}
            <p class="note quiet none">No folders in here.</p>
          {/each}
        </div>
        <div class="actions">
          <button
            class="s-btn pri"
            onclick={() => choose(remote.listing!.path)}
            disabled={remote.busy}
            data-testid="remote-open"
          >
            Open this folder
          </button>
        </div>
      {/if}

      {#if tooOld !== null}
        {@const name = machineName(tooOld.host)}
        <div class="old" data-testid="remote-too-old">
          <p class="error">
            {name} has Chord {tooOld.version}, too old for this app. Run this on {name} to update it, then pick it again:
          </p>
          <UpdateCommand commands={updateCommands(tooOld.host)} />
        </div>
      {:else if remote.error !== null}
        <p class="error" data-testid="remote-error">{remote.error}</p>
      {/if}
    </div>
  </div>
</div>

<style>
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 20;
    background: color-mix(in srgb, var(--bg) 70%, transparent);
    display: flex;
    align-items: flex-start;
    justify-content: center;
    padding-top: 12vh;
  }

  .dialog {
    box-sizing: border-box;
    width: min(520px, calc(100vw - 48px));
    max-height: 76vh;
    display: flex;
    flex-direction: column;
    border-radius: calc(var(--radius) + 5px);
    background: var(--s-ground);
    box-shadow:
      0 0 0 1px var(--rule),
      0 24px 60px -24px rgb(0 0 0 / 0.55);
    font-family: var(--chrome);
    color: var(--ink);
    outline: none;
  }

  header {
    display: flex;
    flex: none;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 16px 16px 8px 20px;
  }

  h2 {
    margin: 0;
    font-family: var(--chrome);
    font-size: var(--s-page-title);
    font-weight: 600;
    letter-spacing: var(--label-track);
    text-transform: var(--label-case);
    color: var(--s-page-title-color);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .close {
    display: grid;
    flex: none;
    place-items: center;
    width: 24px;
    height: 24px;
    padding: 0;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    color: var(--ink-3);
    cursor: pointer;
  }

  .close:hover {
    background: color-mix(in srgb, var(--ink) 7%, transparent);
    color: var(--ink);
  }

  .body {
    min-height: 0;
    overflow-y: auto;
    scrollbar-width: thin;
    padding: 0 20px 20px;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  .note {
    margin: 0;
    font-size: 12.5px;
    line-height: 1.5;
    color: var(--ink-2);
  }

  .note.quiet {
    font-size: 12px;
    color: var(--ink-3);
  }

  .note.none {
    padding: 8px 14px;
  }

  .note code {
    font-family: var(--mono);
    font-size: 11.5px;
    color: var(--ink);
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }

  .path {
    margin: 0;
    font-family: var(--mono);
    font-size: 12px;
    color: var(--ink-2);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .machines,
  .dirs {
    display: flex;
    flex: none;
    flex-direction: column;
    overflow: hidden;
  }

  .dirs {
    max-height: 40vh;
    padding: 4px;
    overflow-y: auto;
    scrollbar-width: thin;
  }

  .machine,
  .dir {
    display: flex;
    flex: none;
    align-items: center;
    border: 0;
    background: none;
    font-family: var(--chrome);
    text-align: left;
    color: var(--ink);
    cursor: pointer;
  }

  .machine {
    --row-round: max(0px, var(--card-radius) - 1px);
    gap: 7px;
    padding: 9px 14px;
    font-size: var(--s-row-label);
  }

  .machine + .machine {
    border-top: 1px solid var(--divider, var(--rule));
  }

  .dir {
    gap: 8px;
    padding: 5px 10px;
    border-radius: var(--radius-sm);
    font-size: 12.5px;
  }

  .folder {
    flex: none;
    fill: none;
    stroke: var(--ink-3);
    stroke-width: 1.4;
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  .machine:hover:not(:disabled),
  .dir:hover:not(:disabled) {
    background: color-mix(in srgb, var(--ink) 5%, transparent);
  }

  /* The row the keyboard is on is lit from the moment the dialog opens,
     since Enter opens it. */
  .machine:focus:not(:disabled),
  .dir:focus:not(:disabled) {
    background: var(--accent-soft);
  }

  /* The ring stands inside the row, round where the card is. */
  .machine:focus-visible,
  .dir:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }

  .machine:first-child {
    border-top-left-radius: var(--row-round);
    border-top-right-radius: var(--row-round);
  }

  .machine:last-child {
    border-bottom-left-radius: var(--row-round);
    border-bottom-right-radius: var(--row-round);
  }

  .machine:disabled,
  .dir:disabled {
    cursor: default;
  }

  .dir.up {
    color: var(--ink-3);
  }

  .dot {
    flex: none;
    align-self: flex-start;
    width: 7px;
    height: 7px;
    margin-top: calc((var(--s-row-label) * 1.4 - 7px) / 2);
    border-radius: 50%;
    background: color-mix(in srgb, var(--ink-3) 70%, transparent);
  }

  .dot.on {
    background: var(--add);
  }

  .label {
    flex: 1;
    min-width: 0;
    line-height: 1.4;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .platform {
    display: block;
    font-size: 12px;
    color: var(--ink-3);
  }

  .state {
    flex: none;
    font-size: 12px;
    color: var(--ink-2);
    white-space: nowrap;
  }

  /* A machine that cannot be opened from here is greyed. */
  .machine.off .label {
    opacity: 0.55;
  }

  .machine.off .state {
    color: var(--ink-3);
  }

  .error {
    margin: 0;
    font-size: 12.5px;
    line-height: 1.5;
    color: var(--del);
  }

  .old {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
</style>
