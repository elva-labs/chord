<script lang="ts">
  import { untrack } from "svelte";
  import Icon from "$lib/components/conversation/Icon.svelte";
  import type { Choice } from "$lib/runChoices";
  import ChoiceSheet from "../components/ChoiceSheet.svelte";
  import PushedBar from "../pairing/PushedBar.svelte";
  import { saveStart } from "../outbox.svelte";
  import { draft, unavailable } from "../newSession.svelte";
  import { following, machineName } from "../sessions.svelte";
  import { phone } from "../phone";
  import { current, replace } from "../route.svelte";

  const form = draft.current;
  const machines = $derived(following.list?.machines ?? []);
  const host = $derived(machines.find(m => m.device === form.machine));
  const reason = $derived(form.machine && !host ? "This computer is no longer listed." : unavailable(host));
  const unknown = $derived(reason || form.loading || (form.error && !form.projects.length));
  const options = $derived({
    On: machines.map(m => ({ name: machineName(m), value: m.device, about: unavailable(m), off: !!unavailable(m), on: m === host })),
    Project: form.projects.map(p => ({ name: p.name, value: p.value, on: p.value === form.project,
      about: form.projects.some(other => other !== p && other.name === p.name) ? p.value : null })),
    Agent: form.agents.map(a => ({ ...a, about: a.unverified ? "Sign-in unknown" : null, on: a.value === form.agent })),
  });
  type Field = keyof typeof options;
  let sheet = $state<Field | null>(null);
  let pick = $state<(value: string) => void>(() => {});
  function show(field: Field) {
    pick = value => choose(field, value);
    sheet = field;
  }

  function choose(field: Field, value: string) {
    if (field === "On") form.pickMachine(value);
    else if (field === "Project") form.pick(value, following.list?.sessions ?? []);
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

  async function start() {
    const result = await form.start(phone(), saveStart);
    if (result && draft.current === form && current().screen === "new") replace({ screen: "session", ...result });
  }
</script>

{#snippet field(title: Field, choices: Choice[], empty: string)}
  {const canPick = $derived(choices.length > 1 || (choices.length === 1 && !choices[0].on))}
  <button class="field" data-testid="pick-{title}" disabled={!canPick || form.sending} onclick={() => show(title)}>
    <span>{title}</span><b>{choices.find(c => c.on)?.name ?? empty}</b>
    {#if canPick}<Icon name="chev" size={16} />{/if}
  </button>
{/snippet}

<main data-testid="new-session">
  <PushedBar title="New session" />
  <section>
    <div class="picks">
      {@render field("On", options.On, "No computers")}
      {@render field("Project", options.Project, unknown ? "–" : form.project || "None open")}
      {@render field("Agent", options.Agent, unknown || !form.selected ? "–" : form.agent || "None available")}
    </div>
    <textarea aria-label="Message" data-testid="new-message" placeholder="Message" bind:value={form.text} readonly={form.sending}></textarea>
    {#if form.uncertain}
      <p role="status">The session may already be running. Changing the message or choices starts a new session.</p>
    {/if}
    {#if reason || form.error}
      <p role="alert">{reason ?? form.error}
        {#if !reason && !form.projects.length}<button onclick={() => load(reason)}>Try again</button>{/if}
      </p>
    {:else if !form.loading && form.project && !form.selected}
      <p role="status">This computer no longer offers the selected project.</p>
    {:else if !form.loading && form.agent && !form.chosen}
      <p role="status">This project no longer offers the selected agent.</p>
    {:else if form.chosen?.unverified}
      <p role="status">This computer cannot confirm whether you’re signed in to {form.chosen.name}.</p>
    {:else if !form.loading && !form.agent}
      <p role="status">{form.selected?.signedOut ? "Sign in to an agent on this computer." : form.project ? "Install an agent on this computer." : "Open a project on this computer first."}</p>
    {/if}
    <button class="go" data-testid="start-session" disabled={!!reason || !form.canStart} onclick={start}>
      {form.sending ? "Starting…" : host ? "Start on " + machineName(host) : "Start"}
    </button>
  </section>
</main>
{#if sheet}
  <ChoiceSheet title={sheet} choices={options[sheet]} testid="new-choices" onClose={() => sheet = null} onPick={pick} />
{/if}

<style>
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
