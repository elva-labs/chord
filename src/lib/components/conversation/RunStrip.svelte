<script lang="ts">
  import { fromAction } from "svelte/attachments";
  import { continuedAfter, attemptState, attemptSignature, gateAttempts, resetTime, reviewLine } from "$lib/reviewAttempts";
  import { retryReview } from "$lib/conductor.svelte";
  import { tick, untrack } from "svelte";
  import { coversBrowser } from "$lib/browser.svelte";
  import type { Conversation } from "$lib/conversation.svelte";
  import { core, type GateStanding, type RunGateState, type RunSeen, type Team } from "$lib/core";
  import { overlayHoldsKeyboard } from "$lib/layout.svelte";
  import { clock } from "$lib/limits.svelte";
  import { allowRound, endRun, hadRun, leadGone, readRun, rereading, runs, seenOf, stepNow, unread, waive, workingOf } from "$lib/runs.svelte";
  import {
    allowedRound,
    approvals,
    builder,
    forYou,
    nextRound,
    holds,
    inAllowedRound,
    ordinal,
    past,
    planner,
    roundLine,
    roundOf,
    saying,
    shortLinks,
    unreadWork,
    waitingOnYou,
    type Step,
  } from "$lib/runSteps";
  import { byKey, byToken, modelLabel, select, sessionModelName } from "$lib/sessions.svelte";
  import { STEP_NAMES, trackOf } from "$lib/teamFlow";
  import { teamSummary } from "$lib/teams.svelte";
  import { linkOf, send, teamTakesNow } from "$lib/integrated.svelte";
  import { heldBefore, switchAsks } from "$lib/teamSwitch.svelte";
  import RunFollow from "../RunFollow.svelte";
  import TeamFlow from "../TeamFlow.svelte";
  import Icon from "./Icon.svelte";
  import Markdown from "./Markdown.svelte";
  import { windowDialog } from "$lib/windowDialogs.svelte";

  /**
   * The line above the composer for a team. Before the first message of a
   * session that will lead one, it is the team's flow: Plan and who plans,
   * the approvals of the plan, Build and who builds, the approvals of the
   * change, Hand over, or the team's summary where those do not fit.
   * Opened, it is the flow row by row, scrolling past a share of the
   * window so the composer stays in reach.
   *
   * From then on it is the run the session is in. Closed, one line: the
   * team's steps in order with the approvals between them, the one the run
   * is on marked, and who does what there; no step is marked while the lead
   * is not running. Opened, the team's flow top to
   * bottom with who stands on each step: the plan, which opens to its
   * text, each approval as it stands, which opens to the record behind it,
   * the builder and the hand over, with the lead's line of what it handed
   * over once it recorded the hand-over. An approval the lead kept for a later
   * change stands apart from one given on the change, with the lead's
   * reason on its row, naming the folder where it is judged in several, and
   * in its record. An approval that holds is waived from its row, saying
   * why in no more than the core takes, and one that waits for the user
   * from the closed line as well, where it is also allowed another round
   * with one click, which the lead is then told as from the user. A round
   * the user allowed is said on the closed line while it is read, on the
   * gate's row, and in its record. Where the run's lead has no row, the run
   * is ended from here once the user says so, and a refusal of either is
   * said where it was asked. A pick in the composer that leaves a run on
   * and not handed over, for another team, an agent or no agent, is asked
   * here the same way, worded for what was picked, and Cancel keeps all
   * as it was. The ask closes once the session is no longer at rest. A run taken up partway through a session says on its Build
   * row that it already holds the files changed before, until it has
   * built. A running lead that has been spoken to, whose
   * row says it leads a team and which is read to be in no run, says
   * nothing is held: that its run has ended and holds again from its next
   * start where this window read it in that run, and only that its run is
   * not running otherwise. A run the core cannot read, of a lead spoken to
   * whose row says it leads a team or of a session this window read in a
   * run, is said to be unreadable where nothing of it was read before. That
   * line opens to what it means for the work and the core's own words for
   * why, with a way to copy them.
   */
  interface Props {
    sessionKey: string;
    conversation: Conversation;
    active: boolean;
    /** The team the session will lead, until its first message. */
    picked: Team | null;
  }

  let { sessionKey, conversation, active, picked }: Props = $props();

  let previewOpen = $state(false);
  let room = $state<HTMLSpanElement | null>(null);
  let stops = $state<HTMLSpanElement | null>(null);
  /** The pre-send stops are wider than the line has room for. */
  let cramped = $state(false);

  $effect(() => {
    if (room === null || stops === null) return;
    const roomEl = room;
    const stopsEl = stops;
    const measure = () => (cramped = stopsEl.offsetWidth > roomEl.clientWidth);
    const watch = new ResizeObserver(measure);
    watch.observe(roomEl);
    watch.observe(stopsEl);
    measure();
    return () => watch.disconnect();
  });

  // Read again when the view comes into sight: a change to the files is
  // not told. Turns are watched by the store.
  $effect(() => {
    const key = sessionKey;
    if (active) untrack(() => void readRun(key));
  });

  let run = $derived(runs.of[sessionKey] ?? null);
  let open = $state(false);
  /** The gate whose waiver is being asked for, by id. */
  let waiving = $state<number | null>(null);
  let reason = $state("");
  let refused = $state<string | null>(null);
  /** What the gates showed when the user was asked why, which the waiver
      names: work that moves while they write is refused, and read again. */
  let seen: RunSeen | null = null;
  /** Why the core refused another round, and where it was asked: the
      closed line, or the gate's row. */
  let roundRefused = $state<{ gate: number; line: boolean; why: string } | null>(null);
  /** The gate another round is being allowed for, while the call is out:
      a second click then asks nothing. */
  let allowing = $state<number | null>(null);
  /** Whether the core answered the call `allowing` waits on: the gate is
      held until the run is read again, which shows the allowance. */
  let allowAnswered = $state(false);
  /** The gates whose waiver is out to the core, by id: each is waived
      once, however it is asked and wherever the popover is by then. */
  let waivePending = $state<number[]>([]);
  /** Whether the end of the run is out to the core. */
  let endingNow = $state(false);

  // The gates are held while the answer to an allowance is not yet in the
  // run the window shows.
  $effect(() => {
    if (allowing !== null && allowAnswered && !rereading.of[sessionKey]) allowing = null;
  });

  // After a refusal the next try names what the gates show then, which the
  // user has been shown alongside the reason.
  $effect(() => {
    if (refused === null || waiving === null || run === null) return;
    const shown = seenOf(run);
    untrack(() => (seen = shown));
  });
  /** The gate whose record is open, by id. */
  let record = $state<number | null>(null);
  /** Whether ending the run is being asked, and why the core refused it. */
  let ending = $state(false);
  let endRefused = $state<string | null>(null);
  /** A record's summary, or why the run cannot be read, was just copied. */
  let copied = $state(false);
  let copiedTimer: ReturnType<typeof setTimeout> | undefined;

  let working = $derived(run === null ? null : workingOf(run));
  let step = $derived<Step | null>(run === null ? null : stepNow(run));
  let baseSaid = $derived(run === null || working === null ? null : saying(run, step, working));
  let fallbackGate = $derived(run?.gates.find((g) => holds(g) && reviewLine(gateAttempts(run, g)) !== null) ?? null);
  let said = $derived(fallbackGate === null ? baseSaid : { who: fallbackGate.gate.who, what: reviewLine(gateAttempts(run, fallbackGate)) ?? "" });
  export function showingRun() {
    return picked === null && run !== null && said !== null;
  }

  let limit = $derived(run === null ? null : waitingOnYou(run));
  /** Whether the waiver being asked for was asked from the closed line. */
  let fromLine = $state(false);
  /** The plan's text is open. */
  let planOpen = $state(false);
  let gone = $derived(run !== null && leadGone(run));
  /** The team a running lead spoken to says it leads while it is read to
      be in no run. */
  let endedTeam = $derived.by(() => {
    if (run !== null || !(sessionKey in runs.of) || conversation.untouched) return null;
    if (linkOf(sessionKey)?.restarting) return null;
    const session = byKey(sessionKey);
    return session?.status === "running" ? session.team : null;
  });
  let endedWords = $derived(
    endedTeam === null
      ? ""
      : hadRun.has(sessionKey)
        ? `The run of ${endedTeam} has ended, so nothing is held. It holds again from this session's next start.`
        : `The run of ${endedTeam} is not running, so nothing is held.`,
  );
  /** Why the run of a session in a team cannot be read, as the core said
      it, where nothing of it was read before. */
  let unreadWhy = $derived.by(() => {
    const why = unread.of[sessionKey];
    if (run !== null || why === undefined) return null;
    const leads = !conversation.untouched && byKey(sessionKey)?.team != null;
    return leads || hadRun.has(sessionKey) ? why : null;
  });
  /** Whether why the run cannot be read is shown. */
  let whyOpen = $state(false);
  let endedOpen = $state(false);
  let shown = $derived(run?.gates.find((gate) => gate.gate.id === record) ?? null);

  const WORDS: Record<GateStanding, string> = {
    waiting: "Waiting",
    approved: "Approved",
    kept: "Approved, kept",
    outOfDate: "Out of date",
    waived: "Waived",
    notNeeded: "Not needed",
  };
  const ICONS: Record<GateStanding, string> = {
    waiting: "circle",
    approved: "check",
    // The approval's check inside the shield the lead's own acts carry, so
    // the shape tells it from an approval given on the change.
    kept: "shield",
    outOfDate: "circle",
    waived: "dash",
    notNeeded: "skip",
  };

  const when = (gate: RunGateState) => (gate.gate.when === "plan" ? "before building" : "before handing over");
  const at = (seconds: number) => clock(seconds * 1000);
  const times = (count: number) => (count === 1 ? "once" : count === 2 ? "twice" : `${count} times`);
  const base = (folder: string) => folder.split("/").at(-1);
  /** A reason as written, made to start a sentence where it follows a full stop. */
  const sentence = (text: string) => text.charAt(0).toLocaleUpperCase() + text.slice(1);
  /** Who kept a gate's approval, and in which folder where it is judged in several. */
  const keptBy = (gate: RunGateState) =>
    gate.kept !== null && gate.folders.length > 1 ? `Kept in ${base(gate.kept.folder)} by the lead` : "Kept by the lead";

  let field = $state<HTMLTextAreaElement | null>(null);
  let sheet = $state<HTMLDivElement | null>(null);
  /** Where the keyboard goes back to when a popover or the record closes. */
  let from: HTMLElement | null = null;

  /** How a stretch of the flow stands against the step the run is on. */
  function mark(of: Step): "done" | "live" | "todo" {
    if (step === of) return "live";
    return step !== null && past(step, of) ? "done" : "todo";
  }

  /** The stops of the run's team, over the gates that apply to the run. */
  let runStops = $derived(
    run === null
      ? []
      : trackOf({ ...run.run.team, gates: run.gates.filter((gate) => gate.standing !== "notNeeded").map(({ gate }) => ({ who: gate.who, when: gate.when })) }),
  );

  /** How a step's stop stands. */
  function stepState(name: string): "done" | "live" | "todo" {
    if (name === STEP_NAMES.plan) return mark("plan");
    if (name === STEP_NAMES.build) return mark("build");
    return step === "done" ? "done" : mark("handOver");
  }

  function track(when: "plan" | "change") {
    const at = run === null ? null : approvals(run, when);
    if (at === null) return null;
    const state = mark(when === "plan" ? "planGates" : "changeGates");
    const all = at.passed === at.of;
    const live = state === "live" || (limit !== null && limit.gate.when === when);
    const shown = live ? ("live" as const) : all && state === "done" ? ("done" as const) : ("todo" as const);
    return { state: shown, text: live ? `${at.passed} of ${at.of}` : `${at.of}` };
  }

  /** The gate the run is on now: the one being read, else the first that holds. */
  let current = $derived.by(() => {
    if (run === null || working === null || (step !== "planGates" && step !== "changeGates")) return null;
    const when = step === "planGates" ? "plan" : "change";
    const held = run.gates.filter((gate) => gate.gate.when === when && holds(gate));
    return (held.find((gate) => working.member(gate.gate.who)) ?? held[0])?.gate.id ?? null;
  });

  /** Whether the run has not come to a gate that was given nothing yet. */
  const later = (gate: RunGateState) =>
    step !== null &&
    gate.verdict === null &&
    gate.waiver === null &&
    gate.standing === "waiting" &&
    !past(step, gate.gate.when === "plan" ? "plan" : "build");

  /** Whether a gate's approver is at work on it, which only the stretch
      the run is on can be. */
  const reading = (gate: RunGateState) =>
    step === (gate.gate.when === "plan" ? "planGates" : "changeGates") &&
    holds(gate) &&
    !gate.atLimit &&
    working !== null &&
    working.member(gate.gate.who);

  const STAGE: Record<Step, string> = {
    plan: "Planning",
    planGates: "Approving the plan",
    build: "Building",
    changeGates: "Approving the change",
    handOver: "Handing over",
    done: "Done",
  };

  let fullLine = $derived(said === null ? "" : step === "done" && run?.handedOver
    ? `${said.what}: ${run.handedOver.line}`
    : `${said.who} ${said.what}`.trim());

  let nowEl = $state<HTMLSpanElement | null>(null);
  /** The bar has no room for its whole line. */
  let cut = $state(false);
  /** The bar says less than the whole line: cut off, or its links shortened. */
  let short = $derived(cut || (said !== null && `${said.who} ${shortLinks(said.what)}`.trim() !== fullLine));

  $effect(() => {
    void fullLine;
    if (nowEl === null) return;
    const el = nowEl;
    const measure = () => (cut = el.scrollWidth > el.clientWidth);
    const watch = new ResizeObserver(measure);
    watch.observe(el);
    measure();
    return () => watch.disconnect();
  });

  /** The closed line as it is read out: where the run is, then what is said. */
  let spoken = $derived.by(() => {
    if (run === null || said === null) return "";
    const at = step === "planGates" ? approvals(run, "plan") : step === "changeGates" ? approvals(run, "change") : null;
    const stage = step === null ? "" : `${STAGE[step]}${at === null ? "" : `, ${at.passed} of ${at.of}`}`;
    const steps = runStops.map(stop => stop.kind === "step" ? stop.name : `${stop.count} ${stop.when} approval${stop.count === 1 ? "" : "s"}`);
    return [stage, fullLine, steps.join(", ")].filter((part) => part !== "").join(". ");
  });

  function standing(gate: RunGateState): string {
    if (reading(gate)) return "Reading";
    if (later(gate)) return "";
    return WORDS[gate.standing];
  }

  function nodeIcon(gate: RunGateState): string {
    if (gate.standing === "waiting" || gate.standing === "outOfDate") return "shield";
    return ICONS[gate.standing];
  }

  /** What the builder runs on: what its session does, else the team's
      first choice for it. */
  let buildModel = $derived.by(() => {
    const title = run === null ? null : builder(run);
    if (run === null || title === null) return null;
    const started = (run.members ?? []).findLast((member) => member.agent === title);
    const session = started === undefined ? null : byToken(started.token);
    const running = session === null ? null : sessionModelName(session);
    if (running !== null) return running;
    const choice = run.run.team.members.find((member) => member.agent === title)?.models?.[0]?.model;
    return choice === undefined ? null : modelLabel(choice);
  });

  async function openPlan(event: MouseEvent) {
    from = event.currentTarget as HTMLElement;
    planOpen = true;
    await tick();
    sheet?.focus();
  }

  // A sheet left open is there again when its conversation comes back to
  // the front, and takes the keyboard after the composer has, unless
  // another dialog holds it.
  $effect(() => {
    if (!active) return;
    void tick().then(() => {
      if (!overlayHoldsKeyboard()) sheet?.focus();
    });
  });

  function closePlan() {
    planOpen = false;
    back();
  }

  function planKeys(event: KeyboardEvent) {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      closePlan();
    }
  }

  async function askWhy(gate: number, event: MouseEvent, line = false) {
    fromLine = line;
    from = event.currentTarget as HTMLElement;
    waiving = gate;
    reason = "";
    refused = null;
    seen = run === null ? null : seenOf(run);
    await tick();
    field?.focus();
  }

  /** Allows the gate another round for what the gates show now, and tells
      the lead as from the user, after its turn where it is at work. */
  async function anotherRound(gate: RunGateState, line = false) {
    if (run === null || allowing !== null) return;
    roundRefused = null;
    const lead = byToken(run.run.lead);
    allowing = gate.gate.id;
    allowAnswered = false;
    const said = await allowRound(sessionKey, gate.gate.id, seenOf(run));
    allowAnswered = true;
    if ("error" in said) {
      allowing = null;
      roundRefused = { gate: gate.gate.id, line, why: said.error };
      return;
    }
    if (lead !== null && !said.answered) send(lead.key, roundLine(gate));
  }

  function back() {
    const to = from;
    from = null;
    if (to?.isConnected) to.focus();
  }

  function cancelWaive() {
    waiving = null;
    refused = null;
    back();
  }

  async function askEnd(event: MouseEvent) {
    from = event.currentTarget as HTMLElement;
    ending = true;
    endRefused = null;
    await tick();
    endSheet?.querySelector<HTMLButtonElement>("[data-testid='gate-end-confirm']")?.focus();
  }

  function cancelEnd() {
    ending = false;
    back();
  }

  async function confirmEnd() {
    if (endingNow) return;
    endingNow = true;
    const said = await endRun(sessionKey).finally(() => (endingNow = false));
    if (said !== null) {
      endRefused = said;
      return;
    }
    ending = false;
    from = null;
  }

  function endKeys(event: KeyboardEvent) {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      if (asked !== null) cancelSwitch();
      else cancelEnd();
    }
  }

  let endSheet = $state<HTMLDivElement | null>(null);

  /** A pick in the composer that ends the run first, waiting for the
      user's word. */
  let asked = $derived(switchAsks.of[sessionKey] ?? null);

  // The ask takes the keyboard as it opens, and goes with the run.
  $effect(() => {
    if (asked === null) return;
    if (run === null) {
      delete switchAsks.of[untrack(() => sessionKey)];
      return;
    }
    untrack(() => {
      ending = false;
      endRefused = null;
      void tick().then(() => endSheet?.querySelector<HTMLButtonElement>("[data-testid='gate-end-confirm']")?.focus());
    });
  });

  // A pick that changes the team is made only at rest: the ask closes as
  // a turn starts or the session goes down.
  $effect(() => {
    if (asked !== null && !teamTakesNow(sessionKey)) delete switchAsks.of[untrack(() => sessionKey)];
  });

  function cancelSwitch() {
    delete switchAsks.of[sessionKey];
    document.querySelector<HTMLElement>(`[data-testid='composer-input']`)?.focus();
  }

  function confirmSwitch() {
    const ask = switchAsks.of[sessionKey];
    delete switchAsks.of[sessionKey];
    ask?.go();
  }

  /** How many files the run held from before the session took its team up,
      until it has built. */
  let before = $derived(run === null ? 0 : heldBefore(run.run.lead));

  async function copyWords(words: string) {
    await core().copyText(words);
    copied = true;
    clearTimeout(copiedTimer);
    copiedTimer = setTimeout(() => (copied = false), 1500);
  }

  async function submitWaive(event: SubmitEvent) {
    event.preventDefault();
    if (waiving === null || seen === null || reason.trim() === "" || waivePending.includes(waiving)) return;
    const gate = waiving;
    refused = null;
    waivePending = [...waivePending, gate];
    const said = await waive(sessionKey, gate, reason.trim(), seen).finally(() => (waivePending = waivePending.filter((id) => id !== gate)));
    // The user may have closed the popover meanwhile, or opened it for
    // another gate: only the popover that asked is answered.
    if (waiving !== gate) return;
    if (said !== null) {
      refused = said;
      return;
    }
    waiving = null;
    back();
  }

  function waiveKeys(event: KeyboardEvent) {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      cancelWaive();
    } else if (event.key === "Enter" && !event.shiftKey) {
      event.preventDefault();
      (event.currentTarget as HTMLElement).closest("form")?.requestSubmit();
    }
  }

  async function openRecord(gate: number, event: MouseEvent) {
    from = event.currentTarget as HTMLElement;
    record = gate;
    details = false;
    brief = false;
    copied = false;
    await tick();
    sheet?.focus();
  }

  function closeRecord() {
    record = null;
    back();
  }

  function sheetKeys(event: KeyboardEvent) {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      closeRecord();
    }
  }

  let details = $state(false);
  let brief = $state(false);

  function title(gate: RunGateState): string {
    const who = gate.gate.who;
    const plan = gate.gate.when === "plan";
    if (gate.standing === "waived") return `${who} ${when(gate)}: waived`;
    if (earlier(gate)) return `${who} ${when(gate)}: waived for an earlier ${plan ? "plan" : "change"}`;
    if (gate.standing === "notNeeded") return `${who} ${when(gate)}: not needed`;
    if (gate.verdict === null) return `${who} ${when(gate)}: waiting`;
    if (gate.verdict.approved && gate.standing === "kept") return `${who} approved an earlier change, kept by the lead`;
    if (gate.verdict.approved && gate.standing === "outOfDate") return `${who} approved an earlier ${plan ? "plan" : "change"}`;
    if (gate.verdict.approved) return `${who} approved the ${plan ? "plan" : "change"}`;
    return plan ? `${who} asked for changes to the plan` : `${who} asked for changes`;
  }

  /** What a verdict was given on: the plan by its version, or the change. */
  function reviewed(gate: RunGateState): string {
    if (gate.gate.when !== "plan") return "The change";
    return gate.verdict?.plan != null ? `Plan v${gate.verdict.plan}` : "The plan";
  }

  /** Whether the gate's waiver was given for an earlier plan or change, so
      it no longer passes the gate. */
  const earlier = (gate: RunGateState) => gate.waiver !== null && holds(gate);

  function summary(gate: RunGateState): string {
    const lines = [title(gate), ...gateAttempts(run, gate).map((a) => `${attemptSignature(a)} · ${a.state}. ${a.reason ?? ""}`)];
    if (gate.verdict !== null) {
      lines.push(reviewed(gate));
      if (gate.verdict.findings.trim() !== "") lines.push("", gate.verdict.findings.trim());
      if (gate.verdict.followUps.trim() !== "") lines.push("", "Follow-ups:", gate.verdict.followUps.trim());
      if (gate.kept !== null) lines.push("", `${keptBy(gate)}: ${gate.kept.reason}`);
    } else if (gate.waiver !== null && !earlier(gate)) {
      lines.push(`Waived: ${gate.waiver.reason}`);
    } else {
      lines.push(forYou(gate.reason));
    }
    return lines.join("\n");
  }

  /** The session that gave the verdict, where it still has a row. */
  let giver = $derived(shown?.verdict ? byToken(shown.verdict.token) : null);

  /** What a gate's row says of a round the user allowed: the one being
      read, or the approval it ended in. */
  function allowedSaid(gate: RunGateState): string | null {
    const round = allowedRound(gate);
    if (round === null) return null;
    if (holds(gate) && inAllowedRound(gate)) return `Round ${round}, allowed by you after it asked for changes ${times(round - 1)}`;
    if (gate.standing === "approved") return `Approved in a ${ordinal(round)} round you allowed`;
    return null;
  }

  /** The record's foot: how often the gate asked for changes, in the folder it asked most in where it is judged in several, and what puts its approval out of date. */
  let foot = $derived.by(() => {
    if (shown === null) return "";
    if (shown.standing === "waived") return `Out of date if ${shown.gate.when === "plan" ? "the plan" : "the work"} changes`;
    const asked = shown.folders.length > 1 ? `Asked for changes at most ${times(shown.asks)} in one folder` : `Asked for changes ${times(shown.asks)}`;
    const said = shown.asks > 0 ? [asked] : [];
    if (shown.standing === "approved") said.push(`Out of date if ${shown.gate.when === "plan" ? "the plan" : "the work"} changes`);
    else if (shown.standing === "kept") said.push("Out of date if the work changes again");
    return said.join(" · ");
  });

  function openSession() {
    if (giver === null) return;
    select(giver.key);
    record = null;
    from = null;
  }
