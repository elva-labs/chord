<script lang="ts">
  /**
   * A sheet that rises from the foot with one list of choices, the model
   * or the effort, each with its line on what it does and the one in use
   * ticked. A choice is taken at once and the sheet goes; a press above it
   * puts it away too.
   */
  import Icon from "$lib/components/conversation/Icon.svelte";
  import type { Choice } from "$lib/runChoices";

  interface Props {
    title: string;
    choices: Choice[];
    onPick: (value: string) => void;
    onClose: () => void;
    testid: string;
  }

  let { title, choices, onPick, onClose, testid }: Props = $props();
</script>

<button class="shade" aria-label="Close" data-testid="{testid}-shade" onclick={onClose}></button>
<div class="sheet" role="dialog" aria-label={title} data-testid={testid}>
  <div class="grip"></div>
  <div class="head">{title}</div>
  <div class="list" role="listbox" aria-label={title}>
    {#each choices as choice (choice.value)}
      <button
        role="option"
        aria-selected={choice.on === true}
        disabled={choice.off === true}
        data-testid="{testid}-choice"
        data-value={choice.value}
        onclick={() => {
          onClose();
          if (choice.on !== true) onPick(choice.value);
        }}
      >
        <span class="words">
          <span class="name">{choice.name}</span>
          {#if choice.about !== null}<span class="about">{choice.about}</span>{/if}
        </span>
        {#if choice.on}<span class="tick"><Icon name="check" size={18} /></span>{/if}
      </button>
    {/each}
  </div>
</div>

<style>
  .shade {
    position: fixed;
    inset: 0;
    z-index: 5;
    border: 0;
    background: rgb(0 0 0 / 0.32);
  }

  .sheet {
    position: fixed;
    left: 0;
    right: 0;
    bottom: 0;
    z-index: 6;
    max-height: 70vh;
    display: flex;
    flex-direction: column;
    padding: 6px var(--inset-right) calc(max(var(--inset-bottom), var(--inset-keyboard)) + 10px) var(--inset-left);
    border-radius: 18px 18px 0 0;
    background: var(--surface);
    color: var(--ink);
    box-shadow: 0 -8px 28px -12px rgb(0 0 0 / 0.4);
  }

  .grip {
    align-self: center;
    width: 36px;
    height: 4px;
    margin: 4px 0 8px;
    border-radius: 2px;
    background: var(--rule-strong);
  }

  .head {
    padding: 4px 20px 8px;
    font-size: 13px;
    font-weight: 600;
    color: var(--ink-2);
  }

  .list {
    overflow-y: auto;
  }

  .list button {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 12px;
    min-height: 52px;
    padding: 8px 20px;
    border: 0;
    background: none;
    color: inherit;
    font: inherit;
    text-align: left;
  }

  .list button:active {
    background: var(--surface-2);
  }

  .list button:disabled {
    opacity: 0.5;
  }

  .words {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .name {
    font-size: 15.5px;
  }

  .about {
    font-size: 13px;
    color: var(--ink-2);
  }

  .tick {
    flex: none;
    color: var(--accent);
    display: inline-flex;
  }
</style>
