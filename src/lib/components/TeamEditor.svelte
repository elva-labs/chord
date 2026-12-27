<script lang="ts">
  /**
   * One team on the Agents tab, made or edited on one screen: its name,
   * then its flow top to bottom, Lead, Plan, Build and Hand over, then the
   * agents it can also call.
   *
   * Lead picks the agent the lead runs as, or none for a plain session,
   * and its starting model. Plan and Build each pick the lead or one
   * agent, with that agent's model; an agent picked becomes one of the
   * team's. Build offers the agents that only read, but they cannot be
   * picked. Each approval stands under the step whose result it approves,
   * the plan under Plan and the change under Build, and is added there; an
   * approval's ⋯ holds the paths it waits on and Remove approval. Picking
   * who approves puts the agent on the team. Review rounds, under the
   * flow, sets how many times an approval asks for changes before it waits
   * for the user; each approval shows its rounds beside who approves,
   * muted while it follows the team's, and may set its own. The team's
   * agents with no step are under Can also call, with Add at their end.
   *
   * A team kept before has Remove team in the ⋯ by its name. Save, or
   * Enter in the name, keeps the team once the core finds nothing that
   * keeps it from being saved. What the core finds about who plans or who
   * builds shows under that step at once; the rest of what keeps the team
   * from being saved is listed from the first Save on, most important
   * first, and its other hints all along. Cancel, Back and Escape leave
   * the team as it was, asking first when anything was changed.
   */
  import { onMount, tick } from "svelte";
  import type { GateWhen, HarnessId, Team, TeamModel, TeamProblem } from "$lib/core";
  import type { Choice } from "$lib/settingChoices";
  import Icon from "$lib/components/conversation/Icon.svelte";
  import ChoiceMenu from "$lib/components/ChoiceMenu.svelte";
  import ConfirmStrip from "$lib/components/ConfirmStrip.svelte";
  import InfoTip from "$lib/components/InfoTip.svelte";
  import { type Agent, allAgents, initials } from "$lib/agents.svelte";
  import { harnessName, installed } from "$lib/harness.svelte";
  import { modelFromKey, modelKey, modelLabel, offeredHarnesses, offeredModels } from "$lib/models";
  import { sessions } from "$lib/sessions.svelte";
  import { workspace } from "$lib/workspace.svelte";
  import { isRemote } from "$lib/remote.svelte";
  import {
    checkTeam,
    gateRounds,
    globsOf,
    hasMember,
    MOST_ROUNDS,
    newGate,
    newTeam,
    refuses,
    removeTeam,
    ROUNDS,
    roundsFromWorkflow,
    roundsIn,
    roundsText,
    saveTeam,
    teamByName,
    teamRounds,
  } from "$lib/teams.svelte";

  interface Props {
    /** The team edited, by name, or null for a new one. */
    editing: string | null;
    /** The project whose installed agents are offered too. */
    project: string | null;
    /** Back to the lists, with the team kept or removed: its name, or
        null where none was kept. */
    onclose: (kept: string | null) => void;
  }

  let { editing, project, onclose }: Props = $props();

  const clone = <T,>(value: T): T => JSON.parse(JSON.stringify(value)) as T;
  const same = (a: string, b: string) => a.trim().toLowerCase() === b.trim().toLowerCase();

  // svelte-ignore state_referenced_locally
  let draft = $state<Team>(clone((editing === null ? undefined : teamByName(editing)) ?? newTeam()));
  const begun = JSON.stringify(draft);
  const changed = $derived(JSON.stringify(draft) !== begun);
  let removing = $state(false);
  let discarding = $state(false);

  /** What the core last found with the draft. What it says about a step
      shows under that step all along; its other hints too, and the rest
      of what keeps the draft from being saved once Save was tried. */
  let found = $state<TeamProblem[]>([]);
  let tried = $state(false);
  let saving = false;
  let asked = 0;
  const refusals = $derived(tried ? found.filter((problem) => !problem.quiet && problem.step === undefined) : []);
  const hints = $derived(found.filter((problem) => problem.quiet && problem.step === undefined));
  const aboutStep = (step: "plan" | "build") => found.filter((problem) => problem.step === step);

  /** Where the open projects are on this machine, which a gate's paths
      are matched against. */
  const folders = (): string[] => workspace.open.map((open) => open.path).filter((path) => !isRemote(path));

  // The core is asked again a moment after the draft last changed.
  $effect(() => {
    const now = JSON.stringify(draft);
    const mine = ++asked;
    const timer = setTimeout(() => {
      void checkTeam(JSON.parse(now) as Team, editing, folders()).then((said) => {
        if (mine === asked) found = said;
      });
    }, 250);
    return () => clearTimeout(timer);
  });

  /** How many sessions in the window lead the team: each has a run that
      lasts until its session is closed for good, asleep or not. */
  const leading = $derived(
    editing === null ? 0 : sessions.all.filter((session) => session.team !== undefined && session.team !== null && same(session.team, editing)).length,
  );

  /** A step that has a picker: the lead's agent, who plans, who builds. */
  type Step = "lead" | "plan" | "build";

  /** The menu open: an agent added to those it can also call, the team's
      ⋯, a step's agent or model, who approves (an approval or a new one
      of the plan or the change), an approval's ⋯, or the rounds of the
      team or of an approval. */
  type Menu =
    | { kind: "member" }
    | { kind: "team" }
    | { kind: "step"; step: Step }
    | { kind: "model"; step: Step }
    | { kind: "who"; gate: number | GateWhen }
    | { kind: "more"; gate: number }
    | { kind: "rounds"; gate: number | "team" };
  let menu = $state<Menu | null>(null);
  /** What the ⋯ of an approval holds typed in its paths field. */
  let globText = $state("");

  let page: HTMLElement;

  const agents = $derived(allAgents(project));
  const agentOf = (title: string): Agent | undefined => agents.find((agent) => same(agent.title, title));

  onMount(() => {
    page.querySelector<HTMLElement>('[data-testid="team-name"]')?.focus();
  });

  /** Puts the keyboard on the element `selector` finds. */
  async function focusOn(selector: string) {
    await tick();
    page.querySelector<HTMLElement>(selector)?.focus();
  }

  const byTestid = (testid: string) => `[data-testid="${testid}"]`;
  const ofGate = (testid: string, gate: number) => `[data-testid="${testid}"][data-gate="${gate}"]`;

  function open(next: Menu) {
    if (next.kind === "more") {
      const touches = draft.gates[next.gate].touches;
      globText = touches?.join(", ") ?? "";
      menu = next;
      void focusOn(byTestid("team-gate-touches"));
      return;
    }
    menu = next;
  }

  /** Puts a menu away, the keyboard back on what opened it unless it
      went elsewhere. */
  function close(how: "escape" | "tab" | "away" = "escape") {
    const was = menu;
    menu = null;
    if (was === null || how === "away") return;
    if (was.kind === "member") void focusOn(byTestid("team-member-add"));
    else if (was.kind === "team") void focusOn(byTestid("team-more"));
    else if (was.kind === "step") void focusOn(byTestid(`team-${was.step}`));
    else if (was.kind === "model") void focusOn(byTestid(`team-${was.step}-model`));
    else if (was.kind === "who")
      void focusOn(
        typeof was.gate === "number" ? ofGate("team-gate-who", was.gate) : `[data-testid="team-gate-add"][data-when="${was.gate}"]`,
      );
    else if (was.kind === "rounds")
      void focusOn(was.gate === "team" ? byTestid("team-rounds") : ofGate("team-gate-rounds", was.gate));
    else void focusOn(ofGate("team-gate-more", was.gate));
  }

  function addMember(title: string) {
    if (!hasMember(draft, title)) draft.members.push({ agent: title });
  }

  /** Whether an agent of the team plans, builds or approves. */
  function hasStep(title: string): boolean {
    return (
      (draft.plan !== undefined && same(draft.plan, title)) ||
      (draft.build !== undefined && same(draft.build, title)) ||
      draft.gates.some((gate) => same(gate.who, title))
    );
  }

  /** The team's agents with no step, which the lead may call for other
      work. */
  const callable = $derived(draft.members.filter((member) => !hasStep(member.agent)));

  function pickMember(title: string) {
    addMember(title);
    close();
  }

  function dropMember(title: string) {
    const at = draft.members.findIndex((member) => same(member.agent, title));
    if (at === -1) return;
    draft.members.splice(at, 1);
    const left = callable;
    void focusOn(
      left.length === 0
        ? byTestid("team-member-add")
        : `[data-testid="team-member"][data-agent="${CSS.escape(left[Math.min(at, left.length - 1)].agent)}"] [data-testid="team-member-remove"]`,
    );
  }

  /** The models a step's agent runs on: the lead's, or the member's
      that plans or builds; none for a step the lead does. */
  function modelsOf(step: Step): TeamModel[] | undefined {
    if (step === "lead") return draft.lead?.models ?? [];
    const title = draft[step];
    if (title === undefined) return undefined;
    return draft.members.find((member) => same(member.agent, title))?.models ?? [];
  }

  /** A step's models as its picker names them: the first, and how many
      more follow it. */
  function modelName(models: TeamModel[]): string {
    if (models.length === 0) return "Any model";
    const first = modelLabel(models[0].harness as HarnessId, models[0].model);
    return models.length === 1 ? first : `${first} +${models.length - 1}`;
  }

  /** The lead as Plan and Build offer it: its agent, else its model. */
  const leadAbout = $derived.by(() => {
    const agent = draft.lead?.agent?.trim();
    const models = draft.lead?.models ?? [];
    if (agent) return models.length === 0 ? `As ${agent}` : `As ${agent}, ${modelName(models)}`;
    return models.length === 0 ? null : modelName(models);
  });

  function pickStep(value: string) {
    if (menu?.kind !== "step") return;
    const step = menu.step;
    if (step === "lead") {
      if (value === "") {
        if (draft.lead !== undefined) {
          delete draft.lead.agent;
          if (Object.keys(draft.lead).length === 0) delete draft.lead;
        }
      } else draft.lead = { ...draft.lead, agent: value };
    } else if (value === "") delete draft[step];
    else {
      addMember(value);
      draft[step] = value;
    }
    close();
  }

  function pickModel(value: string) {
    if (menu?.kind !== "model") return;
    const step = menu.step;
    const chosen = modelFromKey(value);
    const first = (modelsOf(step) ?? [])[0];
    // The ticked model keeps the whole list: only another one replaces it.
    const kept =
      chosen === null ? first === undefined : first !== undefined && first.harness === chosen.agent && first.model === chosen.model;
    if (kept) {
      close();
      return;
    }
    const models = chosen === null ? undefined : [{ harness: chosen.agent, model: chosen.model }];
    if (step === "lead") {
      const { models: _, ...rest } = draft.lead ?? {};
      const lead = models === undefined ? rest : { ...rest, models };
      if (Object.keys(lead).length === 0) delete draft.lead;
      else draft.lead = lead;
    } else {
      const title = draft[step];
      const member = title === undefined ? undefined : draft.members.find((one) => same(one.agent, title));
      if (member !== undefined) {
        if (models === undefined) delete member.models;
        else member.models = models;
      }
    }
    close();
  }

  function pickWho(title: string) {
    if (menu?.kind !== "who") return;
    addMember(title);
    if (typeof menu.gate !== "number") {
      draft.gates.push(newGate(title, menu.gate));
      const at = draft.gates.length - 1;
      menu = null;
      void focusOn(ofGate("team-gate-who", at));
      return;
    }
    draft.gates[menu.gate].who = title;
    close();
  }

  /** Keeps the paths typed for the approval the ⋯ is open on; none waits
      on every change. The core says what is wrong with one. */
  function keepGlobs() {
    if (menu?.kind !== "more") return;
    const globs = globsOf(globText);
    const gate = draft.gates[menu.gate];
    if (globs.length === 0) delete gate.touches;
    else gate.touches = globs;
    close();
  }

  /** Sets the team's rounds, the default unset, or an approval's, unset
      to follow the team's. */
  function pickRounds(value: string) {
    if (menu?.kind !== "rounds") return;
    const rounds = value === "" ? null : Number(value);
    if (menu.gate === "team") {
      if (rounds === null || rounds === ROUNDS) delete draft.rounds;
      else draft.rounds = rounds;
    } else {
      const gate = draft.gates[menu.gate];
      if (rounds === null) delete gate.rounds;
      else gate.rounds = rounds;
    }
    close();
  }

  /** What a rounds menu offers: for an approval, the team's first; then
      one to ten. */
  const roundChoices = $derived.by<Choice[]>(() => {
    if (menu?.kind !== "rounds") return [];
    const gate = menu.gate === "team" ? null : draft.gates[menu.gate];
    const current = gate === null ? teamRounds(draft) : roundsIn(gate?.rounds);
    const listed: Choice[] = Array.from({ length: MOST_ROUNDS }, (_, at) => ({
      value: String(at + 1),
      name: roundsText(at + 1),
      about: null,
      on: current === at + 1,
    }));
    if (gate === null) return listed;
    listed[0] = { ...listed[0], rule: true };
    return [{ value: "", name: `As the team: ${roundsText(teamRounds(draft))}`, about: null, on: current === null }, ...listed];
  });

  /** Where the team's rounds came from while the team is still made from
      a workflow. */
  const fromWorkflow = $derived(roundsFromWorkflow(draft));

  function removeGate() {
    if (menu?.kind !== "more") return;
    const { when } = draft.gates[menu.gate];
    draft.gates.splice(menu.gate, 1);
    menu = null;
    void focusOn(`[data-testid="team-gate-add"][data-when="${when}"]`);
  }

  async function save() {
    if (saving) return;
    saving = true;
    tried = true;
    asked++;
    const said = await saveTeam($state.snapshot(draft) as Team, editing, folders());
    saving = false;
    found = said;
    if (!refuses(said)) onclose(draft.name.trim());
  }

  /** Back to the lists, asking first when anything was changed. */
  function leave() {
    if (changed) discarding = true;
    else onclose(editing);
  }

  async function keepEditing() {
    discarding = false;
    await focusOn(byTestid("team-cancel"));
  }

  /** Escape that nothing in the editor took puts away an open menu, and
      with none open is Back. */
  function keys(e: KeyboardEvent) {
    if (e.key !== "Escape" || e.defaultPrevented) return;
    e.preventDefault();
    e.stopPropagation();
    if (menu !== null) close();
    else leave();
  }

  function remove() {
    if (editing !== null) removeTeam(editing);
    onclose(null);
  }

  async function keepTeam() {
    removing = false;
    await focusOn(byTestid("team-more"));
  }

  /** An agent as a menu offers it, with a lock where it only reads. */
  const asChoice = (agent: Agent, current: string | undefined): Choice => ({
    value: agent.title,
    name: agent.title,
    about: agent.firstLine || null,
    lock: agent.readsOnly,
    on: current !== undefined && same(agent.title, current),
  });

  /** The agents not on the team, for Add. */
  const addable = $derived<Choice[]>(
    agents
      .filter((agent) => !hasMember(draft, agent.title))
      .map((agent) => ({ ...asChoice(agent, undefined), on: undefined })),
  );

  /** Who may approve: every agent, those that only read first. */
  const approvers = $derived.by<Choice[]>(() => {
    const current = menu?.kind === "who" && typeof menu.gate === "number" ? draft.gates[menu.gate]?.who : undefined;
    const sorted = [...agents.filter((agent) => agent.readsOnly), ...agents.filter((agent) => !agent.readsOnly)];
    const listed = sorted.map((agent) => asChoice(agent, current));
    // A member no agent stands for any more is still shown where it approves.
    if (current !== undefined && !listed.some((choice) => choice.on))
      listed.unshift({ value: current, name: current, about: null, lock: false, on: true });
    return listed;
  });

  /** What a step's menu offers: for the lead, no agent or any agent; for
      Plan and Build, the lead or an agent, Build with those that only
      read last and not to be picked. The agent the step names is shown
      even where no agent stands for it any more. */
  const stepChoices = $derived.by<Choice[]>(() => {
    if (menu?.kind !== "step") return [];
    const step = menu.step;
    const current = step === "lead" ? draft.lead?.agent?.trim() || undefined : draft[step];
    const first: Choice =
      step === "lead"
        ? { value: "", name: "No agent", about: "A plain session", on: current === undefined }
        : { value: "", name: "The lead", about: null, end: leadAbout ?? undefined, on: current === undefined };
    const sorted =
      step === "build"
        ? [...agents.filter((agent) => !agent.readsOnly), ...agents.filter((agent) => agent.readsOnly)]
        : agents;
    const listed = sorted.map((agent) => {
      const choice = { ...asChoice(agent, current), about: null };
      return step === "build" && agent.readsOnly ? { ...choice, end: "reads only", off: true } : choice;
    });
    if (current !== undefined && !listed.some((choice) => choice.on))
      listed.unshift({ value: current, name: current, about: null, on: true });
    if (listed.length > 0) listed[0] = { ...listed[0], rule: true };
    return [first, ...listed];
  });

  /** What a step's model menu offers: any model, then the models of each
      harness on the machine, and the ones the step names where those do
      not hold them. */
  const modelChoices = $derived.by<Choice[]>(() => {
    if (menu?.kind !== "model") return [];
    const step = menu.step;
    const held = modelsOf(step) ?? [];
    const first = held[0];
    const choices: Choice[] = [
      {
        value: "",
        name: "Any model",
        about: step === "lead" ? "The one picked when the session starts" : "Its agent's model, or the lead's",
        on: first === undefined,
      },
    ];
    const harnesses = offeredHarnesses(
      installed(),
      held.map((model) => model.harness as HarnessId),
    ).filter((id) => offeredModels(id).length > 0 || held.some((model) => model.harness === id));
    for (const harness of harnesses) {
      const known = offeredModels(harness);
      const kept = held
        .filter((model) => model.harness === harness && !known.some((option) => option.model === model.model))
        .map((model) => ({ agent: harness, model: model.model, label: model.model }));
      for (const option of [...known, ...kept])
        choices.push({
          value: modelKey(option),
          name: option.label,
          about: null,
          on: first !== undefined && first.harness === harness && first.model === option.model,
          section: harnessName(harness),
        });
    }
    return choices;
  });

  /** Where a step runs on more than one model, the model menu names them
      all, since picking another replaces the whole list. */
  const modelNote = $derived.by<string | null>(() => {
    if (menu?.kind !== "model") return null;
    const held = modelsOf(menu.step) ?? [];
    if (held.length < 2) return null;
    const names = held.map((model) => modelLabel(model.harness as HarnessId, model.model));
    const rest = names.slice(1);
    const then = rest.length === 1 ? rest[0] : `${rest.slice(0, -1).join(", ")} and ${rest[rest.length - 1]}`;
    const all = held.length === 2 ? "both" : `all ${held.length}`;
    return `Now: ${names[0]}, then ${then}. Picking another replaces ${all}.`;
  });

  /** The ⋯ of an approval is put away when the keyboard leaves it. */
  function leaveMore(e: FocusEvent) {
    const next = e.relatedTarget as Node | null;
    if (next !== null && !(e.currentTarget as HTMLElement).parentElement?.contains(next)) menu = null;
  }

  function moreKeys(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      close();
    }
  }

  /** The approvals of the plan or of the change, each with where it
      stands in the team's list. */
  const gatesOn = (when: GateWhen) =>
    draft.gates.flatMap((gate, at) => (gate.when === when ? [{ gate, at }] : []));

  const STEP_NAME: Record<Step, string> = { lead: "Lead", plan: "Plan", build: "Build" };
