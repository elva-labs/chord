<script lang="ts">
  /**
   * What the phone keeps of an account could not be read or deleted, so
   * it can neither pair nor follow an account until that is sorted. It
   * says what is wrong and lets the person try again.
   */
  import Icon from "$lib/components/conversation/Icon.svelte";
  import Page from "./Page.svelte";
  import "../pairing/pairing.css";
  import { phone, type PairingTrouble } from "../phone";
  import { pairing, retryPairing, stuckWords } from "../pairing.svelte";

  let { trouble }: { trouble: PairingTrouble } = $props();
  const words = $derived(stuckWords(trouble));
</script>

<Page testid="stuck">
  <div class="hero">
    <span class="ic" aria-hidden="true"><Icon name="warn" size={24} /></span>
    <h1>{words.title}</h1>
    <p data-testid="stuck-words">{words.body}</p>
  </div>
  <span class="grow"></span>
  {#if pairing.said}
    <p class="pair-said" data-testid="stuck-said" role="status">{pairing.said}</p>
  {/if}
  <div class="ways">
    <button class="pair-btn pri" data-testid="retry" disabled={pairing.busy} onclick={() => retryPairing(phone())}>
      Try again
    </button>
  </div>
</Page>

<style>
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

  .grow {
    flex: 1;
  }

  .ways {
    display: flex;
    flex-direction: column;
    gap: 10px;
    margin-top: 16px;
  }
</style>
