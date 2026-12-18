<script lang="ts">
  /**
   * The Agents tab of the settings. Over the agents, the teams in use, each
   * with who plans, who builds and how many approve, and the model its lead
   * starts on where it names one, ending in a row that makes a new one; a
   * team opens in place of the lists to edit. With no teams in use, the
   * teams Chord ships are offered to add, then a blank one.
   *
   * The agents Chord ships and the user's
   * own stand in one list, each with its first line and a lock where it
   * only reads, ending in a row that makes a new one. Under it, the agents
   * installed for the active project's harnesses, a list for each place
   * they are read from, shown only when there are some.
   *
   * A row opens its agent in place of the lists. A shipped one and one of
   * the user's own open to edit: its title, its description and, folded
   * into one line, what it runs on, kept on Save and left as it was on
   * Cancel. A shipped one the user changed is put back as it ships with
   * Reset to shipped, where one of the user's own has Remove. An installed
   * one opens to read: its description, how it works, what it runs on and
   * where it is kept.
   */
  import { tick, untrack } from "svelte";
  import type { HarnessId, InstalledAgent, OwnAgent } from "$lib/core";
  import AgentFallbacks from "$lib/components/AgentFallbacks.svelte";
  import Icon from "$lib/components/conversation/Icon.svelte";
  import ConfirmStrip from "$lib/components/ConfirmStrip.svelte";
  import UnreadEntries from "$lib/components/UnreadEntries.svelte";
  import TeamEditor from "$lib/components/TeamEditor.svelte";
  import InfoTip from "$lib/components/InfoTip.svelte";
  import type { Team } from "$lib/core";
  import { loadTeams, refuses, saveTeam, teams, teamSummary } from "$lib/teams.svelte";
  import { STARTERS } from "$lib/teamStarters";
  import {
    type Agent,
    type Installed,
    agentByKey,
    agentEfforts,
    agentFacts,
    fallbackProblem,
    agents,
    changeOf,
    initials,
    installedAgents,
    LONGEST_TITLE,
    loadInstalled,
    newAgent,
    ownAgents,
    READS_ONLY_ABOUT,
    removeAgent,
    resetShipped,
    saveAgent,
    SHIPPED,
    shippedAgents,
  } from "$lib/agents.svelte";
  import { isChatsFolder } from "$lib/chats.svelte";
  import { capsOf, harnessLabel, harnessName, installed } from "$lib/harness.svelte";
  import { modelFromKey, modelKey, modelLabel, offeredHarnesses, offeredModels } from "$lib/models";
  import { askCatalog } from "$lib/modelCatalog.svelte";
  import { hostOf } from "$lib/remote.svelte";
  import { effortName } from "$lib/settingChoices";
  import { workspace } from "$lib/workspace.svelte";

  /** The project the tab is about: none with a chat in front, which
      belongs to no project. */
  const project = $derived(isChatsFolder(workspace.active) ? null : workspace.active);

  // The installed agents are read again each time the tab opens, and for
  // each project made active while it is open.
  $effect(() => {
    if (project !== null) void loadInstalled(project);
  });

  // The teams in use are asked of the core each time the tab opens.
  $effect(() => {
    void loadTeams();
  });

  /** What a place installed agents are read from is called: the project's
      own, or the harness that keeps them. */
  function sourceLabel(agent: Installed): string {
    return agent.source === "project" ? "From this project" : `From ${harnessLabel(agent.harness)}`;
  }

  const listed = $derived([...shippedAgents(), ...ownAgents()]);
  /** The installed agents by the place they are read from, in the order
      the core lists them, which is harness by harness. */
  const groups = $derived.by(() => {
    const places = new Map<string, { source: string; label: string; agents: Installed[] }>();
    for (const agent of installedAgents(project)) {
      const source = agent.source ?? "";
      const place = places.get(source) ?? { source, label: sourceLabel(agent), agents: [] };
      place.agents.push(agent);
      places.set(source, place);
    }
    return [...places.values()];
  });

  /** What the tab shows: the lists, one of the user's agents being made
      (`editing` null) or edited, a shipped one edited (`shipped` the title
      it ships under), an installed one to read, or a team made or
      edited. */
  type View =
    | { kind: "list" }
    | { kind: "edit"; editing: string | null; shipped?: string }
    | { kind: "read"; key: string }
    | { kind: "team"; editing: string | null };
  let view = $state<View>({ kind: "list" });
  /** The agent last opened or kept, marked in the list. */
  let last = $state<string | null>(null);
  /** The team last opened or kept, marked in its list. */
  let lastTeam = $state<string | null>(null);

  let draft = $state<OwnAgent>(newAgent());
  let folded = $state(true);
  let problem = $state<string | null>(null);
  /** Remove, or Reset to shipped, asked and not yet confirmed. */
  let removing = $state(false);

  const reading = $derived(view.kind === "read" ? agentByKey(view.key, project) : undefined);
  const editing = $derived(view.kind === "edit" ? view.editing : null);
  const shipped = $derived(view.kind === "edit" ? (view.shipped ?? null) : null);
  const changed = $derived(shipped !== null && changeOf(shipped) !== undefined);
  /** The button in the foot that asks before it acts, if any. */
  const asker = $derived(shipped !== null ? "agent-reset" : "agent-remove");

  let section: HTMLElement;

  /** Shows a view and puts the keyboard in it: the title of a form, Back
      over an agent read, and in the lists the team or agent last opened
      or kept, else New agent. A team's form puts the keyboard in itself. */
  async function show(next: View, focus = true) {
    view = next;
    folded = true;
    problem = null;
    removing = false;
    if (!focus || next.kind === "team") return;
    await tick();
    const marked =
      lastTeam !== null
        ? `[data-testid="team-row"][data-team="${CSS.escape(lastTeam)}"]`
        : last === null
          ? null
          : `[data-testid="agent-row"][data-agent="${CSS.escape(last)}"]`;
    const target =
      next.kind === "edit"
        ? section.querySelector<HTMLElement>('[data-testid="agent-title"]')
        : next.kind === "read"
          ? section.querySelector<HTMLElement>('[data-testid="agent-back"]')
          : ((marked === null ? null : section.querySelector<HTMLElement>(marked)) ??
            section.querySelector<HTMLElement>('[data-testid="agent-new"]'));
    target?.focus();
  }

  /** Back to the lists, as when the tab is picked again; the keyboard
      stays where it is. */
  export function home() {
    void show({ kind: "list" }, false);
  }

  function openTeam(name: string | null) {
    lastTeam = name;
    void show({ kind: "team", editing: name });
  }

  /** Why the starter last added was not kept, while it matters. */
  let starterRefused = $state<string | null>(null);

  /** Whether a starter is being added, so a second press waits on it. */
  let adding = false;

  /** Adds one of the starters as it ships, marked in the list. */
  async function addStarter(starter: Team) {
    if (adding) return;
    adding = true;
    starterRefused = null;
    const said = await saveTeam(JSON.parse(JSON.stringify(starter)) as Team, null).finally(() => (adding = false));
    if (refuses(said)) {
      starterRefused = said.find((problem) => !problem.quiet)?.text ?? null;
      return;
    }
    lastTeam = starter.name;
    await tick();
    section.querySelector<HTMLElement>(`[data-testid="team-row"][data-team="${CSS.escape(starter.name)}"]`)?.focus();
  }

  /** The model a team starts its lead on, where it names one. */
  function leadModel(team: Team): string {
    const first = team.lead?.models?.[0];
    return first === undefined ? "" : modelLabel(first.harness, first.model);
  }

  /** Back from a team to the lists, the team kept marked. */
  function closeTeam(kept: string | null) {
    lastTeam = kept;
    void show({ kind: "list" });
  }

  function open(agent: Agent) {
    lastTeam = null;
    last = agent.key;
    if (agent.kind === "installed") {
      void show({ kind: "read", key: agent.key });
      return;
    }
    if (agent.kind === "shipped") {
      const title = agent.key.slice("chord:".length);
      const as = changeOf(title) ?? SHIPPED.find((one) => one.title === title);
      if (as === undefined) return;
      draft = { shipped: title, ...JSON.parse(JSON.stringify(as)) };
      void show({ kind: "edit", editing: agent.title, shipped: title });
      return;
    }
    const own = agents.own.find((one) => one.shipped === undefined && one.title === agent.title);
    if (own === undefined) return;
    draft = $state.snapshot(own);
    void show({ kind: "edit", editing: own.title });
  }

  /** The form for a new agent, as New agent opens it. */
  export function create() {
    lastTeam = null;
    draft = newAgent();
    void show({ kind: "edit", editing: null });
  }

  function save() {
    const said = saveAgent($state.snapshot(draft), editing);
    if (said !== null) {
      problem = said;
      return;
    }
    last = shipped !== null ? `chord:${shipped}` : `own:${draft.title.trim()}`;
    void show({ kind: "list" });
  }

  function remove() {
    if (shipped !== null) {
      resetShipped(shipped);
      last = `chord:${shipped}`;
    } else if (editing !== null) {
      removeAgent(editing);
      last = null;
    }
    void show({ kind: "list" });
  }

  /** Remove or Reset to shipped asked and not confirmed: the keyboard goes
      back to the button that asked. */
  async function keep() {
    removing = false;
    await tick();
    section.querySelector<HTMLElement>(`[data-testid="${asker}"]`)?.focus();
  }

  // The harnesses whose models the editor offers: those installed that run
  // as a conversation, since an agent applies only there, and that have a
  // model to offer, which one Chord knows no list for has not; and the one
  // the agent names so its model can be shown.
  const harnesses = $derived(
    offeredHarnesses(installed(), draft.model === null ? [] : [draft.model.harness]).filter(
      (id) => id === draft.model?.harness || (capsOf(id).integrated && modelsOf(id).length > 0),
    ),
  );

  // Where a harness that runs as a conversation and lists its models is
  // installed, the models it lists for the active project's account, so
  // the editor offers them before a session of it has run. Opening the
  // editor asks again for a list that could not be read; a list heard
  // meanwhile asks nothing. A harness the core reads no list for is not
  // asked.
  $effect(() => {
    if (view.kind !== "edit" || project === null) return;
    const at = project;
    for (const id of installed()) {
      if (capsOf(id).integrated && capsOf(id).listsModels) untrack(() => void askCatalog(id, at, hostOf(at), true));
    }
  });

  /** A harness's models in the menu: those it offers, then the agent's own
      where the list does not hold it. */
  function modelsOf(harness: HarnessId) {
    const known = offeredModels(harness);
    const held = draft.model;
    if (held === null || held.harness !== harness || known.some((option) => option.model === held.model)) return known;
    return [...known, { agent: harness, model: held.model, label: held.model }];
  }

  const modelValue = $derived(draft.model === null ? "" : modelKey({ agent: draft.model.harness, model: draft.model.model }));

  function pickModel(value: string) {
    const chosen = modelFromKey(value);
    draft.model = chosen === null ? null : { harness: chosen.agent, model: chosen.model };
  }

  /** The efforts the menu offers: those the model takes, then the agent's
      own where they do not hold it. */
  const efforts = $derived.by(() => {
    const known = agentEfforts(draft.model?.harness ?? null, draft.model?.model ?? null);
    return draft.effort === null || known.includes(draft.effort) ? known : [...known, draft.effort];
  });

  /** What an agent runs on, as the line under its description says it. */
  function runsOn(agent: Pick<Agent, "model">): string {
    return agent.model === null ? "the session's model" : modelLabel(agent.model.harness, agent.model.model);
  }

  /** How an installed agent works: its text, less the first line where the
      text starts with it. */
  function workings(agent: Pick<Agent, "firstLine" | "text">): string {
    return agent.text.startsWith(agent.firstLine) ? agent.text.slice(agent.firstLine.length).trim() : agent.text;
  }
