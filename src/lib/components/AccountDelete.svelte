<script lang="ts">
  import { fromAction } from "svelte/attachments";
  import { onDestroy, onMount, tick } from "svelte";
  import { chordAccount, countMachines, isPhone } from "$lib/chordAccount.svelte";
  import {
    canCloseDelete,
    closeDelete,
    deleteAccount,
    deleteLogin,
    exportData,
    leaving,
    typedMatches,
  } from "$lib/accountLeaving.svelte";
  import { coversBrowser } from "$lib/browser.svelte";
  import { tabWithin } from "$lib/tabStops";
  import { windowDialog } from "$lib/windowDialogs.svelte";

  /**
   * The dialog that deletes the Chord account, over everything, the
   * settings among it: what goes and what stays, the export offered
   * first, and the GitHub login to type before Delete account answers.
   * Deleting signs in through GitHub again in the browser; while that
   * waits the dialog says so, and Cancel or Escape ends the sign-in. Past
   * the sign-in it says it is deleting and cannot be closed until the
   * answer comes, so a deletion that got no answer says so here, that
   * nothing changed on this machine, and offers to try again. The
   * keyboard goes back where it was once the dialog is gone.
   */

  let login = $derived(deleteLogin(chordAccount.overview));
  let machines = $derived(chordAccount.machines);
  let matches = $derived(typedMatches(leaving.typed, login));
  let busy = $derived(leaving.deleteStage === "busy");
  let signingIn = $derived(busy && chordAccount.overview.signingIn);
  let closable = $derived(canCloseDelete(chordAccount.overview));

  let dialog = $state<HTMLElement | null>(null);
  let field = $state<HTMLInputElement | null>(null);
  let before: HTMLElement | null = null;

  onMount(() => {
    before = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    void tick().then(() => field?.focus());
  });

  onDestroy(() => {
    if (before?.isConnected) before.focus();
  });

  // Deleting disables the field and the buttons, and a disabled control
  // drops the keyboard to the page, where Escape would not reach the
  // dialog. The dialog itself holds the keyboard while it is busy.
  $effect(() => {
    if (!busy || dialog === null) return;
    const held = document.activeElement;
    if (held instanceof HTMLElement && dialog.contains(held) && !held.matches(":disabled")) return;
    dialog.focus();
  });

  /** What happens to the machines, by how many the account has. */
  function machinesWords(): string {
    if (machines === null || machines.length === 0)
      return "Every machine is signed out, and this one forgets the account key. Settings and sessions on them stay as they are.";
    if (machines.length === 1)
      return "This machine is signed out and forgets the account key. Its settings and sessions stay as they are.";
    if (machines.some((one) => isPhone(one.platform)))
      return `${countMachines(machines, " and ")} are signed out, and this machine forgets the account key. Settings and sessions on them stay as they are.`;
    return `All ${machines.length} machines are signed out, and this one forgets the account key. Settings and sessions on them stay as they are.`;
  }

  function exportFirst() {
    closeDelete();
    void exportData();
  }

  function submit(event: SubmitEvent) {
    event.preventDefault();
    if (matches && !busy) void deleteAccount();
  }

  function onkeydown(event: KeyboardEvent) {
    if (event.key === "Tab") {
      tabWithin(event, event.currentTarget as HTMLElement);
      return;
    }
    if (event.key !== "Escape") return;
    event.preventDefault();
    event.stopPropagation();
    closeDelete();
  }
</script>

<div class="scrim" aria-hidden="true" data-testid="account-delete-scrim"></div>
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div
  bind:this={dialog}
  class="delete s-dialog"
  role="alertdialog"
  aria-modal="true"
  aria-labelledby="account-delete-title"
  aria-describedby="account-delete-lede"
  tabindex="-1"
  {onkeydown}
  {@attach windowDialog(closeDelete)}
  {@attach fromAction(coversBrowser)}
  data-card
  data-stage={leaving.deleteStage}
  data-testid="account-delete-dialog"
