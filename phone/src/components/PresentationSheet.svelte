<script lang="ts">
  import type { Snippet } from "svelte";
  let { line, children }: { line: string; children: Snippet } = $props();
  let folded = $state(false);
  function keepFieldVisible(node: HTMLElement) {
    const observer = new ResizeObserver(() => {
      const field = document.activeElement;
      if (field && node.contains(field) && field.matches("input,textarea")) field.scrollIntoView({ block: "nearest" });
    });
    observer.observe(node);
    return { destroy: () => observer.disconnect() };
  }
  let start: number | null = null;
  let dragged = false;

  function down(event: PointerEvent & { currentTarget: HTMLButtonElement }) {
    if (!event.isPrimary) return;
    event.currentTarget.setPointerCapture(event.pointerId);
    start = event.clientY;
    dragged = false;
  }
  function up(event: PointerEvent) {
    if (start === null || !event.isPrimary) return;
    const distance = event.clientY - start;
    start = null;
    dragged = Math.abs(distance) > 16;
    if (dragged) folded = distance > 0;
  }
</script>

<section data-testid="presentation-sheet" aria-label="Answer">
  <button class:folded data-testid="sheet-toggle" aria-expanded={!folded}
    aria-label={folded ? "Answer" : "Collapse answer"}
    onpointerdown={down} onpointerup={up} onpointercancel={() => start = null}
    onclick={event => { if (!dragged || !event.detail) folded = !folded; dragged = false; }}
    onkeydown={event => {
      if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        event.preventDefault();
        folded = event.key === "ArrowDown";
      }
    }}>
    {#if folded}<span dir="auto">{line}</span><b>Answer</b>{/if}
  </button>
  <div use:keepFieldVisible hidden={folded}>{@render children()}</div>
</section>

<style>
  section {
    position: relative; display: flex; flex-direction: column; flex: none;
    max-height: 60%; min-height: 0; background: var(--surface);
    border-top: 1px solid var(--rule-strong); border-radius: 16px 16px 0 0;
    box-shadow: 0 -6px 18px rgb(0 0 0 / .12);
  }
  button {
    position: relative; flex: none; touch-action: none; background: transparent;
    border: 0; color: var(--ink); font: inherit; display: flex; gap: 10px;
    align-items: center; justify-content: space-between; padding: 14px 14px 10px;
  }
  button::before {
    content: ""; position: absolute; top: 8px; left: calc(50% - 17px);
    height: 4px; width: 34px; background: var(--rule-strong); border-radius: 2px;
  }
  .folded { padding-top: 20px; }
  span { font-weight: 600; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  b { color: var(--on-accent, var(--surface)); background: var(--accent); padding: 9px 13px; border-radius: 10px; }
  div:not([hidden]) { display: flex; flex-direction: column; min-height: 0; overflow-y: auto; overscroll-behavior: contain; }
</style>
