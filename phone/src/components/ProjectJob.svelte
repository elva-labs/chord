<script lang="ts">
  import { draft, unavailable } from "../newSession.svelte";
  import { saveStart } from "../outbox.svelte";
  import { lookAgain, type PickedFolder } from "../folders.svelte";
  import { accountPhone, phone, words, type FollowedMachine } from "../phone";
  import { ProjectError, canRetryStart, problem, projectCall, repository, type Choices, type Job, type Tracked } from "../projects.svelte";
  import { current, push, sheetClosed } from "../route.svelte";
  import { machineName, timeWords } from "../sessions.svelte";
  import ChoiceSheet from "./ChoiceSheet.svelte";
  import CloneProgress from "./CloneProgress.svelte";
  import TrustProject from "./TrustProject.svelte";
  import SessionDot from "./SessionDot.svelte";

  let { row, host, now }: { row: Tracked; host: FollowedMachine; now: number } = $props();
  const job = $derived(row.job);
  const computer = $derived(machineName(host));
  const away = $derived(!!unavailable(host) || !host.phoneMakeProjects);
  const folderMade = $derived(job.percent === 100 || job.kind === "startFailed");
  const failed = $derived(job.state === "failed" || job.state === "cancelled");
  /** It started in a folder that was there before. */
  const opens = $derived(draft.current.creation.opens(job));
  import { ownSheet, placeOf } from "../place.svelte";
  const page = placeOf();
  ownSheet(page, "clone", () => page.clone === job.id ? job.state === "cloning" : null);
  let trusting = $state<string>();
  let busy = $state(false);
  let error = $state("");
  let looking = $state(false);

  let place = $state("");
  $effect(() => {
    const { machine, label, job } = row;
    if (away || label || !failed || place || !(opens || (job.url && !folderMade))) return;
    let live = true;
    void projectCall<Choices>(phone(), machine, { op: "choices" }).then(data => {
      if (live) place = data.places.find(p => p.path === job.path)?.label ?? "";
    }).catch(() => {});
    return () => live = false;
  });

  function resume() {
    draft.current.resume(row.machine, job);
    push({ screen: "new" });
  }

  async function finish(action: "cancel" | "remove" | "retry", trust = false) {
    if (busy || away) return;
    busy = true;
    error = "";
    const form = draft.current;
    const creation = form.creation;
    const scoped = accountPhone(phone());
    const source = row;
    const { machine, job: original, label } = source;
    const { id, url, path, name, agent } = original;
    try {
      const reopens = action === "retry" && opens;
      const where = label || place || path;
      let folder: PickedFolder | undefined;
      if (reopens) {
        // The row and its message stay until the folder has answered.
        looking = true;
        folder = await lookAgain(scoped, machine, original, where);
        looking = false;
        if (draft.current !== form || current().screen !== "sessions") return;
      }
      if (action === "retry" && !opens && canRetryStart(original)) {
        const result = await creation.retryStart(scoped, row, trust);
        if (result?.state === "failed") error = problem(result.kind ?? "startFailed");
        if (result?.state === "started" && result.token && draft.current === form && current().screen === "sessions") {
          push({ screen: "session", machine, token: result.token });
        }
        return;
      }
      let stopped = original;
      if (action === "cancel") {
        stopped = await projectCall<Job>(scoped, machine, { op: "cancel", id });
        if (draft.current !== form) return;
        creation.remember(machine, stopped, label);
        if (stopped.state !== "cancelled" && stopped.state !== "failed") return;
      }
      const open = await form.takeStopped(scoped, { ...source, job: stopped }, saveStart, action);
      if (!open || draft.current !== form) return;
      form.pickMachine(machine);
      if (reopens) form.reopen(original, where, folder);
      if (action === "retry" && url) {
        creation.editing = { clone: true, name, path, query: url, repo: repository(url) };
        creation.active = true;
        const edit = creation.editing;
        try {
          const fresh = await creation.make(scoped, machine, saveStart, url, label);
          if (!fresh || form.machine !== machine) return;
          if (fresh.state === "failed") form.error = problem(fresh.kind ?? "cloneFailed");
          else form.resume(machine, { ...fresh, agent });
        } catch (e) {
          if (!creation.active || creation.editing !== edit) return;
          edit.error = words(e);
        }
      }
      await sheetClosed();
      if (draft.current === form && current().screen === "sessions") {
        push({ screen: "new" });
      }
    } catch (e) {
      if (e instanceof ProjectError && e.kind === "trustRequired" && canRetryStart(original) && !trust) {
        trusting = original.agent ?? undefined;
      } else error = words(e);
    } finally {
      busy = looking = false;
    }
  }
