<script lang="ts">
  import { ownSheet, placeOf, rememberScroll } from "../place.svelte";
  import {notice,message} from "../notifications.svelte";
  /**
   * The root of the app: the account's projects and sessions, as the
   * desktop's sessions pane lies on the window's ground. Its top bar holds
   * the title and the view menu; under it the search field and a chip for
   * each machine. A row opens its conversation over the list.
   */
  import { draft } from "../newSession.svelte";
  import { outgoing, pendingOutboxes } from "../outbox.svelte";
  import { onMount } from "svelte";
  import Icon from "$lib/components/conversation/Icon.svelte";
  import AccountGlyph from "$lib/components/AccountGlyph.svelte";
  import Chevron from "$lib/components/Chevron.svelte";
  import MachineTag from "$lib/components/MachineTag.svelte";
  import ProjectJob from "../components/ProjectJob.svelte";
  import AwayCard from "../components/AwayCard.svelte";
  import SessionDot from "../components/SessionDot.svelte";
  import SessionFold from "../components/SessionFold.svelte";
  import ProfilePicture from "../components/ProfilePicture.svelte";
  import { accountCopy, profilePicture } from "../settings.svelte";
  import SessionBranch from "../components/SessionBranch.svelte";
  import ViewMenu from "../components/ViewMenu.svelte";
  import { phone, type ListedSession } from "../phone";
  import { searchTyping } from "../platform";
  import { push } from "../route.svelte";
  import {
    display,
    drawn,
    expanded,
    following,
    foldProjects,
    summaryOf,
    machineName,
    putAway,
    showMachine,
    view,
    type ProjectGroup,
  } from "../sessions.svelte";

  const dots = { away: "away", asking: "permission", unread: "unread", working: "live working", recent: "live", stale: "stale" };

  function status(summary: ReturnType<typeof summaryOf>) {
    const away = summary.dot === "away";
    if (summary.waiting) return [
      away && "Away, last known",
      summary.waiting === 1 ? "1 session needs you" : `${summary.waiting} sessions need you`,
      summary.asking && `${summary.asking} asking`,
      summary.unread && `${summary.unread} unread`,
    ].filter(Boolean).join(", ");
    if (summary.dot === "away") return summary.lastActive ? "Away, last known active" : "Away, last known at rest";
    if (summary.working) return `${summary.working} working`;
    if (summary.dot === null) return "At rest, all in Earlier";
    return summary.dot === "recent" ? "At rest, recently active" : "At rest, older activity";
  }

  const page = placeOf();
  ownSheet(page, "menu");
  let now = $state(Date.now());

  onMount(() => {
    const tick = setInterval(() => (now = Date.now()), 30_000);
    return () => clearInterval(tick);
  });

  const list = $derived(display.list(following.list));
  const shown = $derived(list === null ? null : drawn(list, view, now, display, draft.current.creation.jobs));
  const names = $derived(new Map((list?.machines ?? []).map((machine) => [machine.device, machineName(machine)])));

  function open(session: ListedSession) {
    push({ screen: "session", tappedAt: performance.now(), machine: session.machine, token: session.token });
  }

  function tryNow() {
    void phone().tryNow();
  }

  /** The chip's dot: filled while the machine is online, open while it is
      away. */
  function chipDot(state: string): string {
    return state === "online" ? "on" : "away";
  }
</script>

