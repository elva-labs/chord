<script lang="ts">
  import { onMount, tick, untrack } from "svelte";
  import { coversBrowser } from "$lib/browser.svelte";
  import { returnFocus } from "$lib/layout.svelte";
  import {
    browse,
    choose,
    closeRemote,
    connect,
    hostLabel,
    machineName,
    openMachine,
    pair,
    parentOf,
    pathOn,
    remote,
  } from "$lib/remote.svelte";
  import { machines, updateCommands } from "$lib/machines.svelte";
  import { platformWord, relay, stateWords } from "$lib/relay.svelte";
  import UpdateCommand from "$lib/components/UpdateCommand.svelte";

  /**
   * Reaching a machine. Over the workbench like the settings, and closed the
   * same ways. One of the account's machines the relay reaches, picked from
   * a list where the relay is on for the account; or, below, a token pasted
   * from the machine or the name of a host the user's ssh already reaches.
   * Then the machine's folders.
   */

  let dialog: HTMLDivElement;
  let tokenField = $state<HTMLTextAreaElement | null>(null);

  // The keyboard is taken on the way in and handed back on the way out,
  // whichever way the dialog closed.
  onMount(() => {
    dialog.focus();
    const machine = dialog.querySelector<HTMLElement>("[data-testid='relay-machine']:not(:disabled)");
    (machine ?? tokenField)?.focus();
    return returnFocus;
  });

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

  /** Every name worth suggesting: the configuration's hosts and the paired
      machines, once each. */
  let suggestions = $derived(
    Array.from(
      new Set([...remote.hosts.configured, ...remote.hosts.saved.map((saved) => saved.target)]),
    ),
  );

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

  // Connecting puts the folders in place of the fields, and the button the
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

