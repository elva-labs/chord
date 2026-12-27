<script lang="ts">
  import { fromAction } from "svelte/attachments";
  import { registerOpenInfoTip } from "$lib/infoTip";

  /**
   * A small info icon that reveals explanatory text on hover or keyboard
   * focus. Drawn as an inline SVG line icon matching the app's other glyphs,
   * and promoted to the top layer so tooltips never clip inside cards or
   * menus. Pressing Escape dismisses an open tip before any enclosing menu
   * or dialog sees it.
   */
  let {
    text,
    label = "More info",
    size = 14,
    tabindex,
    testid,
  }: {
    text: string;
    label?: string;
    size?: number;
    tabindex?: number;
    testid?: string;
  } = $props();

  const tipId = `info-tip-${Math.random().toString(36).slice(2, 9)}`;

  let button = $state<HTMLButtonElement | null>(null);
  let tipEl = $state<HTMLDivElement | null>(null);
  let hovered = $state(false);
  let focused = $state(false);
  let toggled = $state(false);
  let dismissed = $state(false);
  let left = $state(8);
  let top = $state(8);

  let open = $derived((hovered || focused || toggled) && !dismissed && text.trim() !== "");

  function dismiss() {
    dismissed = true;
    toggled = false;
  }

  function place() {
    if (button === null || tipEl === null) return;
    const anchor = button.getBoundingClientRect();
    const box = tipEl.getBoundingClientRect();
    const margin = 8;
    const gap = 6;
    const vw = window.innerWidth || 1000;
    const vh = window.innerHeight || 700;
    const nextLeft = Math.max(margin, Math.min(anchor.left, vw - box.width - margin));
    const fitsBelow = anchor.bottom + gap + box.height + margin <= vh;
    const nextTop = fitsBelow
      ? anchor.bottom + gap
      : Math.max(margin, anchor.top - box.height - gap);
    left = nextLeft;
    top = nextTop;
  }

  $effect(() => {
    if (!open) return;
    const unregister = registerOpenInfoTip(dismiss);
    const onEscape = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.isComposing) return;
      e.preventDefault();
      e.stopImmediatePropagation();
      dismiss();
    };
    window.addEventListener("keydown", onEscape, true);
    return () => {
      unregister();
      window.removeEventListener("keydown", onEscape, true);
    };
  });

  $effect(() => {
    if (!open || tipEl === null) return;
    void text;
    place();
    const onMove = () => place();
    window.addEventListener("scroll", onMove, true);
    window.addEventListener("resize", onMove);
    return () => {
      window.removeEventListener("scroll", onMove, true);
      window.removeEventListener("resize", onMove);
    };
  });

  function topLayer(node: HTMLElement) {
    if (typeof node.showPopover === "function") {
      node.popover = "manual";
      try {
        node.showPopover();
      } catch {
        document.body.appendChild(node);
      }
    } else {
      document.body.appendChild(node);
    }
    return {
      destroy() {
        if (typeof node.hidePopover === "function") {
          try {
            node.hidePopover();
          } catch {
            // Already hidden or detached.
          }
        }
        node.remove();
      },
    };
  }

  function directEvents(node: HTMLButtonElement) {
    node.addEventListener("click", onClick);
    return {
      destroy() {
        node.removeEventListener("click", onClick);
      },
    };
  }

  function onEnter() {
    dismissed = false;
    hovered = true;
  }

  function onLeave() {
    hovered = false;
    toggled = false;
    if (!focused) dismissed = false;
  }

  function onFocus() {
    dismissed = false;
    focused = true;
  }

  function onBlur() {
    focused = false;
    toggled = false;
    dismissed = false;
  }

  function onClick(e: MouseEvent) {
    e.stopPropagation();
    if (open) {
      dismiss();
    } else {
      dismissed = false;
      if (!focused && !hovered) toggled = true;
    }
  }
</script>

<button
  type="button"
  class="info-btn"
  {tabindex}
  aria-label={label}
  aria-describedby={open ? tipId : undefined}
  bind:this={button}
  {@attach fromAction(directEvents)}
  onmouseenter={onEnter}
  onmouseleave={onLeave}
  onfocus={onFocus}
  onblur={onBlur}
  data-testid={testid ?? "info-tip-trigger"}
>
  <svg class="glyph" viewBox="0 0 16 16" width={size} height={size} aria-hidden="true">
    <circle cx="8" cy="8" r="6" />
    <path d="M8 7.5v3.5" />
    <path d="M8 5h.01" />
  </svg>
</button>

{#if open}
  <div
    class="tip"
    id={tipId}
    role="tooltip"
    bind:this={tipEl}
    {@attach fromAction(topLayer)}
    style:left="{left}px"
    style:top="{top}px"
    data-testid={testid ? `${testid}-tip` : "info-tip"}
  >
    {text}
  </div>
{/if}

<style>
  .info-btn {
    display: inline-grid;
    place-items: center;
    flex: none;
    width: 18px;
    height: 18px;
    padding: 0;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    color: var(--ink-3);
    vertical-align: middle;
    cursor: pointer;
  }

  .info-btn:hover,
  .info-btn:focus-visible {
    color: var(--accent);
  }

  .info-btn:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }

  .glyph {
    display: block;
    flex: none;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.4;
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  .tip {
    position: fixed;
    inset: auto;
    z-index: 200;
    width: max-content;
    max-width: 300px;
    margin: 0;
    padding: 8px 10px;
    border: 1px solid var(--rule-strong);
    border-radius: var(--radius);
    background: var(--paint-surface, var(--surface));
    color: var(--ink-2);
    box-shadow: 0 4px 16px color-mix(in srgb, black 24%, transparent);
    font-family: var(--chrome);
    font-size: 12px;
    font-weight: 400;
    line-height: 1.5;
    letter-spacing: 0;
    text-transform: none;
    white-space: normal;
    pointer-events: none;
  }
</style>
