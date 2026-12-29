<script lang="ts">
  import { fromAction } from "svelte/attachments";
  import { onDestroy, untrack } from "svelte";
  import { coversBrowser } from "$lib/browser.svelte";
  import { aboveFoot } from "$lib/aboveFoot.svelte";
  import { escapeGivesBack, keepsKeyboard } from "$lib/floatingKeyboard.svelte";
  import { secretDockedIn } from "$lib/docked.svelte";
  import { askerName, secrets } from "$lib/secrets.svelte";
  import { byToken, shownName } from "$lib/sessions.svelte";
  import SecretCard from "$lib/components/SecretCard.svelte";
  import Plain from "$lib/components/conversation/Plain.svelte";
  import { SETTLE } from "$lib/components/AskChoices.svelte";
  import { windowDialog } from "$lib/windowDialogs.svelte";

  /**
   * An agent's ask for a secret, over the window: for a session in a
   * terminal, or one not on screen to dock it. The oldest such ask shows;
   * the rest wait behind it. It stands above the composer and dock of the
   * session on screen, never takes the keyboard by itself, and takes no
   * answer for a moment after it comes, so a key meant for what was there
   * before answers nothing.
   */

  let shown = $derived(secrets.asks.find((ask) => secretDockedIn(ask) === null) ?? null);
  let more = $derived(secrets.asks.filter((ask) => ask !== shown && secretDockedIn(ask) === null).length);
  let row = $derived(shown === null ? null : byToken(shown.request.session));

  let over = $state<HTMLDivElement | null>(null);
  const giveBack = keepsKeyboard(() => shown?.request.id, () => over);
  let card = $state<SecretCard | null>(null);

  let armed = $state(false);
  let settling: ReturnType<typeof setTimeout> | null = null;
  $effect(() => {
    const now = shown?.request.id ?? null;
    untrack(() => {
      if (settling !== null) clearTimeout(settling);
      settling = null;
      armed = false;
      if (now === null) return;
      settling = setTimeout(() => {
        settling = null;
        armed = true;
      }, SETTLE);
    });
  });
  onDestroy(() => {
    if (settling !== null) clearTimeout(settling);
  });
</script>

{#if shown !== null}
  {#key shown.request.id}
    <div class="over" bind:this={over} data-card {@attach windowDialog(() => card?.decline(), { floats: true })} {@attach fromAction(coversBrowser)} {@attach fromAction(aboveFoot)} {@attach escapeGivesBack}>
      <SecretCard
        bind:this={card}
        ask={shown}
        who={askerName(shown)}
        {armed}
        id="secret-over"
        role="alertdialog"
        class="floating"
        place="over"
        onAnswered={giveBack}
      >
        {#snippet aside()}{#if row !== null}<span class="in" data-testid="secret-session"
              >in <Plain text={shownName(row)} /></span
            >{/if}{#if more > 0}<span class="in" data-testid="secret-more">, {more} more waiting</span>{/if}{/snippet}
      </SecretCard>
    </div>
  {/key}
{/if}

<style>
  /* Over the window and a peeked sessions pane, standing above the
     composer and dock of the conversation on screen. */
  .over {
    position: fixed;
    bottom: 28px;
    left: 50%;
    transform: translateX(-50%);
    z-index: 7;
    width: min(520px, calc(100vw - 48px));
    max-height: calc(100vh - 56px);
    display: flex;
    flex-direction: column;
  }

  .over > :global(.ask-card.floating) {
    min-height: 0;
    overflow: auto;
    box-shadow:
      inset 0 0 0 1px color-mix(in srgb, var(--accent) 55%, var(--rule)),
      0 22px 50px -24px rgb(0 0 0 / 0.55);
  }

  :global(:root[data-cards]) .over > :global(.ask-card.floating) {
    background: var(--paint-surface);
  }

  .in {
    flex: none;
    max-width: 50%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--ask-fine, 12px);
    color: var(--ink-3);
  }
</style>