</script>

{#snippet facts(agent: Pick<Agent, "model" | "effort" | "readsOnly">)}
  Runs on <b>{runsOn(agent)}</b>{#each agentFacts(agent).slice(1) as fact (fact)}&ensp;·&ensp;{fact}{/each}
{/snippet}

{#snippet row(agent: Agent)}
  <button
    type="button"
    class="arow"
    class:on={agent.key === last}
    onclick={() => open(agent)}
    data-testid="agent-row"
    data-agent={agent.key}
  >
    <span class="av" aria-hidden="true">{initials(agent.title)}</span>
    <span class="txt">
      <b class="t1">{agent.title}</b>
      <span class="t2">{agent.firstLine}</span>
    </span>
    <span class="dfl">
      {#if agent.readsOnly}
        <span class="lock" title={READS_ONLY_ABOUT} data-testid="agent-reads-only"><Icon name="lock" size={13} /></span>
        <span class="hidden">Reads only</span>
      {/if}
    </span>
  </button>
{/snippet}

<section class="agents" data-testid="settings-agents" bind:this={section}>
  {#if view.kind === "list"}
    <h3>
      Teams{#if teams.inUse.length === 0}<InfoTip
          text="A team takes your message through a plan, a build and approvals, so you only answer when one of them needs you."
          size={13}
          testid="team-about"
        />{/if}
    </h3>
    <div class="alist" data-testid="team-list">
      {#each teams.inUse as team (team.name)}
        <button
          type="button"
          class="arow"
          class:on={team.name === lastTeam}
          onclick={() => openTeam(team.name)}
          data-testid="team-row"
          data-team={team.name}
        >
          <span class="av" aria-hidden="true"><Icon name="team" size={14} /></span>
          <span class="txt">
            <b class="t1">{team.name}</b>
            <span class="t2">{teamSummary(team)}</span>
          </span>
          <span class="dfl" data-testid="team-row-model">{leadModel(team)}</span>
        </button>
      {/each}
      {#if teams.inUse.length === 0}
        {#each STARTERS as starter (starter.name)}
          <button
            type="button"
            class="arow new"
            onclick={() => addStarter(starter)}
            aria-label="Add {starter.name}: {teamSummary(starter)}"
            data-testid="team-starter"
            data-team={starter.name}
          >
            <span class="av" aria-hidden="true"><Icon name="plus" size={13} /></span>
            <span class="txt">
              <b class="t1">{starter.name}</b>
              <span class="t2">{teamSummary(starter)}</span>
            </span>
            <span class="use" aria-hidden="true">Add</span>
          </button>
        {/each}
      {/if}
      <button type="button" class="arow dim" onclick={() => openTeam(null)} data-testid="team-new">
        <span class="av" aria-hidden="true"><Icon name="plus" size={13} /></span>
        <span class="txt"><b class="t1">{teams.inUse.length === 0 ? "Blank team" : "New team"}</b></span>
        <span></span>
      </button>
    </div>
    {#if starterRefused !== null}
      <p class="error" role="alert" data-testid="team-starter-refused">{starterRefused}</p>
    {/if}
    <UnreadEntries field="teams" />
    {#if teams.refused !== null}
      <p class="error" role="alert" data-testid="team-refused">{teams.refused}</p>
    {/if}

    <h3>Agents</h3>
    <div class="alist" data-testid="agent-list">
      {#each listed as agent (agent.key)}
        {@render row(agent)}
      {/each}
      <button type="button" class="arow dim" onclick={create} data-testid="agent-new">
        <span class="av" aria-hidden="true"><Icon name="plus" size={13} /></span>
        <span class="txt"><b class="t1">New agent</b></span>
        <span></span>
      </button>
    </div>
    <UnreadEntries field="agents" />
    {#if agents.refused !== null}
      <p class="error" role="alert" data-testid="agent-refused">{agents.refused}</p>
    {/if}

    {#each groups as group (group.source)}
      <h3>{group.label}</h3>
      <div class="alist" data-testid="agent-installed" data-source={group.source}>
        {#each group.agents as agent (agent.key)}
          {@render row(agent)}
        {/each}
      </div>
    {/each}
  {:else if view.kind === "team"}
    <TeamEditor editing={view.editing} {project} onclose={closeTeam} />
  {:else if view.kind === "edit"}
    <div class="editor-layout">
      <aside class="editor-list" aria-label="Agents and teams">
        <h3>Agents</h3>
        {#each listed as agent (agent.key)}
          <button type="button" class:chosen={last === agent.key} onclick={() => open(agent)}><b>{agent.title}</b><small>{agent.firstLine}</small></button>
        {/each}
        <button type="button" onclick={create}>+ New agent</button>
        <h3>Teams</h3>
        {#each teams.inUse as team (team.name)}<button type="button" onclick={() => openTeam(team.name)}>{team.name}</button>{/each}
      </aside>
      <div class="editor-form">
    <div class="pg-h">
      <button type="button" class="back" onclick={() => void show({ kind: "list" })} data-testid="agent-back"
        >Agents /</button
      >
      <h4>{editing ?? "New agent"}</h4>
    </div>

    <label class="f">
      <span class="lab">Title</span>
      <input
        type="text"
        bind:value={draft.title}
        maxlength={LONGEST_TITLE}
        spellcheck="false"
        autocomplete="off"
        data-testid="agent-title"
      />
    </label>
    <label class="f">
      <span class="lab">Description</span>
      <textarea
        bind:value={draft.description}
        rows="5"
        placeholder="Its first line says what it does; the rest, how it works."
        data-testid="agent-description"
      ></textarea>
    </label>

    <button
      type="button"
      class="fold"
      aria-expanded={!folded}
      onclick={() => (folded = !folded)}
      data-testid="agent-fold"
    >
      <span class="chev" class:rot={!folded}><Icon name="chev" size={12} /></span>
      <span>{@render facts(draft)}</span>
    </button>
    {#if !folded}
      <div class="dgrid" data-testid="agent-defaults">
        <label for="agent-model">Model</label>
        <select
          id="agent-model"
          value={modelValue}
          onchange={(event) => pickModel(event.currentTarget.value)}
          data-testid="agent-model"
        >
          <option value="">Session's model</option>
          {#each harnesses as harness (harness)}
            <optgroup label={harnessName(harness)}>
              {#each modelsOf(harness) as option (option.model)}
                <option value={modelKey(option)}>{option.label}</option>
              {/each}
            </optgroup>
          {/each}
        </select>
        <label for="agent-effort">Effort</label>
        <select
          id="agent-effort"
          value={draft.effort ?? ""}
          onchange={(event) => (draft.effort = event.currentTarget.value === "" ? null : event.currentTarget.value)}
          data-testid="agent-effort"
        >
          <option value="">Session's effort</option>
          {#each efforts as effort (effort)}
            <option value={effort}>{effortName(effort)}</option>
          {/each}
        </select>
        <label for="agent-files">Files</label>
        <select
          id="agent-files"
          value={draft.readsOnly ? "reads" : "changes"}
          onchange={(event) => (draft.readsOnly = event.currentTarget.value === "reads")}
          title={draft.readsOnly ? READS_ONLY_ABOUT : "The agent may change files, as the mode allows."}
          data-testid="agent-files"
        >
          <option value="reads">Reads only</option>
          <option value="changes">Changes files</option>
        </select>
      </div>
    {/if}

    <AgentFallbacks bind:draft />

    {#if problem !== null}
      <p class="error" role="alert" data-testid="agent-problem">{problem}</p>
    {/if}

    {#if removing && shipped !== null}
      <ConfirmStrip
        question={`Put "${shipped}" back as Chord ships it?`}
        action="Reset"
        onConfirm={remove}
        onCancel={keep}
        testid="agent-reset-ask"
      />
    {:else if removing && editing !== null}
      <ConfirmStrip
        question={`Remove the agent "${editing}"?`}
        action="Remove"
        onConfirm={remove}
        onCancel={keep}
        testid="agent-remove-ask"
      />
    {:else}
      <div class="foot">
        {#if shipped !== null}
          {#if changed}
            <button type="button" class="btn quiet" onclick={() => (removing = true)} data-testid="agent-reset"
              >Reset to shipped</button
            >
          {/if}
        {:else if editing !== null}
          <button type="button" class="btn danger" onclick={() => (removing = true)} data-testid="agent-remove"
            >Remove</button
          >
        {/if}
        <span class="acts">
          <button type="button" class="btn quiet" onclick={() => void show({ kind: "list" })} data-testid="agent-cancel"
            >Cancel</button
          >
          <button type="button" class="btn pri" onclick={save} disabled={fallbackProblem(draft) !== null} data-testid="agent-save">Save</button>
        </span>
      </div>
    {/if}
      </div>
    </div>
  {:else if reading !== undefined}
    <div class="pg-h">
      <button type="button" class="back" onclick={() => void show({ kind: "list" })} data-testid="agent-back"
        >Agents /</button
      >
      <h4>{reading.title}</h4>
    </div>
    <div class="f">
      <span class="lab">Description</span>
      <div class="ro" data-testid="agent-lead">{reading.firstLine}</div>
    </div>
    {#if workings(reading) !== ""}
      <div class="f">
        <span class="lab">How it works</span>
        <div class="ro" data-testid="agent-text">{workings(reading)}</div>
      </div>
    {/if}
    {#if reading.runsAs !== undefined}
      <p class="runs" data-testid="agent-facts">
        {#each agentFacts(reading) as fact, at (fact)}{#if at > 0}&ensp;·&ensp;{/if}{fact}{/each}
      </p>
      <p class="note" data-testid="agent-runs-as-itself">
        A session started as it runs it with its own tools, servers, agents and model, and is told none of this
        page.
      </p>
    {:else}
      <p class="runs" data-testid="agent-facts">{@render facts(reading)}</p>
    {/if}
    <p class="whence note" data-testid="agent-whence">
      Read from <code>{reading.path}</code>; it is changed where it is kept.
    </p>
  {:else}
    <div class="pg-h">
      <button type="button" class="back" onclick={() => void show({ kind: "list" })} data-testid="agent-back"
        >Agents /</button
      >
    </div>
    <p class="note">This agent is no longer installed.</p>
  {/if}
</section>

<style>
  .editor-layout { display: grid; grid-template-columns: 190px minmax(0, 1fr); gap: 20px; }
  .editor-form .foot { position: sticky; bottom: 0; z-index: 1; background: var(--s-ground); padding-bottom: 8px; }
  .editor-form { display: flex; flex-direction: column; gap: 12px; min-width: 0; }
  .editor-list { max-height: 70vh; overflow-y: auto; padding: 8px; background: var(--surface); border-radius: var(--card-radius); }
  .editor-list h3 { margin: 8px 8px 12px; }
  .editor-list h3:not(:first-child) { margin-top: 24px; }
  .editor-list button { width: 100%; padding: 8px; border: 0; background: transparent; color: var(--ink-2); text-align: left; font: inherit; border-radius: var(--radius); cursor: pointer; }
  .editor-list button.chosen { background: var(--accent-soft); color: var(--accent); }
  .editor-list b { display: block; font-size: 12.5px; font-weight: 500; }
  .editor-list small { display: block; font-size: 11.5px; line-height: 1.4; margin-top: 3px; }
  @media (max-width: 1050px) { .editor-layout { grid-template-columns: minmax(0, 1fr); } .editor-list { display: none; } }

  /* The column the other tabs read on, edge to edge. */
  .agents {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding-bottom: 4px;
  }

  /* A section's name: 22px under the card above it, 6px over its own. */
  h3 {
    display: flex;
    align-items: center;
    min-height: 22px;
    margin: 10px 2px -6px;
    font-family: var(--chrome);
    font-size: var(--heading-size);
    letter-spacing: var(--label-track);
    text-transform: var(--label-case);
    font-weight: var(--heading-weight);
    color: var(--heading-color);
  }

  h3:first-child {
    margin-top: 6px;
  }

  .alist {
    display: flex;
    flex-direction: column;
    background: var(--s-card-fill, var(--clear-surface));
    border: 1px solid var(--s-card-edge, var(--rule));
    border-radius: var(--card-radius);
    box-shadow: var(--s-card-shadow, none);
    overflow: hidden;
  }

  .arow {
    display: grid;
    grid-template-columns: 26px minmax(0, 1fr) auto;
    column-gap: 10px;
    align-items: center;
    width: 100%;
    min-height: 42px;
    padding: 7px 14px;
    border: 0;
    background: none;
    font-family: var(--chrome);
    font-size: var(--s-row-label, 13px);
    text-align: left;
    color: var(--ink);
    cursor: pointer;
  }

  .arow + .arow {
    border-top: 1px solid var(--divider, var(--rule));
  }

  .arow:hover {
    background: color-mix(in srgb, var(--ink) 4%, transparent);
  }

  .arow.on {
    background: var(--accent-soft);
  }

  .arow:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }

  .arow.dim {
    color: var(--ink-2);
  }

  .arow.dim .av,
  .arow.dim .t1 {
    opacity: 0.6;
  }

  .arow.dim:hover .av,
  .arow.dim:hover .t1 {
    opacity: 1;
  }

  .av {
    width: 24px;
    height: 24px;
    border-radius: var(--radius);
    display: grid;
    place-items: center;
    background: var(--surface-2);
    color: var(--ink-2);
    font-size: 10.5px;
    font-weight: 600;
    letter-spacing: 0.02em;
  }

  .arow.on .av {
    background: var(--paint-surface);
    color: var(--accent);
  }

  .txt {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  .t1 {
    font-weight: 600;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .t2 {
    font-size: 12px;
    color: var(--ink-2);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .dfl {
    font-size: 12px;
    color: var(--ink-3);
    white-space: nowrap;
  }

  h3 :global(.info-btn) {
    margin-left: 6px;
  }

  .arow.new .av {
    background: none;
    box-shadow: inset 0 0 0 1px var(--rule-strong, var(--rule));
    color: var(--ink-3);
  }

  .use {
    font-size: 12px;
    color: var(--accent);
    white-space: nowrap;
  }

  .lock {
    display: block;
  }

  .hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }

  .pg-h {
    display: flex;
    align-items: baseline;
    gap: 6px;
    min-width: 0;
  }

  .pg-h h4 {
    margin: 0;
    font-family: var(--chrome);
    font-size: 15px;
    font-weight: 600;
    color: var(--ink);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .back {
    flex: none;
    padding: 0;
    border: 0;
    background: none;
    font-family: var(--chrome);
    font-size: 12.5px;
    color: var(--ink-3);
    cursor: pointer;
  }

  .back:hover {
    color: var(--ink);
  }

  .f {
    display: flex;
    flex-direction: column;
    gap: 5px;
    min-width: 0;
  }

  .lab {
    font-size: 12px;
    color: var(--ink-3);
  }

  input,
  textarea,
  select {
    box-sizing: border-box;
    border: 1px solid var(--field-border);
    border-radius: var(--radius);
    background: var(--surface-2);
    font-family: var(--chrome);
    color: var(--ink);
  }

  input {
    height: 28px;
    padding: 0 9px;
    font-size: var(--field-size);
  }

  textarea {
    min-height: 102px;
    padding: 8px 10px;
    font-size: 12.5px;
    resize: vertical;
  }

  select {
    height: 28px;
    padding: 0 6px 0 8px;
    font-size: 12.5px;
  }

  input:focus-visible,
  textarea:focus-visible,
  select:focus-visible,
  .fold:focus-visible,
  .back:focus-visible,
  .btn:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }

  .ro {
    padding: 8px 10px;
    font-family: var(--chrome);
    border-radius: var(--radius);
    box-shadow: inset 0 0 0 1px var(--divider, var(--rule));
    font-size: 12.5px;
    line-height: 1.6;
    color: var(--ink-2);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  .fold {
    display: flex;
    align-items: center;
    gap: 6px;
    align-self: flex-start;
    padding: 2px 0;
    border: 0;
    background: none;
    font-family: var(--chrome);
    font-size: 12.5px;
    text-align: left;
    color: var(--ink-2);
    cursor: pointer;
  }

  .fold:hover {
    color: var(--ink);
  }

  .chev {
    display: inline-flex;
    color: var(--ink-3);
    transition: transform 0.12s;
  }

  .chev.rot {
    transform: rotate(90deg);
  }

  .fold b,
  .runs b {
    font-weight: 500;
    color: var(--ink);
  }

  .runs {
    margin: 0;
    font-family: var(--chrome);
    font-size: 12.5px;
    color: var(--ink-2);
  }

  .dgrid {
    display: grid;
    grid-template-columns: 64px minmax(0, 220px);
    gap: 8px 10px;
    align-items: center;
    margin: -2px 0 0 18px;
    font-size: 12.5px;
    color: var(--ink-3);
  }

  .foot {
    display: flex;
    align-items: center;
    gap: 8px;
    padding-top: 12px;
    border-top: 1px solid var(--divider, var(--rule));
  }

  /* Under a rule as the form's foot is, but running as one line of text. */
  .whence {
    padding-top: 12px;
    border-top: 1px solid var(--divider, var(--rule));
  }

  .foot .acts {
    display: flex;
    gap: 6px;
    margin-left: auto;
  }

  .btn {
    display: inline-flex;
    align-items: center;
    height: 26px;
    padding: 0 10px;
    border: 0;
    border-radius: var(--radius);
    background: none;
    font-family: var(--chrome);
    font-size: var(--btn-size);
    font-weight: var(--btn-weight);
    letter-spacing: var(--label-track-tight);
    text-transform: var(--label-case);
    white-space: nowrap;
    cursor: pointer;
  }

  .btn.pri {
    background: var(--accent);
    color: var(--surface);
  }

  .btn.quiet {
    padding: 0 8px;
    color: var(--ink-2);
  }

  .btn.quiet:hover {
    color: var(--ink);
  }

  .btn.danger {
    padding: 0 6px;
    color: var(--del);
  }

  .note {
    margin: 0;
    font-size: 12.5px;
    line-height: 1.5;
    color: var(--ink-3);
  }

  .note code {
    font-family: var(--mono);
    font-size: 11.5px;
    overflow-wrap: anywhere;
  }

  .error {
    margin: 0;
    font-size: 12px;
    line-height: 1.5;
    color: var(--del);
  }
</style>
