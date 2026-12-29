<script lang="ts">
  import { fromAction } from "svelte/attachments";
  import { tick } from "svelte";
  import { coversBrowser } from "$lib/browser.svelte";
  import { hangMenu } from "$lib/hangMenu";
  import { putAway } from "$lib/popover";
  import { thisKind } from "$lib/hosting.svelte";
  import { ALL, HERE, needs, machineStatus } from "$lib/machineGroups";
  import { machineLabel, machineView, pickMachine } from "$lib/machineView.svelte";

  let { here, cursor = false, folded = false, now }: {
    here: number; cursor?: boolean; folded?: boolean; now: number;
  } = $props();

  const items = $derived([
    { id: ALL, name: "All", count: 0, status: "" },
    { id: HERE, name: "This " + thisKind(), count: here, status: "" },
    ...machineView.machines.map(m => ({
      id: m.device, name: machineLabel(m), status: machineStatus(m, now),
      count: m.state === "online" ? m.rows.filter(needs).length : 0,
    })),
  ]);
  const picked = $derived(items.find(item => item.id === machineView.pick) ?? items[1]);
  let bar: HTMLDivElement;
  let ruler: HTMLDivElement;
  let menu = $state<HTMLDivElement>();
  let open = $state(false);
  let index = $state(0);
  let pointed = $state<string>();
  let slots = $state(0);
  let single = $state(true);

  function order(count: number) {
    const visible = items.slice(0, count);
    if (count > 2 && !visible.includes(picked)) visible[count - 1] = picked;
    return visible;
  }

  const visible = $derived(single ? [] : order(slots));
  const hidden = $derived(items.filter(item => !visible.includes(item)));
  const total = $derived(hidden.reduce((n, item) => n + (item === picked ? 0 : item.count), 0));
  const buttonTitle = $derived(single ? [picked.name, picked.status].filter(Boolean).join(" · ") : "More machines");
  const keys = $derived([...visible.map(item => item.id), ...(hidden.length ? ["more"] : [])]);
  const key = $derived(pointed && keys.includes(pointed) ? pointed : single ? "more" : picked.id);

  // The ruler uses the same font, weight and padding as the buttons. A
  // badge sits on a button's corner and takes no room.
  // Reserve the exact overflow counter before shortening the last name.
  $effect(() => {
    const all = items;
    const choice = picked;
    const small = folded;
    function fit() {
      const room = bar.getBoundingClientRect().width;
      const widths = Array.from(ruler.children, el => el.getBoundingClientRect().width);
      for (let count = all.length; !small && count >= 2; count--) {
        const shown = order(count);
        if (!shown.includes(choice)) continue;
        const more = count < all.length ? widths[all.length + count - 2] + 4 : 0;
        const before = shown.slice(0, -1).reduce((n, item) => n + widths[all.indexOf(item)] + 4, 0);
        const last = shown[count - 1];
        const full = widths[all.indexOf(last)];
        const min = count === 2 ? full : Math.min(full, widths[2 * all.length - 2 + all.indexOf(last)]);
        if (before + more + min <= room) {
          slots = count;
          single = false;
          return;
        }
      }
      single = true;
    }
    const observer = new ResizeObserver(fit);
    observer.observe(bar);
    observer.observe(ruler);
    fit();
    return () => observer.disconnect();
  });

  $effect(() => {
    if (!open) return;
    if (!hidden.length) {
      open = false;
      return;
    }
    return putAway({ inside: () => [bar], close: () => open = false, control: () => bar });
  });

  function select(id: string) {
    open = false;
    pointed = undefined;
    pickMachine(id);
  }

  function toggle() {
    index = Math.max(0, hidden.indexOf(picked));
    open = !open;
  }

  export function activate() {
    if (key === "more") toggle();
    else select(key);
  }

  export function keyboard(event: KeyboardEvent) {
    if (event.altKey || event.metaKey || event.ctrlKey) return false;
    const k = event.key;
    if (open && hidden.length) {
      if (k === "Enter" || k === " ") select(hidden[index]?.id ?? picked.id);
      else if (k === "Escape" || k === "Tab") open = false;
      else if (k === "ArrowDown" || k === "ArrowUp") {
        index = (index + (k === "ArrowDown" ? 1 : -1) + hidden.length) % hidden.length;
        void tick().then(() => menu?.children[index]?.scrollIntoView({ block: "nearest" }));
      } else if (k === "ArrowRight" || k === "ArrowLeft") open = false;
      else return false;
      return k !== "Tab";
    }
    if (k !== "ArrowLeft" && k !== "ArrowRight") return false;
    pointed = keys[(keys.indexOf(key) + (k === "ArrowRight" ? 1 : -1) + keys.length) % keys.length];
    return true;
  }
</script>

