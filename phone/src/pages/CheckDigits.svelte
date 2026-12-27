<script lang="ts">
  /**
   * The code is joined: the phone's key went to the desktop through the
   * account, and the phone waits for Add there. Once the desktop shows
   * them, the six digits and the desktop's name are here to compare. The
   * name the phone joined with is how the account's machines list it. The
   * pairing can be cancelled here until the desktop's Add arrives. The
   * name is the desktop's own, so each mention of it is isolated, and text
   * written right to left in it cannot reorder the sentence around it.
   * The digits are said by a live line out of sight, there from the start
   * so that a screen reader hears them as they come.
   */
  import Icon from "$lib/components/conversation/Icon.svelte";
  import Page from "./Page.svelte";
  import "../pairing/pairing.css";
  import { phone } from "../phone";
  import { pairing, cancelPairing } from "../pairing.svelte";

  let {
    digits,
    desktop,
    name,
    trouble,
  }: { digits: string | null; desktop: string | null; name: string; trouble: boolean } = $props();

  /** The digits as a screen reader says them: each on its own, the two
   * halves apart, where "482 117" would be read as two numbers. */
  const said = $derived(
    digits === null
      ? ""
      : `The six digits are ${digits
          .split(" ")
          .map((half) => [...half].join(" "))
          .join(", ")}`,
  );
</script>

<Page testid="check-digits">
  <div class="hero">
    <span class="ic" aria-hidden="true"><Icon name="check" size={24} /></span>
    {#if digits !== null && desktop !== null}
      <h1>Check the digits on <bdi>{desktop}</bdi></h1>
      <p>
        This phone's key went to <bdi>{desktop}</bdi>. Add it there if <bdi>{desktop}</bdi> shows the same six digits;
        that signs the key and lets the phone in.
      </p>
    {:else}
      <h1>Sent to your desktop</h1>
      <p>This phone's key is on its way to your desktop. The six digits to compare show here once the desktop has them.</p>
    {/if}
  </div>
  <div class={["code6", { waiting: digits === null }]} data-testid="digits" aria-hidden="true">{digits ?? "··· ···"}</div>
  <p class="sr" role="status" aria-live="polite" data-testid="digits-said">{said}</p>
  <p class="pair-fine" data-testid="check-fine">
    {#if trouble}
      Chord cannot reach your account just now. It keeps trying.
    {:else if desktop !== null}
      Waiting for <bdi>{desktop}</bdi>
    {:else}
      Waiting for your desktop
    {/if}
  </p>
  <span class="grow"></span>
  <div class="card" data-testid="phone-name">
    <span class="name"><span>This phone's name</span><small>How your machines list it</small></span>
    <span class="value">{name}</span>
  </div>
  {#if pairing.said}<p class="pair-said" role="status">{pairing.said}</p>{/if}
  <button class="pair-btn quiet" data-testid="cancel" onclick={() => cancelPairing(phone())}>Cancel</button>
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
    overflow-wrap: anywhere;
  }

  .hero p {
    margin: 0;
    color: var(--ink-2);
    font-size: 15.5px;
  }

  .code6 {
    margin: 22px 0 6px;
    text-align: center;
    font-family: var(--mono);
    font-size: 34px;
    letter-spacing: 0.12em;
    color: var(--ink);
  }

  .code6.waiting {
    color: var(--ink-3);
  }

  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    margin: 0;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }

  .pair-fine {
    margin-top: 0;
  }

  .grow {
    flex: 1;
    min-height: 24px;
  }

  .card {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 14px;
    min-height: 52px;
    margin-bottom: 12px;
    padding: 9px 14px;
    border-radius: var(--card-radius);
    background: var(--surface);
    box-shadow: var(--card-cast), 0 0 0 1px var(--rule);
  }

  .name {
    min-width: 0;
    display: flex;
    flex-direction: column;
  }

  .name > span {
    font-size: 15px;
    color: var(--ink);
  }

  .name small {
    font-size: 13px;
    line-height: 1.4;
    color: var(--ink-3);
  }

  .value {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 14px;
    color: var(--ink-3);
  }
</style>
