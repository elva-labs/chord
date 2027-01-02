<script lang="ts">
  import { fromAction } from "svelte/attachments";
  import { onDestroy, tick } from "svelte";
  import {
    MASKED_KEY,
    addedWords,
    askNewKey,
    cancelNewKey,
    chordAccount,
    copyKey,
    countMachines,
    hideKey,
    isPhone,
    keyKept,
    leftOutWords,
    makeNewKey,
    newKeyGoesTo,
    newKeyLeavesOut,
    planNewKey,
    saveKey,
    showKey,
    takeOut,
  } from "$lib/chordAccount.svelte";
  import type { AccountPlanMachine } from "$lib/core";
  import AccountGlyph from "./AccountGlyph.svelte";
  import KeyPasswordAsk, { wrongPasswordWords } from "./KeyPasswordAsk.svelte";

  /**
   * The account key on the Chord account page: hidden until the operating
   * system has asked who is there, or Chord has asked for the password of
   * this computer where the system cannot, then shown with Copy and Hide until it
   * hides itself a minute later or the settings close. Making a new key
   * asks first in its row, then lists the machines the key goes to, this
   * one first, with a way to take any other out and the machines left out
   * and why; once made, the new key is shown to save.
   */

  let { now }: { now: number } = $props();

  function revealAsk(node: HTMLElement) {
    node.scrollIntoView?.({ block: "nearest" });
  }

  let flow = $derived(chordAccount.newKey);
  let shown = $derived(chordAccount.shownKey);
  let goesTo = $derived(flow === null ? [] : newKeyGoesTo(flow));
  let leavesOut = $derived(flow === null ? [] : newKeyLeavesOut(flow));
  let saved = $state(false);
  let row = $state<HTMLElement | null>(null);
  let ask = $derived(chordAccount.keyAsk?.first === false && chordAccount.keyAsk.action !== "add" ? chordAccount.keyAsk : null);
  // An ask open anywhere, here or in the setting-up dialog, holds the
  // key's buttons until it closes.
  let held = $derived(chordAccount.keyAsk !== null);

  // An ask that closes with the keyboard in it hands the keyboard back to
  // the key's row.
  let asking = false;
  $effect(() => {
    const open = ask !== null;
    if (open || !asking) {
      asking = open;
      return;
    }
    asking = false;
    void tick().then(() => {
      const active = document.activeElement;
      if (active !== null && active !== document.body && active.isConnected) return;
      row?.querySelector<HTMLElement>("button:not(:disabled)")?.focus();
    });
  });

  // Show and Copy, Hide and Show, change places as the key shows and
  // hides: the keyboard on the one going moves to the one coming.
  let keyboardInRow = false;
  $effect.pre(() => {
    void shown;
    keyboardInRow = row !== null && row.contains(document.activeElement);
  });
  $effect(() => {
    const now = shown;
    if (!keyboardInRow) return;
    keyboardInRow = false;
    void tick().then(() => {
      const active = document.activeElement;
      if (active !== null && active !== document.body && active.isConnected) return;
      const to = now === null ? "account-key-show" : "account-key-copy";
      row?.querySelector<HTMLElement>(`[data-testid="${to}"]`)?.focus();
    });
  });

  // The key and a new key under way go with the page.
  onDestroy(() => {
    hideKey();
    chordAccount.newKey = null;
  });

  function name(machine: AccountPlanMachine): string {
    return machine.label ?? (isPhone(platform(machine)) ? "Unnamed phone" : "Unnamed machine");
  }

  /** What a machine of the plan runs, by the account's list. */
  function platform(machine: AccountPlanMachine): string {
    return chordAccount.machines?.find((one) => one.id === machine.id)?.platform ?? "unknown";
  }

  async function save() {
    saved = await saveKey(false);
  }
</script>