{#snippet badge(n: number)}
  {#if n}<span class="num">{n}</span>{/if}
{/snippet}

<div class={["machines", { folded }]} role="group" aria-label="Machines" data-row="machines" data-testid="machine-chips">
  <div class="bar" bind:this={bar}>
    <div class="measure" aria-hidden="true">
      <div bind:this={ruler}>
        {#each items as item}
          <span class={["chip", { on: item === picked }]}>{item.name}</span>
        {/each}
        {#each items.slice(2) as _, i}
          <span class="chip">+{items.length - i - 2}</span>
        {/each}
        {#each items as _}
          <span class="chip on">Ab…</span>
        {/each}
      </div>
    </div>
    {#if folded}
      <span class="chip on" data-testid="folded-machine"><span class="name">{picked.name}</span>{@render badge(total)}</span>
    {:else}
      {#each visible as item (item.id)}
        <button class={["chip", {
          short: item === visible.at(-1),
          dim: item.status,
          on: picked === item,
          cursor: cursor && key === item.id,
        }]}
          title={item.status ? item.name + " · " + item.status : item.name}
          aria-label={[item.name, item.count || "", item.status].filter(Boolean).join(", ")} aria-pressed={picked === item} tabindex="-1" data-testid="machine-chip"
          onclick={() => select(item.id)}><span class="name">{item.name}</span>{@render badge(item.count)}</button>
      {/each}
      {#if hidden.length}
        <button class={["chip", { on: single, cursor: cursor && key === "more" }]} tabindex="-1"
          aria-haspopup="menu" aria-expanded={open} title={buttonTitle}
          aria-label={single ? buttonTitle + (total ? ", " + total + " elsewhere" : "") : undefined}
          data-testid="machine-more" onclick={toggle}>
          {#if single}<span class="name">{picked.name}</span><svg class="chevron" viewBox="0 0 16 16" aria-hidden="true"><path d="M4 6.25 8 10l4-3.75" /></svg>{:else}+{hidden.length}{/if}{@render badge(total)}
        </button>
        {#if open}
          <div class="choices" bind:this={menu} role="menu" {@attach fromAction(hangMenu)} {@attach fromAction(coversBrowser)} data-testid="machine-overflow-menu">
            {#each hidden as item, i (item.id)}
              <button role="menuitemradio" aria-checked={item === picked} tabindex="-1" class={{ at: i === index, dim: item.status }}
                onpointermove={() => index = i} onclick={() => select(item.id)} title={item.name}>
                <span class="name">{item.name}</span>{@render badge(item.count)}
                {#if item.status}<small>{item.status}</small>{/if}
              </button>
            {/each}
          </div>
        {/if}
      {/if}
    {/if}
  </div>
</div>

<style>
  .machines { flex: none; padding: 6px 10px; font: 11.5px/1.5 var(--chrome); color: var(--ink-2); }
  .folded { width: var(--folded); padding-inline: 5px; }
  .bar, .measure > div { position: relative; display: flex; gap: 4px; }
  .measure { position: absolute; width: 0; height: 0; overflow: hidden; visibility: hidden; }
  .measure > div { width: max-content; }
  button { border: 0; background: none; font: inherit; color: inherit; cursor: pointer; }
  .chip { position: relative; display: inline-flex; align-items: center; flex: none; gap: 2px; height: 23px; padding: 0 7px; border-radius: var(--radius-tag); white-space: nowrap; }
  .chip.short, .chip[aria-haspopup].on, .folded .chip.on { min-width: 0; flex-shrink: 1; }
  .name { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .chevron { flex: none; width: 11px; height: 11px; fill: none; stroke: currentColor; stroke-width: 1.5; stroke-linecap: round; stroke-linejoin: round; }
  .dim, small { color: var(--ink-3); }
  .chip:not(.on):hover, .at { background: var(--surface-2); color: var(--ink); }
  .on.dim { color: var(--ink-3); }
  .on { background: var(--accent-soft); color: var(--accent); font-weight: 600; }
  :global(.nav:focus-within) .cursor { outline: 1px solid var(--accent); }
  .num { flex: none; min-width: 14px; padding: 0 3px; box-sizing: border-box; border-radius: 7px; background: var(--accent); color: var(--surface); font: 600 9.5px/14px var(--chrome); font-variant-numeric: tabular-nums; letter-spacing: 0; text-align: center; }
  .chip .num { position: absolute; top: -5px; right: -4px; }
  .chip:focus-visible { outline: 1px solid var(--accent); }
  .choices { position: fixed; margin: 0; inset: auto; min-width: 176px; max-width: min(320px, 95vw); max-height: 65vh; overflow-y: auto; padding: 4px 0; border-radius: var(--radius); border: 1px solid var(--rule-strong); background: var(--surface); box-shadow: 0 8px 24px rgb(0 0 0 / .2); color: var(--ink-2); font: 12.5px/1.5 var(--chrome); }
  .choices button { width: 100%; padding: 4px 14px; display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; text-align: left; }
  small { width: 100%; font-size: 11.5px; overflow-wrap: anywhere; }
</style>
