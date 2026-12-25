<script lang="ts">
  let { leave }: { leave: () => void } = $props();
</script>

<section aria-label="Demo" data-testid="demo-strip">
  <b>Demo</b><span>Nothing you do here is sent</span>
  <button data-testid="leave-demo" onclick={leave}>Leave</button>
</section>

<style>
  section {
    position: fixed;
    z-index: 40;
    inset: 0 0 auto;
    height: var(--inset-top);
    padding: calc(var(--inset-top) - 40px) calc(var(--inset-right) + 6px) 0 calc(var(--inset-left) + 18px);
    display: flex;
    align-items: center;
    gap: 8px;
    background: var(--accent-soft);
    color: var(--ink-2);
    font-size: 13.5px;
    line-height: 20px;
  }

  b { color: var(--ink); font-weight: 600; }
  span { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }

  button {
    position: relative;
    flex: none;
    height: 40px;
    padding: 0 12px;
    border: 0;
    background: none;
    color: var(--accent);
    font: 600 14px var(--sans);
    cursor: pointer;
  }

  button::after { content: ""; position: absolute; inset: -4px 0; }
</style>