<div class="s-grp" data-testid="account-key">
  <div class="s-head">
    <h3 class="s-title">Account key</h3>
    <span class="s-hint">Adds a machine when none of yours is at hand</span>
  </div>
  <div class="s-card">
    <div bind:this={row} class="s-row" data-testid="account-key-row" data-shown={shown === null ? null : "true"}>
      <span class="who">
        <span class={["ic", { on: shown !== null }]}><AccountGlyph name="key" size={14} /></span>
        <span class={["key", { masked: shown === null }]} data-testid="account-key-text">{shown ?? MASKED_KEY}</span>
      </span>
      <div class="s-ctl">
        {#if shown === null}
          <button class="s-btn" onclick={() => void showKey()} disabled={held} data-testid="account-key-show"
            >Show</button
          >
          {#if flow?.stage === "done"}
            <button class="s-btn" onclick={() => void save()} disabled={held} data-testid="account-key-save"
              ><AccountGlyph name={saved ? "check" : "save"} size={13} /><span class="gap"
                >{saved ? "Saved" : "Save as a file"}</span
              ></button
            >
          {/if}
        {:else}
          <button class="s-btn" onclick={() => void copyKey()} disabled={held} data-testid="account-key-copy"
            ><AccountGlyph name={chordAccount.keyCopied ? "check" : "copy"} size={13} /><span class="gap"
              >{chordAccount.keyCopied ? "Copied" : "Copy"}</span
            ></button
          >
          {#if flow?.stage === "done"}
            <button class="s-btn" onclick={() => void save()} disabled={held} data-testid="account-key-save"
              ><AccountGlyph name={saved ? "check" : "save"} size={13} /><span class="gap"
                >{saved ? "Saved" : "Save as a file"}</span
              ></button
            >
          {:else}
            <button class="s-btn" onclick={hideKey} disabled={held} data-testid="account-key-hide">Hide</button>
          {/if}
        {/if}
      </div>
    </div>
    {#if ask !== null}
      <KeyPasswordAsk {ask} />
    {/if}
    {#if flow?.stage === "done"}
      <div class="s-inset" data-testid="new-key-done">
        <p>
          <b>This is your new key.</b> Save it where you kept the old one, and throw the old one away. If you lose the key
          and every machine you signed in on, what you synced cannot be opened again, by you or by us.
        </p>
        <div class="s-line end">
          <button
            class="s-btn pri"
            onclick={() => void keyKept()}
            disabled={chordAccount.setUpBusy}
            data-testid="new-key-saved">I have saved it</button
          >
        </div>
      </div>
    {:else}
      <div class="s-row" data-testid="new-key-row">
        <span class="s-name"
          ><span>Make a new key</span><small
            >For when the key may have been seen by someone else. The old one stops working.</small
          ></span
        >
        <div class="s-ctl">
          <button class="s-btn" onclick={askNewKey} disabled={flow !== null} data-testid="new-key-make"
            >Make a new key</button
          >
        </div>
      </div>
      {#if flow?.stage === "ask"}
        <div class="s-inset" {@attach fromAction(revealAsk)} data-testid="new-key-ask">
          <p>
            <b>Make a new account key?</b> The key you saved stops working at once. A machine you removed can still read what it had already downloaded.
          </p>
          <div class="s-line end">
            <button class="s-btn" onclick={cancelNewKey} data-testid="new-key-cancel">Cancel</button>
            <button class="s-btn pri" onclick={() => void planNewKey()} disabled={flow.busy} data-testid="new-key-go"
              >Make a new key</button
            >
          </div>
        </div>
      {/if}
    {/if}
  </div>
  {#if ask?.wrong}
    <p class="s-after bad" role="alert" data-testid="key-ask-wrong">{ask.alert ?? wrongPasswordWords(ask.action)}</p>
  {:else if chordAccount.keyError !== null}
    <p class="s-after bad" role="alert" data-testid="account-key-error">{chordAccount.keyError}</p>
  {:else if flow?.error != null && flow.stage !== "plan"}
    <p class="s-after bad" role="alert" data-testid="new-key-error">{flow.error}</p>
  {:else if shown !== null}
    <p class="s-after" data-testid="account-key-hides">Hides itself in a minute.</p>
  {/if}
</div>

{#if flow?.stage === "plan"}
  <div class="s-grp" data-testid="new-key-plan">
    <div class="s-head">
      <h3 class="s-title">The new key goes to</h3>
      <span class="s-hint">A machine you take out is removed</span>
    </div>
    {#if goesTo.length > 1}
      <p class="s-after changed" data-testid="new-key-setup-warning">
        {#if goesTo[0].deviceProof}
          A computer that can't verify the new key will ask to be set up again. A phone that can't verify it must be added again.
        {:else}
          Your other computers must be set up again, and phones added again.
        {/if}
      </p>
    {/if}
    {#if flow.changed}
      <p class="s-after changed" data-testid="new-key-changed">
        <span class="ic warn"><AccountGlyph name="info" size={14} /></span><span
          >Your machines changed while the list was open, so nothing was made. Look over it again.</span
        >
      </p>
    {/if}
    <div class="s-card">
      {#each goesTo as machine (machine.id)}
        <div class="s-row" data-testid="new-key-machine" data-current={machine.current ? "true" : null}>
          <span class="who">
            <span class="ic"><AccountGlyph name={isPhone(platform(machine)) ? "phone" : "laptop"} size={14} /></span>
            <span class="s-name"
              ><span class="machine-name"
                >{name(machine)}{#if machine.current}<span class="this">This machine</span>{/if}</span
              ><small>{addedWords(machine.added, now)}</small></span
            >
          </span>
          {#if !machine.current}
            <div class="s-ctl">
              <button class="s-btn" onclick={() => takeOut(machine.id, true)} data-testid="new-key-take-out"
                >Take out</button
              >
            </div>
          {/if}
        </div>
      {/each}
    </div>
    {#if leavesOut.length > 0}
      <div class="s-head left">
        <h3 class="s-title">Left out</h3>
      </div>
      <div class="s-card">
        {#each leavesOut as { machine, why } (machine.id)}
          <div class="s-row" data-testid="new-key-left-out" data-why={why}>
            <span class="who">
              <span class="ic"><AccountGlyph name={isPhone(platform(machine)) ? "phone" : "laptop"} size={14} /></span>
              <span class="s-name"><span>{name(machine)}</span><small>{leftOutWords(why)}</small></span>
            </span>
            {#if why === "byUser"}
              <div class="s-ctl">
                <button class="s-btn" onclick={() => takeOut(machine.id, false)} data-testid="new-key-put-back"
                  >Put back</button
                >
              </div>
            {/if}
          </div>
        {/each}
      </div>
    {/if}
    {#if flow.error !== null}
      <p class="s-after bad" role="alert" data-testid="new-key-error">{flow.error}</p>
    {/if}
    <div class="s-line end foot">
      <button class="s-btn" onclick={cancelNewKey} data-testid="new-key-cancel">Cancel</button>
      <button class="s-btn pri" onclick={() => void makeNewKey()} disabled={flow.busy} data-testid="new-key-confirm"
        >Make the key for {countMachines(
          goesTo.map((machine) => ({ platform: platform(machine) })),
          " and ",
        )}</button
      >
    </div>
  </div>
{/if}

<style>
  .who {
    display: flex;
    align-items: center;
    gap: 12px;
    min-width: 0;
  }

  .ic {
    display: inline-flex;
    flex: none;
    color: var(--ink-3);
  }

  .ic.on {
    color: var(--accent);
  }

  .ic.warn {
    color: var(--dormant);
  }

  .changed {
    display: flex;
    align-items: flex-start;
    gap: 8px;
  }

  .changed .ic {
    margin-top: 1px;
  }

  .key {
    min-width: 0;
    overflow: hidden;
    font: 12.5px var(--mono);
    letter-spacing: 0.03em;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--ink);
    user-select: all;
  }

  .key.masked {
    color: var(--ink-3);
    user-select: none;
  }

  .gap {
    margin-left: 6px;
  }

  .s-line.end {
    justify-content: flex-end;
  }

  .foot {
    margin-top: 12px;
  }

  .left {
    margin-top: 14px;
  }

  .machine-name {
    display: inline-flex;
    align-items: center;
    gap: 8px;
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
</style>
