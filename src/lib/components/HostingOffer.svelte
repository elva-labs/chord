<script lang="ts">
  import { chordAccount, loadMachines } from "$lib/chordAccount.svelte";
  import { hosting } from "$lib/hosting.svelte";
  import { claimOffer, hostingOffer } from "$lib/hostingOffer";
  import { machineLists } from "$lib/machineLists.svelte";
  import { relay } from "$lib/relay.svelte";
  import { settings } from "$lib/settings.svelte";
  import HostOpenAsk from "./HostOpenAsk.svelte";

  let account = $derived(chordAccount.overview);
  let ready = $derived(account.signedIn && account.keys === "held" && account.signedOutEverywhere === null);
  let another = $derived(machineLists.machines.length > 0 || relay.machines.length > 0 ||
    relay.phones.length > 0 || !!chordAccount.machines?.some(one => !one.current));
  let decision = $derived(hostingOffer(account, hosting.open, another));
  let shown = $state(false);

  $effect(() => {
    if (ready && chordAccount.machines === null) void loadMachines();
  });

  $effect(() => {
    if (!ready || decision === "settled") shown = false;
    if (!hosting.ready || decision === "wait" || (decision === "ask" && settings.open)) return;
    const asking = decision === "ask";
    let active = true;
    void claimOffer(() => active).then(claimed => {
      if (claimed && asking) shown = true;
    });
    return () => { active = false; };
  });
</script>

{#if shown && decision === "ask" && !settings.open}
  <aside class="s-dialog" data-testid="hosting-offer" aria-live="polite">
    <HostOpenAsk brief cancelWords="Not now" cancel={() => (shown = false)} done={() => (shown = false)} />
  </aside>
{/if}

<style>
  aside {
    position: fixed;
    right: 16px;
    bottom: 36px;
    z-index: 9;
    width: min(360px, 90vw);
    font-family: var(--chrome);
    background: var(--surface);
    border: 1px solid var(--rule-strong);
    border-radius: var(--radius-card, 0);
    overflow: hidden;
    box-shadow: var(--card-shadow);
  }
</style>
