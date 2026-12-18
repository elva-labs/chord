<script lang="ts">
  /**
   * The pairing code typed in, pushed over Welcome or in place of the
   * camera, with why when the camera could not be used. The eight
   * characters show in two groups of four; the field under them takes the
   * phone's full keyboard and reads what is typed as the account does, so
   * I, L and O land as 1, 1 and 0 and anything outside the code's letters
   * is left out. Continue looks the code up once all eight are in.
   */
  import { onMount } from "svelte";
  import "../pairing/pairing.css";
  import PushedBar from "../pairing/PushedBar.svelte";
  import { phone } from "../phone";
  import { enterCode, pairing, typedCode } from "../pairing.svelte";

  let code = $state("");
  let field: HTMLInputElement;
  let focused = $state(false);

  onMount(() => field.focus());

  const full = $derived(code.length === 8);
  const cells = $derived(Array.from({ length: 8 }, (_, at) => code[at] ?? ""));

  function typed(event: Event) {
    const input = event.currentTarget as HTMLInputElement;
    code = typedCode(input.value);
    // The field holds what is shown, so a dropped character does not
    // linger out of sight.
    input.value = code;
    pairing.said = null;
  }

  /** The field is not seen, so its caret stays at the end, where typing
      and deleting land. */
  function toEnd(event: Event) {
    const input = event.currentTarget as HTMLInputElement;
    input.setSelectionRange(input.value.length, input.value.length);
  }

  function submit(event: SubmitEvent) {
    event.preventDefault();
    if (full && !pairing.entering) void enterCode(phone(), code);
  }
</script>

<main class="typed" data-testid="typed-code">
  <PushedBar title="Pairing code" />
  <form class="body" onsubmit={submit}>
    {#if pairing.why}
      <p class="pair-said" data-testid="typed-why">{pairing.why}</p>
    {/if}
    <p class="lede">The eight characters under the code on your desktop. It works once, for a few minutes.</p>
    <label class="pcode" data-testid="pcode">
      <span class="cells" aria-hidden="true">
        {#each cells as cell, at (at)}
          {#if at === 4}<i>–</i>{/if}
          <span class="cell" class:cur={focused && (at === code.length || (full && at === 7))}>{cell}</span>
        {/each}
      </span>
      <input
        bind:this={field}
        class="field"
        data-testid="code-field"
        aria-label="Pairing code"
        type="text"
        inputmode="text"
        autocapitalize="characters"
        autocomplete="off"
        autocorrect="off"
        spellcheck="false"
        enterkeyhint="go"
        maxlength="24"
        value={code}
        oninput={typed}
        onfocus={(event) => {
          focused = true;
          toEnd(event);
        }}
        onkeydown={toEnd}
        onpointerup={toEnd}
        onblur={() => (focused = false)}
      />
    </label>
    {#if pairing.said}
      <p class="pair-said" data-testid="typed-said" role="alert">{pairing.said}</p>
    {/if}
    <span class="grow"></span>
    <button class="pair-btn pri" data-testid="continue" type="submit" disabled={!full || pairing.entering}>
      {pairing.entering ? "Looking up the code" : "Continue"}
    </button>
  </form>
</main>

<style>
  .typed {
    display: flex;
    flex-direction: column;
    min-height: 100vh;
    min-height: 100dvh;
    background: var(--bg);
    color: var(--ink);
  }

  .body {
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 14px;
    padding: 6px calc(var(--inset-right) + 24px) calc(var(--inset-bottom) + 20px) calc(var(--inset-left) + 24px);
  }

  .lede {
    margin: 0;
    color: var(--ink-2);
    font-size: 15px;
  }

  .pcode {
    position: relative;
    display: block;
    margin-top: 6px;
  }

  .cells {
    display: grid;
    grid-template-columns: repeat(4, 1fr) 14px repeat(4, 1fr);
    gap: 6px;
    align-items: center;
  }

  .cell {
    display: flex;
    align-items: center;
    justify-content: center;
    height: 50px;
    border-radius: var(--radius);
    background: var(--surface);
    box-shadow: inset 0 0 0 1px var(--rule-strong);
    font-family: var(--mono);
    font-size: 20px;
    color: var(--ink);
  }

  .cell.cur {
    box-shadow: inset 0 0 0 2px var(--accent);
  }

  .cells i {
    text-align: center;
    color: var(--ink-3);
    font-style: normal;
  }

  /* Over the boxes and not seen, so a tap on them opens the keyboard. */
  .field {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    opacity: 0;
    border: 0;
    caret-color: transparent;
    font-size: 16px;
  }

  .grow {
    flex: 1;
    min-height: 16px;
  }
</style>
