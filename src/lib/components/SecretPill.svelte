<script lang="ts">
  import Icon from "$lib/components/conversation/Icon.svelte";

  /** A secret by its name, with a lock: what stands wherever the value
      would be, which the window never has. */
  interface Props {
    name: string;
    testid?: string;
  }

  let { name, testid = "secret-pill" }: Props = $props();
</script>

<span class="secret-pill" title="A secret Chord holds; the agent sees only its name" data-testid={testid}
  ><Icon name="lock" size={11} />{name}</span
>

<style>
  .secret-pill {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    padding: 0 5px 0 4px;
    border-radius: 4px;
    background: var(--accent-soft);
    color: var(--accent);
    font-family: var(--mono);
    font-size: 0.88em;
    line-height: 1.55;
    white-space: nowrap;
    vertical-align: baseline;
  }

  .secret-pill :global(svg) {
    flex: none;
  }
</style>
