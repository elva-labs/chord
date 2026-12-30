<script lang="ts">
  import {
    answerSaid,
    chordAccount,
    dismissAnswer,
    newKeyAfterNotMe,
    openGitHubSecurity,
    type AnswerButton,
  } from "$lib/chordAccount.svelte";
  import type { AccountAnswer } from "$lib/core";
  import AccountGlyph from "./AccountGlyph.svelte";

  /**
   * How an answer given here to a machine asking to join stands, until it
   * is put away. Without `icon` it stands in a row that has one.
   */

  let { answer, now, icon = true }: { answer: AccountAnswer; now: number; icon?: boolean } = $props();

  let told = $derived(answerSaid(answer, now));
  let error = $derived(chordAccount.requestError?.pairing === answer.pairing ? chordAccount.requestError.text : null);

  const BUTTONS: Record<AnswerButton, string> = {
    close: "Close",
    openGitHub: "Open GitHub",
    later: "Later",
    makeNewKey: "Make a new key",
  };

  function press(button: AnswerButton) {
    if (button === "openGitHub") openGitHubSecurity();
    else if (button === "makeNewKey") void newKeyAfterNotMe(answer.pairing);
    else void dismissAnswer(answer.pairing);
  }
</script>

<div class="s-row" data-testid="answer-row" data-state={answer.state}>
  <span class="who">
    {#if icon}
      <span class="ic {told.icon}"><AccountGlyph name={told.icon === "warn" ? "caution" : told.icon} size={14} /></span>
    {/if}
    <span class="s-name" role="status"
      ><span>{told.title}</span><small>{told.body ?? told.sub}</small>{#if error !== null}<small class="bad"
          >{error}</small
        >{/if}</span
    >
  </span>
  {#if told.buttons.length > 0}
    <div class="s-ctl">
      {#each told.buttons as button (button)}
        <button
          class={["s-btn", { pri: button === "makeNewKey" }]}
          onclick={(event) => {
            if (event.detail <= 1) press(button);
          }}
          data-testid="answer-row-button"
          data-button={button}>{BUTTONS[button]}</button
        >
      {/each}
    </div>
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
    color: var(--ink-3);
  }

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

  .bad {
    margin: 2px 0 0;
    color: var(--del);
  }
</style>
