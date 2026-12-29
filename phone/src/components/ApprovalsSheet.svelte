<script lang="ts">
  /**
   * A team's run over the conversation of its lead or a member: the run
   * from its plan to its hand-over, and in the same sheet the plan, what an
   * approver said, and the user's answer where its approval waits for them.
   * Each view opened over another is a step of the back stack.
   *
   * An answer names what is on screen, and is taken only a moment after
   * that last changed. The sheet closes once the computer has taken it, if
   * the user is still where they gave it.
   */
  import { onMount, tick, untrack } from "svelte";
  import { SETTLE } from "$lib/components/AskChoices.svelte";
  import Icon from "$lib/components/conversation/Icon.svelte";
  import Markdown from "$lib/components/conversation/Markdown.svelte";
  import type { Approvals } from "../approvals.svelte";
  import { phone, type ListedSession, type TeamRunSummary } from "../phone";
  import type { Place } from "../place.svelte";
  import { restTaps } from "../rest";
  import { covered } from "../route.svelte";
  import { screen } from "../screen.svelte";
  import { askedLine, flowOf, moment, nextRound, open as isOpen, reading, standingWords, waiveLeaves, type Shown } from "../teamRun";

  interface Props {
    page: Place;
    store: Approvals;
    run: TeamRunSummary;
    /** The run is over, or its lead is gone. */
    ended: boolean;
    /** The session on screen. */
    token: string;
    /** The computer's sessions, and what it is called. */
    sessions: readonly ListedSession[];
    place: string;
    /** The computer tells the run now, and takes answers. */
    live: boolean;
    /** Why it does not, once that is known. */
    away: string | null;
    lastSeen: number | undefined;
    openSession: (token: string) => void;
  }

  let { page, store, run, ended, token, sessions, place, live, away, lastSeen, openSession }: Props = $props();

  let sheet = $state<HTMLElement | null>(null);
  let heading = $state<HTMLElement | null>(null);
  const path = $derived(page.run ?? ["run"]);
  const view = $derived(path[path.length - 1]);
  const kind = $derived(view.split(":")[0]);
  const id = $derived(Number(view.split(":")[1]));

  const detail = $derived(store.detail);
  const waiting = $derived(ended ? [] : store.waiting(run));
  const shown = $derived<Shown>({ run, waiting, gates: detail?.gates ?? null, sessions, live });
  const member = (agent: string | null) => {
    if (agent === null) return run.lead;
    const of = sessions.filter(({ teamRun }) => teamRun?.lead === run.lead && teamRun.agent === agent);
    return (of.find(({ running }) => running) ?? of[0])?.token;
  };
  const elsewhere = (to: string | undefined) => (to !== undefined && to !== token && sessions.some((row) => row.token === to) ? to : null);
  const flow = $derived(flowOf(shown, { hasPlanText: detail?.plan != null, builder: elsewhere(member(run.builder)) }));

  const summary = $derived(run.approvals.find((approval) => approval.id === id));
  const gate = $derived(detail?.gates.find((known) => known.id === id));
  const wait = $derived(waiting.find((approval) => approval.id === id));
  const reads = $derived(live && summary !== undefined && reading(run, summary, sessions));
  const stands = $derived(summary && standingWords(shown, summary));
  const what = $derived(summary?.when === "plan" ? "the plan" : "the change");
  /** Who to go to: the one reading, else the one whose words these are. */
  const reviewer = $derived.by(() => {
    if (!summary) return null;
    const verdict = gate?.verdict?.token;
    return elsewhere(!reads && sessions.some((row) => row.token === verdict) ? verdict : member(summary.who));
  });
  /** What the lead tells the approver, where it has asked for the round. */
  const tells = $derived(sessions.find((row) => row.token === run.lead)?.conduct?.find((ask) => ask.kind === "gate" && ask.gate === id)?.prompt);

  const busy = $derived(store.busy?.gate === id ? store.busy : null);
  const problem = $derived(store.problems[id]);
  const draft = $derived(store.draft(id));
  const length = $derived([...(draft?.reason.trim() ?? "")].length);
  const most = $derived(detail?.reasonMost ?? 500);
  const takes = $derived(live && !ended && wait !== undefined && gate !== undefined && gate.atLimit && isOpen(gate) && store.busy === null && store.lost === null && !store.behind);
  /** The round a press would allow, by what the press is an answer to. */
  const round = $derived(nextRound(gate ?? wait ?? { rounds: 0, allowed: 0 }));

  const keyboard = $derived(screen.insets.keyboard ?? 0);
  let height = $state(0);
  /** The keyboard leaves no room for the buttons under the words. */
  const low = $derived(kind === "waive" && keyboard > 0 && height - keyboard - screen.insets.top < 240);

  const title = $derived(
    kind === "run" ? run.team
      : kind === "plan" ? "Plan"
      : kind === "hand" ? "Hand over"
      : kind === "waive" ? `Waive ${summary?.who ?? "the approver"}’s approval`
      : summary?.who ?? "Approval",
  );
  const beside = $derived(
    kind === "plan" ? (detail?.plan ? moment(detail.plan.at) : "")
      : kind === "hand" ? (run.handedOver ? moment(run.handedOver.at) : "")
      : kind === "gate" && stands && stands.mark !== "yours" && stands.words !== "Not yet" ? stands.words : "",
  );

  // What is pressed is what stood there for a moment: another view, another
  // state of the work and a problem that came up all start it again.
  let armed = $state(false);
  $effect(() => {
    void view; void gate?.seen; void store.busy; void problem;
    armed = false;
    const timer = setTimeout(() => { armed = true; }, SETTLE);
    return () => clearTimeout(timer);
  });

  // Work that has changed is read on the approval, and waived from there.
  $effect(() => {
    if (kind === "waive" && store.moved === id) untrack(up);
  });

  // What is typed, or why it was not taken, stays in sight as the keyboard
  // takes its room.
  $effect(() => {
    void height;
    if (kind !== "waive" || (keyboard === 0 && !problem)) return;
    const why = problem !== undefined;
    void tick().then(() => {
      const body = sheet?.querySelector<HTMLElement>(".body");
      const field = body?.querySelector("textarea");
      if (!body || !field) return;
      const under = field.getBoundingClientRect().bottom - body.getBoundingClientRect().bottom + 6;
      body.scrollTop = why ? body.scrollHeight : Math.max(0, body.scrollTop + under);
    });
  });

  function go(next: string[] | null) {
    restTaps("page");
    page.run = next;
  }

  /** Back to the view under this one, or from an approval opened straight
      from the conversation to the run it is of. */
  function up() {
    go(path.length > 1 ? path.slice(0, -1) : ["run"]);
  }

  function look(to: string) {
    if (to.startsWith("gate:")) store.forgive(Number(to.slice(5)));
    go([...path, to]);
  }

  function startWaiver() {
    if (!armed || !takes || !gate) return;
    store.begin(id, gate.seen);
    go([...path, `waive:${id}`]);
  }

  async function decide(reason: string | null) {
    if (!armed || !takes || !gate) return;
    const from = page.run;
    const seen = reason === null ? gate.seen : draft?.seen;
    if (seen === undefined) return;
    if (!(await store.decide(phone(), token, { gate: id, seen, reason }, place))) return;
    // Someone who went on is not taken back.
    if (page.run === from) go(null);
  }

  // One step of the back stack for each view.
  const steps: (() => void)[] = [];
  function cover(depth: number) {
    while (steps.length > depth) steps.pop()!();
    while (steps.length < depth) {
      const at = steps.length;
      steps.push(covered(() => {
        steps.length = Math.min(steps.length, at);
        go(at === 0 ? null : path.slice(0, at));
      }));
    }
  }
  $effect(() => {
    const depth = path.length;
    untrack(() => cover(depth));
  });

  /** The keyboard's place follows the view, and goes back to the line that
      opened the one left. */
  let last: string[] | null = null;
  $effect(() => {
    const now = path;
    const was = last;
    last = now;
    void tick().then(() => {
      if (page.run === null) return;
      const line = was && was.length > now.length ? sheet?.querySelector<HTMLElement>(`[data-go="${was[now.length]}"]`) : null;
      const field = kind === "waive" ? sheet?.querySelector<HTMLElement>("textarea") : null;
      (line ?? field ?? heading)?.focus({ preventScroll: true });
    });
  });

  onMount(() => {
    const from = document.activeElement;
    return () => {
      cover(0);
      if (from instanceof HTMLElement && from.isConnected && from !== document.body) from.focus({ preventScroll: true });
      else document.querySelector<HTMLElement>("[data-testid='run-line']")?.focus({ preventScroll: true });
    };
  });

  function pressed(event: KeyboardEvent) {
    if (event.key === "Escape") {
      event.preventDefault();
      go(path.length > 1 ? path.slice(0, -1) : null);
    } else if (event.key === "Tab") {
      const among = [...(sheet?.querySelectorAll<HTMLElement>("button:not(:disabled), textarea, a[href]") ?? [])];
      const at = among.indexOf(document.activeElement as HTMLElement);
      const next = at === -1 ? (event.shiftKey ? among.length - 1 : 0) : at + (event.shiftKey ? -1 : 1);
      event.preventDefault();
      among[(next + among.length) % among.length]?.focus();
    }
  }
