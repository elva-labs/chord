<script lang="ts">
  import { fromAction } from "svelte/attachments";
  import { tick, type Snippet } from "svelte";
  let { line, children, folded = $bindable(false) }: { folded?: boolean; line: string; children: Snippet } = $props();
  let activeQuestion = $state("");
  let fits = $state(false);
  function measure(line: HTMLElement) {
    let frame: number;
    const observer = new ResizeObserver(() => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => { fits = line.scrollWidth <= line.clientWidth; });
    });
    observer.observe(line);
    return { destroy() { cancelAnimationFrame(frame); observer.disconnect(); } };
  }
  function keepFieldVisible(node: HTMLElement) {
    function focus() {
      // Closing a dialog can move focus during a render.
      queueMicrotask(() => {
        if (!node.isConnected) return;
        const field = document.activeElement;
        fits = false;
        activeQuestion = field instanceof HTMLInputElement && node.contains(field)
          ? field.getAttribute("aria-label") ?? "" : "";
      });
    }
    node.addEventListener("focusin", focus);
    node.addEventListener("focusout", focus);
    const observer = new ResizeObserver(() => {
      const field = document.activeElement;
      if (field && node.contains(field) && field.matches("input,textarea")) field.scrollIntoView({ block: "nearest" });
    });
    observer.observe(node);
    return { destroy() {
      observer.disconnect();
      node.removeEventListener("focusin", focus);
      node.removeEventListener("focusout", focus);
    } };
  }
  let sheet: HTMLElement;
  let start: { y: number; height: number; folded: boolean } | null = null;
  let height = $state<number | undefined>();
  let dragged = false;

  function down(event: PointerEvent & { currentTarget: HTMLButtonElement }) {
    if (!event.isPrimary) return;
    // Keep the keyboard and the sheet at the same height as the drag begins.
    event.preventDefault();
    for (const animation of sheet.getAnimations()) animation.finish();
    event.currentTarget.setPointerCapture(event.pointerId);
    start = { y: event.clientY, height: sheet.offsetHeight, folded };
    dragged = false;
  }
  function move(event: PointerEvent) {
    if (!start || !event.isPrimary) return;
    const distance = event.clientY - start.y;
    if (!dragged && Math.abs(distance) < 6) return;
    dragged = true;
    folded = false;
    height = Math.max(56, start.height - distance);
  }
  async function up(event: PointerEvent) {
    if (!start || !event.isPrimary) return;
    const before = sheet.offsetHeight;
    const distance = event.clientY - start.y;
    folded = event.type === "pointercancel" || Math.abs(distance) <= 16 ? start.folded : distance > 0;
    start = null;
    height = undefined;
    if (!dragged || matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    await tick();
    if (sheet) sheet.animate([{height: before+"px"}, {height: sheet.offsetHeight+"px"}], {duration:180, easing:"ease-out"});
  }
</script>

<section bind:this={sheet} style:height={height === undefined ? undefined : height+"px"} class={{ typing: !!activeQuestion, compact: fits && !!activeQuestion }} data-testid="presentation-sheet" aria-label="Answer">
  <button class={{ folded }} data-testid="sheet-toggle" aria-expanded={!folded}
    aria-label={folded ? `Answer: ${line}` : "Collapse answer"}
    onpointerdown={down} onpointermove={move} onpointerup={up} onpointercancel={up}
    onclick={event => { if (!dragged || !event.detail) folded = !folded; dragged = false; }}
    onkeydown={event => {
      if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        event.preventDefault();
        folded = event.key === "ArrowDown";
      }
    }}>
    {#if folded}<span dir="auto">{line}</span><b>Answer</b>{/if}
  </button>
  {#if activeQuestion && !folded}<p {@attach fromAction(measure)} data-testid="focused-question" dir="auto">{activeQuestion}</p>{/if}
  <div {@attach fromAction(keepFieldVisible)} hidden={folded}>{@render children()}</div>
</section>

<style>
  section {
    position: relative; display: flex; flex-direction: column; flex: none;
    max-height: 60%; min-height: 0; background: var(--surface);
    border-top: 1px solid var(--rule-strong); border-radius: 16px 16px 0 0;
    box-shadow: 0 -6px 18px rgb(0 0 0 / .12);
  }
  .typing { max-height: max(60%, min(210px, 100% - 72px)); }
  .compact :global(.question:has(input:focus) .ask:not(:has(.chip))) { display: none; }
  .typing :global(.ask-card .what) { display: none; }
  .typing :global(.ask-card .body) { min-height: 46px; }
  .typing :global(.ask-card) { overflow-y: auto; gap: 4px; padding-bottom: 4px; }
  p { flex: none; overflow: hidden; white-space: nowrap; text-overflow: ellipsis; font-weight: 600; margin: 0 14px 4px; }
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
