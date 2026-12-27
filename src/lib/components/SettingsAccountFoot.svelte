<script lang="ts">
  import { chordAccount, waitingCount } from "$lib/chordAccount.svelte";
  import AccountGlyph from "./AccountGlyph.svelte";
  import AccountPicture from "./AccountPicture.svelte";

  /**
   * The Chord account at the foot of the Settings sidebar: a tab of two
   * lines, "Chord account" over the GitHub login, with the account's
   * picture, or the person in outline over a quiet "Sign in" signed out.
   * The changes waiting for a yes are counted at its end. It opens the
   * Chord account page and starts nothing itself.
   */
  let {
    on,
    tabindex,
    onclick,
    onkeydown,
  }: {
    on: boolean;
    tabindex: number;
    onclick: () => void;
    onkeydown: (event: KeyboardEvent) => void;
  } = $props();

  let overview = $derived(chordAccount.overview);
  let count = $derived(waitingCount(overview));
  let line = $derived(
    !overview.loaded
      ? null
      : overview.signedIn
        ? overview.login
        : overview.signingIn
          ? "Signing in"
          : overview.noKeychain
            ? "Not on this machine"
            : "Sign in",
  );
</script>

<button
  class={["me", { on }]}
  aria-current={on ? "page" : undefined}
  {tabindex}
  {onclick}
  {onkeydown}
  data-testid="settings-tab-chordAccount"
>
  <span class="pic">
    {#if overview.signedIn}
      <AccountPicture login={overview.login} name={overview.name} picture={overview.picture} size={24} />
    {:else}
      <span class="person" data-testid="settings-account-person"><AccountGlyph name="person" size={24} /></span>
    {/if}
  </span>
  <span class="who">
    <b>Chord account</b>
    {#if line !== null}<small data-testid="settings-account-line">{line}</small>{/if}
  </span>
  {#if count > 0}<span class="count" data-testid="settings-tab-count">{count}</span>{/if}
</button>

<style>
  .me {
    display: flex;
    align-items: center;
    gap: 9px;
    width: 100%;
    height: 42px;
    padding: 0 10px 0 9px;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    font-family: var(--chrome);
    text-align: left;
    color: var(--ink-2);
    cursor: pointer;
  }

  .me:hover {
    background: color-mix(in srgb, var(--ink) 5%, transparent);
  }

  .me.on {
    background: var(--accent-soft);
  }

  .me:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }

  .pic {
    flex: none;
    display: inline-flex;
  }

  .person {
    display: inline-flex;
    color: var(--ink-3);
  }

  .me .person :global(.glyph) {
    stroke-width: 1.05;
  }

  .who {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    line-height: 1.25;
  }

  .who b {
    font-size: var(--btn-size);
    font-weight: 400;
    letter-spacing: var(--label-track-tight);
    white-space: nowrap;
    color: var(--ink-2);
  }

  .who small {
    overflow: hidden;
    font-size: 11.5px;
    white-space: nowrap;
    text-overflow: ellipsis;
    color: var(--ink-3);
  }

  .me:hover .who b {
    color: var(--ink);
  }

  .me.on .who b {
    color: var(--accent);
  }

  .me.on .who small {
    color: color-mix(in srgb, var(--accent) 70%, var(--ink-3));
  }

  /* How many changes wait for a yes, at the item's end. */
  .count {
    flex: none;
    display: inline-grid;
    place-items: center;
    min-width: 18px;
    height: 18px;
    padding: 0 5px;
    box-sizing: border-box;
    border-radius: 9px;
    background: var(--accent);
    font-size: 11px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    color: var(--on-accent, var(--surface));
  }
</style>
