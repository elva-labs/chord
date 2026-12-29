<script lang="ts">
  import { untrack } from "svelte";
  import {
    answerSaid,
    approveRequest,
    chordAccount,
    codeDigits,
    codeWords,
    dismissAnswer,
    newKeyAfterNotMe,
    notMe,
    openGitHubSecurity,
    requestLine,
    type AnswerButton,
  } from "$lib/chordAccount.svelte";
  import type { AccountAnswer } from "$lib/core";
  import AccountGlyph from "./AccountGlyph.svelte";

  /**
   * The machines asking to join, on the Chord account page and on Your
   * machines, so a request is not lost when the status bar's popover closes: each with the code
   * it shows to type, Not me and Approve. How each answer given here
   * ended stays under them until it is put away.
   */

  let { now }: { now: number } = $props();

  let overview = $derived(chordAccount.overview);
  /** The code typed for each request, as digits. */
  let codes = $state<Record<string, string>>({});

  const BUTTONS: Record<AnswerButton, string> = {
    close: "Close",
    openGitHub: "Open GitHub",
    later: "Later",
    makeNewKey: "Make a new key",
  };

  function typed(pairing: string, event: Event) {
    const field = event.currentTarget as HTMLInputElement;
    codes[pairing] = codeDigits(field.value);
    field.value = codeWords(codes[pairing]);
  }

  // A typed code goes once its request is answered.
  $effect(() => {
    const asking = new Set(overview.requests.map((request) => request.pairing));
    untrack(() => {
      for (const pairing of Object.keys(codes)) if (!asking.has(pairing)) delete codes[pairing];
    });
  });

  function approve(pairing: string) {
    const code = codes[pairing] ?? "";
    if (code.length < 6 || chordAccount.answeringRequest !== null) return;
    void approveRequest(pairing, code);
  }

  function press(answer: AccountAnswer, button: AnswerButton) {
    if (button === "openGitHub") openGitHubSecurity();
    else if (button === "makeNewKey") void newKeyAfterNotMe(answer.pairing);
    else void dismissAnswer(answer.pairing);
  }

  function errorFor(pairing: string): string | null {
    return chordAccount.requestError?.pairing === pairing ? chordAccount.requestError.text : null;
  }
</script>

{#if overview.requests.length > 0 || overview.answers.length > 0}
  <div class="s-grp" data-testid="account-requests">
    <div class="s-head">
      <h3 class="s-title">Machines asking to join</h3>
      <span class="s-hint">Approve only one you are signing in on now</span>
    </div>
    <div class="s-card">
      {#each overview.requests as request (request.pairing)}
        {const code = $derived(codes[request.pairing] ?? "")}
        <div class="s-row" data-testid="request-row">
          <span class="who">
            <span class="ic accent"><AccountGlyph name="laptop" size={14} /></span>
            <span class="s-name"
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
              oninput={(event) => typed(request.pairing, event)}
              onkeydown={(event) => {
                if (event.key === "Enter") approve(request.pairing);
              }}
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
              disabled={chordAccount.answeringRequest !== null}
              data-testid="request-row-not-me">Not me</button
            >
            <button
              class="s-btn pri"
              onclick={() => approve(request.pairing)}
              disabled={code.length < 6 || chordAccount.answeringRequest !== null}
              data-testid="request-row-approve">Approve</button
            >
          </div>
          {#if errorFor(request.pairing) !== null}
            <p class="bad" role="alert">{errorFor(request.pairing)}</p>
          {/if}
        </div>
      {/each}
      {#each overview.answers as answer (answer.pairing)}
        {const told = $derived(answerSaid(answer, now))}
        <div class="s-row" data-testid="answer-row" data-state={answer.state}>
          <span class="who">
            <span class="ic {told.icon}"
              ><AccountGlyph name={told.icon === "warn" ? "caution" : told.icon} size={14} /></span
            >
            <span class="s-name"
              ><span>{told.title}</span><small>{told.body ?? told.sub}</small>{#if errorFor(answer.pairing) !== null}<small
                  class="bad">{errorFor(answer.pairing)}</small
                >{/if}</span
            >
          </span>
          {#if told.buttons.length > 0}
            <div class="s-ctl">
              {#each told.buttons as button (button)}
                <button
                  class={["s-btn", { pri: button === "makeNewKey" }]}
                  onclick={() => press(answer, button)}
                  data-testid="answer-row-button"
                  data-button={button}>{BUTTONS[button]}</button
                >
              {/each}
            </div>
          {/if}
        </div>
      {/each}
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

  .ic.accent,
  .ic.turning {
    color: var(--accent);
  }

  .ic.check {
    color: var(--add);
  }

  .ic.warn,
  .ic.info {
    color: var(--dormant);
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

  small.bad {
    margin: 2px 0 0;
  }
</style>
