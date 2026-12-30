<script lang="ts">
  import { answersShown, chordAccount } from "$lib/chordAccount.svelte";
  import AccountAnswerRow from "./AccountAnswerRow.svelte";
  import AccountRequestAsk from "./AccountRequestAsk.svelte";

  /**
   * The machines asking to join, on the Chord account page, so a request is
   * not lost when the status bar's popover closes, with how each answer
   * given here ended under them until it is put away.
   */

  let { now }: { now: number } = $props();

  let overview = $derived(chordAccount.overview);
  let answers = $derived(answersShown());
</script>

{#if overview.requests.length > 0 || answers.length > 0}
  <div class="s-grp" data-keeps-focus="requests" data-testid="account-requests">
    <div class="s-head">
      <h3 class="s-title">Machines asking to join</h3>
      <span class="s-hint">Approve only one you are signing in on now</span>
    </div>
    <div class="s-card">
      {#each overview.requests as request (request.pairing)}
        <div class="s-wrap"><AccountRequestAsk {request} {now} /></div>
      {/each}
      {#each answers as answer (answer.pairing)}
        <div class="s-wrap"><AccountAnswerRow {answer} {now} /></div>
      {/each}
    </div>
  </div>
{/if}