>
  <h2 id="account-delete-title">Delete your Chord account?</h2>
  <p id="account-delete-lede" class="lede">This cannot be undone.</p>
  <ul>
    <li>
      Everything stored on the account is removed now: your look, preferences, agents, teams, workflows and themes.
    </li>
    <li data-testid="account-delete-machines">{machinesWords()}</li>
    <li>Your GitHub account is not touched. You can make a new Chord account later, and it starts empty.</li>
  </ul>
  <form onsubmit={submit}>
    <label for="account-delete-login">Type <b>{login}</b> to confirm</label>
    <input
      bind:this={field}
      bind:value={leaving.typed}
      id="account-delete-login"
      class="s-field"
      type="text"
      autocomplete="off"
      autocapitalize="off"
      spellcheck="false"
      disabled={busy}
      data-testid="account-delete-typed"
    />
    {#if signingIn}
      <p class="said" role="status" data-testid="account-delete-waiting">
        Finish signing in with GitHub in your browser. The account is deleted once you have.
      </p>
    {:else if busy}
      <p class="said" role="status" data-testid="account-delete-deleting">Deleting the account.</p>
    {:else if leaving.deleteUnknown}
      <p class="said bad" role="alert" data-testid="account-delete-unknown">
        No answer came, so it is not known whether the account was deleted. Nothing changed on this machine. Try
        again to find out.
      </p>
    {:else if leaving.deleteError !== null}
      <p class="said bad" role="alert" data-testid="account-delete-error">{leaving.deleteError}</p>
    {/if}
    <div class="acts">
      <button type="button" class="link" onclick={exportFirst} disabled={busy} data-testid="account-delete-export"
        >Export my data first</button
      >
      <button type="button" class="s-btn" onclick={closeDelete} disabled={!closable} data-testid="account-delete-cancel"
        >Cancel</button
      >
      <button type="submit" class="s-btn danger" disabled={!matches || busy} data-testid="account-delete-confirm"
        >{busy && !signingIn ? "Deleting…" : leaving.deleteUnknown ? "Try again" : "Delete account"}</button
      >
    </div>
  </form>
</div>

<style>
  /* Over everything, the settings among it. */
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 30;
    background: color-mix(in srgb, var(--bg) 70%, transparent);
  }

  .delete {
    position: fixed;
    top: 50%;
    left: 50%;
    z-index: 31;
    box-sizing: border-box;
    width: min(440px, calc(100vw - 48px));
    max-height: calc(100vh - 48px);
    overflow-y: auto;
    transform: translate(-50%, -50%);
    padding: 22px 22px 18px;
    border-radius: calc(var(--radius) + 5px);
    background: var(--s-ground);
    box-shadow:
      0 0 0 1px var(--rule),
      0 24px 60px -24px rgb(0 0 0 / 0.55);
    font-family: var(--chrome);
    color: var(--ink);
    outline: none;
  }

  :global(:root[data-cards]) .delete {
    background: var(--paint-surface);
  }

  h2 {
    margin: 0 0 4px;
    font-size: 16px;
    font-weight: 600;
  }

  .lede {
    margin: 0 0 12px;
    font-size: 13px;
    color: var(--del);
  }

  ul {
    margin: 0 0 16px;
    padding-left: 18px;
    font-size: 12.5px;
    line-height: 1.5;
    color: var(--ink-2);
  }

  li + li {
    margin-top: 6px;
  }

  label {
    display: block;
    margin-bottom: 6px;
    font-size: 12.5px;
    color: var(--ink-2);
  }

  label b {
    font-weight: 600;
    color: var(--ink);
  }

  input {
    width: 100%;
  }

  .said {
    margin: 10px 0 0;
    font-size: 12.5px;
    line-height: 1.5;
    color: var(--ink-2);
  }

  .said.bad {
    color: var(--del);
  }

  .acts {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: 16px;
  }

  .link {
    margin-right: auto;
    padding: 0;
    border: none;
    background: none;
    font-family: var(--chrome);
    font-size: 12.5px;
    color: var(--accent);
    cursor: pointer;
  }

  .link:hover:not(:disabled) {
    text-decoration: underline;
  }

  .link:disabled {
    color: var(--ink-3);
    cursor: default;
  }

  .link:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
    border-radius: 2px;
  }

  .s-btn.danger,
  .s-btn.danger:hover:not(:disabled) {
    border-color: transparent;
    background: var(--del);
    color: var(--surface);
  }
</style>
