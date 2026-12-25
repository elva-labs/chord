<script lang="ts">
  import { pairing, startDemo } from "../pairing.svelte";
  /**
   * Without a screen lock only the demo opens. Setting a lock ends
   * that visit and lets the phone check its pairing.
   */
  import Closed from "./Closed.svelte";
  import { phone } from "../phone";
  import { platformWords } from "../platform";

  const says = platformWords();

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
  title={says.noLockTitle}
  lede={says.noLockBody}
>
  {#snippet foot()}
    {#if failed}
      <p class="said" role="alert" data-testid="no-screen-lock-said">{says.settingsFailed}</p>
    {/if}
    <button class="btn" onclick={() => void openSettings()} data-testid="open-lock-settings">{says.openSettings}</button>
    <button class="pair-btn quiet" data-testid="try-demo" disabled={pairing.entering || pairing.scanning} style="margin-top: 10px" onclick={startDemo}>Try the demo, no computer needed</button>
  {/snippet}
</Closed>
