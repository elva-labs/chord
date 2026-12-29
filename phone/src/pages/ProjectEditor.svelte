<script lang="ts">
  import { ownSheet, placeOf } from "../place.svelte";
  const page = placeOf();
  ownSheet(page, "places", () => choices ? true : null);
  import { onMount, untrack } from "svelte";
  import Icon from "$lib/components/conversation/Icon.svelte";
  import ChoiceSheet from "../components/ChoiceSheet.svelte";
  import PushedBar from "../pairing/PushedBar.svelte";
  import { type NewSession, unavailable } from "../newSession.svelte";
  import { saveStart } from "../outbox.svelte";
  import { covered } from "../route.svelte";
  import { following, machineName } from "../sessions.svelte";
  import { phone, words, type FollowedMachine } from "../phone";
  import { problem, projectCall, ProjectError, repository, suggestions, type Suggestion, type Choices, type Creation, type Check, type Target, type Repository } from "../projects.svelte";

  let { form, edit = $bindable(), machines, reason, computer }: {
    form: NewSession; edit: Creation; machines: FollowedMachine[]; reason: string | null; computer: string;
  } = $props();
  const creation = $derived(form.creation);
  let choices = $state<Choices>();
  let sources = $state.raw<Suggestion[]>([]);
  const others = $derived(suggestions(choices?.repositories ?? [], sources, following.list?.sessions ?? []));
  let loadError = $state("");
  let reload = $state(0);
  let refresh = $state(0);
  let target = $state<Target>();
  let check = $state<Check>();
  let refusal = $state.raw<ProjectError>();
  let error = $state("");
  let makeError = $state("");
  let accepting = $state(false);
  let diagnostic = $state(false);
  const place = $derived(choices?.places.find(p => p.path === edit.path));
  const address = $derived(repository(edit.query));
  const matches = $derived(others.filter(r => (r.name + " " + r.remote).toLowerCase().includes(edit.query.trim().toLowerCase())));
  const key = $derived(check?.state === "unknownKey" ? check : undefined);
  const wrong = $derived(key?.published === false || refusal?.kind === "wrongKey" || refusal?.kind === "changedKey");
  const readable = $derived(check?.state === "readable");
  const existing = $derived(target?.state === "project" ? target.project : undefined);
  const busy = $derived(creation.making || accepting);
  onMount(() => covered(() => creation.active = false));
  $effect(() => {
    void reload;
    if (reason) return;
    let live = true;
    const machine = form.machine;
    const computers = untrack(() => machines.filter(m => edit.clone && m.device !== machine && m.phoneMakeProjects && !unavailable(m)));
    const ask = (device: string) => projectCall<Choices>(phone(), device, { op: "choices" });
    loadError = "";
    void ask(machine).then(data => {
      if (!live) return;
      choices = data;
      if (!edit.path || (!edit.pending && !data.places.some(p => p.path === edit.path))) {
        edit.path = data.places[0]?.path ?? "";
      }
      sources = [];
      for (const m of computers) {
        void ask(m.device).then(list => {
          if (live) sources = [...sources, ...list.repositories.map(repo => ({
            ...repo, computer: machineName(m), device: m.device,
          }))];
        }).catch(() => {
          // A computer that goes away cannot offer its repositories.
        });
      }
    }).catch(e => { if (live) loadError = words(e); });
    return () => live = false;
  });

  $effect(() => {
    const address = edit.repo?.address;
    const path = choices && untrack(() => place?.path);
    void refresh;
    check = refusal = undefined;
    diagnostic = false;
    if (!address || !path || reason || edit.pending) return;
    let live = true;
    void projectCall<Check>(phone(), form.machine, { op: "check", path, address })
      .then(reply => { if (live) check = reply; })
      .catch(e => { if (live) refusal = e instanceof ProjectError ? e : new ProjectError("failed", words(e)); });
    return () => live = false;
  });

  $effect(() => {
    const name = edit.name;
    const path = place?.path;
    target = undefined;
    error = "";
    if (!name.trim() || !path || reason || edit.pending || (edit.clone && !readable)) return;
    let live = true;
    const machine = form.machine;
    const timer = setTimeout(() => {
      void projectCall<Target>(phone(), machine, { op: "target", path, name })
        .then(reply => { if (live) target = reply; })
        .catch(e => {
          if (live) error = e.kind === "taken" ? `There is already a folder called ${name} in ${place?.label}. Choose another name or place.` : words(e);
        });
    }, 200);
    return () => { live = false; clearTimeout(timer); };
  });

  $effect(() => {
    void edit.name;
    void edit.path;
    makeError = "";
  });

  function select(repo?: Repository) {
    edit.repo = repo && { name: repo.name, address: repo.address, remote: repo.remote };
    edit.name = repo?.name ?? "";
  }

  async function trustKey() {
    if (!key || wrong || reason || busy) return;
    accepting = true;
    const { url, host, port, fingerprint } = key;
    try {
      await projectCall(phone(), form.machine, { op: "trustKey", path: edit.path, url, host, port, fingerprint });
      refresh++;
    } catch (e) {
      check = undefined;
      refusal = e instanceof ProjectError ? e : new ProjectError("failed", words(e));
    } finally {
      accepting = false;
    }
  }

  async function make() {
    if (reason || busy) return;
    if (existing) {
      const rows = following.list?.sessions ?? [];
      form.use(existing, rows);
      if (!form.selected) await form.load(phone(), rows, reason);
      return;
    }
    makeError = "";
    edit.error = undefined;
    const machine = form.machine;
    try {
      const job = await creation.make(phone(), machine, saveStart, check?.url, place?.label);
      if (form.machine !== machine) return;
      if (job?.state === "failed") {
        form.error = job.kind ? problem(job.kind) : "This project could not be made.";
      } else if (job) form.resume(machine, job);
    } catch (e) {
      makeError = words(e);
    }
  }