</script>

{#snippet stepRow(step: Step, who: string, tip: string | null)}
  {const models = $derived(modelsOf(step))}
  {const said = $derived(step === "lead" ? [] : aboutStep(step))}
  <div class="fr" data-testid="team-step" data-step={step}>
    <span class="nd"><i class="dot"></i></span>
    <span class="k">{STEP_NAME[step]}</span>
    <span class="w">
      <span class="picker">
        <button
          type="button"
          class="pick"
          aria-haspopup="menu"
          aria-expanded={menu?.kind === "step" && menu.step === step}
          aria-label="{STEP_NAME[step]}: {who}"
          aria-describedby={said.length === 0 ? undefined : said.map((_, at) => `team-${step}-said-${at}`).join(" ")}
          onclick={() => open({ kind: "step", step })}
          data-testid="team-{step}"><span class="pt">{who}</span><Icon name="down" size={11} /></button
        >
        {#if menu?.kind === "step" && menu.step === step}
          <ChoiceMenu
            label={step === "lead" ? "The lead's agent" : step === "plan" ? "Who plans" : "Who builds"}
            heading={step === "lead" ? "The lead's agent" : step === "plan" ? "Who plans" : "Who builds"}
            choices={stepChoices}
            below
            filter
            most={10}
            onpick={pickStep}
            onclose={close}
            testid="team-step-menu"
            optionTestid="team-step-option"
          />
        {/if}
      </span>
      {#if models !== undefined}
        <span class="picker">
          <button
            type="button"
            class="pick m"
            aria-haspopup="menu"
            aria-expanded={menu?.kind === "model" && menu.step === step}
            aria-label="{STEP_NAME[step]}'s model: {modelName(models)}"
            onclick={() => open({ kind: "model", step })}
            data-testid="team-{step}-model"><span class="pt">{modelName(models)}</span><Icon name="down" size={11} /></button
          >
          {#if menu?.kind === "model" && menu.step === step}
            <ChoiceMenu
              label="Model"
              choices={modelChoices}
              note={modelNote}
              below
              onpick={pickModel}
              onclose={close}
              testid="team-model-menu"
              optionTestid="team-model-option"
            />
          {/if}
        </span>
      {/if}
    </span>
    <span class="e">{#if tip !== null}<InfoTip text={tip} label="About {STEP_NAME[step]}" size={13} />{/if}</span>
  </div>
  {#if step !== "lead"}
    {#each said as problem, at (at)}
      <div class="fr msg">
        <span class="nd"></span><span class="k"></span>
        <p
          id="team-{step}-said-{at}"
          class={problem.quiet ? "hint" : "error"}
          role={problem.quiet ? undefined : "alert"}
          data-testid={problem.quiet ? "team-hint" : "team-problem"}
          data-step={step}
        >
          {problem.text}
        </p>
      </div>
    {/each}
  {/if}
{/snippet}

{#snippet approvals(when: GateWhen)}
  {#each gatesOn(when) as { gate, at } (at)}
    <div class="fr gt" data-testid="team-gate" data-when={when}>
      <span class="nd"><Icon name="shield" size={13} /></span>
      <span class="k">Approves</span>
      <span class="w">
        <span class="picker">
          <button
            type="button"
            class="pick"
            aria-haspopup="menu"
            aria-expanded={menu?.kind === "who" && menu.gate === at}
            aria-label="Approves the {when === 'plan' ? 'plan' : 'change'}: {gate.who}"
            onclick={() => open({ kind: "who", gate: at })}
            data-testid="team-gate-who"
            data-gate={at}><span class="pt">{gate.who}</span><Icon name="down" size={11} /></button
          >
          {#if menu?.kind === "who" && menu.gate === at}
            <ChoiceMenu
              label="Who approves"
              heading="Who approves"
              choices={approvers}
              below
              filter
              most={8}
              onpick={pickWho}
              onclose={close}
              testid="team-who-menu"
              optionTestid="team-who-option"
            />
          {/if}
        </span>
        <span class="picker">
          <button
            type="button"
            class="pick"
            class:m={roundsIn(gate.rounds) === null}
            aria-haspopup="menu"
            aria-expanded={menu?.kind === "rounds" && menu.gate === at}
            aria-label="Rounds of {gate.who}'s approval of the {when === 'plan' ? 'plan' : 'change'}: {roundsText(gateRounds(draft, gate))}{roundsIn(gate.rounds) === null ? ', as the team' : ''}"
            onclick={() => open({ kind: "rounds", gate: at })}
            data-testid="team-gate-rounds"
            data-gate={at}
            data-own={roundsIn(gate.rounds) !== null}><span class="pt">{roundsText(gateRounds(draft, gate))}</span><Icon name="down" size={11} /></button
          >
          {#if menu?.kind === "rounds" && menu.gate === at}
            <ChoiceMenu
              label="{gate.who}'s rounds"
              heading="{gate.who}'s rounds"
              choices={roundChoices}
              below
              onpick={pickRounds}
              onclose={close}
              testid="team-rounds-menu"
              optionTestid="team-rounds-option"
            />
          {/if}
        </span>
        {#if gate.touches !== undefined}
          <span class="cond" data-testid="team-gate-cond"
            >only {#each gate.touches as glob, i (i)}{#if i > 0}{i === gate.touches.length - 1 ? " or " : ", "}{/if}<code
                >{glob}</code
              >{/each}</span
          >
        {/if}
      </span>
      <span class="e">
        <span class="picker">
          <button
            type="button"
            class="more"
            aria-label="More for {gate.who}'s approval of the {when === 'plan' ? 'plan' : 'change'}"
            aria-haspopup="dialog"
            aria-expanded={menu?.kind === "more" && menu.gate === at}
            onclick={() => (menu?.kind === "more" && menu.gate === at ? close() : open({ kind: "more", gate: at }))}
            data-testid="team-gate-more"
            data-gate={at}><Icon name="dots" size={13} /></button
          >
          {#if menu?.kind === "more" && menu.gate === at}
            <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
            <div
              class="fmenu"
              role="dialog"
              aria-label="More for {gate.who}'s approval of the {when === 'plan' ? 'plan' : 'change'}"
              tabindex="-1"
              onfocusout={leaveMore}
              onkeydown={moreKeys}
              data-testid="team-gate-menu"
            >
              <label class="gl">
                <span class="gl-l">Only when it touches</span>
                <input
                  type="text"
                  class="glob"
                  bind:value={globText}
                  placeholder="infra/**"
                  spellcheck="false"
                  autocomplete="off"
                  onkeydown={(e) => {
                    if (e.key === "Enter") {
                      e.preventDefault();
                      keepGlobs();
                    }
                  }}
                  data-testid="team-gate-touches"
                />
              </label>
              <div class="gl-a">
                <button type="button" class="btn pri" onclick={keepGlobs} data-testid="team-gate-touches-done">Done</button>
              </div>
              <div class="sep"></div>
              <button type="button" class="rm" onclick={removeGate} data-testid="team-gate-remove">Remove approval</button>
            </div>
          {/if}
        </span>
      </span>
    </div>
  {/each}
  <div class="fr add">
    <span class="nd"></span><span class="k"></span>
    <span class="w">
      <span class="picker">
        <button
          type="button"
          class="addg"
          aria-haspopup="menu"
          aria-expanded={menu?.kind === "who" && menu.gate === when}
          onclick={() => open({ kind: "who", gate: when })}
          data-testid="team-gate-add"
          data-when={when}><Icon name="plus" size={12} />Approval of the {when === "plan" ? "plan" : "change"}</button
        >
        {#if menu?.kind === "who" && menu.gate === when}
          <ChoiceMenu
            label="Who approves"
            heading="Who approves"
            choices={approvers}
            actions
            below
            filter
            most={8}
            onpick={pickWho}
            onclose={close}
            testid="team-who-menu"
            optionTestid="team-who-option"
          />
        {/if}
      </span>
    </span>
    <span class="e"></span>
  </div>
{/snippet}

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="team" bind:this={page} onkeydown={keys} data-testid="team-editor">
  <div class="pg-h">
    <button type="button" class="back" onclick={leave} data-testid="team-back">Agents /</button>
    <h4>{editing ?? "New team"}</h4>
    {#if editing !== null}
      <span class="picker head">
        <button
          type="button"
          class="btn quiet icon"
          aria-label="More for this team"
          aria-haspopup="menu"
          aria-expanded={menu?.kind === "team"}
          onclick={() => open({ kind: "team" })}
          data-testid="team-more"><Icon name="dots" size={14} /></button
        >
        {#if menu?.kind === "team"}
          <ChoiceMenu
            label="More for this team"
            choices={[{ value: "remove", name: "Remove team", about: null }]}
            actions
            below
            end
            onpick={() => {
              menu = null;
              removing = true;
            }}
            onclose={close}
            testid="team-more-menu"
            optionTestid="team-more-option"
          />
        {/if}
      </span>
    {/if}
  </div>

  <label class="f">
    <span class="lab">Name</span>
    <input
      type="text"
      bind:value={draft.name}
      spellcheck="false"
      autocomplete="off"
      onkeydown={(e) => {
        if (e.key === "Enter") {
          e.preventDefault();
          void save();
        }
      }}
      data-testid="team-name"
    />
  </label>

  {#if leading > 0}
    <p class="note" data-testid="team-in-use">
      {leading === 1 ? "A session leads" : `${leading} sessions lead`} this team. Runs in progress keep their
      steps and approvals, and start the agents the team has once you save.
    </p>
  {/if}

  <div class="flc" role="group" aria-label="How the team works" data-testid="team-flow">
    {@render stepRow("lead", draft.lead?.agent?.trim() || "No agent", "The session you start. It runs the team and talks to you.")}
    {@render stepRow("plan", draft.plan ?? "The lead", null)}
    {@render approvals("plan")}
    {@render stepRow("build", draft.build ?? "The lead", "When another agent builds, the lead only reads.")}
    {@render approvals("change")}
    <div class="fr todo">
      <span class="nd"><i class="dot o"></i></span>
      <span class="k">Hand over</span>
      <span class="w">Push, pull request</span>
      <span class="e"></span>
    </div>
  </div>

  <div class="f" data-testid="team-rounds-field">
    <span class="lab"
      ><span id="team-rounds-label">Review rounds</span><InfoTip
        text="How many times an approval may ask for changes before it waits for you. Then you allow another round or waive it. An approval may set its own."
        label="About Review rounds"
        size={13}
      /></span
    >
    <div class="rnd">
      <span class="picker">
        <button
          type="button"
          class="pick"
          aria-haspopup="menu"
          aria-expanded={menu?.kind === "rounds" && menu.gate === "team"}
          aria-labelledby="team-rounds-label team-rounds-value"
          onclick={() => open({ kind: "rounds", gate: "team" })}
          data-testid="team-rounds"><span class="pt" id="team-rounds-value">{roundsText(teamRounds(draft))}</span><Icon
            name="down"
            size={11}
          /></button
        >
        {#if menu?.kind === "rounds" && menu.gate === "team"}
          <ChoiceMenu
            label="Review rounds"
            heading="Review rounds"
            choices={roundChoices}
            below
            onpick={pickRounds}
            onclose={close}
            testid="team-rounds-menu"
            optionTestid="team-rounds-option"
          />
        {/if}
      </span>
      <span class="hint">An approval that asks for changes this many times waits for you.</span>
    </div>
    {#if fromWorkflow !== null}
      <p class="hint" data-testid="team-rounds-from">
        From the workflow {fromWorkflow.workflow}: its review could send the work back {fromWorkflow.limit === 1
          ? "once"
          : fromWorkflow.limit === 2
            ? "twice"
            : `${fromWorkflow.limit} times`}, {fromWorkflow.limit + 1 > MOST_ROUNDS
          ? `so the Reviewer gets ${teamRounds(draft)} looks, the most, one fewer than before.`
          : `so the Reviewer still gets ${teamRounds(draft)} looks before you are asked.`}
      </p>
    {/if}
  </div>

  <div class="f">
    <span class="lab"
      ><span id="team-callable">Can also call</span><InfoTip
        text="Agents the lead may start for other work, such as research or tests."
        label="About Can also call"
        size={13}
      /></span
    >
    <div class="mems" role="group" aria-labelledby="team-callable" data-testid="team-members">
      {#each callable as member (member.agent)}
        <span class="mem" data-testid="team-member" data-agent={member.agent}>
          <span class="av" aria-hidden="true">{initials(member.agent)}</span>
          <span class="mt">{member.agent}</span>
          <button
            type="button"
            class="mx"
            aria-label="Take {member.agent} off the team"
            title="Take off the team"
            onclick={() => dropMember(member.agent)}
            data-testid="team-member-remove"><Icon name="x" size={10} /></button
          >
        </span>
      {/each}
      <span class="picker">
        <button
          type="button"
          class="mem add"
          aria-haspopup="menu"
          aria-expanded={menu?.kind === "member"}
          onclick={() => open({ kind: "member" })}
          data-testid="team-member-add"><Icon name="plus" size={12} />Add</button
        >
        {#if menu?.kind === "member"}
          <ChoiceMenu
            label="Add an agent"
            heading="Add an agent"
            choices={addable}
            note={addable.length === 0 ? "Every agent is on the team." : null}
            actions
            below
            filter
            most={8}
            onpick={pickMember}
            onclose={close}
            testid="team-member-menu"
            optionTestid="team-member-option"
          />
        {/if}
      </span>
    </div>
  </div>

  <div class="problems" role="alert">
    {#each refusals as problem, at (at)}
      <p class="error" data-testid="team-problem">{problem.text}</p>
    {/each}
  </div>
  {#each hints as hint, at (at)}
    <p class="hint" data-testid="team-hint">{hint.text}</p>
  {/each}

  {#if discarding}
    <ConfirmStrip
      question={editing === null ? "Discard this new team?" : `Discard changes to "${editing}"?`}
      action="Discard"
      onConfirm={() => onclose(editing)}
      onCancel={keepEditing}
      testid="team-discard-ask"
    />
  {:else if removing && editing !== null}
    <ConfirmStrip
      question={`Remove the team "${editing}"?`}
      action="Remove"
      onConfirm={remove}
      onCancel={keepTeam}
      testid="team-remove-ask"
    />
  {:else}
    <div class="foot">
      <span class="acts">
        <button type="button" class="btn quiet" onclick={leave} data-testid="team-cancel">Cancel</button>
        <button type="button" class="btn pri" onclick={() => void save()} data-testid="team-save">Save</button>
      </span>
    </div>
  {/if}
</div>

<style>
  .team {
    display: flex;
    flex-direction: column;
    gap: 12px;
    font-family: var(--chrome);
  }

  .picker {
    position: relative;
    display: inline-flex;
    min-width: 0;
    max-width: 100%;
  }

  .flc {
    --bgc: var(--surface-2);
    padding: 6px 10px 6px 8px;
    border-radius: calc(var(--radius) + 3px);
    background: var(--bgc);
  }

  .fr {
    position: relative;
    display: grid;
    grid-template-columns: 18px 72px minmax(0, 1fr) auto;
    column-gap: 10px;
    align-items: center;
    min-height: 34px;
    padding: 3px 0;
    font-size: 12.5px;
    color: var(--ink-2);
  }

  .nd {
    align-self: stretch;
    display: grid;
    place-items: center;
    color: var(--ink-3);
  }

  .nd::before {
    content: "";
    position: absolute;
    left: 8.5px;
    top: 0;
    bottom: 0;
    width: 1px;
    background: var(--rule-strong, var(--rule));
  }

  .fr:first-child .nd::before {
    top: 50%;
  }

  .fr:last-child .nd::before {
    bottom: 50%;
  }

  .nd > :global(*) {
    position: relative;
    z-index: 1;
  }

  .nd :global(svg) {
    background: var(--bgc);
    box-shadow: 0 0 0 2px var(--bgc);
  }

  .dot {
    width: 9px;
    height: 9px;
    border-radius: 50%;
    background: var(--ink-2);
    box-shadow: 0 0 0 3px var(--bgc);
  }

  .dot.o {
    background: var(--bgc);
    box-shadow:
      inset 0 0 0 1.5px var(--ink-3),
      0 0 0 3px var(--bgc);
  }

  .k {
    font-size: 12.5px;
    font-weight: 600;
    color: var(--ink);
    white-space: nowrap;
    letter-spacing: var(--label-track-fine);
    text-transform: var(--label-case);
  }

  :global(:root:not([data-look="modern"])) .k {
    font-size: 10.5px;
    font-weight: normal;
  }

  .w {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px 6px;
    min-width: 0;
  }

  .e {
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--ink-3);
  }

  .gt {
    min-height: 30px;
  }

  .gt .k {
    font-weight: 400;
    color: var(--ink-3);
  }

  .fr.add {
    min-height: 28px;
  }

  .todo .k,
  .todo .w {
    color: var(--ink-3);
  }

  .todo .k {
    font-weight: 500;
  }

  .fr.msg {
    min-height: 0;
    padding: 0 0 4px;
  }

  .fr.msg p {
    grid-column: 3 / 5;
  }

  .pg-h {
    display: flex;
    align-items: baseline;
    gap: 6px;
    min-width: 0;
  }

  .pg-h h4 {
    margin: 0;
    font-size: 15px;
    font-weight: 600;
    color: var(--ink);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .pg-h .head {
    margin-left: auto;
    align-self: center;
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
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 12px;
    color: var(--ink-3);
  }

  input {
    box-sizing: border-box;
    height: 28px;
    padding: 0 9px;
    border: 1px solid var(--field-border);
    border-radius: var(--radius);
    background: var(--surface-2);
    font-family: var(--chrome);
    font-size: var(--field-size);
    color: var(--ink);
  }

  .rnd {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 10px;
  }

  .mems {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .mem {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 30px;
    max-width: 100%;
    box-sizing: border-box;
    padding: 0 4px 0 4px;
    border: 0;
    border-radius: calc(var(--radius) * 1.15);
    box-shadow: inset 0 0 0 1px var(--divider, var(--rule));
    background: none;
    font-family: var(--chrome);
    font-size: 12.5px;
    color: var(--ink);
  }

  .mem .av {
    flex: none;
    width: 22px;
    height: 22px;
    border-radius: var(--radius);
    display: grid;
    place-items: center;
    background: var(--surface-2);
    color: var(--ink-2);
    font-size: 10px;
    font-weight: 600;
    letter-spacing: 0.02em;
  }

  .mt {
    min-width: 0;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .mx {
    flex: none;
    display: grid;
    place-items: center;
    width: 18px;
    height: 18px;
    padding: 0;
    border: 0;
    border-radius: var(--radius);
    background: none;
    color: var(--ink-3);
    cursor: pointer;
  }

  .mx:hover {
    color: var(--ink);
    background: color-mix(in srgb, var(--ink) 6%, transparent);
  }

  .mem.add {
    padding: 0 10px 0 8px;
    color: var(--ink-3);
    cursor: pointer;
  }

  .mem.add:hover {
    color: var(--ink);
  }

  .pick {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    height: 24px;
    max-width: min(260px, 100%);
    padding: 0 5px 0 8px;
    border: 0;
    border-radius: var(--radius);
    background: var(--clear-surface);
    box-shadow: inset 0 0 0 1px var(--divider, var(--rule));
    font-family: var(--chrome);
    font-size: 13px;
    font-weight: 500;
    color: var(--ink);
    cursor: pointer;
  }

  .pick.m {
    font-weight: 400;
    color: var(--ink-2);
  }

  .pick[aria-expanded="true"] {
    box-shadow: inset 0 0 0 1px var(--accent);
  }

  .pick :global(svg) {
    flex: none;
    color: var(--ink-3);
  }

  .pt {
    min-width: 0;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .more {
    display: grid;
    place-items: center;
    width: 22px;
    height: 22px;
    padding: 0;
    border: 0;
    border-radius: var(--radius);
    background: none;
    color: var(--ink-3);
    cursor: pointer;
  }

  .more:hover,
  .more[aria-expanded="true"] {
    color: var(--ink);
    background: color-mix(in srgb, var(--ink) 6%, transparent);
  }

  .cond {
    font-size: 12px;
    color: var(--ink-3);
    overflow-wrap: anywhere;
  }

  .cond code,
  .glob {
    font-family: var(--mono);
    font-size: 11.5px;
  }

  .cond code {
    padding: 1px 4px;
    border-radius: var(--radius-sm);
    background: var(--surface);
    color: var(--ink-2);
  }

  .addg {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 2px 4px;
    margin-left: -4px;
    border: 0;
    border-radius: var(--radius);
    background: none;
    font-family: var(--chrome);
    font-size: 12px;
    color: var(--ink-3);
    cursor: pointer;
  }

  .addg:hover,
  .addg[aria-expanded="true"] {
    color: var(--ink);
  }

  .fmenu {
    position: absolute;
    top: calc(100% + 6px);
    right: 0;
    z-index: 5;
    width: 260px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 8px;
    border-radius: calc(var(--radius) + 2px);
    background: var(--paint-surface, var(--surface));
    box-shadow:
      0 0 0 1px var(--divider, var(--rule)),
      0 12px 32px color-mix(in srgb, black 24%, transparent);
  }

  .gl {
    display: flex;
    flex-direction: column;
    gap: 5px;
  }

  .gl-l {
    font-size: 12px;
    color: var(--ink-3);
  }

  .gl-a {
    display: flex;
    justify-content: flex-end;
  }

  .sep {
    height: 1px;
    margin: 2px -8px;
    background: var(--divider, var(--rule));
  }

  .rm {
    padding: 4px 2px;
    border: 0;
    border-radius: var(--radius);
    background: none;
    font-family: var(--chrome);
    font-size: 13px;
    text-align: left;
    color: var(--del);
    cursor: pointer;
  }

  .rm:hover {
    background: color-mix(in srgb, var(--del) 8%, transparent);
  }

  .foot {
    display: flex;
    align-items: center;
    gap: 8px;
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

  .btn.icon {
    padding: 0 6px;
  }

  input:focus-visible,
  .back:focus-visible,
  .btn:focus-visible,
  .mem.add:focus-visible,
  .mx:focus-visible,
  .pick:focus-visible,
  .more:focus-visible,
  .addg:focus-visible,
  .rm:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }

  .problems {
    display: contents;
  }

  .error,
  .hint,
  .note {
    margin: 0;
    font-size: 12px;
    line-height: 1.5;
  }

  .error {
    color: var(--del);
  }

  .hint,
  .note {
    color: var(--ink-3);
  }
</style>
