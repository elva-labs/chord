<script lang="ts">
  /**
   * The name of one of the user's machines as a small tag: beside a row
   * of another machine's session and beside its name in the header. Dashed
   * for a session of this machine that went on on that one.
   */
  let { name, testid, moved = false }: { name: string; testid?: string; moved?: boolean } = $props();
</script>

<span class={["machine-tag", { moved }]} data-testid={testid}>{name}</span>

<style>
  .machine-tag {
    flex: none;
    align-self: center;
    padding: 0 4px;
    border: 1px solid var(--rule-strong);
    border-radius: var(--radius-tag);
    font-family: var(--chrome);
    font-size: 9.5px;
    line-height: 1.4;
    letter-spacing: var(--label-track-fine);
    white-space: nowrap;
    color: var(--ink-3);
  }
  .machine-tag.moved {
    border-style: dashed;
  }
</style>
