<script lang="ts">
  import type { HarnessId } from "$lib/core";
  import { harnessDescriptor } from "$lib/harness.svelte";
  import type { TrustPlace } from "$lib/trust";
  import Plain from "./conversation/Plain.svelte";

  let { place, agent }: { place: TrustPlace; agent: HarnessId } = $props();
  let scope = $derived(harnessDescriptor(agent)?.trustScope);
</script>

<span data-testid="trust-scope">
  {#if place.repository}
    This session runs in <Plain text={place.session} />{#if place.session !== place.resolved}. This resolves to <Plain
        text={place.resolved}
      />{/if}{place.inside ? ", inside a worktree of " : ", a worktree of "}<Plain text={place.folder} />.
    Trusting <Plain text={place.folder} /> <Plain text={place.scope} />
  {:else}
    {#if place.session !== place.resolved}This resolves to <Plain text={place.resolved} />.{" "}{/if}{#if scope}<Plain text={scope} />{/if}
  {/if}
</span>

<style>
  span { overflow-wrap: anywhere; }
</style>
