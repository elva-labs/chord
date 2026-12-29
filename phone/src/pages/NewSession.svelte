<script lang="ts">
  import { ownSheet, placeOf } from "../place.svelte";
  const page = placeOf();
  ownSheet(page, "choice", () => front);
  ownSheet(page, "trusting", () => front);
  import { untrack } from "svelte";
  import Icon from "$lib/components/conversation/Icon.svelte";
  import type { Choice } from "$lib/runChoices";
  import ChoiceSheet from "../components/ChoiceSheet.svelte";
  import TrustProject from "../components/TrustProject.svelte";
  import FolderPicker from "./FolderPicker.svelte";
  import ProjectEditor from "./ProjectEditor.svelte";
  import CloneProgress from "../components/CloneProgress.svelte";
  import PushedBar from "../pairing/PushedBar.svelte";
  import { saveStart } from "../outbox.svelte";
  import { draft, unavailable } from "../newSession.svelte";
  import { following, machineName } from "../sessions.svelte";
  import { phone } from "../phone";
  import { restTaps } from "../rest";
  import { back, current, replace } from "../route.svelte";

  const form = draft.current;
  const machines = $derived(following.list?.machines ?? []);
  const host = $derived(machines.find(m => m.device === form.machine));
  const reason = $derived(form.machine && !host ? "This computer is no longer listed." : unavailable(host));
  const unknown = $derived(reason || form.loading || (form.error && !form.projects.length));
  const creation = form.creation;
  /** Neither the folders nor the project editor have its place. */
  const front = $derived(!form.finding && !(creation.active && creation.editing));
  let over = $state<HTMLElement>();
  let fields = $state<HTMLElement>();
  let wasFront = untrack(() => front);
  $effect(() => {
    if (front) restTaps("page");
    if (front === wasFront) return;
    wasFront = front;
    // What had the focus has gone with its page.
    const next = untrack(() => front ? fields?.querySelector<HTMLElement>("[data-testid=pick-Project]") : over);
    next?.focus({ preventScroll: true });
  });
  const blocked = $derived(reason ?? (!host?.phoneMakeProjects ? "Update Chord on this computer." : null));
  const noFolders = $derived(blocked ?? (!host?.phoneOpenFolders ? "Update Chord on this computer." : null));
  const held = $derived(form.opens ? noFolders : form.job ? blocked : null);
  const trusting = $derived(page.trusting);
  $effect(() => {
    if (trusting && (trusting !== (form.opens?.value ?? form.job?.id) || !form.chosen)) page.trusting = undefined;
  });
  const options = $derived({
    On: machines.map(m => ({ name: machineName(m), value: m.device, about: unavailable(m), off: !!unavailable(m), on: m === host })),
    Project: [...form.available.map(p => ({ name: p.name, value: "project:" + p.value, on: p.value === form.project,
      about: p === form.folder ? "In " + form.folder.label : form.available.some(other => other !== p && other.name === p.name) ? p.value : null })),
      { value: "make", name: "New project", icon: "plus", rule: true, off: !!blocked, about: blocked ?? "An empty folder on " + machineName(host) },
      { value: "clone", name: "Clone a repository", icon: "branch", off: !!blocked, about: blocked ?? "From GitHub or any Git address" },
      { value: "open", name: "Open a folder", icon: "folder", off: !!noFolders, about: noFolders ?? "One that is already on " + machineName(host) },
    ],
    Agent: form.agents.map(a => ({ ...a, about: a.unverified ? "Sign-in unknown" : null, on: a.value === form.agent })),
  });
  type Field = keyof typeof options;
  // ChoiceSheet closes before calling the pick handler.
  const sheet = $derived(page.choice);
  let pick = $state<(value: string) => void>(() => {});
  function show(field: Field) {
    pick = value => choose(field, value);
    page.choice = field;
  }
  if (page.choice) show(page.choice);

  function choose(field: Field, value: string) {
    if (field === "On") form.pickMachine(value);
    else if (field === "Project" && (value === "make" || value === "clone")) {
      if (!blocked) creation.begin(value === "clone");
    }
    else if (field === "Project" && value === "open") {
      if (noFolders) return;
      page.top = 0;
      form.find();
    }
    else if (field === "Project") form.pick(value.slice("project:".length), following.list?.sessions ?? []);
    else form.agent = value;
    form.error = "";
  }

  function load(reason: string | null) {
    void form.load(phone(), following.list?.sessions ?? [], reason);
  }
  $effect(() => {
    const why = reason;
    const machine = form.machine;
    untrack(() => load(machine ? why : "No computers available."));
  });

  async function start(trust = false) {
    if (reason || held) return;
    if (!form.opens && form.job?.url && !form.retryJob && !trust) {
      page.trusting = form.job.id;
      return;
    }
    const result = await form.start(phone(), saveStart, trust);
    if (!result || draft.current !== form || current().screen !== "new") return;
    if (result.needsTrust !== undefined) {
      if ((form.opens?.value ?? form.job?.id) === result.needsTrust) page.trusting = result.needsTrust;
    } else if (result.queued) back();
    else replace({ screen: "session", ...result });
  }
</script>

