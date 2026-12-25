<script lang="ts">
  import type { Snippet } from "svelte";
  let { bar, notifications, leave }: { bar: Snippet; notifications: boolean; leave: () => void } = $props();
</script>

<main data-testid="settings" class="settings">
  {@render bar()}
  <div class="set">
    <h3>This demo</h3>
    <section data-card>
      <div class="row"><span>A sample computer<small>The sessions are made up and the replies are prepared. Nothing you do is sent, and nothing is kept when you leave.</small></span></div>
    </section>
    <h3>With your own computer</h3>
    <section data-card>
      <div class="row"><span>Your sessions<small>On every computer in your Chord account, answered by your own agents</small></span></div>
      {#if notifications}
        <div class="row"><span>Notifications<small>When a session has a question or is done</small></span></div>
      {/if}
      <div class="row"><span>This phone<small>Its name, its key and signing out</small></span></div>
      <div class="row"><span>Your look<small>The colours and theme you chose on the desktop</small></span></div>
    </section>
    <button class="pair-btn pri" data-testid="pair-own" onclick={leave}>Pair your computer</button>
    <p class="pair-fine">Ends the demo and shows how.</p>
  </div>
</main>

<style>
  button { margin-top: 24px; }
  .pair-fine { margin-top: 10px; }
  .settings {
    min-height: 100dvh;
    color: var(--ink);
    background: var(--bg);
  }

  .set {
    padding: 0 calc(var(--inset-right) + 14px) calc(24px + var(--inset-bottom)) calc(var(--inset-left) + 14px);
  }

  h3 {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    margin: 20px 2px 8px;
    font-size: 14px;
    font-weight: 600;
    color: var(--ink);
  }

  section {
    border-radius: var(--card-radius, 12px);
    background: var(--paint-card, var(--surface));
    overflow: hidden;
    box-shadow: var(--card-cast);
  }

  .row {
    display: flex;
    width: 100%;
    gap: 12px;
    align-items: center;
    justify-content: space-between;
    min-height: 52px;
    padding: 9px 14px;
    text-align: left;
    border: 0;
    background: none;
    color: inherit;
    font-size: 15px;
  }

  .row + .row {
    border-top: 1px solid var(--rule);
  }

  .row > span:first-child:not(.avatar) {
    flex: 1;
    min-width: 0;
  }

  small {
    display: block;
    color: var(--ink-2);
    font-size: 13px;
    line-height: 1.4;
    margin-top: 3px;
  }

</style>
