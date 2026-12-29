<script lang="ts">
  /**
   * The commands that put or update Chord on a machine, to run there: each in
   * full, in the code font, with a copy button in its corner, and where
   * there is more than one, which to run when above it.
   */
  import CopyButton from "$lib/components/CopyButton.svelte";
  import type { UpdateLine } from "$lib/machines.svelte";

  let { commands, testid = "update-command" }: { commands: UpdateLine[]; testid?: string } = $props();
</script>

<div class="commands">
  {#each commands as { label, command } (command)}
    {#if label !== null}<span class="label" data-testid="{testid}-label">{label}:</span>{/if}
    <div class="command" data-testid={testid}>
      <code>{command}</code>
      <CopyButton text={command} label="Copy the command" class="corner" />
    </div>
  {/each}
</div>

<style>
  .commands {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .label {
    margin-top: 2px;
    font-size: var(--meta-size);
    color: var(--ink-2);
  }

  .command {
    position: relative;
    padding: 5px 30px 5px 8px;
    border-radius: var(--radius-sm);
    background: var(--clear-surface, var(--surface));
    box-shadow: inset 0 0 0 1px var(--rule-strong);
    font: 11px/1.45 var(--mono);
    color: var(--ink);
    word-break: break-all;
    user-select: text;
  }

  code {
    font: inherit;
  }

  .command :global(.corner) {
    position: absolute;
    top: 3px;
    right: 2px;
    height: 20px;
    padding: 0 5px;
  }

  /* "Copied" is said beside the icon, over the command's end. */
  .command :global(.corner.done) {
    background: var(--clear-surface, var(--surface));
  }
</style>