{#snippet field(title: Field, choices: Choice[], empty: string)}
  {const canPick = $derived(choices.length > 1 || (choices.length === 1 && !choices[0].on))}
  <button class="field" data-testid="pick-{title}" disabled={!canPick || form.sending || form.taking || creation.making} onclick={() => show(title)}>
    <span>{title}</span><b class={{ faint: !choices.some(c => c.on) }}>{choices.find(c => c.on)?.name ?? empty}{#if title === "Project" && form.opens}{" "}<small>in {form.opens.label}</small>{/if}</b>
    {#if canPick}<Icon name="chev" size={16} />{/if}
  </button>
{/snippet}

{#if form.finding}
  <FolderPicker bind:main={over} {form} finding={form.finding} reason={noFolders} computer={machineName(host)} mac={host?.platform === "macos"} />
{:else if creation.active && creation.editing}
  <ProjectEditor bind:main={over} {form} bind:edit={creation.editing} {machines} reason={blocked} computer={machineName(host)} />
{:else}
<main data-testid="new-session">
  <PushedBar title="New session" />
  <section>
    <div class="picks" bind:this={fields}>
      {@render field("On", options.On, "No computers")}
      {@render field("Project", options.Project, unknown ? "–" : form.project || "Choose")}
      {@render field("Agent", options.Agent, unknown || !form.selected ? "–" : form.agent || "None available")}
    </div>
    <textarea aria-label="Message" data-testid="new-message" placeholder="Message" bind:value={form.text} readonly={form.sending || form.taking}></textarea>
    {#if form.job?.state === "cloning"}<CloneProgress job={form.job} away={!!reason} />{/if}
    {#if form.uncertain}
      <p role="status">The session may already be running. Changing the message or choices starts a new session.</p>
    {/if}
    {#if held}
      <p role="status">{held}</p>
    {:else if form.lost && !reason && !form.error}
      <p role="alert">{form.lost}</p>
    {:else if reason || form.error}
      <p role="alert">{reason ?? form.error}
        {#if !reason && !form.projects.length}<button onclick={() => load(reason)}>Try again</button>{/if}
      </p>
    {:else if !form.loading && form.project && !form.selected}
      <p role="status">This computer no longer offers the selected project.</p>
    {:else if !form.loading && form.agent && !form.chosen}
      <p role="status">This project no longer offers the selected agent.</p>
    {:else if form.chosen?.unverified}
      <p role="status">This computer cannot confirm whether you’re signed in to {form.chosen.name}.</p>
    {:else if !form.loading && !form.agent && (form.project || blocked)}
      <p role="status">{form.selected?.signedOut ? "Sign in to an agent on this computer." : form.project ? "Install an agent on this computer." : "Open a project on this computer first."}</p>
    {/if}
    {#if form.opens && form.chosen && !reason && !held && !form.error && !form.uncertain && !form.projects.some(p => p.value === form.project)}
      <p role="status" data-testid="becomes-project">{form.opens.name} in {form.opens.label} becomes a project on {machineName(host)} when you start.</p>
    {/if}
    <button class="go" data-testid="start-session" disabled={!!reason || !!held || !form.canStart || creation.making} onclick={() => start()}>
      {form.sending ? "Starting…" : form.job?.state === "cloning" ? "Start when the clone is done" : host ? "Start on " + machineName(host) : "Start"}
    </button>
  </section>
</main>
{#if sheet}
  <ChoiceSheet title={sheet} choices={options[sheet]} testid="new-choices" onClose={() => page.choice = null} onPick={pick} />
{/if}
{#if form.opens && trusting === form.opens.value && form.chosen}
  <TrustProject project={form.opens.name} place={form.opens.label} agent={form.chosen.name} computer={machineName(host)}
    has={form.opens.has[form.agent] ?? []} scope={form.opens.scope[form.agent]} changed={form.opens.changed?.includes(form.agent)}
    close={() => page.trusting = undefined} accept={() => start(true)} />
{:else if form.job && trusting === form.job.id && form.chosen}
  <TrustProject project={form.job.name} agent={form.chosen.name} computer={machineName(host)}
    close={() => page.trusting = undefined} accept={() => start(true)} />
{/if}
{/if}

<style>
  .field small { font-size: inherit; font-weight: 400; color: var(--ink-2); }
  .field b.faint { color: var(--quiet-ink); font-weight: 400; }
  main, section { display: flex; flex-direction: column; }
  main { height: 100dvh; padding-bottom: max(var(--inset-bottom), var(--inset-keyboard)); background: var(--deep); color: var(--ink); --bg: var(--deep); }
  section { flex: 1; min-height: 0; gap: 8px; padding: 4px calc(14px + var(--inset-right)) 8px calc(14px + var(--inset-left)); }
  .picks, p { overflow: auto; }
  .picks, textarea { background: var(--surface); border-radius: var(--radius); box-shadow: inset 0 0 0 1px var(--rule); }
  button, textarea { color: inherit; border: 0; font: inherit; }
  button { background: transparent; min-height: 48px; }
  .field { display: flex; align-items: center; gap: 10px; padding: 0 14px; width: 100%; text-align: left; }
  .field + .field { border-top: 1px solid var(--rule); }
  .field:disabled { opacity: 1; }
  .field span { width: 66px; color: var(--quiet-ink); }
  .field b { flex: 1; font-weight: 500; }
  .field b, .go { overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
  textarea { flex: 1; min-height: 38px; padding: 7px 14px; resize: none; font-size: 16px; }
  textarea:focus { outline: 1px solid var(--accent); outline-offset: -1px; }
  p { margin: 0; color: var(--ink-2); overflow-wrap: anywhere; }
  p button { color: var(--accent); }
  .go { background: var(--accent); color: var(--surface); border-radius: var(--radius); font-weight: 600; padding: 0 16px; }
  .go:disabled { opacity: .55; }
</style>
