<script lang="ts">
  import { tick } from "svelte";
  import { attachedLine, attachedName, attachedWords, disconnect, hosting, thisKind } from "$lib/hosting.svelte";
  import { putAway } from "$lib/popover";
  import { openRemoteMachines } from "$lib/settings.svelte";

  /**
   * In the status bar, before the account mark, while another machine of
   * the account is attached to this one: a chip naming it, or saying how
   * many. A press opens a popover listing each machine attached, since
   * when and how many sessions it has open here, with Disconnect each, and
   * the way to Settings › Remote machines.
   */

  const WIDTH = 300;
  const EDGE = 8;

  let button = $state<HTMLButtonElement | null>(null);
  let popover = $state<HTMLElement | null>(null);
  let open = $state(false);
  let at = $state({ right: EDGE, bottom: 0 });

  let words = $derived(attachedWords());

  // The last machine leaving puts the popover away with the chip.
  $effect(() => {
    if (words === null) open = false;
  });

  function place() {
    if (button === null) return;
    const box = button.getBoundingClientRect();
    const foot = button.closest("footer")?.getBoundingClientRect().top ?? box.top;
    const right = Math.max(EDGE, Math.min(window.innerWidth - box.right, window.innerWidth - EDGE - WIDTH));
    at = { right, bottom: window.innerHeight - foot + 6 };
  }

  /** Opened from the keyboard, its first button takes the keyboard; a
      click leaves it where it was. */
  function toggle(event: MouseEvent) {
    if (open) {
      open = false;
      return;
    }
    place();
    open = true;
    if (event.detail === 0) void tick().then(() => popover?.querySelector<HTMLElement>("button")?.focus());
  }

  function onfocusout(event: FocusEvent) {
    const next = event.relatedTarget as Node | null;
    if (next === null || button?.contains(next) || popover?.contains(next)) return;
    open = false;
  }

  function settings() {
    open = false;
    openRemoteMachines();
  }

  $effect(() => {
    if (!open) return;
    return putAway({
      inside: () => [button, popover],
      close: () => (open = false),
      control: () => button,
    });
  });
</script>

{#if words !== null}
  <button
    bind:this={button}
    class="chip"
    class:open
    onclick={toggle}
    {onfocusout}
    aria-haspopup="dialog"
    aria-expanded={open}
    data-testid="attached-chip"><span class="dot" aria-hidden="true"></span>{words}</button
  >
{/if}

{#if open && words !== null}
  <div
    bind:this={popover}
    class="pop"
    data-card
    role="dialog"
    aria-label="Attached to this {thisKind()}"
    tabindex="-1"
    {onfocusout}
    style:right="{at.right}px"
    style:bottom="{at.bottom}px"
    style:width="{WIDTH}px"
    data-testid="attached-popover"
  >
    <div class="hd">
      <b>Attached to this {thisKind()}</b>
      <span>Through your Chord account, end to end encrypted.</span>
    </div>
    {#each hosting.attached as one (one.device)}
      <div class="row" data-testid="attached-popover-row" data-device={one.device}>
        <span class="dot" aria-hidden="true"></span>
        <span class="who"
          ><span class="nm">{attachedName(one.device)}</span><span class="ln">{attachedLine(one, false)}</span></span
        >
        <button class="btn" onclick={() => void disconnect(one.device)} data-testid="attached-popover-disconnect"
          >Disconnect</button
        >
      </div>
    {/each}
    <div class="menu">
      <button class="mi" onclick={settings} data-testid="attached-popover-settings">Remote machines settings…</button>
    </div>
  </div>
{/if}

<style>
  .chip {
    flex: none;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 18px;
    margin: 0 10px 0 0;
    padding: 0 8px;
    border: 1px solid color-mix(in srgb, var(--add) 45%, var(--rule-strong));
    border-radius: 999px;
    background: color-mix(in srgb, var(--add) 10%, transparent);
    font: inherit;
    color: var(--ink);
    white-space: nowrap;
    cursor: pointer;
  }

  .chip:hover,
  .chip.open {
    background: color-mix(in srgb, var(--add) 18%, transparent);
  }

  .chip:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }

  .dot {
    flex: none;
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--add);
  }

  .pop {
    position: fixed;
    z-index: 30;
    display: flex;
    flex-direction: column;
    overflow: hidden;
    border-radius: calc(var(--radius) + 3px);
    background: var(--paint-surface);
    box-shadow:
      0 0 0 1px var(--divider, var(--rule-strong)),
      0 12px 32px color-mix(in srgb, black 24%, transparent);
    color: var(--ink);
    font-family: var(--chrome);
    font-size: var(--row-size);
    white-space: normal;
    cursor: default;
  }

  .pop:focus {
    outline: none;
  }

  .hd {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 12px 14px 10px;
  }

  .hd b {
    font-weight: 600;
  }

  .hd span,
  .ln {
    color: var(--ink-3);
    font-size: calc(var(--row-size) - 0.5px);
  }

  .row {
    display: flex;
    align-items: center;
    gap: 9px;
    padding: 9px 14px;
    border-top: 1px solid var(--divider, var(--rule));
  }

  .who {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  .nm {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .btn {
    flex: none;
    height: 26px;
    padding: 0 10px;
    border: 0;
    border-radius: var(--radius-sm);
    background: transparent;
    box-shadow: inset 0 0 0 1px var(--rule-strong);
    font-family: var(--chrome);
    font-size: var(--btn-size);
    font-weight: var(--btn-weight);
    color: var(--ink);
    cursor: pointer;
  }

  .btn:hover {
    background: color-mix(in srgb, var(--ink) 6%, transparent);
  }

  .menu {
    display: flex;
    flex-direction: column;
    padding: 4px 0;
    border-top: 1px solid var(--divider, var(--rule));
  }

  .mi {
    display: flex;
    align-items: center;
    height: 30px;
    padding: 0 14px;
    border: 0;
    background: none;
    font: inherit;
    text-align: left;
    color: var(--ink);
    cursor: pointer;
  }

  .mi:hover {
    background: color-mix(in srgb, var(--paint-surface) 90%, var(--ink) 10%);
  }

  .btn:focus-visible,
  .mi:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
</style>
