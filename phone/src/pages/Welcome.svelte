<script lang="ts">
  /**
   * The first screen of the phone app: the mark and the app's name, in
   * the middle of the screen. A build that does not talk to the
   * production account service says so under them.
   */
  import BladeMark from "$lib/components/BladeMark.svelte";
  import Page from "./Page.svelte";
  import { account, stageWords } from "../stage.svelte";

  const stage = $derived(stageWords(account.stage));
</script>

<Page testid="welcome">
  <div class="middle">
    <div class="mark" data-testid="welcome-mark"><BladeMark /></div>
    <h1>Chord</h1>
    <p class="lede">Your sessions, from your phone.</p>
  </div>
  {#if stage}
    <p class="stage" data-testid="welcome-stage">{stage}</p>
  {/if}
</Page>

<style>
  .middle {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 12px;
    text-align: center;
  }

  .mark {
    width: 112px;
    height: 112px;
    margin-bottom: 12px;
  }

  .mark :global(svg) {
    display: block;
    width: 100%;
    height: 100%;
  }

  h1 {
    margin: 0;
    font-family: var(--display);
    font-size: 34px;
    font-weight: 700;
    letter-spacing: -0.01em;
    line-height: 1.1;
  }

  .lede {
    margin: 0;
    color: var(--ink-2);
    font-size: 16px;
  }

  .stage {
    margin: 0;
    align-self: center;
    padding: 4px 10px;
    border-radius: 999px;
    background: var(--surface-2);
    color: var(--ink-3);
    font-size: 12.5px;
  }
</style>
