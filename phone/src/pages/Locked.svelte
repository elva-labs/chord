<script lang="ts">
  /**
   * The app is locked: it opens once the person at the phone passes the
   * prompt, with their fingerprint, face or the phone's code. The page asks
   * for the prompt by itself at a fresh start and when the phone is
   * unlocked; Unlock asks again.
   */
  import Closed from "./Closed.svelte";
  import { lock, unlock, unlockWords } from "../gate.svelte";
  import { devicePhone } from "../phone";
  import { platformWords } from "../platform";

  const said = $derived(unlockWords(lock.said));
</script>

<Closed
  testid="locked"
  sign="lock"
  title="Chord is locked"
  lede={platformWords().unlockWith}
>
  {#snippet foot()}
    {#if said}
      <p class="said" role="alert" data-testid="locked-said">{said}</p>
    {/if}
    <button class="btn" onclick={() => void unlock(devicePhone())} disabled={lock.unlocking} data-testid="unlock"
      >Unlock</button
    >
  {/snippet}
</Closed>
