<script lang="ts" module>
  import type { KeyAsk } from "$lib/chordAccount.svelte";

  const VERB: Record<KeyAsk["action"], string> = { show: "Show", copy: "Copy", save: "Save", add: "Add" };

  /** What a wrong password left undone, said under the ask. */
  export function wrongPasswordWords(action: KeyAsk["action"]): string {
    const undone = {
      show: "The key stays hidden.",
      copy: "The key was not copied.",
      save: "The key was not saved.",
      add: "The phone was not added.",
    };
    return `That is not your computer password. ${undone[action]}`;
  }
</script>

<script lang="ts">
  import { tick } from "svelte";
  import { answerKeyAsk, cancelKeyAsk } from "$lib/chordAccount.svelte";
  import AccountGlyph from "./AccountGlyph.svelte";

  /**
   * Chord asking for the password the user signs in to the computer
   * with, where the system cannot ask who is there itself: in place under
   * the account key or a phone that asks on the Chord account page, or in the setting-up
   * dialog in place of its buttons (`inDialog`). Return checks it, Escape
   * in it and Cancel close it, until it is being checked. The field takes
   * the keyboard as it opens and, emptied, after a wrong password, and
   * whatever has it keeps it meanwhile.
   */

  let { ask, inDialog = false }: { ask: KeyAsk; inDialog?: boolean } = $props();

  let password = $state("");
  let field = $state<HTMLInputElement | null>(null);

  $effect(() => {
    if (ask.busy) return;
    if (ask.wrong) password = "";
    void tick().then(() => field?.focus());
  });

  function submit(event: SubmitEvent) {
    event.preventDefault();
    answerKeyAsk(password);
  }

  function onkeydown(event: KeyboardEvent) {
    if (event.key !== "Escape") return;
    event.preventDefault();
    event.stopPropagation();
    cancel();
  }

  function cancel() {
    if (!ask.busy) cancelKeyAsk();
  }
</script>

<form
  class={inDialog ? "ask" : "s-inset"}
  onsubmit={submit}
  data-testid="key-ask"
  data-action={ask.action}
  data-busy={ask.busy ? "true" : null}
>
  <p>
    <b>Type your computer password, the one you sign in with, to {ask.action} the {ask.action === "add" ? "phone" : "key"}.</b>
    {#if !inDialog}
      Chord asks for it because this system has no other way to ask who is there.
    {/if}
  </p>
  <div class={inDialog ? "col" : "s-line"}>
    <input
      bind:this={field}
      bind:value={password}
      class={inDialog ? "field" : "s-field grow"}
      type="password"
      placeholder="Your computer password"
      autocomplete="current-password"
      aria-label="Your computer password"
      readonly={ask.busy}
      {onkeydown}
      data-testid="key-ask-password"
    />
    <div class={inDialog ? "pair" : "s-ctl"}>
      <button
        type="button"
        class={inDialog ? "btn" : "s-btn"}
        onclick={cancel}
        {onkeydown}
        aria-disabled={ask.busy}
        data-testid="key-ask-cancel">Cancel</button
      >
      <button
        type="submit"
        class={inDialog ? "btn pri" : "s-btn pri"}
        aria-disabled={ask.busy}
        {onkeydown}
        data-testid="key-ask-go"
        >{#if ask.busy}<AccountGlyph name="turning" size={13} />{:else if inDialog}<AccountGlyph
            name="lock"
            size={14}
          />{/if}<span class={{ gap: ask.busy && !inDialog }}>{VERB[ask.action]}</span></button
      >
    </div>
  </div>
  {#if ask.said !== null}
    <p class="said" role="status" data-testid="key-ask-said">{ask.said}</p>
  {/if}
</form>

<style>
  .s-inset p b {
    font-weight: 600;
  }

  p.said {
    margin: 8px 0 0;
  }

  .grow {
    flex: 1;
  }

  .gap {
    margin-left: 6px;
  }

  .ask {
    margin: 12px 0 0;
  }

  .ask p {
    margin: 0 0 8px;
    font-size: 12.5px;
    line-height: 1.45;
    color: var(--ink-2);
  }

  .ask p b {
    font-weight: 600;
    color: var(--ink);
  }

  .field {
    box-sizing: border-box;
    width: 100%;
    height: 32px;
    padding: 0 11px;
    border: 0;
    border-radius: var(--radius-sm);
    background: var(--field-bg);
    font: 13px var(--chrome);
    color: var(--ink);
    outline: none;
  }

  .field::placeholder {
    color: var(--ink-3);
  }

  .field:focus {
    box-shadow: 0 0 0 1.5px var(--accent);
  }

  .pair {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 8px;
    margin-top: 8px;
  }

  .btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 7px;
    height: 30px;
    padding: 0 14px;
    border: 0;
    border-radius: var(--radius-sm);
    background: transparent;
    box-shadow: inset 0 0 0 1px var(--rule-strong);
    font-family: var(--chrome);
    font-size: var(--btn-size);
    font-weight: var(--btn-weight);
    white-space: nowrap;
    color: var(--ink);
    cursor: pointer;
  }

  .btn:hover:not([aria-disabled="true"]) {
    background: color-mix(in srgb, var(--ink) 6%, transparent);
  }

  .btn.pri {
    box-shadow: none;
    background: var(--accent);
    color: var(--on-accent, var(--surface));
  }

  .btn.pri:hover:not([aria-disabled="true"]) {
    background: var(--accent);
    filter: brightness(1.06);
  }

  .btn[aria-disabled="true"],
  .field:read-only {
    opacity: 0.45;
    cursor: default;
  }

  .btn:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
</style>
