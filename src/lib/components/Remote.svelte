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
  import { apart, platformWord, relay, standingWords, stateWords } from "$lib/relay.svelte";
  import { chordAccount, openSetUp } from "$lib/chordAccount.svelte";
  import { openChordAccount } from "$lib/settings.svelte";
  import SheetClose from "$lib/components/SheetClose.svelte";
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
<div class="s-scrim" onclick={closeRemote} use:coversBrowser data-testid="remote-scrim">
  <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div
    class="dialog s-dialog s-sheet"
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
    <header class="s-sheet-head">
      <h2 class="s-sheet-title" id="remote-title">
        {#if remote.step === "browse" && remote.target !== null}
          On {machineName(remote.target)}
        {:else}
          Open a project on another machine
        {/if}
      </h2>
      <SheetClose onclick={closeRemote} testid="remote-close" />
    </header>

    <div class="s-sheet-body">
      {#if remote.step === "pick"}
        {#if relay.machines.length > 0}
          <p class="s-say">
            The machines in your Chord account that let others open them. Pick one, then a folder on it.
          </p>
          <div class="s-card s-opts" role="listbox" aria-label="Machines" data-testid="relay-machines">
            {#each relay.machines as machine (machine.device)}
              {@const platform = platformWord(machine.platform)}
              <!-- svelte-ignore a11y_role_has_required_aria_props -->
              <button
                class="s-opt machine"
                class:off={!machine.choosable}
                role="option"
                disabled={!machine.choosable || remote.busy}
                onclick={() => openMachine(machine.device)}
                data-testid="relay-machine"
                data-state={machine.state}
              >
                <span class="dot" class:on={machine.state !== "asleep" && machine.state !== "offline" && machine.state !== "closed"}></span>
                <span class="s-opt-name"
                  ><span class="name">{machine.name === null ? "Unnamed machine" : apart(machine.name)}</span>{#if platform !== null}<span class="s-opt-sub"
                      >{platform}</span
                    >{/if}</span
                >
                <span class="s-opt-aside state">{stateWords(machine, now)}</span>
              </button>
            {/each}
          </div>
          <p class="s-say quiet">
            A machine is listed once it signs in to your account: on a server, run <code>chord-remote sign-in</code> there.
          </p>
        {:else if relay.standing.state === "connected"}
          <p class="s-say" data-testid="remote-none">
            No other machine is signed in to your Chord account. On a server, run <code>chord-remote sign-in</code> there. On
            a computer with Chord, sign in, then turn on Let your other machines open this one in Settings › Remote machines.
          </p>
        {:else}
          <p class="s-say" data-testid="remote-none">{standingWords(chordAccount.overview.login).line}</p>
          {#if relay.standing.state === "signed_out"}
            <div class="s-sheet-foot">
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
            <p class="s-say quiet none">No folders in here.</p>
          {/each}
        </div>
        <div class="s-sheet-foot">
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
  .dialog {
    width: min(520px, calc(100vw - 48px));
  }

  .none {
    padding: 8px 14px;
  }

  code {
    font-family: var(--mono);
    font-size: 11.5px;
    color: var(--ink);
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

  .s-opts {
    overflow: hidden;
  }

  .machine {
    gap: 7px;
  }

  .dirs {
    display: flex;
    flex: none;
    flex-direction: column;
    max-height: 40vh;
    padding: 4px;
    overflow-y: auto;
    scrollbar-width: thin;
  }

  .dir {
    display: flex;
    flex: none;
    align-items: center;
    gap: 8px;
    padding: 5px 10px;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    font-family: var(--chrome);
    font-size: 12.5px;
    text-align: left;
    color: var(--ink);
    cursor: pointer;
  }

  .folder {
    flex: none;
    fill: none;
    stroke: var(--ink-3);
    stroke-width: 1.4;
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  .dir:hover:not(:disabled) {
    background: color-mix(in srgb, var(--ink) 5%, transparent);
  }

  /* The folder the keyboard is on is lit, since Enter goes into it. */
  .dir:focus:not(:disabled) {
    background: var(--accent-soft);
  }

  .dir:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }

  .dir:disabled {
    cursor: default;
  }

  .dir.up {
    color: var(--ink-3);
  }

  .label {
    flex: 1;
    min-width: 0;
    line-height: 1.4;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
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

  /* A machine that cannot be opened from here is greyed. */
  .machine.off .s-opt-name {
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