</script>

<main data-testid="project-editor">
  <PushedBar title={edit.clone ? "Clone a repository" : "New project"} />
  <section>
    {#if edit.clone && !edit.repo}
      <label class="picks entry">
        <input bind:value={edit.query} data-testid="repo-address" placeholder="A project, an address or owner/repo"
          aria-label="Repository" autocapitalize="off" autocomplete="off" autocorrect="off" spellcheck={false}
          onkeydown={e => { if (e.key === "Enter" && address && !reason) select(address); }} />
      </label>
      {#if matches.length}
        <div class="sub">Your projects that are not on {computer}</div>
        <div class="picks opts">
          {#each matches as repo}
            <button disabled={!!reason} onclick={() => select(repo)} data-testid="known-repository">
              {repo.name}<small>{repo.remote} · on {repo.computer}</small>
            </button>
          {/each}
        </div>
      {/if}
      {#if address}
        <div class="picks opts"><button disabled={!!reason} onclick={() => select(address)} data-testid="check-repository">
          {address.name}<small>{address.remote}</small>
        </button></div>
        <p>Tap it to check that {computer} can read it.</p>
      {:else if edit.query && !matches.length}
        <p>Enter owner/repo or a Git address.</p>
      {/if}
    {:else}
      {#if edit.repo}
        <div class="picks">
          <div class="picked">
            <span><b>{edit.repo.name}</b><small>{edit.repo.remote}</small></span>
            {#if !key && !wrong && !edit.pending}<button onclick={() => select()}>Change</button>{/if}
          </div>
          {#if !reason && !edit.pending && !loadError}
            <div class={["line", { ok: readable }]} role="status">
              {#if readable}
                <Icon name="check" size={16} /> {computer} can read it
              {:else if key || refusal}
                <Icon name="info" size={16} />
                <span>
                  {#if key && wrong}
                    <b>This is not the key {key.host} publishes.</b> Someone may be in between.
                  {:else if key}
                    <b>{computer} has never connected to {key.host} over SSH.</b> Check that this is the server’s key before you trust it.
                  {:else if refusal?.kind === "refused"}
                    <b>{computer} can’t read it.</b> It may lack access, or the address may be wrong.
                  {:else}
                    {refusal?.message}
                  {/if}
                </span>
              {:else}
                <i class="spin"></i> Checking that {computer} can read it
              {/if}
            </div>
          {/if}
        </div>
        {#if key}<div class="mono">{key.fingerprint}</div>{/if}
        {#if wrong}
          <p>Look into it on {computer}. Nothing was cloned.</p>
        {:else if key}
          <p>If you trust it, {computer} remembers this key for all of Git and SSH.</p>
        {:else if refusal?.kind === "refused"}
          <p>Give it access on the computer: open Chord there, choose Clone a repository, then Set up access. Or sign in to Git in a terminal there. Then try again here.</p>
          <button class="link" aria-expanded={diagnostic} onclick={() => diagnostic = !diagnostic}>What Git said</button>
          {#if diagnostic}<div class="mono">{refusal.message}</div>{/if}
        {/if}
      {/if}
      {#if !edit.clone || readable || edit.pending}
        <div class="picks">
          <label class="entry field"><span>Name</span>
            <input data-testid="project-name" bind:value={edit.name} readonly={busy || !!edit.pending}
              autocapitalize="off" autocomplete="off" autocorrect="off" spellcheck={false} />
          </label>
          <button class="field" data-testid="project-place" disabled={busy || !!edit.pending || !choices} onclick={() => page.places = true}>
            <span>In</span><b>{place?.label ?? "Choose"}</b><Icon name="chev" size={16} />
          </button>
        </div>
        {#if makeError || error}<p class="bad" role="alert">{makeError || error}</p>
        {:else if edit.pending}<p>Check whether the computer received this request.</p>
        {:else if existing}<p>{edit.name} is already a project on {computer}.</p>
        {:else if !reason && !edit.clone && !page.places}<p>Makes an empty folder on {computer}.</p>{/if}
      {/if}
    {/if}
    {#if edit.error}<p class="bad" role="alert">{edit.error}</p>{/if}
    {#if reason}
      <p role="alert">{reason}{edit.pending ? "" : " Nothing was made."}</p>
    {:else if loadError}
      <p role="alert">{loadError}</p>
    {/if}
    {#if loadError && !reason}
      <button class="go" onclick={() => reload++}>Try again</button>
    {:else if wrong}
      <button class="go" onclick={() => select()}>Back</button>
    {:else if key}
      <div class="pair">
        <button disabled={busy} onclick={() => select()}>Cancel</button>
        <button class="go" data-testid="trust-key" disabled={busy || !!reason} onclick={trustKey}>Trust and go on</button>
      </div>
    {:else if refusal}
      <button class="go" disabled={!!reason} onclick={() => refresh++}>Try again</button>
    {:else if !edit.clone || edit.repo}
      <button class="go" data-testid="make-project" disabled={busy || !!reason || (!target && !edit.pending)} onclick={make}>
        {edit.pending && !busy ? "Try again" : existing ? "Use " + edit.name : (edit.clone ? "Clone on " : "Create on ") + computer}
      </button>
    {/if}
  </section>
</main>
{#if page.places && choices}
  <ChoiceSheet title="In" testid="project-places" onClose={() => page.places = false} onPick={path => edit.path = path}
    choices={choices.places.map((p, i) => ({ name: p.label, value: p.path, on: p.path === edit.path,
      about: i === 0 && p.count ? "Your latest project is here" : p.home ? "Home folder" : p.count + (p.count === 1 ? " project" : " projects") }))} />
{/if}

<style>
  main, section { display: flex; flex-direction: column; }
  main { height: 100dvh; padding-bottom: max(var(--inset-bottom), var(--inset-keyboard)); background: var(--deep); color: var(--ink); --bg: var(--deep); }
  section { flex: 1; min-height: 0; overflow: auto; gap: 8px; padding: 4px calc(14px + var(--inset-right)) 8px calc(14px + var(--inset-left)); overflow-wrap: anywhere; }
  section > * { flex: none; }
  .picks { background: var(--surface); border-radius: var(--radius); box-shadow: inset 0 0 0 1px var(--rule); }
  button, input { background: none; border: 0; color: inherit; font: inherit; min-height: 48px; }
  button:disabled { opacity: .55; }
  input { flex: 1; min-width: 0; outline: none; padding: 0; caret-color: var(--accent); font-size: 16px; }
  input::placeholder { color: var(--quiet-ink); font-size: 15px; }
  .field, .entry { display: flex; align-items: center; gap: 10px; padding: 0 14px; width: 100%; text-align: left; }
  .entry:focus-within { box-shadow: inset 0 0 0 1px var(--accent); border-radius: var(--radius); }
  .field + .field, .opts button + button, .line { border-top: 1px solid var(--rule); }
  .field span { width: 66px; color: var(--quiet-ink); }
  .field b, .picked span { flex: 1; min-width: 0; }
  b { font-weight: 500; }
  p, .line { font-size: 14px; line-height: 1.45; }
  p { padding: 0 4px; margin: 0; color: var(--ink-2); }
  .bad, .line :global(svg) { color: var(--del); }
  .line.ok :global(svg) { color: var(--add); }
  .line { display: flex; gap: 10px; padding: 12px 14px; }
  .line b { font-weight: 600; }
  .spin { flex: none; width: 16px; height: 16px; border: 2px solid var(--rule-strong); border-top-color: var(--accent); border-radius: 50%; }
  @media (prefers-reduced-motion: no-preference) { .spin { animation: spin 1s linear infinite; } }
  @keyframes spin { to { transform: rotate(360deg); } }
  .go, .pair button { border-radius: var(--radius); font-weight: 600; }
  .go { margin-top: auto; background: var(--accent); color: var(--surface); padding: 0 12px; }
  .pair { margin-top: auto; display: flex; gap: 8px; }
  .pair button { flex: 1; margin: 0; padding: 0 6px; }
  .pair button:first-child { border: 1px solid var(--rule-strong); }
  .sub, small { display: block; font-size: 13px; color: var(--ink-2); }
  .sub { padding: 6px 4px 0; font-weight: 600; }
  .opts button { display: block; width: 100%; text-align: left; min-height: 56px; padding: 8px 14px; font-size: 15.5px; }
  .picked { display: flex; align-items: center; gap: 10px; padding: 10px 6px 10px 14px; }
  .picked button { padding: 0 10px; color: var(--accent); }
  .mono { padding: 10px 12px; border-radius: var(--radius-sm); background: var(--surface-2); font: 12.5px/1.5 var(--mono); white-space: pre-wrap; }
  .link { align-self: flex-start; padding: 0 4px; color: var(--accent); }
</style>
