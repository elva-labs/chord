<script lang="ts">
  import { codeDigits, codeWords, typesCode } from "$lib/chordAccount.svelte";

  let { pairing, phone = false, busy, blocked = false, submit, decline, error = null }: {
    pairing: string;
    phone?: boolean;
    busy: boolean;
    blocked?: boolean;
    submit: (digits: string) => void;
    decline: () => void;
    error?: string | null;
  } = $props();

  /** The code typed, as digits. */
  let code = $state("");
  function typed(event: Event) {
    const field = event.currentTarget as HTMLInputElement;
    code = codeDigits(field.value);
    field.value = codeWords(code);
    if (!phone) typesCode(pairing, code);
  }

  function approve() {
    if (blocked || busy || code.length < 6) return;
    submit(code);
  }

  function onKey(event: KeyboardEvent) {
    if (event.key !== "Enter" || event.repeat) return;
    event.preventDefault();
    approve();
  }
</script>

<div class="s-inset form">
  <p>{phone ? "Type the six digits on your phone. Do this only if you are adding it now." : "Type the code it shows. Do this only if you are signing in there now."}</p>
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
      aria-label={phone ? "The six digits on your phone" : "The code the machine shows"}
      data-testid={phone ? "phone-digits" : "request-row-code"}
    />
    <span class="grow"></span>
    <button
      class="s-btn"
      onclick={decline}
      aria-disabled={busy}
      data-testid={phone ? "phone-not-me" : "request-row-not-me"}>Not me</button
    >
    <button
      class="s-btn pri"
      onclick={approve}
      disabled={blocked || code.length < 6}
      aria-disabled={busy}
      data-testid={phone ? "phone-add" : "request-row-approve"}>{phone ? "Add" : "Approve"}</button
    >
  </div>
  {#if error !== null}
    <p class="bad" role="alert">{error}</p>
  {/if}
</div>

<style>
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