</script>

<div data-testid="project-job">
  {#if job.state === "cloning"}
    <CloneProgress {job} {away} cancel={() => page.clone = job.id} />
  {:else if failed}
    <div class="fail">
      <p>
        <b>{job.state === "cancelled" ? "The clone was cancelled." : folderMade || opens ? "The session could not start." : job.url ? "The clone stopped." : "The folder could not be made."}</b>
        {#if opens}
          {#if job.kind === "gone"}{job.name} is no longer in {row.label || place || job.path}.
          {:else if job.kind === "trustRequired"}{job.name} has to be trusted again. Its settings or instructions may have changed.
          {:else if job.kind === "interrupted"}Chord stopped before it did.
          {:else if job.kind === "refused"}{computer} no longer allowed it from this phone.{/if}
        {:else if canRetryStart(job)}
          Try again in the same folder.
        {:else if job.kind === "unreachable" && job.url}
          {computer} lost its connection to {repository(job.url)?.remote.split("/")[0] ?? "the server"}.
        {:else if job.kind && job.kind !== "startFailed"}
          {problem(job.kind)}
        {/if}
      </p>
      <p>{#if job.url && !folderMade && job.kind !== "invalidPlace"}{#if row.label || place}Nothing is left in {row.label || place}.{/if}{/if} {job.text ? "Your message is kept." : ""}</p>
      <div>
        <button class="btn" disabled={busy || away} onclick={() => finish("remove")}>Remove</button>
        {#if (opens && job.kind !== "gone") || (!opens && canRetryStart(job)) || (job.url && !folderMade)}
          <button class="btn" disabled={busy || away} onclick={() => finish("retry")}>Try again</button>
        {/if}
      </div>
    </div>
  {/if}
  {#if looking}<p role="status">Looking for {job.name} on {computer}</p>{/if}
  {#if error}<p role="alert">{error}</p>{/if}
  {#if job.text}
    <div class={["row", { dim: away || failed }]}>
      <SessionDot dot="away" />
      <span>{job.text}<small>{failed ? "Not started" : job.state === "starting" ? "Starting…" : "Starts when the clone is done"}</small></span>
      <time>{timeWords({ started: row.at, lastTurn: null, running: false }, now)}</time>
    </div>
  {:else if job.state === "cloning"}
    <button class="btn" data-testid="resume-project" disabled={away || busy} onclick={resume}>New session</button>
  {/if}
</div>
{#if trusting && trusting === job.agent && !opens && canRetryStart(job)}
  <TrustProject project={job.name} agent={job.agents.find(a => a.value === job.agent)?.name ?? trusting} {computer}
    close={() => trusting = undefined} accept={() => finish("retry", true)} />
{/if}
{#if page.clone === job.id && job.state === "cloning"}
  <ChoiceSheet title="{job.name}, cloning on {computer}" testid="cancel-clone"
    choices={[{ value: "cancel", icon: "x", name: "Cancel the clone", about: job.text ? "Your message goes back to New session" : null, off: away || busy }]}
    onClose={() => page.clone = undefined} onPick={() => finish("cancel")} />
{/if}

<style>
  .btn { position: relative; min-height: 30px; padding: 0 14px; border: 0; border-radius: var(--radius); box-shadow: inset 0 0 0 1px var(--rule-strong); background: none; color: var(--ink); font: inherit; font-size: 14px; font-weight: 500; }
  .btn::after { content: ""; position: absolute; inset: -9px 0; }
  .btn:disabled { opacity: .55; }
  .fail { margin: 4px 4px 6px; padding: 10px 12px; border-radius: var(--radius); background: color-mix(in srgb,var(--ink) 5%,transparent); font-size: 13.5px; color: var(--ink-2); overflow-wrap: anywhere; }
  p { margin: 0 0 4px; }
  b { color: var(--del); font-weight: 600; }
  .fail div { display: flex; justify-content: flex-end; gap: 14px; margin-top: 10px; }
  .row { display: flex; align-items: baseline; gap: 12px; padding: 9px 10px; }
  .dim { opacity: .62; }
  .row span { flex: 1; min-width: 0; overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
  small, time { display: block; font-size: 13px; color: var(--ink-2); }
</style>
