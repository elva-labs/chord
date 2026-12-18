<script lang="ts">
  /**
   * The phone was added on the desktop and keeps what it was handed; the
   * account is being told the pairing is finished. It goes on to the
   * sessions list by itself once that is done, after a wait that grows
   * while the account cannot tell, and at once when the network returns.
   * A pairing cancelled while the desktop's answer may be kept shows here
   * too, while the phone signs out and wipes what it kept.
   */
  import Icon from "$lib/components/conversation/Icon.svelte";
  import { phone } from "../phone";
  import { pairing, cancelPairing } from "../pairing.svelte";
  import Page from "./Page.svelte";
  import "../pairing/pairing.css";

  let { trouble, cancelling = false }: { trouble: boolean; cancelling?: boolean } = $props();
</script>

<Page testid={cancelling ? "cancelling" : "finishing"}>
  <div class="hero">
    <span class="ic" aria-hidden="true"><Icon name="wait" size={24} /></span>
    {#if cancelling}
      <h1>Cancelling the pairing</h1>
      <p>Chord is taking this phone out of your account again and deleting what it was handed.</p>
    {:else}
      <h1>Finishing the pairing</h1>
      <p>This phone was added to your account. Chord is finishing the pairing, and opens your sessions once it has.</p>
    {/if}
  </div>
  <p class="pair-fine" data-testid="finishing-fine">
    {trouble
      ? "Chord cannot reach your account just now. It tries again by itself, and as soon as the network is back."
      : cancelling
        ? "Cancelling"
        : "Finishing"}
  </p>
  {#if trouble && !cancelling}
    <span class="grow"></span>
    {#if pairing.said}<p class="pair-said" role="status">{pairing.said}</p>{/if}
    <button class="pair-btn quiet" data-testid="cancel" onclick={() => cancelPairing(phone())}>Cancel</button>
  {/if}
</Page>

<style>
  .grow { flex: 1; min-height: 24px; }
  .hero {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 12px;
    margin-top: 40px;
  }

  .ic {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 52px;
    height: 52px;
    border-radius: 50%;
    background: var(--accent-soft);
    color: var(--accent);
  }

  h1 {
    margin: 0;
    font-size: 27px;
    font-weight: 600;
    letter-spacing: -0.01em;
    line-height: 1.2;
  }

  .hero p {
    margin: 0;
    color: var(--ink-2);
    font-size: 15.5px;
  }

  .pair-fine {
    margin-top: 28px;
  }
</style>
