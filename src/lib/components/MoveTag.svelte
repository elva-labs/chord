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

  import type { Session } from "$lib/sessions.svelte";
  import { checkStart, chooseStart, option } from "$lib/startMachine.svelte";
  import { machineLists } from "$lib/machineLists.svelte";
  import { machineLabel } from "$lib/machineView.svelte";
  import { thisKind } from "$lib/hosting.svelte";
  import { transfers } from "$lib/draftTransfer.svelte";
  import { preparations, destinationHint, sourceOf, identityOf } from "$lib/sessionProject.svelte";

  let { name, token, testid, start }: { name: string; token: string; testid: string; start?: Session } = $props();
  let target = $derived(start && transfers[start.key]?.name);
  let one = $derived(thereOf(token));
  let hereHint = $derived(one && destinationHint(sourceOf(token, one.machineId) ?? identityOf(one.project), null));
  let reasons = $state<Record<string, string>>({});
  let choices = $derived(start ? [undefined, ...machineLists.machines].map(machine => ({
    machine, id: machine?.device ?? "here", label: machine ? machineLabel(machine) : "This " + thisKind(),
    ...option(start!, machine),
  })) : []);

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
    const row = start;
    if (row) {
      reasons = {};
      const results = reasons;
      for (const { machine, id } of choices) {
        void checkStart(row, machine).catch(() => "Could not reach this computer").then(why => {
          if (start === row && reasons === results) reasons[id] = why;
        });
      }
    }
    await tick();
    menu?.querySelector<HTMLElement>("[role=menuitem]:not(:disabled)")?.focus({ preventScroll: true });
  }

  function key(event: KeyboardEvent) {
    if (!open || (event.key !== "Escape" && event.key !== "Tab")) return;
    if (event.key === "Escape") event.preventDefault();
    event.stopPropagation();
    shut(true);
  }

  let offered = $derived(movedAwayOf(token)?.offer === true);
  let movable = $derived(one !== null && canMoveHere(one));
  let empty = $derived(!start && !movable && !offered);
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
      disabled={moving(token) || empty || !!target || !!preparations[token]?.cancel}
      onclick={() => void toggle()}
      aria-haspopup="menu"
      aria-expanded={open}
      title="This session is on {target || name}"
      data-testid={testid}>{target || name}{#if !empty}<span class="chev" aria-hidden="true"><Icon name="chev" size={10} /></span>{/if}</button
    >
    {#if open && !empty}
      <div class="menu" class:choosing={!!start} bind:this={menu} data-card use:hangMenu={{ gap: 4, start: true }} use:coversBrowser role="menu" tabindex="-1" onkeydown={walk} data-testid="machine-menu">
        {#if start}
          {#each choices as choice (choice.id)}
            {@const reason = choice.why || reasons[choice.id]}
            <button role="menuitem" aria-current={choice.current ? "true" : undefined} class:current={choice.current} disabled={!!reason} tabindex="-1"
              data-testid="start-on-{choice.id}" onclick={() => {
                shut(false);
                focusPane("agent");
                if (start) void chooseStart(start, choice.machine);
              }}>{choice.label}{#if reason || choice.hint || choice.detail}<small>{reason || choice.hint || choice.detail}</small>{/if}</button>
          {/each}
        {:else if movable}
          <button role="menuitem" tabindex="-1" onclick={pick} data-testid="machine-move-here">Move here{#if hereHint}<small>{hereHint}</small>{/if}</button>
        {/if}
        {#if !start && offered}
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
    max-height: 65vh;
    max-width: min(320px, 90vw);
    margin: 0;
    padding: 4px 0;
    overflow: auto;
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
  .menu.choosing { min-width: 208px; }
  .menu.choosing button { padding: 4px 14px; }
  .menu small { display: block; color: var(--ink-3); font-size: 11.5px; line-height: 1.3; }
  .menu button:disabled { color: var(--ink-3); cursor: default; }
  .menu button { overflow-wrap: anywhere; }
  .menu button.current { font-weight: 600; color: var(--ink); }
  .menu button:focus-visible { outline: 1px solid var(--accent); outline-offset: -2px; }
  .menu button:hover:not(:disabled),
  .menu button:focus {
    background: var(--surface-2);
    color: var(--ink);
  }
</style>
