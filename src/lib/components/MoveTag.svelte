<script lang="ts">
  /**
   * The machine a session is on, beside its name, as a button with Move
   * here behind it, and taking its newer work where it went from here and
   * the core did not take that by itself. While the session moves, and
   * where neither can be done, it only names the machine.
   */
  import Icon from "$lib/components/conversation/Icon.svelte";
  import { coversBrowser } from "$lib/browser.svelte";
  import { moveHere, moving } from "$lib/continuing.svelte";
  import { hangMenu } from "$lib/hangMenu";
  import { focusPane } from "$lib/layout.svelte";
  import { canMoveHere } from "$lib/lastCopy.svelte";
  import { movedAway, movedAwayOf, takeNewerWork } from "$lib/movedAway.svelte";
  import { thereOf } from "$lib/sending.svelte";
  import { tick } from "svelte";

  let { name, token, testid }: { name: string; token: string; testid: string } = $props();

  let open = $state(false);
  let button = $state<HTMLButtonElement | null>(null);
  let menu = $state<HTMLElement | null>(null);

  function shut(back: boolean) {
    open = false;
    if (back) button?.focus();
  }

  async function toggle() {
    open = !open;
    if (!open) return;
    await tick();
    menu?.querySelector<HTMLElement>("[role=menuitem]")?.focus({ preventScroll: true });
  }

  function key(event: KeyboardEvent) {
    if (!open || (event.key !== "Escape" && event.key !== "Tab")) return;
    if (event.key === "Escape") event.preventDefault();
    event.stopPropagation();
    shut(true);
  }

  let offered = $derived(movedAwayOf(token)?.offer === true);
  let one = $derived(thereOf(token));
  let movable = $derived(one !== null && canMoveHere(one));
  let empty = $derived(!movable && !offered);
  $effect(() => {
    if (empty) open = false;
  });

  /** The arrows walk the items there are. */
  function walk(event: KeyboardEvent & { currentTarget: HTMLElement }) {
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    event.preventDefault();
    const items = [...event.currentTarget.querySelectorAll<HTMLElement>("[role=menuitem]:not(:disabled)")];
    const at = items.indexOf(document.activeElement as HTMLElement) + (event.key === "ArrowDown" ? 1 : -1);
    items[Math.max(0, Math.min(at, items.length - 1))]?.focus();
  }

  function take() {
    shut(true);
    void takeNewerWork(token);
  }

  function pick() {
    shut(false);
    void moveHere(token);
    focusPane("agent");
  }
</script>

  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <span
    class="anchor"
    onkeydown={key}
    onfocusout={(event) => {
      if (event.relatedTarget !== null && !event.currentTarget.contains(event.relatedTarget as Node)) open = false;
    }}
  >
    <button
      class="tag"
      class:open
      bind:this={button}
      disabled={moving(token) || empty}
      onclick={() => void toggle()}
      aria-haspopup="menu"
      aria-expanded={open}
      title="This session is on {name}"
      data-testid={testid}>{name}{#if !empty}<span class="chev" aria-hidden="true"><Icon name="chev" size={10} /></span>{/if}</button
    >
    {#if open && !empty}
      <div class="menu" bind:this={menu} data-card use:hangMenu={{ gap: 4, start: true }} use:coversBrowser role="menu" tabindex="-1" onkeydown={walk} data-testid="machine-menu">
        {#if movable}
          <button role="menuitem" tabindex="-1" onclick={pick} data-testid="machine-move-here">Move here</button>
        {/if}
        {#if offered}
          <button role="menuitem" tabindex="-1" onclick={take} disabled={movedAway.taking !== null} data-testid="machine-take">Take the newer work</button>
        {/if}
      </div>
    {/if}
  </span>

<svelte:window
  onpointerdown={(event) => {
    if (open && !(button?.parentElement?.contains(event.target as Node) ?? false)) open = false;
  }}
/>

<style>
  .anchor {
    flex: none;
    display: inline-flex;
    align-self: center;
  }
  .tag {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 1px 6px;
    border: 1px solid var(--rule-strong);
    border-radius: var(--radius-tag);
    background: none;
    font: 400 11px/1.5 var(--chrome);
    white-space: nowrap;
    color: var(--ink-2);
    cursor: pointer;
  }
  .tag:hover:not(:disabled),
  .tag.open {
    background: var(--surface-2);
    color: var(--ink);
  }
  .tag:disabled {
    cursor: default;
  }
  .chev {
    display: inline-flex;
    transform: rotate(90deg);
  }
  .menu {
    position: fixed;
    inset: auto;
    width: max-content;
    height: fit-content;
    min-width: 176px;
    margin: 0;
    padding: 4px 0;
    overflow: visible;
    background: var(--paint-surface);
    border: 1px solid var(--rule-strong);
    border-radius: var(--radius);
    box-shadow: 0 8px 24px color-mix(in srgb, black 25%, transparent);
  }
  .menu button {
    display: block;
    width: 100%;
    padding: 5px var(--pane-pad);
    border: 0;
    outline: none;
    background: none;
    font: 400 12.5px var(--chrome);
    text-align: left;
    color: var(--ink-2);
    cursor: pointer;
  }
  .menu button:hover,
  .menu button:focus {
    background: var(--surface-2);
    color: var(--ink);
  }
</style>