<main {@attach rememberScroll} class="sessions" data-testid="sessions">
  <header class="top">
    <h1>Projects &amp; sessions</h1>
    <button class="ib" aria-label="Settings" data-testid="settings-button" onclick={() => push({ screen: "settings" })}>
      <span class="me">
        <ProfilePicture picture={profilePicture(accountCopy.data?.picture)}>
          {#snippet fallback()}<AccountGlyph name="person" size={20} />{/snippet}
        </ProfilePicture>
      </span>
    </button>
    <button
      class={["ib", { open: page.menu }]}
      aria-label="View"
      aria-expanded={page.menu}
      data-testid="view-button"
      onclick={() => (page.menu = !page.menu)}><Icon name="sort" size={20} /></button
    >
    <button class="add" aria-label="New session" data-testid="new-session-button" onclick={() => {
      if (list) draft.current.open(list, view.machine);
      push({ screen: "new" });
    }}><span><Icon name="plus" size={22} /></span></button>
  </header>
  {#if page.menu}
    <ViewMenu projects={shown ? [...shown.projects, ...shown.inactive] : []} onClose={() => (page.menu = false)} />
  {/if}

  <div class="list">
    {#if outgoing.error}<p class="relay" role="status">{outgoing.error}</p>{/if}
    {#each pendingOutboxes().filter((box) => !list?.sessions.some((session) => session.machine === box.machine && session.token === box.token)) as box}
      <button class="btn waiting" data-testid="outgoing-session" onclick={() => push({ screen: "session", machine: box.machine, token: box.token })}>Waiting messages · {names.get(box.machine) ?? "another machine"}</button>
    {/each}
    <label class="search">
      <Icon name="search" size={17} />
      <input
        type="search"
        placeholder="Go to a session or project"
        aria-label="Search sessions and projects"
        autocomplete="off"
        {...searchTyping()}
        data-testid="sessions-search"
        oninput={() => (view.searchFolds = {})}
        bind:value={view.query}
      />
    </label>

    {#if list !== null && list.machines.length > 0}
      <div class="chips" role="group" aria-label="Machines" data-testid="machine-chips">
        <button class={["chip", { on: view.machine === null }]} aria-pressed={view.machine === null} onclick={() => showMachine(null)}
          >All machines</button
        >
        {#each list.machines as machine (machine.device)}
          <button
            class={["chip", { on: view.machine === machine.device }]}
            aria-pressed={view.machine === machine.device}
            data-testid="machine-chip"
            aria-label={display.unknown(machine.device) ? machineName(machine) : `${machineName(machine)}, ${chipDot(machine.state) === "on" ? "online" : "away"}`}
            data-state={display.unknown(machine.device) ? undefined : machine.state}
            onclick={() => showMachine(view.machine === machine.device ? null : machine.device)}
            >{#if !display.unknown(machine.device)}<i class="cdot {chipDot(machine.state)}"></i>{/if}{machineName(machine)}</button
          >
        {/each}
      </div>
    {/if}

    {#if notice.message}
      <div class="relay banner" data-testid="notice-message" role="status">
        <button class="x" aria-label="Dismiss" onclick={()=>message()}><Icon name="x" size={16} /></button>
        <p>{notice.message}</p>
        {#if notice.retry}<button class="btn" onclick={notice.retry}>Try again</button>{/if}
      </div>
    {/if}
    <!-- The Needs you heading says it where it stands. -->
    {#if view.group !== "needs" || !shown?.needs.length}
      <div class="viewlabel" data-testid="view-label">{view.group === "needs" ? "Needs you first" : "By project"}</div>
    {/if}

    {#if shown !== null}
      {#if shown.relay !== null}
        <div class="relay" data-testid="relay-line">
          <p>{shown.relay.text}</p>
          {#if shown.relay.tryNow}<button class="btn" onclick={tryNow}>Try now</button>{/if}
        </div>
      {/if}

      {#if shown.needs.length > 0}
        <section data-testid="needs-you">
          <h2 class="grp"><b>Needs you</b><span class="n">{shown.needs.length}</span></h2>
          {#each shown.needsTrees as node (`${node.session.machine}\n${node.session.token}`)}
            <SessionBranch {node} {now} pinned machine={names.get(node.session.machine)} onOpen={open} />
          {/each}
        </section>
        {#if shown.projects.length > 0}<div class="sep"></div>{/if}
      {/if}

      {#snippet project(group: ProjectGroup)}
        {const jobs = $derived(group.jobs?.filter(({ job }) => job.state !== "ready" || job.text) ?? [])}
        <section class="project" data-testid="project" data-key={group.key}>
          {#if jobs.length || group.trees.length || group.earlier.length}
            <h2 class="project-name">
              <button class="grp" data-testid="project-fold" aria-expanded={!group.folded}
                onclick={() => foldProjects([group], !group.folded)}>
                <Chevron open={!group.folded} size={14} />
                <b>{group.name}</b>{#if group.machine}<MachineTag name={machineName(group.machine)} testid="project-machine" />{/if}
                {#if group.folded}
                  {const summary = $derived(summaryOf(group, now))}
                  <span class="sum" role="img" aria-label={status(summary)} data-testid="project-summary">
                    <SessionDot dot={summary.dot === null ? "" : dots[summary.dot]} testid="project-dot" />
                    {#if summary.waiting}{summary.waiting}{/if}
                  </span>
                {/if}
              </button>
            </h2>
          {:else}
            <h2 class="grp">
              <b>{group.name}</b>
              {#if group.jobs && group.machine}<MachineTag name={machineName(group.machine)} testid="project-machine" />{/if}
            </h2>
          {/if}
          {#if !group.folded}
            {#if group.away !== null}
              {const away = $derived(group.away)}
              <AwayCard {away} onTry={tryNow} onClose={() => putAway(away)} />
            {/if}
            {#each jobs as row (row.job.id)}
              {#if group.machine}<ProjectJob {row} host={group.machine} {now} />{/if}
            {/each}
            {#each group.trees as node (`${node.session.machine}\n${node.session.token}`)}
              <SessionBranch {node} {now} dim={group.dim} onOpen={open} />
            {/each}
            {#if group.earlier.length}
              <SessionFold id={group.key} count={group.earlier.length} />
              {#if expanded["earlier:" + group.key]}
                {#each group.earlier as node (node.session.token)}
                  <SessionBranch {node} {now} dim={group.dim} onOpen={open} />
                {/each}
              {/if}
            {/if}
          {/if}
        </section>
      {/snippet}

      {#each shown.projects as group (group.key)}
        {@render project(group)}
      {/each}

      {#if shown.inactive.length > 0}
        <div class="sep"></div>
        <button
          class="fold"
          aria-expanded={view.inactiveOpen}
          data-testid="inactive-fold"
          onclick={() => (view.inactiveOpen = !view.inactiveOpen)}
        >
          <Chevron open={view.inactiveOpen} size={14} /><span>Inactive</span><span class="n">{shown.inactive.length}</span>
        </button>
        {#if view.inactiveOpen}
          {#each shown.inactive as group (group.key)}
            {@render project(group)}
          {/each}
        {/if}
      {/if}

      {#if shown.needs.length === 0 && shown.projects.length === 0 && shown.inactive.length === 0}
        {#if list && !view.query.trim() && display.reaching(list, view.machine)}
          <p class="empty" data-testid="sessions-loading">Loading sessions…</p>
        {:else if shown.relay === null}
          <p class="empty" data-testid="sessions-empty">
            {view.query.trim() !== "" ? "No session or project holds that." : "No sessions yet. Tap + to start one on a computer."}
          </p>
        {/if}
      {/if}
    {/if}
  </div>
</main>

<style>
  .sessions {
    position: relative;
    min-height: 100vh;
    min-height: 100dvh;
    padding: var(--inset-top) var(--inset-right) calc(var(--inset-foot) + 16px) var(--inset-left);
    background: var(--deep);
    color: var(--ink);
  }

  .top {
    display: flex;
    align-items: center;
    gap: 4px;
    min-height: 52px;
    padding: 0 8px 0 18px;
  }

  h1 {
    flex: 1;
    min-width: 0;
    margin: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 17px;
    font-weight: 600;
  }

  @media (max-width: 350px) {
    .top { gap: 0; padding: 0 4px 0 12px; }
    h1 { font-size: 15px; }
  }

  .ib {
    flex: none;
    width: 40px;
    height: 40px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border: 0;
    border-radius: 50%;
    background: none;
    color: var(--ink-2);
  }

  .add {
    display: grid;
    place-items: center;
    flex: none;
    width: 48px;
    height: 48px;
    border: 0;
    background: transparent;
  }

  .add span {
    display: grid;
    place-items: center;
    width: 34px;
    height: 34px;
    border-radius: var(--radius);
    background: var(--accent);
    color: var(--surface);
  }

  .me {
    flex: none;
    display: grid;
    place-items: center;
    width: 30px;
    height: 30px;
  }

  .ib.open {
    background: color-mix(in srgb, var(--ink) 9%, transparent);
    color: var(--ink);
  }

  /* Each takes presses over 48 pixels down, however small it is
     drawn, and what stands around it leaves that room, so no press meant for
     one lands on the next. */
  :is(.ib, .chip, .btn) {
    position: relative;
  }

  :is(.ib, .chip, .x, .btn)::after {
    content: "";
    position: absolute;
    top: 50%;
    left: 50%;
    width: 100%;
    height: 48px;
    translate: -50% -50%;
  }

  /* The banner's corner, whose 48 pixels lie inside the banner. */
  .x::after {
    top: -4px;
    left: auto;
    right: -6px;
    width: 48px;
    translate: none;
  }

  .waiting {
    margin-block: 9px;
  }

  .list {
    padding: 0 8px;
  }

  .search {
    display: flex;
    align-items: center;
    gap: 8px;
    height: 40px;
    margin: 2px 4px 10px;
    padding: 0 12px;
    border-radius: var(--radius);
    background: color-mix(in srgb, var(--surface-2) 70%, var(--surface));
    color: var(--ink-3);
  }

  .search input {
    flex: 1;
    min-width: 0;
    height: 100%;
    border: 0;
    background: none;
    color: var(--ink);
    font: inherit;
    font-size: 15px;
    outline: none;
  }

  .search input::placeholder {
    color: var(--ink-3);
  }

  .chips {
    display: flex;
    gap: 6px;
    overflow-x: auto;
    scrollbar-width: none;
    /* The row clips what reaches past it, so it is as tall as its presses. */
    margin: -9px 4px -3px;
    padding: 9px 0;
  }

  .chips + .viewlabel {
    margin-top: 4px;
  }

  .chip {
    flex: none;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 30px;
    padding: 0 11px;
    border: 0;
    border-radius: 99px;
    box-shadow: inset 0 0 0 1px var(--rule-strong);
    background: none;
    color: var(--ink-2);
    font: inherit;
    font-size: 13.5px;
    white-space: nowrap;
  }

  .chip.on {
    background: var(--accent-soft);
    box-shadow: none;
    color: var(--ink);
    font-weight: 500;
  }

  .cdot {
    width: 7px;
    height: 7px;
    border: 1px solid var(--add);
    border-radius: 50%;
    background: var(--add);
  }

  .cdot.away {
    background: none;
    border-color: var(--ink-3);
  }

  .viewlabel { margin:10px 10px 0; color:var(--ground-quiet); font-size:12px; }

  .grp {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 0;
    padding: 12px 10px 4px;
    font-size: 15px;
    font-weight: 600;
  }

  .project-name { margin: 0; }

  button.grp {
    width: 100%;
    min-height: 48px;
    padding: 6px 10px 0 7px;
    border: 0;
    border-radius: var(--radius);
    background: none;
    color: inherit;
    font: inherit;
    font-size: 15px;
    text-align: left;
  }
  button.grp:active { background: var(--surface-2); }
  button.grp :global(.chevron) { margin-right: 1px; color: var(--ink-2); }
  .sum {
    flex: none;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding-left: 4px;
    font-size: 12.5px;
    font-weight: 400;
  }
  .grp b, .grp :global(.machine-tag) {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .grp b {
    font-weight: 600;
  }

  .grp :global(.machine-tag) {
    max-width: 40%;
    padding: 0 6px;
    font-size: 11.5px;
    font-weight: 400;
    line-height: 1.5;
  }

  .n {
    font-size: 12.5px;
    font-weight: 400;
    color: var(--ground-quiet);
  }

  .sep {
    height: 1px;
    margin: 8px 10px 0;
    background: var(--divider, var(--rule));
  }

  .fold {
    display: flex;
    align-items: center;
    width: 100%;
    min-height: 48px;
    gap: 9px;
    padding: 0 7px;
    border: 0;
    background: none;
    color: var(--ink-2);
    font: inherit;
    font-size: 14.5px;
  }

  .fold .n {
    font-size: 13px;
  }

  .relay {
    display: flex;
    align-items: center;
    gap: 10px;
    margin: 4px 4px 6px;
    padding: 10px 12px;
    border-radius: var(--radius);
    background: color-mix(in srgb, var(--ink) 5%, transparent);
    color: var(--ink-2);
    font-size: 13.5px;
  }

  /* Room for the corner's 48 pixels, so its presses and the button's stay
     apart. */
  .banner {
    position: relative;
    min-height: 48px;
    padding-right: 52px;
  }

  .x {
    position: absolute;
    top: 4px;
    right: 6px;
    width: 28px;
    height: 28px;
    display: grid;
    place-items: center;
    border: 0;
    background: none;
    color: var(--ink-3);
  }

  .relay p {
    flex: 1;
    margin: 0;
  }

  .btn {
    flex: none;
    height: 30px;
    padding: 0 14px;
    border: 0;
    border-radius: var(--radius);
    box-shadow: inset 0 0 0 1px var(--rule-strong);
    background: none;
    color: var(--ink);
    font: inherit;
    font-size: 14px;
    font-weight: 500;
  }

  .empty {
    margin: 24px 14px;
    color: var(--ink-3);
    font-size: 14px;
  }
</style>
