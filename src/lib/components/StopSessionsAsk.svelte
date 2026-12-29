<script lang="ts">
  import { fromAction } from "svelte/attachments";
  /**
   * The host names what stops. Cancel has the keyboard.
   * Tab stays inside the sheet, and Escape cancels.
   */
  import { tick } from "svelte";
  import AskCard from "$lib/components/AskCard.svelte";
  import AskChoices, { type AskChoice } from "$lib/components/AskChoices.svelte";
  import { coversBrowser } from "$lib/browser.svelte";
  import { reconnect, stopQuestion, stopSessions } from "$lib/reconnect.svelte";
  import { tabWithin } from "$lib/tabStops";
  import { windowDialog } from "$lib/windowDialogs.svelte";

  let asked = $derived(reconnect.stopping === null ? null : stopQuestion(reconnect.stopping));

  const choices: AskChoice[] = [
    {
      id: "stop",
      label: "Stop sessions",
      testid: "stop-sessions-confirm",
      danger: true,
      run: () => void stopSessions(true),
    },
    { id: "cancel", label: "Cancel", testid: "stop-sessions-cancel", quiet: true, run: () => void stopSessions(false) },
  ];
  const dismiss: AskChoice[] = [
    { id: "cancel", label: "OK", testid: "stop-sessions-ok", run: () => void stopSessions(false) },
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
    void stopSessions(false);
  }
</script>

{#if asked !== null}
  <div class="scrim" aria-hidden="true"></div>
  <div class="stop" data-card {@attach windowDialog(cancel)} {@attach fromAction(coversBrowser)} {@attach fromAction(cancelFirst)} data-testid="stop-sessions-ask">
    <AskCard
      variant="sheet"
      role="alertdialog"
      aria-labelledby="stop-sessions-what"
      aria-describedby="stop-sessions-fact"
      whatId="stop-sessions-what"
      factId="stop-sessions-fact"
      tabindex={-1}
      onkeydown={keys}
      data-testid="stop-sessions"
    >
      {#snippet what()}<b>{asked.title}</b>{/snippet}
      {#snippet fact()}{asked.fact}{/snippet}
      {#snippet actions()}<AskChoices choices={asked.dismissOnly ? dismiss : choices} bind:pointed />{/snippet}
    </AskCard>
  </div>
{/if}

<style>
  .stop {
    position: fixed;
    top: 50%;
    left: 50%;
    transform: translate(-50%, -50%);
    z-index: 40;
    width: min(380px, calc(100vw - 48px));
  }

  .stop > :global(.ask-card) {
    outline: none;
  }

  .scrim {
    position: fixed;
    inset: 0;
    z-index: 39;
    background: color-mix(in srgb, var(--ink) 8%, transparent);
  }

  :global(:root[data-cards]) .stop > :global(.ask-card) {
    background: var(--paint-surface);
  }
</style>
