<script lang="ts">
  import { approveRequest, chordAccount, codeDigits, codeWords, notMe, requestLine, typesCode } from "$lib/chordAccount.svelte";
  import type { AccountRequest } from "$lib/core";
  import AccountGlyph from "./AccountGlyph.svelte";

  /**
   * A machine asking to join: which it says it is, the code it shows to
   * type, Not me and Approve. It takes no focus as it arrives, and its
   * buttons keep it while an answer is on its way. Without `icon` it stands
   * in a row that has one.
   */

  let { request, now, icon = true }: { request: AccountRequest; now: number; icon?: boolean } = $props();

  /** The code typed, as digits. */
  let code = $state("");
  let busy = $derived(chordAccount.answeringRequest !== null);
  let error = $derived(
    chordAccount.requestError?.pairing === request.pairing ? chordAccount.requestError.text : null,
  );

  function typed(event: Event) {
    const field = event.currentTarget as HTMLInputElement;
    code = codeDigits(field.value);
    field.value = codeWords(code);
    typesCode(request.pairing, code);
  }

  function approve() {
    if (code.length < 6) return;
    void approveRequest(request.pairing, code);
  }

  function onKey(event: KeyboardEvent) {
    if (event.key !== "Enter") return;
    event.preventDefault();
    approve();
  }
</script>

<div class="s-row" data-testid="request-row">
  <span class="who">
    {#if icon}<span class="ic"><AccountGlyph name="laptop" size={14} /></span>{/if}
    <span class="s-name" role="status"
      ><span>A machine wants to join your account</span><small>{requestLine(request, now)}</small></span
    >
  </span>
</div>
<div class="s-inset form">
  <p>Type the code it shows. Do this only if you are signing in there now.</p>
  <div class="s-line">
    <input
      class="s-field code"
      value={codeWords(code)}
      oninput={typed}
      onkeydown={onKey}
      inputmode="numeric"
      autocomplete="off"
      spellcheck="false"
      placeholder="000 000"
      aria-label="The code the machine shows"
      data-testid="request-row-code"
    />
    <span class="grow"></span>
    <button
      class="s-btn"
      onclick={() => void notMe(request.pairing)}
      aria-disabled={busy}
      data-testid="request-row-not-me">Not me</button
    >
    <button
      class="s-btn pri"
      onclick={approve}
      disabled={code.length < 6}
      aria-disabled={busy}
      data-testid="request-row-approve">Approve</button
    >
  </div>
  {#if error !== null}
    <p class="bad" role="alert">{error}</p>
  {/if}
</div>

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
    color: var(--accent);
  }

  .s-inset {
    border-top: 1px solid var(--divider, var(--rule));
  }

  .code {
    width: 120px;
    font-family: var(--mono);
    letter-spacing: 0.1em;
    text-align: center;
  }

  .grow {
    flex: 1;
  }

  .bad {
    margin: 8px 0 0;
    color: var(--del);
  }
</style>