<!-- svelte-ignore a11y_click_events_have_key_events -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="scrim" onclick={closeRemote} use:coversBrowser data-testid="remote-scrim">
  <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div
    class="dialog"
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
          On {hostLabel(remote.target)}
        {:else}
          Open a project on another machine
        {/if}
      </h2>
      <button class="tool" onclick={closeRemote} data-testid="remote-close">Esc</button>
    </header>

    <div class="body">
      {#if remote.step === "connect"}
        {#if relay.machines.length > 0}
          <p class="note">
            The machines in your Chord account that let others open them. Pick one, then a folder on it.
          </p>
          <div class="machines" role="listbox" aria-label="Machines" data-testid="relay-machines">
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
                  ><span class="name">{machine.name ?? "Unnamed machine"}</span
                  >{#if platform !== null}<span class="platform">{" · "}{platform}</span>{/if}</span
                >
                <span class="state">{stateWords(machine, now)}</span>
              </button>
            {/each}
          </div>
          <p class="note quiet">
            A machine is listed once it signs in to your account: on a server, run <code>chord-remote sign-in</code> there.
          </p>
        {/if}
        <p class="note">
          On the machine, run <code>chord-remote connect</code> and paste what it
          prints. It brings the key, the address and the user with it.
        </p>
        <form
          class="fields"
          onsubmit={(e) => {
            e.preventDefault();
            pair();
          }}
        >
          <textarea
            bind:this={tokenField}
            bind:value={remote.token}
            rows="3"
            placeholder="awb1.…"
            autocomplete="off"
            spellcheck="false"
            aria-label="Token"
            data-testid="remote-token"
          ></textarea>
          <div class="actions">
            <button class="primary" type="submit" disabled={remote.busy} data-testid="remote-pair">
              {remote.busy ? "Connecting…" : "Connect"}
            </button>
          </div>
        </form>
        <p class="note quiet">Or a host your ssh already reaches, as you would name it there.</p>
        <form
          class="fields"
          onsubmit={(e) => {
            e.preventDefault();
            connect();
          }}
        >
          <label>
            <span>Host</span>
            <input
              bind:value={remote.host}
              list="remote-hosts"
              placeholder="name, or user@name"
              autocomplete="off"
              spellcheck="false"
              data-testid="remote-host"
            />
            <datalist id="remote-hosts">
              {#each suggestions as name (name)}
                <option value={name}></option>
              {/each}
            </datalist>
          </label>
          <div class="actions">
            <button class="primary" type="submit" disabled={remote.busy} data-testid="remote-connect">
              {remote.busy ? "Connecting…" : "Connect"}
            </button>
          </div>
        </form>
      {:else if remote.listing !== null}
        <p class="path" data-testid="remote-path">{pathOn(remote.listing.path)}</p>
        <!-- No folder is ever chosen, so none says it is not, which a
             screen reader would read out on each. -->
        <div class="dirs" role="listbox" aria-label="Folders" bind:this={dirs}>
          {#if up !== null}
            <!-- svelte-ignore a11y_role_has_required_aria_props -->
            <button class="dir up" role="option" onclick={() => into(up!)} disabled={remote.busy} data-testid="remote-up">
              ..
            </button>
          {/if}
          {#each remote.listing.dirs as dir (dir.path)}
            <!-- svelte-ignore a11y_role_has_required_aria_props -->
            <button class="dir" role="option" onclick={() => into(dir.path)} disabled={remote.busy} data-testid="remote-dir">
              {dir.name}
            </button>
          {:else}
            <p class="note quiet">No folders in here.</p>
          {/each}
        </div>
        <div class="actions">
          <button
            class="primary"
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
            {name} has Chord {tooOld.version}, too old for this app. Run this on {name} to update it, then Connect again:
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
    padding-top: 8vh;
  }

  .dialog {
    width: min(520px, calc(100vw - 48px));
    max-height: 84vh;
    display: flex;
    flex-direction: column;
    background: var(--paint-surface);
    border: 1px solid var(--accent);
    border-radius: var(--radius);
    box-shadow: 0 18px 48px color-mix(in srgb, black 35%, transparent);
    outline: none;
  }

  header {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    padding: 9px var(--pane-pad);
    border-bottom: 1px solid var(--head-rule);
    flex: none;
  }

  h2 {
    margin: 0;
    font-family: var(--chrome);
    font-size: var(--title-size);
    letter-spacing: var(--label-track);
    text-transform: var(--label-case);
    font-weight: 500;
    color: var(--accent);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .body {
    overflow-y: auto;
    padding: 10px var(--pane-pad) 14px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .note {
    margin: 0;
    font-size: 12.5px;
    line-height: 1.5;
    color: var(--ink-2);
  }

  .note.quiet {
    color: var(--ink-3);
  }


  .fields {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  label {
    display: grid;
    grid-template-columns: 8ch 1fr;
    align-items: center;
    gap: 8px;
    font-family: var(--chrome);
    font-size: 10.5px;
    letter-spacing: var(--label-track-tight);
    text-transform: var(--label-case);
    color: var(--ink-3);
  }

  .note code {
    font-family: var(--mono);
    font-size: 11.5px;
    color: var(--ink);
  }

  textarea {
    width: 100%;
    box-sizing: border-box;
    resize: vertical;
    font-family: var(--mono);
    font-size: 11.5px;
    line-height: 1.4;
    padding: 6px 8px;
    border: 1px solid var(--field-border);
    border-radius: var(--radius);
    background: var(--bg);
    color: var(--ink);
    outline: none;
    word-break: break-all;
  }

  textarea:focus {
    border-color: var(--accent);
  }

  input {
    font-family: var(--chrome);
    font-size: 12.5px;
    padding: 5px 8px;
    border: 1px solid var(--field-border);
    border-radius: var(--radius);
    background: var(--bg);
    color: var(--ink);
    outline: none;
  }

  /* On a card that lets a background through, a field is the ink let
     through rather than the window's ground. */
  :global(:root[data-cards]) :is(input, textarea) {
    background: var(--field-bg);
  }

  input:focus {
    border-color: var(--accent);
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }

  .primary {
    font-family: var(--chrome);
    font-size: var(--btn-size);
    font-weight: var(--btn-weight);
    letter-spacing: var(--label-track-tight);
    text-transform: var(--label-case);
    padding: 4px 10px;
    border: 1px solid var(--accent);
    border-radius: var(--radius);
    background: var(--accent-soft);
    color: var(--accent);
    cursor: pointer;
  }

  .primary:disabled {
    opacity: 0.5;
    cursor: default;
  }

  .tool {
    border: 0;
    border-radius: var(--radius);
    background: none;
    font-family: var(--chrome);
    font-size: var(--btn-size);
    letter-spacing: var(--label-track-tight);
    text-transform: var(--label-case);
    color: var(--ink-3);
    cursor: pointer;
    padding: 2px 6px;
  }

  .tool:hover {
    color: var(--accent);
  }

  .path {
    margin: 0;
    font-family: var(--chrome);
    font-size: 11.5px;
    color: var(--ink);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .dirs {
    display: flex;
    flex-direction: column;
    max-height: 40vh;
    overflow-y: auto;
    border: 1px solid var(--rule);
    border-radius: var(--radius);
  }

  .dir {
    text-align: left;
    padding: 4px 10px;
    border: 0;
    border-bottom: 1px solid var(--rule);
    background: none;
    font-family: var(--chrome);
    font-size: 12px;
    color: var(--ink-2);
    cursor: pointer;
  }

  .dir:last-child {
    border-bottom: 0;
  }

  .dir:hover:not(:disabled) {
    color: var(--accent);
    background: var(--accent-soft);
  }

  .dir.up {
    color: var(--ink-3);
  }

  .machines {
    display: flex;
    flex-direction: column;
    border: 1px solid var(--rule);
    border-radius: var(--radius);
  }

  .machine {
    display: flex;
    align-items: baseline;
    gap: 6px;
    text-align: left;
    padding: 4px 10px;
    border: 0;
    border-bottom: 1px solid var(--rule);
    background: none;
    font-family: var(--chrome);
    font-size: 12px;
    color: var(--ink);
    cursor: pointer;
  }

  .machine:last-child {
    border-bottom: 0;
  }

  /* The row the keyboard is on is lit as the pointer lights one, from the
     moment the dialog opens, since Enter opens it. */
  .machine:hover:not(:disabled),
  .machine:focus {
    color: var(--accent);
    background: var(--accent-soft);
    outline: none;
  }

  .machine:disabled {
    cursor: default;
  }

  .machine.off {
    color: var(--ink-3);
  }

  .dot {
    flex: none;
    align-self: center;
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--ink-3);
  }

  .dot.on {
    background: var(--add);
  }

  .label {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .platform {
    color: var(--ink-3);
  }

  .state {
    margin-left: auto;
    color: var(--ink-2);
    white-space: nowrap;
  }

  .machine.off .state {
    color: var(--ink-3);
  }

  .error {
    margin: 0;
    font-size: 12px;
    line-height: 1.5;
    color: var(--del);
  }

  .old {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
</style>
