<script lang="ts">
  /**
   * The list's view menu, the desktop pane's sort button: group by project
   * with Needs you on top or by project only, and order by last used or by
   * name. A choice is taken at once and the menu goes away; a press outside
   * it puts it away too, and so does an iPhone's swipe back.
   */
  import { onMount } from "svelte";
  import Icon from "$lib/components/conversation/Icon.svelte";
  import { offers } from "../platform";
  import { covered } from "../route.svelte";
  import { foldProjects, type ProjectGroup, setGroup, setOrder, view, type Grouping, type Ordering } from "../sessions.svelte";

  let { onClose, projects }: { projects: ProjectGroup[]; onClose: () => void } = $props();

  onMount(() => (offers().backClosesView ? covered(() => onClose()) : undefined));

  const groups: { id: Grouping; label: string }[] = [
    { id: "needs", label: "By project, Needs you on top" },
    { id: "project", label: "By project" },
  ];
  const orders: { id: Ordering; label: string }[] = [
    { id: "used", label: "Last used" },
    { id: "name", label: "Name" },
  ];
</script>

<button class="shade" aria-label="Close the view menu" data-testid="view-shade" onclick={onClose}></button>
<div class="menu" role="menu" data-testid="view-menu">
  <div class="mh">Group</div>
  {#each groups as group (group.id)}
    <button
      role="menuitemradio"
      aria-checked={view.group === group.id}
      data-testid="view-group-{group.id}"
      onclick={() => {
        setGroup(group.id);
        onClose();
      }}
      >{group.label}{#if view.group === group.id}<span class="tick"><Icon name="check" size={16} /></span>{/if}</button
    >
  {/each}
  <hr />
  <div class="mh">Order</div>
  {#each orders as order (order.id)}
    <button
      role="menuitemradio"
      aria-checked={view.order === order.id}
      data-testid="view-order-{order.id}"
      onclick={() => {
        setOrder(order.id);
        onClose();
      }}
      >{order.label}{#if view.order === order.id}<span class="tick"><Icon name="check" size={16} /></span>{/if}</button
    >
  {/each}
  <hr />
  {#each [true, false] as folded}
    <button role="menuitem" data-testid={folded ? "collapse-all" : "open-all"}
      onclick={() => {
        foldProjects(projects, folded);
        onClose();
      }}>{folded ? "Collapse all" : "Open all"}</button>
  {/each}
</div>

<style>
  .shade {
    position: fixed;
    inset: 0;
    z-index: 3;
    border: 0;
    background: none;
  }

  .menu {
    position: absolute;
    top: calc(var(--inset-top) + 52px);
    right: calc(var(--inset-right) + 12px);
    z-index: 4;
    min-width: min(250px, 90vw);
    max-width: 94vw;
    max-height: calc(100dvh - var(--inset-top) - var(--inset-foot) - 60px);
    overflow: auto;
    padding: 5px;
    border-radius: 10px;
    background: var(--surface);
    box-shadow:
      0 0 0 1px var(--rule),
      0 18px 40px -14px rgb(0 0 0 / 0.5);
  }

  .mh {
    padding: 8px 12px 3px;
    font-size: 12.5px;
    color: var(--ink-3);
  }

  .menu button {
    min-height: 48px;
    display: flex;
    align-items: center;
    gap: 12px;
    width: 100%;
    padding: 10px 12px;
    border: 0;
    border-radius: 7px;
    background: none;
    color: var(--ink);
    font: inherit;
    font-size: 15px;
    text-align: left;
  }

  .menu button:active {
    background: color-mix(in srgb, var(--ink) 8%, transparent);
  }

  .tick {
    display: inline-flex;
    margin-left: auto;
    color: var(--accent);
  }

  hr {
    height: 1px;
    margin: 4px 6px;
    border: 0;
    background: var(--rule);
  }
</style>
