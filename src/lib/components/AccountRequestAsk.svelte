<script lang="ts">
  import { approveRequest, chordAccount, notMe, requestLine } from "$lib/chordAccount.svelte";
  import type { AccountRequest } from "$lib/core";
  import AccountApproval from "./AccountApproval.svelte";
  import AccountGlyph from "./AccountGlyph.svelte";

  /**
   * A machine asking to join: which it says it is, the code it shows to
   * type, Not me and Approve. It takes no focus as it arrives, and its
   * buttons keep it while an answer is on its way. Without `icon` it stands
   * in a row that has one.
   */

  let { request, now, icon = true }: { request: AccountRequest; now: number; icon?: boolean } = $props();

  let busy = $derived(chordAccount.answeringRequest !== null);
  let error = $derived(
    chordAccount.requestError?.pairing === request.pairing ? chordAccount.requestError.text : null,
  );
</script>

<div class="s-row" data-testid="request-row">
  <span class="who">
    {#if icon}<span class="ic"><AccountGlyph name="laptop" size={14} /></span>{/if}
    <span class="s-name" role="status"
      ><span>A machine wants to join your account</span><small>{requestLine(request, now)}</small></span
    >
  </span>
</div>
<AccountApproval
  pairing={request.pairing}
  {busy}
  {error}
  submit={(code) => void approveRequest(request.pairing, code)}
  decline={() => void notMe(request.pairing)}
/>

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
</style>
