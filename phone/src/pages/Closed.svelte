<script lang="ts">
  /**
   * A screen the app shows while it is closed: the mark and a small sign
   * above the middle, what is wrong and what to do under them, and the one
   * thing to tap at the foot, where a thumb reaches it.
   */
  import type { Snippet } from "svelte";
  import AccountGlyph from "$lib/components/AccountGlyph.svelte";
  import BladeMark from "$lib/components/BladeMark.svelte";
  import Page from "./Page.svelte";

  let {
    testid,
    sign,
    title,
    lede,
    foot,
  }: {
    testid: string;
    sign: "lock" | "caution";
    title: string;
    lede: string;
    foot?: Snippet;
  } = $props();
</script>

<Page {testid}>
  <div class="middle">
    <div class="mark">
      <BladeMark />
      <span class="sign" data-testid="closed-sign" data-sign={sign}><AccountGlyph name={sign} size={18} /></span>
    </div>
    <h1>{title}</h1>
    <p class="lede">{lede}</p>
  </div>
  {#if foot}
    <div class="foot">{@render foot()}</div>
  {/if}
</Page>

<style>
  .middle {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 10px;
    text-align: center;
  }

  .mark {
    position: relative;
    width: 72px;
    height: 72px;
    margin-bottom: 14px;
  }

  .mark :global(svg) {
    display: block;
    width: 100%;
    height: 100%;
  }

  .sign {
    position: absolute;
    right: -10px;
    bottom: -8px;
    display: grid;
    place-items: center;
    width: 32px;
    height: 32px;
    border-radius: 50%;
    background: var(--bg);
    box-shadow: inset 0 0 0 1px var(--rule-strong);
    color: var(--ink-2);
  }

  .sign[data-sign="caution"] {
    color: var(--del);
  }

  .sign :global(svg) {
    width: 18px;
    height: 18px;
  }

  h1 {
    margin: 0;
    font-family: var(--display);
    font-size: 24px;
    font-weight: 700;
    letter-spacing: -0.01em;
    line-height: 1.2;
  }

  .lede {
    max-width: 32ch;
    margin: 0;
    color: var(--ink-2);
    font-size: 15px;
    line-height: 1.5;
  }

  .foot {
    display: flex;
    flex-direction: column;
    align-items: stretch;
    gap: 12px;
    padding-top: 16px;
  }

  .foot :global(.btn) {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 8px;
    height: 48px;
    padding: 0 18px;
    border: 0;
    border-radius: var(--radius-sm);
    background: var(--accent);
    color: var(--on-accent, var(--surface));
    font-family: var(--chrome);
    font-size: 16px;
    font-weight: 600;
    cursor: pointer;
  }

  .foot :global(.btn:disabled) {
    opacity: 0.45;
    cursor: default;
  }

  .foot :global(.btn:focus-visible) {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }

  .foot :global(.said) {
    margin: 0;
    text-align: center;
    color: var(--ink-2);
    font-size: 14px;
  }
</style>
