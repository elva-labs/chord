<script lang="ts">
  import { offerWords } from "$lib/accountChanges";
  import { chordAccount, lookAtWaiting, offerTold, said, unoffered } from "$lib/chordAccount.svelte";
  import { hooksNoticeDue } from "$lib/notice.svelte";
  import AskCard from "$lib/components/AskCard.svelte";
  import AskChoices, { type AskChoice } from "$lib/components/AskChoices.svelte";

  /**
   * The offer over the open session that changes from other machines wait
   * for the user's yes, drawn as the app's other offers are. It tells of
   * each change once: "Look at them" opens the list on the Chord account
   * page, "Later" puts it away, and either way the count stays on the mark
   * and the tab until the list is empty. It waits while the hooks offer is
   * up, so one offer stands there at a time.
   */

  let overview = $derived(chordAccount.overview);
  let fresh = $derived(unoffered(overview));
  let due = $derived(
    fresh.length > 0 && said(overview, Date.now()).state === "approve" && !hooksNoticeDue(),
  );
  let words = $derived(offerWords(overview.waiting));

  const choices: AskChoice[] = [
    { id: "look", label: "Look at them", testid: "account-offer-look", primary: true, run: lookAtWaiting },
    { id: "later", label: "Later", testid: "account-offer-later", quiet: true, run: offerTold },
  ];
</script>

{#if due}
  <div class="notice" data-card>
    <AskCard
      variant="offer"
      role="status"
      aria-labelledby="account-offer-what"
      whatId="account-offer-what"
      factId="account-offer-fact"
      data-testid="account-offer"
    >
      {#snippet what()}<b>{words.what}</b>{/snippet}
      {#snippet fact()}{words.fact}{/snippet}
      {#snippet actions()}<AskChoices {choices} describedby="account-offer-fact" />{/snippet}
    </AskCard>
  </div>
{/if}

<style>
  /* Over the top of the session, where the other offers stand, so the
     prompt at the bottom stays clear. */
  .notice {
    position: absolute;
    top: 12px;
    right: 12px;
    z-index: 2;
    width: min(380px, calc(100% - 24px));
  }

  .notice > :global(.ask-card) {
    box-shadow:
      inset 0 0 0 1px var(--rule-strong),
      0 14px 34px -20px rgb(0 0 0 / 0.5);
  }

  :global(:root[data-cards]) .notice > :global(.ask-card) {
    background: var(--paint-surface);
  }
</style>
