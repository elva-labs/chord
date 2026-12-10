<script lang="ts">
  /**
   * The command that updates Chord on a machine, to run there: in full, in
   * the code font, with a copy button in its corner.
   */
  import CopyButton from "$lib/components/CopyButton.svelte";

  let { command, testid = "update-command" }: { command: string; testid?: string } = $props();
</script>

<div class="command" data-testid={testid}>
  <code>{command}</code>
  <CopyButton text={command} label="Copy the command" class="corner" />
</div>

<style>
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
