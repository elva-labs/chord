<script lang="ts">
  /**
   * The phone has no screen lock. Chord keeps its keys only on a phone that
   * has one, so it stays closed until one is set; the system's settings
   * open from here, and the app goes on once it is back.
   */
  import Closed from "./Closed.svelte";
  import { phone } from "../phone";

  let failed = $state(false);

  async function openSettings() {
    failed = false;
    try {
      await phone().openLockSettings();
    } catch {
      failed = true;
    }
  }
</script>

<Closed
  testid="no-screen-lock"
  sign="lock"
  title="Set a screen lock first"
  lede="Chord keeps its keys only on a phone with a PIN, pattern or password. Set one, then come back."
>
  {#snippet foot()}
    {#if failed}
      <p class="said" role="alert" data-testid="no-screen-lock-said">The settings did not open. Open them from the phone's home screen.</p>
    {/if}
    <button class="btn" onclick={() => void openSettings()} data-testid="open-lock-settings">Open settings</button>
  {/snippet}
</Closed>