</script>

<svelte:window onkeydown={pressed} bind:innerHeight={height} />

{#snippet mark(of: string)}
  <span class={["nd", of]} aria-hidden="true">
    {#if of === "done"}<Icon name="check" size={15} />{:else if of === "waived"}<Icon name="dash" size={15} />{:else}<i></i>{/if}
  </span>
{/snippet}

<button class="shade" tabindex="-1" aria-label="Close" data-testid="run-sheet-shade" onclick={() => go(null)}></button>
<div bind:this={sheet} class={["sheet", { typing: keyboard > 0, low, refused: problem !== undefined }]} role="dialog" aria-modal="true" aria-labelledby="run-sheet-title" tabindex="-1" data-testid="run-sheet" data-view={kind} data-armed={armed ? "" : undefined}>
  <div class="grip"></div>
  <div class="hd" data-testid="run-sheet-title-row">
    {#if kind !== "run"}<button class="bk" aria-label={kind === "waive" ? "Back to the approval" : "Back to the run"} data-testid="run-back" onclick={up}><Icon name="back" size={20} /></button>{/if}
    <h2 id="run-sheet-title" bind:this={heading} tabindex="-1" dir="auto">{title}</h2>
    {#if beside}<span data-testid="run-beside">{beside}</span>{/if}
  </div>
  {#if ended}
    <p class="note" role="status" data-testid="run-ended">This run has ended on {place}. This is how it stood last.</p>
  {:else if away && kind === "run"}
    <p class="note" data-testid="run-away">{away}{lastSeen ? ` This is how it stood at ${moment(lastSeen)}.` : ""}</p>
  {/if}

  {#if kind === "run"}
    <div class="body">
      {#each flow as row (row.key)}
        {#snippet inside()}
          {@render mark(row.mark)}
          <span class="w"><span class="n">{#if row.stage}<b>{row.name}</b>{:else}{row.name}{/if}{#if row.sub}{" "}<em>{row.sub}</em>{/if}</span>
          {#if row.standing}<span class={["s", { you: row.mark === "yours" }]}>{row.standing}</span>{/if}</span>
        {/snippet}
        {#if row.pane || row.session}
          <button class={["fl", row.mark]} data-go={row.pane ?? row.key} data-testid="run-row" onclick={() => (row.pane ? look(row.pane) : openSession(row.session!))}>
            {@render inside()}<span class="go"><Icon name="chev" size={14} /></span>
          </button>
        {:else}
          <div class={["fl", row.mark]} data-testid="run-row">{@render inside()}<span class="go"></span></div>
        {/if}
      {/each}
    </div>
    {#if live && store.failed && !detail}<p class="note" role="status" data-testid="run-unread">The plan and what was asked for could not be read. Trying again…</p>{/if}
  {:else if kind === "plan"}
    <div class="body dt">{#if detail?.plan}<Markdown text={detail.plan.text} />{:else}{@render unread()}{/if}</div>
  {:else if kind === "hand"}
    <div class="body dt">{#if run.handedOver}<Markdown text={run.handedOver.line} />{:else}<p class="q">Not handed over yet.</p>{/if}</div>
  {:else if summary === undefined}
    <div class="body dt"><p class="q">This approval is no longer part of the run.</p></div>
  {:else if kind === "gate"}
    <div class="body dt" data-testid="approval-detail">
      {#if gate}
        {#if gate.standing === "waived" && gate.waiver}
          <p class="q">Waived by you at {moment(gate.waiver.at)}: “{gate.waiver.reason}”</p>
        {:else if gate.standing === "notNeeded"}
          <p class="q">This run needs no approval of {what} from {gate.who}.</p>
        {/if}
        {#if gate.standing === "kept"}
          <p class="q">Approved an earlier version.</p>
          {#if gate.kept}<p>Kept by the lead: {gate.kept.reason}</p>{/if}
        {:else if gate.standing === "outOfDate" && gate.verdict?.approved && !gate.atLimit}
          <p class="q">Approved an earlier version.</p>
          <p>{summary.when === "plan" ? "The plan" : "The change"} is different now, so it needs a new look.</p>
        {:else if gate.standing === "approved"}
          <p class="q">Approved {what}{gate.asks > 0 ? ` in round ${gate.asks + 1}` : ""}.</p>
        {:else if gate.standing !== "notNeeded"}
          <p class="q">{askedLine(gate, reads)}</p>
        {/if}
        {#if gate.verdict?.findings}<Markdown text={gate.verdict.findings} />{/if}
        {#if gate.verdict?.followUps}<p class="q">For later:</p><Markdown text={gate.verdict.followUps} />{/if}
        {#if gate.folders.length > 1}
          <ul class="q">{#each gate.folders as folder, i (i)}<li>{folder.name ?? "A folder"}: {folder.atLimit ? "asked for changes" : ({ waiting: "not approved yet", outOfDate: "out of date", approved: "approved", kept: "approved, kept", waived: "waived", notNeeded: "not needed" })[folder.standing]}</li>{/each}</ul>
        {/if}
      {:else}
        {#if wait}<p class="q">Asked for changes {wait.asks <= wait.rounds ? `${wait.asks} of ${wait.rounds} times` : `${wait.asks} times`}.</p>{/if}
        {@render unread()}
      {/if}
      {#if wait && tells}<p class="q">The lead tells it, for round {round}:</p><Markdown text={tells} />{/if}
    </div>
    {@render said()}
    {#if wait}
      <div class="acts">
        <button class="act" disabled={!takes} data-testid="approval-waive" onclick={startWaiver}>Waive…</button>
        <button class="act primary" disabled={!takes} data-testid="approval-allow" onclick={() => void decide(null)}>{busy ? "Allowing…" : `Allow round ${round}`}</button>
      </div>
    {/if}
    {#if reviewer}<button class="ses" data-testid="approval-session" onclick={() => openSession(reviewer)}>Open {summary.who}’s session</button>{/if}
  {:else}
    <div class="body dt">
      {#if (wait && draft) || busy}
        <p class="q">{waiveLeaves(run, id, summary.when)} Your reason is kept with the run.</p>
        <textarea rows="2" aria-label="Why?" placeholder="Why?" readonly={busy !== null} value={draft?.reason ?? ""} data-testid="waive-reason"
          oninput={(event) => store.type(id, event.currentTarget.value)}></textarea>
        {#if length > most * 0.9}<p class={["q", { over: length > most }]} role="status">{length} of {most} characters</p>{/if}
      {:else if wait}
        <p class="q" role="status">Look at the approval again before you waive it.</p>
      {:else}
        <p class="q" role="status">This approval no longer waits for you.</p>
      {/if}
      {@render said()}
    </div>
    <div class="acts">
      <button class="act" disabled={busy !== null} data-testid="waive-cancel" onclick={up}>{(wait && draft) || busy ? "Cancel" : "Back"}</button>
      {#if (wait && draft) || busy}<button class="act primary" disabled={!takes || length === 0 || length > most} data-testid="waive-send" onclick={() => void decide(draft?.reason ?? "")}>{busy ? "Waiving…" : "Waive"}</button>{/if}
    </div>
  {/if}
  <button class="close" data-testid="run-close" onclick={() => go(null)}>Close</button>
</div>

{#snippet unread()}
  {#if live}<p class="q" role="status">{store.failed ? "This could not be read. Trying again…" : "Reading…"}</p>
  {:else}<p class="q">What was said shows when {place} is back.</p>{/if}
{/snippet}

{#snippet said()}
  {#if problem}<p class="problem" role="alert" data-testid="approval-problem">{problem}</p>
  {:else if wait && !live && !ended}<p class="note" role="status" data-testid="approval-away">{away ? `${away} Answer when it is back.` : `Connecting to ${place}… Answer when it is connected.`}</p>{/if}
{/snippet}

<style>
  .shade { position: fixed; inset: 0; z-index: 5; border: 0; background: rgb(0 0 0 / 0.32); }

  .sheet {
    position: fixed;
    left: 0;
    right: 0;
    bottom: 0;
    z-index: 6;
    max-height: min(76vh, calc(100dvh - var(--inset-top) - 60px));
    display: flex;
    flex-direction: column;
    padding: 6px var(--inset-right) calc(max(var(--inset-bottom), var(--inset-keyboard)) + 10px) var(--inset-left);
    border-radius: 18px 18px 0 0;
    background: var(--surface);
    color: var(--ink);
    box-shadow: 0 -8px 28px -12px rgb(0 0 0 / 0.4);
  }

  .sheet:focus, h2:focus { outline: none; }
  .grip { flex: none; align-self: center; width: 36px; height: 4px; margin: 4px 0 8px; border-radius: 2px; background: var(--rule-strong); }

  .hd { flex: none; display: flex; align-items: center; gap: 8px; min-height: 44px; padding: 0 20px 4px; }
  h2 { flex: 1; min-width: 0; margin: 0; font-size: 1rem; font-weight: 600; overflow: hidden; overflow-wrap: anywhere; display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 2; line-clamp: 2; }
  .hd span { flex: none; max-width: 50%; font-size: .8125rem; color: var(--ink-2); }
  .bk { flex: none; display: inline-flex; align-items: center; justify-content: center; width: 48px; height: 48px; margin: -2px -6px -2px -14px; border: 0; background: none; color: var(--ink); }

  .note { flex: none; margin: 0 20px 8px; font-size: .84375rem; line-height: 1.4; color: var(--ink-2); }
  .problem { flex: none; margin: 4px 20px 6px; font-size: .875rem; line-height: 1.4; color: var(--del); }
  .body { overflow-y: auto; min-height: 0; overscroll-behavior: contain; }

  .fl { position: relative; display: flex; align-items: center; gap: 12px; width: 100%; min-height: 48px; padding: 4px 16px 4px 20px; border: 0; background: none; color: inherit; font: inherit; font-size: .9375rem; text-align: left; }
  button.fl:active { background: var(--surface-2); }
  .nd { flex: none; width: 16px; height: 16px; display: inline-flex; align-items: center; justify-content: center; color: var(--ink-3); }
  .nd.done { color: var(--add); }
  .nd i { width: 9px; height: 9px; border-radius: 50%; background: var(--accent); }
  .nd.todo i { background: none; box-shadow: inset 0 0 0 1.5px var(--ink-3); }
  .nd.yours i { width: 11px; height: 11px; background: none; box-shadow: inset 0 0 0 2px var(--accent); }
  /* The line from one mark to the next, half of it in each row. */
  .fl::before, .fl::after { content: ""; position: absolute; left: 27.5px; width: 1px; height: calc(50% - 9px); background: var(--rule-strong); }
  .fl::before { top: 0; }
  .fl::after { bottom: 0; }
  .fl:first-child::before, .fl:last-child::after { display: none; }
  /* How it stands goes under the name where the two have no room side by side. */
  .w { flex: 1; min-width: 0; display: flex; flex-wrap: wrap; align-items: baseline; column-gap: 12px; }
  .n { flex: 1 1 auto; max-width: 100%; overflow-wrap: anywhere; display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 2; line-clamp: 2; overflow: hidden; }
  .n b { font-weight: 600; }
  .n em { margin-left: 3px; font-style: normal; font-size: .84375rem; color: var(--ink-2); }
  .s { flex: none; max-width: 100%; font-size: .84375rem; color: var(--ink-2); }
  .s.you { color: var(--accent); font-weight: 600; }
  .fl.todo .n, .fl.todo .n b { color: var(--ink-2); font-weight: 400; }
  .go { flex: none; width: 14px; color: var(--ink-3); }

  .dt { padding: 0 20px 6px; font-size: .9375rem; line-height: 1.5; overflow-wrap: anywhere; }
  .dt p { margin: 0 0 10px; }
  .dt .q { color: var(--ink-2); font-size: .84375rem; }
  .dt ul { margin: 0 0 10px; padding-left: 20px; }
  .dt .over { color: var(--del); }
  .dt :global(.md) { margin-bottom: 10px; }
  .dt .note, .dt .problem { margin: 4px 0 6px; }

  textarea { display: block; width: 100%; box-sizing: border-box; margin-bottom: 6px; padding: 10px 12px; border: 1px solid var(--rule-strong); border-radius: var(--radius); background: var(--field-bg); color: var(--ink); font: inherit; font-size: 16px; resize: none; }

  .acts { flex: none; display: flex; flex-wrap: wrap; gap: 8px; padding: 6px 20px 2px; }
  .act { flex: 1 1 0; min-width: min-content; min-height: 48px; padding: 4px 12px; border: 0; border-radius: var(--radius); background: none; box-shadow: inset 0 0 0 1px var(--rule-strong); color: var(--ink); font: inherit; font-size: .9375rem; font-weight: 500; white-space: nowrap; }
  .act.primary { background: var(--accent); box-shadow: none; color: var(--surface); }
  .act:active:not(:disabled) { background: var(--surface-2); }
  .act.primary:active:not(:disabled) { background: color-mix(in srgb, var(--accent) 78%, var(--ink)); }
  .act:disabled { opacity: .5; }
  .ses { flex: none; min-height: 48px; padding: 0 16px 0 20px; border: 0; background: none; color: var(--accent); font: inherit; font-size: .9375rem; text-align: left; }

  /* For a reader of the screen and a keyboard, who have no place outside
     the sheet to press. */
  .close { position: absolute; right: 12px; top: 8px; min-height: 44px; padding: 0 12px; border: 0; border-radius: var(--radius); background: var(--surface-2); color: var(--ink); font: inherit; }
  .close:not(:focus-visible) { width: 1px; min-height: 0; height: 1px; padding: 0; overflow: hidden; clip-path: inset(50%); }

  /* On its side, or over the keyboard, a phone is low. */
  @media (max-height: 500px) { .sheet { max-height: calc(100dvh - var(--inset-top) - 8px); } }
  /* Why an answer was not taken leaves room for what was asked for. */
  @media (max-height: 700px) { .sheet.refused { max-height: calc(100dvh - var(--inset-top) - 8px); } }
  .sheet.typing { max-height: calc(100dvh - var(--inset-top) - 8px); }

  /* The button stands beside the title, whose arrow cancels. */
  .sheet.low { display: grid; grid-template: "hd acts" auto "note note" auto "body body" minmax(0, 1fr) / minmax(0, 1fr) auto; height: calc(100dvh - var(--inset-top)); max-height: none; padding-top: 4px; }
  .low .grip, .low .acts [data-testid="waive-cancel"] { display: none; }
  .low .hd { grid-area: hd; }
  .low h2 { -webkit-line-clamp: 1; line-clamp: 1; }
  .low > .note { grid-area: note; }
  .low .acts { grid-area: acts; align-self: center; padding: 0 20px 0 0; }
  .low .body { grid-area: body; }
</style>