</script>

<RunFollow {sessionKey} />

{#snippet waiveForm()}
  {const working = $derived(waiving !== null && waivePending.includes(waiving))}
  <form class="wpop" onsubmit={submitWaive} data-testid="gate-waive-ask">
    <label for="gate-why-{sessionKey}"><b>Why?</b></label>
    <textarea
      id="gate-why-{sessionKey}"
      bind:this={field}
      bind:value={reason}
      readonly={working}
      rows="2"
      maxlength={run?.reasonMost}
      onkeydown={waiveKeys}
      data-testid="gate-waive-why"></textarea>
    {#if refused !== null}<p class="refused" role="alert" data-testid="gate-waive-problem">{refused}</p>{/if}
    <div class="acts">
      <button type="button" class="quiet" onclick={cancelWaive}>Cancel</button>
      <button type="submit" class="primary" disabled={reason.trim() === "" || working} aria-busy={working ? "true" : undefined} data-testid="gate-waive-confirm">{working ? "Waiving…" : "Waive"}</button>
    </div>
  </form>
{/snippet}

{#snippet roundProblem()}
  <div class="wpop" data-testid="gate-round-ask">
    <p class="refused" role="alert" data-testid="gate-round-problem">{roundRefused?.why}</p>
    <div class="acts">
      <button type="button" class="quiet" onclick={() => (roundRefused = null)}>Close</button>
    </div>
  </div>
{/snippet}

{#snippet gateRow(gate: RunGateState)}
  <li class={["fr gt", gate.standing, { todo: later(gate), current: current === gate.gate.id }]} aria-current={current === gate.gate.id ? "step" : undefined} data-testid="gate-row" data-standing={gate.standing}>
    <span class="nd">
      {#if current === gate.gate.id}<i class="dot"></i>{:else}<Icon name={nodeIcon(gate)} size={13} />{/if}
    </span>
    <span class="k">{STEP_NAMES.approves}</span>
    <span class="w"><b>{gate.gate.who}</b>{#if gate.gate.touches?.length}<code title={gate.gate.touches.join(", ")}>{gate.gate.touches.join(", ")}</code>{/if}</span>
    <span class="e">
      {#if holds(gate) && gate.atLimit}
        <button type="button" class="wv" disabled={allowing !== null} onclick={() => void anotherRound(gate)} data-testid="gate-another-round">{allowing === gate.gate.id ? "Allowing…" : `Allow round ${nextRound(gate)}`}</button>
      {/if}
      {#if holds(gate)}
        <button type="button" class="wv" disabled={waivePending.includes(gate.gate.id)} onclick={(event) => void askWhy(gate.gate.id, event)} data-testid="gate-waive">{waivePending.includes(gate.gate.id) ? "Waiving…" : "Waive"}</button>
      {/if}
      <span class={["gv", { due: reading(gate) }]} data-testid="gate-standing">{standing(gate)}</span>
      {#if step !== null && standing(gate) === ""}<span class="sr">not yet</span>{/if}
      <button
        type="button"
        class="op"
        aria-label="The record of {gate.gate.who} {when(gate)}"
        onclick={(event) => void openRecord(gate.gate.id, event)}
        data-testid="gate-open"><Icon name="chev" size={12} /></button
      >
    </span>
    {#if gate.gate.added}<span class="gsub">Added by the lead</span>{/if}
    {#if gate.kept !== null}<span class="gsub wraps" data-testid="gate-kept">{keptBy(gate)}: {gate.kept.reason}</span>{/if}
    {#if reviewLine(gateAttempts(run, gate)) !== null}<span class="gsub wraps" data-testid="gate-fallback-line">{reviewLine(gateAttempts(run, gate))}</span>{/if}
    {#if holds(gate) && !gate.atLimit && gate.reason}
      <span class="gsub wraps">{forYou(gate.reason)}</span>
    {/if}
    {#if holds(gate) && gate.atLimit}<span class="gsub wraps" data-testid="gate-limit">{forYou(gate.reason)}</span>
    {:else if allowedSaid(gate) !== null}<span class="gsub" data-testid="gate-allowed">{allowedSaid(gate)}</span>
    {:else if roundOf(gate) !== null}<span class="gsub" data-testid="gate-round">{roundOf(gate)}</span>
    {:else if earlier(gate)}<span class="gsub" data-testid="gate-earlier">Waived by you for an earlier {gate.gate.when === "plan" ? "plan" : "change"}</span>{/if}
    {#if gate.folders.length > 1}
      {#each gate.folders as place (place.folder)}
        <span class="gsub" title={place.folder}><span class="place">{base(place.folder)}</span>: {place.atLimit ? "waits for you" : WORDS[place.standing].toLowerCase()}</span>
      {/each}
    {/if}
    {#if roundRefused !== null && roundRefused.gate === gate.gate.id && !roundRefused.line}{@render roundProblem()}{/if}
    {#if waiving === gate.gate.id && !fromLine}{@render waiveForm()}{/if}
  </li>
{/snippet}

{#snippet stateSaid(state: "done" | "live" | "todo")}
  {#if step !== null && state !== "live"}<span class="sr">{state === "done" ? "done" : "not yet"}</span>{/if}
{/snippet}

{#snippet node(state: "done" | "live" | "todo")}
  <span class="nd">{#if state === "done"}<Icon name="check" size={13} />{:else}<i class={["dot", { open: state === "todo" }]}></i>{/if}</span>
{/snippet}

{#if picked !== null}
  {const summed = $derived(teamSummary(picked))}
  <div class={["gbox", { open: previewOpen }]} data-testid="team-track">
    <div class="gbar">
      <button
        type="button"
        class="toggle"
        aria-expanded={previewOpen}
        aria-label="{picked.name}'s flow: {summed}"
        onclick={() => (previewOpen = !previewOpen)}
        title={summed}
        data-testid="team-track-toggle"
      >
        <span class="room" bind:this={room}>
          <span class={["trk", { cramped }]} bind:this={stops}>
            {#each trackOf(picked) as stop, index (index)}
              {#if index > 0}<i class="ln" aria-hidden="true"></i>{/if}
              {#if stop.kind === "step"}
                <span class="s" data-testid="team-track-stop">{stop.name}{#if stop.who !== null}<em>{stop.who}</em>{/if}</span>
              {:else}
                <span class="s g" title="{stop.count} {stop.count === 1 ? 'approval' : 'approvals'}" data-testid="team-track-stop"
                  ><Icon name="shield" size={12} />{stop.count}</span
                >
              {/if}
            {/each}
          </span>
          {#if cramped}<span class="sum" data-testid="team-track-summary">{summed}</span>{/if}
        </span>
      </button>
      <button type="button" class="tg" tabindex="-1" aria-hidden="true" onclick={() => (previewOpen = !previewOpen)}>
        <Icon name={previewOpen ? "down" : "upc"} size={12} />
      </button>
    </div>
    {#if previewOpen}
      <div class="preview"><TeamFlow team={picked} named={false} testid="team-track-flow" /></div>
    {/if}
  </div>
{:else if run !== null && said !== null}
  {const quiet = $derived(!open && step === "done" && said.what === "")}
  <div class={["gbox", { open, quiet, ask: limit !== null }]} data-part="run" data-tone={limit !== null ? "ask" : undefined} data-testid="gate-line" data-step={step ?? undefined}>
    <div class="gbar">
      <button
        type="button"
        class="toggle"
        aria-expanded={open}
        aria-label={spoken}
        onclick={() => (open = !open)}
        title={fullLine || spoken}
        data-testid="gate-line-toggle"
      >
        <span class="trk" data-testid="run-track">
          {#each runStops as stop, index (index)}
            {#if index > 0}<i class="ln" aria-hidden="true"></i>{/if}
            {#if stop.kind === "step"}
              {const state = $derived(stepState(stop.name))}
              <span class="s {state}" data-state={state}>{#if state === "done"}<Icon name="check" size={11} />{/if}<span>{stop.name}</span></span>
            {:else}
              {const at = $derived(track(stop.when))}
              {#if at !== null}
                <span class="s g {at.state}" data-state={at.state} data-testid="run-approvals-{stop.when}"
                  ><Icon name={at.state === "done" ? "check" : "shield"} size={at.state === "done" ? 11 : 12} /><span>{at.text}</span></span
                >
              {/if}
            {/if}
          {/each}
        </span>
        <span class="now" title={fullLine} bind:this={nowEl} data-testid="gate-line-why">{#if said.who !== ""}<b>{said.who}</b>{" "}{/if}{shortLinks(said.what)}</span>
      </button>
      {#if limit !== null && !open}
        <button type="button" class="wv shown" disabled={allowing !== null} onclick={() => void anotherRound(limit!, true)} data-testid="run-another-round">{allowing === limit!.gate.id ? "Allowing…" : `Allow round ${nextRound(limit!)}`}</button>
        <button type="button" class="wv shown" disabled={waivePending.includes(limit!.gate.id)} onclick={(event) => void askWhy(limit!.gate.id, event, true)} data-testid="run-waive">{waivePending.includes(limit!.gate.id) ? "Waiving…" : "Waive"}</button>
      {/if}
      {#if gone}
        <button
          type="button"
          class="end"
          aria-expanded={ending}
          onclick={(event) => void askEnd(event)}
          title="Its lead is closed: end the run here"
          data-testid="gate-line-end">End run</button
        >
      {/if}
      <span class="slot">
        {#if rereading.of[sessionKey]}
          <span class="reread" role="status" aria-label="Reading the run…" data-testid="run-rereading"></span>
        {/if}
      </span>
      <button type="button" class="tg" tabindex="-1" aria-hidden="true" onclick={() => (open = !open)}>
        <Icon name={open ? "down" : "upc"} size={12} />
      </button>
    </div>
    {#if roundRefused !== null && roundRefused.line}{@render roundProblem()}{/if}
    {#if waiving !== null && fromLine}{@render waiveForm()}{/if}
    {#if asked !== null}
      <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
      <div class="wpop" role="group" aria-labelledby="gate-end-{sessionKey}" bind:this={endSheet} onkeydown={endKeys} data-testid="gate-end-ask">
        <p id="gate-end-{sessionKey}"><b>End this run?</b> {asked.begins}</p>
        <div class="acts">
          <button type="button" class="quiet" onclick={cancelSwitch} data-testid="gate-end-cancel">Cancel</button>
          <button type="button" class="primary" onclick={confirmSwitch} data-testid="gate-end-confirm">{asked.button}</button>
        </div>
      </div>
    {:else if ending}
      <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
      <div class="wpop" role="group" aria-labelledby="gate-end-{sessionKey}" bind:this={endSheet} onkeydown={endKeys} data-testid="gate-end-ask">
        <p id="gate-end-{sessionKey}"><b>End this run?</b> Its approvals no longer hold. They hold again if its lead is started again.</p>
        {#if endRefused !== null}<p class="refused" role="alert" data-testid="gate-end-problem">{endRefused}</p>{/if}
        <div class="acts">
          <button type="button" class="quiet" onclick={cancelEnd} data-testid="gate-end-cancel">Cancel</button>
          <button type="button" class="primary" onclick={() => void confirmEnd()} disabled={endingNow} data-testid="gate-end-confirm">{endingNow ? "Ending…" : "End run"}</button>
        </div>
      </div>
    {/if}
    {#if open}
      {#if short && (said.who || unreadWork(run))}
        <div class="detail" data-testid="gate-line-whole">{fullLine}</div>
      {/if}
      <ol class="flow" aria-label="The run's steps" data-testid="gate-rows">
        <li class={["fr", { todo: step !== null && mark("plan") === "todo" }]} aria-current={mark("plan") === "live" ? "step" : undefined} data-testid="run-step-plan">
          {@render node(mark("plan"))}
          <span class="k">{STEP_NAMES.plan}{@render stateSaid(mark("plan"))}</span>
          <span class="w"><b>{planner(run) ?? "Lead"}</b>{#if run.plan?.version}<span>v{run.plan.version}</span>{/if}</span>
          <span class="e">
            {#if run.plan?.text}<button type="button" class="link" onclick={(event) => void openPlan(event)} data-testid="run-plan-open">Open</button>{/if}
          </span>
        </li>
        {#each run.gates.filter((gate) => gate.gate.when === "plan") as gate (gate.gate.id)}{@render gateRow(gate)}{/each}
        <li class={["fr", { todo: step !== null && mark("build") === "todo" }]} aria-current={mark("build") === "live" ? "step" : undefined} data-testid="run-step-build">
          {@render node(mark("build"))}
          <span class="k">{STEP_NAMES.build}{@render stateSaid(mark("build"))}</span>
          <span class="w"><b>{builder(run) ?? "Lead"}</b>{#if buildModel !== null}<span>{buildModel}</span>{/if}</span>
          <span class="e">{step !== null && mark("build") === "todo" ? "after the plan" : ""}</span>
          {#if before > 0 && mark("build") !== "done" && step !== "done"}<span class="gsub" data-testid="run-build-before"
              >Already holds the {before === 1 ? "1 file" : `${before} files`} changed before the team joined</span
            >{/if}
        </li>
        {#each run.gates.filter((gate) => gate.gate.when === "change") as gate (gate.gate.id)}{@render gateRow(gate)}{/each}
        <li class={["fr", { todo: step !== null && step !== "done" && mark("handOver") === "todo" }]} aria-current={step === "handOver" ? "step" : undefined} data-testid="run-step-hand-over">
          {@render node(step === "done" ? "done" : mark("handOver"))}
          <span class="k">{STEP_NAMES.hand}{@render stateSaid(step === "done" ? "done" : mark("handOver"))}</span>
          <span class="w">{#if run.handedOver}<b>Lead</b><span>{at(run.handedOver.at)}</span>{/if}</span>
          <span class="e"></span>
          {#if run.handedOver}<span class="gsub wraps" data-testid="run-hand-over-line">Handed over: {run.handedOver.line}</span>{/if}
        </li>
      </ol>
    {/if}
  </div>
{:else if unreadWhy !== null}
  <div class={["gbox", { open: whyOpen }]} data-testid="gate-line-unread">
    <div class="gbar">
      <button
        type="button"
        class="toggle lone"
        aria-expanded={whyOpen}
        onclick={() => (whyOpen = !whyOpen)}
        title="The team's run can't be read"
        data-testid="gate-line-unread-toggle"
      >
        <span class="shield"><Icon name="shield" size={13} /></span>
        <span class="now" data-testid="gate-line-unread-why">The team's run can't be read</span>
      </button>
      <button type="button" class="tg" tabindex="-1" aria-hidden="true" onclick={() => (whyOpen = !whyOpen)}>
        <Icon name={whyOpen ? "down" : "upc"} size={12} />
      </button>
    </div>
    {#if whyOpen}
      <div class="because">
        <p>Until it can be read, nothing is approved: this session's pushes, pull requests and the sessions it starts are refused, and its goal waits.</p>
        <p class="raw" data-testid="gate-line-unread-detail">{unreadWhy}</p>
        <button type="button" class="quiet copy" onclick={() => void copyWords(unreadWhy!)} data-testid="gate-line-unread-copy"
          ><Icon name={copied ? "check" : "copy"} size={12} /><span aria-live="polite">{copied ? "Copied" : "Copy details"}</span></button
        >
      </div>
    {/if}
  </div>
{:else if endedTeam !== null}
  <div class="gbox quiet" data-testid="gate-line-ended">
    <div class="gbar">
      <button type="button" class="toggle lone" aria-expanded={endedOpen} title={endedWords} onclick={() => (endedOpen = !endedOpen)}>
        <span class="shield"><Icon name="shield" size={13} /></span>
        <b>Approvals</b>
        <span class="now why" data-testid="gate-line-ended-why">{endedWords}</span>
        <Icon name={endedOpen ? "down" : "upc"} size={12} />
      </button>
    </div>
    {#if endedOpen}<div class="detail" data-testid="ended-detail">{endedWords}</div>{/if}
  </div>
{/if}

{#if planOpen && run?.plan}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="scrim" {@attach windowDialog(closePlan)} onclick={closePlan} {@attach fromAction(coversBrowser)}>
    <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
    <div
      class="sheet"
      role="dialog"
      aria-modal="true"
      aria-labelledby="run-plan-{sessionKey}"
      tabindex="-1"
      bind:this={sheet}
      onclick={(event) => event.stopPropagation()}
      onkeydown={planKeys}
      data-testid="run-plan"
    >
      <div class="head">
        <h2 id="run-plan-{sessionKey}">Plan v{run.plan.version}</h2>
        <button type="button" class="quiet copy" onclick={closePlan}>Close</button>
      </div>
      <Markdown text={run.plan.text} flat />
    </div>
  </div>
{/if}

{#if shown !== null}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="scrim" {@attach windowDialog(closeRecord)} onclick={closeRecord} {@attach fromAction(coversBrowser)}>
    <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
    <div
      class="sheet"
      role="dialog"
      aria-modal="true"
      aria-labelledby="gate-record-{sessionKey}"
      tabindex="-1"
      bind:this={sheet}
      onclick={(event) => event.stopPropagation()}
      onkeydown={sheetKeys}
      data-testid="gate-record"
    >
      <div class="head">
        <span class="gs {shown.standing}"><Icon name={ICONS[shown.standing]} size={14} /></span>
        <h2 id="gate-record-{sessionKey}">{title(shown)}</h2>
        <button type="button" class="quiet copy" onclick={() => void copyWords(summary(shown!))} data-testid="gate-record-copy"
          ><Icon name={copied ? "check" : "copy"} size={12} /><span aria-live="polite">{copied ? "Copied" : "Copy summary"}</span></button
        >
      </div>
      {#if shown.waiver !== null}
        <p class="note" data-testid="gate-record-waiver">
          <b>Waived by you{earlier(shown) ? ` for an earlier ${shown.gate.when === "plan" ? "plan" : "change"}` : ""}, {at(shown.waiver.at)}.</b>
          {sentence(shown.waiver.reason)}
        </p>
      {/if}
      {#if shown.kept !== null}
        <p class="note" data-testid="gate-record-keep"><b>Kept by the lead, {at(shown.kept.at)}.</b> {sentence(shown.kept.reason)}</p>
      {/if}
      {#if shown.verdict !== null}
        {const verdict = $derived(shown.verdict)}
        <p class="what">
          <Icon name={verdict.plan !== null ? "file" : "branch"} size={13} />
          <b>{reviewed(shown)}</b>
          <span>· {at(verdict.at)}</span>
        </p>
        {const allowedAt = $derived(shown.allowedAt === undefined ? shown.allowances?.at(-1)?.at : shown.allowedAt)}
        {const round = $derived(allowedRound(shown))}
        {#if allowedAt != null && round !== null}
          <p class="note plain" data-testid="gate-record-allowed">
            <b>You allowed a {ordinal(round)} round, {at(allowedAt)}.</b>
            It asked for changes {times(round - 1)} before it.
          </p>
        {/if}
        <p class="vd" data-testid="gate-record-verdict">
          {#if shown.standing === "kept"}
            <b>Approved on an earlier change.</b> No reviewer has seen the change since; the lead kept the approval for it.
          {:else}
            <b>{shown.standing === "outOfDate" ? "Out of date." : verdict.approved ? "Approved." : "Asked for changes."}</b>
            {forYou(shown.reason)}
          {/if}
        </p>
        {#if verdict.findings.trim() !== ""}
          <p class="sub">Findings</p>
          <p class="find" data-testid="gate-record-findings">{verdict.findings.trim()}</p>
        {/if}
        {#if verdict.followUps.trim() !== ""}
          <p class="sub">Follow-ups, needing no second look</p>
          <p class="find" data-testid="gate-record-follow-ups">{verdict.followUps.trim()}</p>
        {/if}
        <button type="button" class="fold" aria-expanded={details} onclick={() => (details = !details)} data-testid="gate-record-details">
          <span class={["chev", { turned: details }]}><Icon name="chev" size={12} /></span>Details
        </button>
        {#if details}
          <table class="rec">
            <tbody>
              <tr><th>Reviewed</th><td><code>{verdict.on.slice(0, 7)}</code>{#if verdict.folder !== null}<span class="m">{" · in "}<code>{verdict.folder}</code></span>{/if}</td></tr>
              {#if shown.kept !== null}
                <tr><th>Kept for</th><td><code>{shown.kept.on.slice(0, 7)}</code><span class="m">{" · in "}<code>{shown.kept.folder}</code></span></td></tr>
              {/if}
              <tr><th>Agent</th><td data-testid="gate-record-agent">{verdict.agent}</td></tr>
              <tr>
                <th>Brief</th>
                <td>
                  {#if brief}<p class="brief">{verdict.brief}</p>{/if}
                  <button type="button" class="link" onclick={() => (brief = !brief)}>{brief ? "Hide" : "Show"}</button>
                </td>
              </tr>
              <tr><th>Time</th><td>{at(verdict.at)}</td></tr>
            </tbody>
          </table>
        {/if}
      {:else if shown.standing !== "waived"}
        <p class="vd">{forYou(shown.reason)}</p>
      {/if}
      {#if gateAttempts(run, shown).length > 0}
        {const attempts = $derived(gateAttempts(run, shown))}
        {const current = $derived(attempts.at(-1)!)}
        {const waits = $derived(current.state === "limited" || current.state === "held")}
        <section class="review-record" data-testid="gate-attempts">
          {#if waits}
            <p><b>{reviewLine(attempts)}</b></p>
            {#each attempts.filter((a) => a.limitedAt != null || a.state === "limited" || a.state === "superseded") as attempt (attempt.token)}
              <p data-testid="gate-attempt">{attemptSignature(attempt)} · {attempt.resetsAt === null ? "Reset time unknown" : `Reset ${resetTime(attempt.resetsAt)}`}</p>
            {/each}
            <button type="button" class="btn" data-testid="gate-retry-review" onclick={() => { const row = byKey(sessionKey); if (row) void retryReview(row.project, current.lead, current.token); }}>Retry review</button>
          {:else}
            <p><b>{current.state === "completed" ? "Reviewed by" : "Reviewing on"} {attemptSignature(current)}</b></p>
            <p>Round {current.scope.round} · Reads only</p>
            {#if continuedAfter(attempts)}<p>{continuedAfter(attempts)}</p>{/if}
          {/if}
        </section>
      {/if}
      {#if shown.gate.added}
        <p class="what"><Icon name="shield" size={13} /><span>Added by the lead.</span></p>
      {/if}
      {#if foot !== "" || giver !== null}
        <div class="foot">
          <span data-testid="gate-record-foot">{foot}</span>
          {#if giver !== null}
            <button type="button" class="btn" onclick={openSession} data-testid="gate-record-session">
              Open session
            </button>
          {/if}
        </div>
      {/if}
    </div>
  </div>
{/if}

<style>
  .review-record { border-top: 1px solid var(--rule); padding-top: 12px; color: var(--ink-2); font-size: 12px; line-height: 1.5; }
  .review-record p { margin: 0; }
  .review-record .btn { margin-top: 10px; }
  .gbox {
    container: strip / inline-size;
    position: relative;
    max-width: 740px;
    margin: 0 auto 6px;
    border-radius: calc(var(--radius) + 5px);
    background: var(--field-bg);
    box-shadow: inset 0 0 0 1px var(--divider, var(--rule));
    font-family: var(--chrome);
  }

  .gbox.ask {
    box-shadow: inset 0 0 0 1px var(--accent);
  }

  .gbox.quiet {
    background: none;
    box-shadow: none;
  }

  .gbar {
    display: flex;
    align-items: center;
    gap: 6px;
    padding-right: 6px;
    height: calc(32px * max(1, var(--text-scale, 1)));
  }

  .gbox.open .gbar {
    border-bottom: 1px solid var(--divider, var(--rule));
  }

  .toggle {
    container: line / inline-size;
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 10px;
    height: 100%;
    padding: 0 4px 0 8px;
    border: 0;
    border-radius: calc(var(--radius) + 5px);
    background: none;
    font: inherit;
    font-size: var(--conv-meta);
    letter-spacing: normal;
    text-transform: none;
    color: var(--ink-2);
    white-space: nowrap;
    text-align: left;
    cursor: pointer;
  }

  .toggle.lone {
    gap: 8px;
    padding-left: 12px;
  }

  /* Why the run cannot be read: the core's words, whole and to be taken. */
  .because {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 6px;
    padding: 8px 12px 10px;
    font-size: var(--conv-small);
    line-height: 1.45;
    color: var(--ink-2);
  }

  .because p {
    margin: 0;
  }

  .because .raw {
    align-self: stretch;
    max-height: 20vh;
    overflow-y: auto;
    font-family: var(--mono);
    font-size: var(--conv-meta);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    user-select: text;
    color: var(--ink);
  }

  .because .copy {
    margin-left: 0;
    padding: 0;
  }

  .shield {
    flex: none;
    color: var(--ink-3);
  }

  .quiet .toggle b {
    color: var(--ink-3);
    font-weight: 500;
  }

  .detail {
    padding: 4px 12px 8px;
    font-size: var(--conv-meta);
    overflow-wrap: anywhere;
    color: var(--ink);
  }

  .why::before {
    content: "·";
    margin-right: 8px;
    color: var(--ink-3);
  }

  .trk {
    flex: none;
    display: flex;
    align-items: center;
  }

  .s {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    height: 20px;
    padding: 0 8px;
    border-radius: calc(var(--radius) * 4);
    box-shadow: inset 0 0 0 1px var(--rule);
    font-size: var(--label-size);
    letter-spacing: var(--label-track-fine);
    text-transform: var(--label-case);
    color: var(--ink-3);
    font-variant-numeric: tabular-nums;
  }

  .s.g {
    padding: 0 7px 0 5px;
  }

  .s em {
    font-style: normal;
    color: var(--ink-2);
    text-transform: none;
    letter-spacing: 0;
  }

  .room {
    position: relative;
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    overflow: hidden;
  }

  /* At their own width always, so they can be measured against the room. */
  .room .trk {
    width: max-content;
  }

  .room .trk.cramped {
    position: absolute;
    visibility: hidden;
  }

  .sum {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .preview {
    max-height: 40vh;
    overflow-y: auto;
    padding: 6px 12px 8px;
  }

  .s.done {
    color: var(--ink-2);
  }

  .s.done :global(svg) {
    color: var(--add);
  }

  .s.live {
    color: var(--accent);
    background: var(--accent-soft);
    box-shadow: inset 0 0 0 1px var(--accent);
  }

  .ln {
    width: 8px;
    height: 1px;
    background: var(--rule-strong);
  }

  /* The closed strip is one line high: a long line is cut here, and is
     whole on hover and in the opened steps. */
  .now {
    flex: 1 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--ink);
  }

  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }

  .slot {
    flex: none;
    width: 12px;
    height: 12px;
  }

  .reread {
    display: block;
    height: 100%;
    border: 1.5px solid var(--rule-strong);
    border-top-color: var(--ink-2);
    border-radius: 50%;
    opacity: 0;
    animation: reread-in 0.2s ease 0.8s forwards;
  }

  @media (prefers-reduced-motion: no-preference) {
    .reread {
      animation: reread-in 0.2s ease 0.8s forwards, spin 1s linear infinite;
    }
  }

  @keyframes spin {
    to { transform: rotate(1turn); }
  }

  @keyframes reread-in {
    to {
      opacity: 1;
    }
  }

  .now b {
    font-weight: 600;
  }

  @container strip (max-width: 620px) {
    .s.done { padding-inline: 5px; }
    .s.done span { display: none; }
    /* A plan approval still has the entire build and hand-over ahead. */
    .gbar:has(.wv) .trk:has(.live ~ .todo ~ .todo) > :not(.live),
    .gbar:has(.end) .trk:has(.todo) > :not(.live) { display: none; }
  }

  @container strip (max-width: 430px) {
    .toggle > .trk:has(.live) > :not(.live),
    .toggle > .trk:not(:has(.live, .done)) {
      display: none;
    }
  }

  /* The action labels can leave less room than the strip width suggests. */
  @container line (max-width: 260px) {
    .toggle > .trk:has(.live) > :not(.live) { display: none; }
  }

  /* Keep the actions at chrome size even with large conversation text. */
  .gbar .wv,
  .gbar .end {
    font-size: min(var(--conv-meta), 13px);
  }

  @container strip (max-width: 500px) {
    .gbar:has(.wv) { gap: 4px; }
    .gbar:has(.wv) .toggle { gap: 6px; padding-right: 0; }
    .gbar:has(.wv) .s { letter-spacing: normal; padding-inline: 4px; }
    .gbar .wv, .gbar .end { padding-inline: 5px; font-size: min(var(--conv-meta), 12px); }
    .gbar:has(.end) .wv { padding-inline: 3px; }
    .gbar:has(.end):has(.wv) { gap: 2px; padding-right: 2px; }
    .gbar:has(.end) .wv, .gbar:has(.wv) .end { font-size: 11px; }
  }

  @container strip (max-width: 430px) {
    .fr.gt .e {
      grid-column: 2 / -1;
      flex-wrap: wrap;
    }
  }

  .gbar .tg {
    flex: none;
    display: grid;
    place-items: center;
    padding: 4px;
    color: var(--ink-3);
  }

  .end {
    flex: none;
  }

  .flow {
    /* What a step's mark paints to hide the line behind it: the box's fill
       over the card's paint, and that fill taken onto the surface for the
       ring, which needs a plain colour. */
    --bgc: linear-gradient(var(--field-bg), var(--field-bg)), var(--paint-surface, var(--surface));
    --ring: color-mix(in srgb, var(--field-bg), var(--surface));
    margin: 0;
    padding: 4px 8px 6px;
    list-style: none;
  }

  .fr {
    position: relative;
    display: grid;
    grid-template-columns: 18px 76px minmax(0, 1fr) auto;
    column-gap: 10px;
    align-items: center;
    min-height: 28px;
    font-size: var(--conv-small);
    color: var(--ink-2);
  }

  .fr.gt {
    min-height: 26px;
  }

  .nd {
    grid-column: 1;
    grid-row: 1;
    align-self: stretch;
    display: grid;
    place-items: center;
    color: var(--ink-3);
  }

  /* The rail that joins the steps, from the middle of the first node to
     the middle of the last. */
  .fr::before {
    content: "";
    position: absolute;
    left: 8.5px;
    top: 0;
    bottom: 0;
    width: 1px;
    background: var(--rule-strong);
  }

  .fr:first-child::before {
    top: 14px;
  }

  .fr:last-child::before {
    bottom: calc(100% - 14px);
  }

  .nd > :global(*) {
    position: relative;
    background: var(--bgc);
    box-shadow: 0 0 0 2px var(--ring);
  }

  .dot {
    width: 9px;
    height: 9px;
    border-radius: 50%;
  }

  .nd > .dot {
    background: var(--accent);
  }

  .nd > .dot.open {
    background: var(--bgc);
    box-shadow:
      inset 0 0 0 1.5px var(--ink-3),
      0 0 0 3px var(--ring);
  }

  li:not(.gt) .nd > :global(svg),
  .approved .nd {
    color: var(--add);
  }

  .k {
    font-weight: 600;
    color: var(--ink);
    white-space: nowrap;
    letter-spacing: var(--label-track-fine);
    text-transform: var(--label-case);
  }

  :global(:root:not([data-look="modern"])) .k {
    font-size: var(--label-size);
    font-weight: normal;
  }

  .gt .k {
    font-weight: 400;
    color: var(--ink-3);
  }

  .w {
    display: flex;
    align-items: baseline;
    gap: 7px;
    min-width: 0;
    white-space: nowrap;
    overflow: hidden;
    color: var(--ink-3);
  }

  .w b {
    min-width: 0;
    flex: 0 1 auto;
    overflow: hidden;
    text-overflow: ellipsis;
    font-weight: 500;
    color: var(--ink);
  }

  .w code {
    flex: 0 1000 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .todo .k,
  .todo .w b,
  .notNeeded .w b {
    color: var(--ink-3);
  }

  .e {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: var(--conv-meta);
    color: var(--ink-3);
    white-space: nowrap;
  }

  .e .link {
    padding: 1px 6px;
  }

  .wv {
    flex: none;
    font-size: var(--conv-meta);
  }

  .e .wv {
    opacity: 0;
  }

  .fr:hover .wv,
  .current .wv,
  .e .wv:focus-visible,
  .fr:has(.wpop) .wv {
    opacity: 1;
  }

  .gv {
    color: var(--ink-2);
  }

  .gv.due {
    color: var(--accent);
  }

  .approved .gv {
    color: var(--add);
  }

  .notNeeded .gv {
    color: var(--ink-3);
  }

  .op {
    display: grid;
    place-items: center;
    padding: 2px 4px;
    color: var(--accent);
  }

  .gsub {
    grid-column: 3 / -1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--conv-meta);
    line-height: 1.4;
    color: var(--ink-3);
  }

  /* A line of the lead's own words, the hand-over or why an approval was
     kept, is shown whole in the opened steps: the closed strip cuts it. */
  .gsub.wraps {
    white-space: normal;
    overflow-wrap: anywhere;
  }

  .place {
    color: var(--ink-2);
  }

  button {
    border: 0;
    background: none;
    font: inherit;
    letter-spacing: normal;
    text-transform: none;
    cursor: pointer;
  }

  .wv,
  .end,
  .btn {
    padding: 1px 7px;
    border-radius: var(--radius-sm);
    box-shadow: inset 0 0 0 1px var(--rule-strong);
    color: var(--ink);
    white-space: nowrap;
  }

  .wv:hover,
  .end:hover,
  .btn:hover {
    background: var(--surface-2);
  }

  .wpop {
    position: absolute;
    z-index: 6;
    right: 8px;
    bottom: calc(100% + 4px);
    width: min(300px, calc(100% - 16px));
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin: 0;
    padding: 11px 12px 12px;
    border-radius: calc(var(--radius) + 2px);
    background: var(--paint-surface);
    box-shadow:
      0 0 0 1px var(--divider, var(--rule)),
      0 12px 32px color-mix(in srgb, black 24%, transparent);
    font-size: var(--conv-small);
    color: var(--ink-2);
  }

  .wpop p {
    margin: 0;
  }

  .wpop b {
    color: var(--ink);
    font-weight: 600;
  }

  textarea {
    min-height: 54px;
    padding: 6px 8px;
    border: 0;
    border-radius: var(--radius);
    background: var(--surface-2);
    box-shadow: inset 0 0 0 1px var(--rule);
    font: inherit;
    color: var(--ink);
    resize: vertical;
  }

  textarea:focus {
    outline: none;
    box-shadow: inset 0 0 0 1px var(--accent);
  }

  .refused {
    margin: 0;
    color: var(--del);
  }

  .acts {
    display: flex;
    justify-content: flex-end;
    gap: 6px;
  }

  .acts button {
    height: calc(26px * max(1, var(--text-scale, 1)));
    padding: 0 10px;
    border-radius: var(--radius);
    font-weight: 500;
  }

  .primary {
    background: var(--accent);
    color: var(--surface);
  }

  .primary:disabled {
    opacity: 0.45;
    cursor: default;
  }

  .quiet {
    color: var(--ink-2);
  }

  .quiet:hover {
    color: var(--ink);
  }

  .scrim {
    position: fixed;
    inset: 0;
    z-index: 20;
    display: flex;
    align-items: flex-start;
    justify-content: center;
    padding-top: 10vh;
    background: color-mix(in srgb, var(--bg) 70%, transparent);
  }

  .sheet {
    width: min(560px, calc(100vw - 48px));
    max-height: 80vh;
    overflow: auto;
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 16px 18px 14px;
    border-radius: calc(var(--radius) * 2);
    background: var(--paint-surface, var(--surface));
    box-shadow:
      0 0 0 1px var(--divider, var(--rule)),
      0 18px 48px color-mix(in srgb, black 35%, transparent);
    font-family: var(--chrome);
    font-size: var(--conv-small);
    line-height: 1.5;
    color: var(--ink-2);
    outline: none;
  }

  .head {
    display: flex;
    align-items: center;
    gap: 9px;
  }

  h2 {
    flex: 1;
    min-width: 0;
    margin: 0;
    font-size: calc(var(--conv-size) + 0.5px);
    font-weight: 600;
    color: var(--ink);
    overflow-wrap: anywhere;
  }

  .copy {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    font-size: var(--conv-meta);
    white-space: nowrap;
  }

  .sheet p {
    margin: 0;
  }

  .what {
    display: flex;
    align-items: center;
    gap: 7px;
    color: var(--ink-2);
  }

  .what b {
    color: var(--ink);
    font-weight: 600;
  }

  .vd,
  .note {
    padding: 10px 12px;
    border-radius: var(--radius);
    background: var(--surface-2);
    color: var(--ink-2);
    overflow-wrap: anywhere;
  }

  /* A round the user allowed is said in a line of its own, not boxed as
     a waiver or a keep is, since it passes nothing. */
  .note.plain {
    padding: 12px 0 13px;
    background: none;
  }

  .vd b,
  .note b {
    color: var(--ink);
  }

  .sub {
    font-size: var(--conv-meta);
    color: var(--ink-3);
  }

  .find,
  .brief {
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    color: var(--ink);
  }

  .sheet .fold {
    align-self: flex-start;
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 0;
    color: var(--ink-2);
  }

  .chev {
    display: grid;
    transition: transform 120ms ease;
  }

  .chev.turned {
    transform: rotate(90deg);
  }

  .rec {
    width: 100%;
    border-collapse: collapse;
  }

  .rec th {
    width: 96px;
    padding: 5px 12px 5px 0;
    text-align: left;
    font-weight: 400;
    color: var(--ink-3);
    vertical-align: top;
    white-space: nowrap;
  }

  .rec td {
    padding: 5px 0;
    color: var(--ink);
    vertical-align: top;
    overflow-wrap: anywhere;
  }

  .rec tr + tr th,
  .rec tr + tr td {
    border-top: 1px solid var(--divider, var(--rule));
  }

  .m {
    color: var(--ink-2);
  }

  code {
    font-family: var(--mono);
    font-size: var(--conv-fine);
    padding: 1px 5px;
    border-radius: var(--radius-sm);
    background: var(--surface-2);
  }

  .link {
    padding: 0;
    color: var(--accent);
  }

  .foot {
    display: flex;
    align-items: center;
    gap: 8px;
    padding-top: 12px;
    border-top: 1px solid var(--divider, var(--rule));
    font-size: var(--conv-meta);
    color: var(--ink-3);
  }

  .foot .btn {
    margin-left: auto;
    height: calc(26px * max(1, var(--text-scale, 1)));
    padding: 0 10px;
  }
</style>
