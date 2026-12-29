<script lang="ts">
  import { fromAction } from "svelte/attachments";
  /**
   * The question before a machine's Chord is restarted on the newer build
   * there: what stops and in which projects, which are working or waiting
   * on the user, another computer following them, and what comes back.
   * Cancel has the keyboard; Tab stays inside the sheet, and Escape
   * cancels.
   */
  import { tick } from "svelte";
  import AskCard from "$lib/components/AskCard.svelte";
  import AskChoices, { type AskChoice } from "$lib/components/AskChoices.svelte";
  import { coversBrowser } from "$lib/browser.svelte";
  import { machines } from "$lib/machines.svelte";
  import { answerRestart, restartQuestion } from "$lib/reconnect.svelte";
  import { tabWithin } from "$lib/tabStops";
  import { windowDialog } from "$lib/windowDialogs.svelte";

  let host = $derived(machines.asking);
  let asked = $derived(host === null ? null : restartQuestion(host));

  const choices: AskChoice[] = [
    {
      id: "restart",
      label: "Restart",
      testid: "restart-confirm",
      danger: true,
      run: () => void answerRestart(true),
    },
    { id: "cancel", label: "Cancel", testid: "restart-cancel", quiet: true, run: () => void answerRestart(false) },
  ];
  let pointed = $state<string | null>("cancel");

  function cancelFirst(node: HTMLElement) {
    pointed = "cancel";
    void tick().then(() => node.querySelector<HTMLButtonElement>('[data-choice="cancel"]')?.focus());
  }

  function keys(event: KeyboardEvent) {
    if (event.key === "Tab") {
      tabWithin(event, event.currentTarget as HTMLElement);
      return;
    }
    if (event.key !== "Escape") return;
    event.preventDefault();
    event.stopPropagation();
    cancel();
  }

  function cancel() {
    void answerRestart(false);
  }
</script>

{#if asked !== null}
  <div class="scrim" aria-hidden="true"></div>
  <div class="restart" data-card {@attach windowDialog(cancel)} {@attach fromAction(coversBrowser)} {@attach fromAction(cancelFirst)} data-testid="restart-ask">
    <AskCard
      variant="sheet"
      role="alertdialog"
      aria-labelledby="restart-what"
      aria-describedby="restart-fact"
      whatId="restart-what"
      factId="restart-fact"
      tabindex={-1}
      onkeydown={keys}
      data-testid="restart"
    >
      {#snippet what()}<b>{asked.title}</b>{/snippet}
      {#snippet fact()}{asked.fact}{/snippet}
      {#if asked.after !== ""}<p class="after" data-testid="restart-after">{asked.after}</p>{/if}
      {#snippet actions()}<AskChoices {choices} bind:pointed />{/snippet}
    </AskCard>
  </div>
{/if}

<style>
  .restart {
    position: fixed;
    top: 50%;
    left: 50%;
    transform: translate(-50%, -50%);
    z-index: 40;
    width: min(400px, calc(100vw - 48px));
  }

  .restart > :global(.ask-card) {
    outline: none;
  }

  /* What comes back, as a second line of fact. */
  .after {
    margin: -2px 0 0;
    overflow-wrap: anywhere;
  }

  .scrim {
    position: fixed;
    inset: 0;
    z-index: 39;
    background: color-mix(in srgb, var(--ink) 8%, transparent);
  }

  :global(:root[data-cards]) .restart > :global(.ask-card) {
    background: var(--paint-surface);
  }
</style>
