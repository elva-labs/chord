import { flushSync } from "svelte";
import { reopen } from "$lib/reopen.svelte";
import { dismissedOutages, reviewerOutages } from "$lib/reviewers.svelte";
import { pluginMark } from "$lib/pluginStarts.svelte";
import { resetHints, wasShown } from "$lib/hints.svelte";
import { reviewTakeovers } from "$lib/reviewTakeovers.svelte";
import { Conversation, type Part } from "$lib/conversation.svelte";
import { describeMadeUp } from "../madeUpHarness";
import { madeUp } from "../madeUpHarness";
import { afterEach, beforeEach, describe, expect, it, onTestFinished, vi } from "vitest";
import { chordAccount } from "$lib/chordAccount.svelte";
import { cameOnScreen, forgetSeen, resetSeen, seenAt } from "$lib/seen.svelte";
import { keepLine, lineFor, rereadLines, takeLine } from "$lib/continuedLines";
import {
  keepForNext,
  answer,
  cancelSignIn,
  compact,
  configure,
  conversationOf,
  follow,
  followHeldRun,
  readsOnlyNext,
  goBack,
  undoGoBack,
  goOnAfterLimit,
  goOnIfCold,
  handleOf,
  heard,
  lead,
  leadFromHere,
  teamTakesNow,
  interrupt,
  lastWords,
  launch,
  leftUnsent,
  linkFor,
  openPage,
  takeLeftUnsent,
  listenIntegrated,
  startMode,
  readAgain,
  endedAway,
  keptHandle,
  reattach,
  retakeConversations,
  reply,
  resetIntegrated,
  resume,
  updateLine,
  resumeWhole,
  review,
  run,
  send,
  linkOf,
  sendNow,
  sendNowBlocked,
  signIn,
  startAgain,
  onTheirWay,
  stopCommand,
  takeBack,
  takeBackCommand,
  takesMessage,
  trust,
  turnReadsOnly,
  unspoken,
  workAs,
  waitsOn,
  waitsFor,
} from "$lib/integrated.svelte";
import { going, lineage, resetGoingOn, wentOn, wholeOf } from "$lib/goingOn.svelte";
import {
  GO_ON,
  MARGIN,
  choose as chooseResume,
  continueAfterLimit,
  look,
  resetAutoResume,
  resumesWords,
} from "$lib/autoResume.svelte";
import {
  carriedBy,
  carries as carriesNote,
  GOING_ON_END,
  GOING_ON_HEAD,
  ownImages as ownImagesOf,
  spoken as spokenWords,
  typedWords,
  unansweredNote,
} from "$lib/instructions";
import { leftOutOf, resetSenders, typedOf, WORKBENCH } from "$lib/senders.svelte";
import type { HarnessId, IntegratedImage } from "$lib/core";
import { stateWord } from "$lib/orchestrator.svelte";
import { beganHere, heldBefore, startsFromHere, takenUpOf } from "$lib/teamSwitch.svelte";
import { setAgentsOn, switches } from "$lib/switches.svelte";
import { readsOnlyByHand, resetReadsOnly, turnedByHand } from "$lib/readsOnly.svelte";
import { forgetAgentRow, keepLastAgent, lastAgent, resetSessionAgents, startAs } from "$lib/sessionAgents.svelte";
import {
  userStarted,
  isStopping,
  agentNamed,
  byKey,
  close,
  create,
  openPast,
  startLike,
  stopSession,
  isMine,
  loadRemembered,
  markUnread,
  noted,
  onlyAPlace,
  onScreenNow,
  onWaiting,
  renamed,
  reopened,
  runningByToken,
  reset as resetSessions,
  sessions,
  started as startedTerminal,
  ended as endedTerminal,
  label,
  midTurn,
  movedForward,
  otherWayFor,
  reopenOtherWay,
  reopeningRow,
  byToken,
  launch as launchTerminal,
  viewed,
  exact,
  belled,
  wake,
  sessionModelName,
  lastActive,
  compactsAt,
  goesOnAt,
  toldFor,
} from "$lib/sessions.svelte";
import { holdMode, keepMode, keepMost, modeOf, mostOf, resetModes, terminalEnded } from "$lib/sessionModes";
import { resetModels, ranOn } from "$lib/sessionModels";
import { adoptLastChosen, anyChosen, chosenFor, lastChosen, resetLastChosen } from "$lib/lastChosen.svelte";
import { choose } from "$lib/settingChoices";
import { create as createShell, forOwner, reset as resetShells } from "$lib/terminals.svelte";
import { conductor, resetConductor, startedFor } from "$lib/conductor.svelte";
import { attention, resetAttention } from "$lib/attention.svelte";
import { applyDetect, describeHarnesses, resetHarnesses } from "$lib/harness.svelte";
import { adoptWorkflows, defaultWorkflow, reset as resetWorkflows, unknowWorkflows } from "$lib/workflows.svelte";
import { adoptAccounts, reset as resetAccounts } from "$lib/accounts.svelte";
import { orchestratorPrompt } from "$lib/workflowInstructions";
import { dropWaiting, resetTerminalWork, sendWaitingNow, waitingFor } from "$lib/terminalWork.svelte";
import { limitsOf, resetLimits } from "$lib/limits.svelte";
import { catalogName, catalogOf, resetCatalogs } from "$lib/modelCatalog.svelte";
import { backstopFor, backstopsOn, compactAt, resetCompactAt } from "$lib/compactAt.svelte";
import { fakeIntegrated, type FakeIntegrated, type FakeIntegratedOptions } from "../fakeIntegrated";

const PROJECT = "/home/ada/dev/demo";

let fake: FakeIntegrated;

/** The terminal side of the fake core, made new for each test. */
const pty = {
  spawned: [] as { session?: string; mode?: string; agent?: string }[],
  written: [] as [string, string][],
  killed: [] as string[],
  onWrite: (_id: string, _data: string) => {},
};
let stopListening = () => {};

/** The fake core behind the seam, its integrated sessions scripted. */
async function install(options: FakeIntegratedOptions = {}) {
  fake = fakeIntegrated(options);
  (window as unknown as { __CHORD_CORE__: unknown }).__CHORD_CORE__ = {
    integratedStart: async (start: Parameters<FakeIntegrated["start"]>[0]) => fake.start(start),
    integratedTrustStatus: async () => { throw new Error("no such method: integrated_trust_status"); },
    integratedTrust: async (trusted: Parameters<FakeIntegrated["trust"]>[0]) => fake.trust(trusted),
    signIn: (options: Parameters<FakeIntegrated["signIn"]>[0]) => fake.signIn(options),
    signInCancel: async (id: string) => fake.signInCancel(id),
    integratedSend: async (
      id: string,
      message: string,
      text: string,
      images?: never[],
      answering?: string[],
    ) => fake.send(id, message, text, images, answering),
    integratedInterrupt: async (id: string) => fake.interrupt(id),
    integratedSendNow: async (id: string) => fake.sendNow(id),
    integratedWithdraw: async (id: string, message: string) => fake.withdraw(id, message),
    integratedRun: async (id: string, command: string, text: string, offered?: boolean) =>
      fake.run(id, command, text, offered),
    integratedStopCommand: async (id: string, command: string) => fake.stopCommand(id, command),
    integratedCompact: async (id: string, instructions?: string) => fake.compact(id, instructions),
    integratedReview: async (id: string, target: Parameters<FakeIntegrated["review"]>[1]) => fake.review(id, target),
    integratedSignIn: async (id: string, server: string) => fake.serverSignIn(id, server),
    integratedAnswer: async (id: string, request: string, choice: never, message?: string, mark?: string) =>
      fake.answer(id, request, choice, message, mark),
    integratedReply: async (id: string, request: string, answers: string[][] | null, mark?: string) =>
      fake.reply(id, request, answers, mark),
    integratedConfigure: async (id: string, settings: never) => fake.configure(id, settings),
    integratedSnapshot: async (id: string) => fake.snapshot(id),
    integratedHistory: async (options: Parameters<FakeIntegrated["history"]>[0]) =>
      fake.history(options),
    integratedStop: async (id: string) => fake.stop(id),
    onIntegratedEvent: async (handler: Parameters<FakeIntegrated["subscribe"]>[0]) =>
      fake.subscribe(handler),
    projectInfo: async (path: string) => ({ path, name: "demo", repository: path, isGit: true }),
    transcriptsMany: async (projects: string[]) => projects.map(() => []),
    // A terminal session: what each spawn asked for, what was typed to a
    // pty, and which were killed.
    spawn: async (options: { session?: string }) => {
      pty.spawned.push(options);
      return { ptyId: `pty-${100 + pty.spawned.length}`, sessionId: options.session ?? null };
    },
    write: async (id: string, data: string) => {
      pty.written.push([id, data]);
      pty.onWrite(id, data);
    },
    kill: async (id: string) => {
      pty.killed.push(id);
    },
  };
  stopListening = await listenIntegrated();
}

const settled = () => new Promise((resolve) => setTimeout(resolve, 0));

/** The texts of the row's messages, in the order sent. */
const userTextsOf = (key: string) =>
  conversationOf(key)
    .order.map((id) => conversationOf(key).messages[id]?.text)
    .filter((text) => text !== undefined);

/** An integrated row, started, with its conversation's id known. */
async function started(options: { prompt?: string; resumedFrom?: string; agent?: HarnessId } = {}) {
  const session = create(
    PROJECT,
    options.resumedFrom ?? null,
    options.agent ?? "claude-code",
    null,
    options.prompt ?? null,
    null,
    null,
    undefined,
    "integrated",
  );
  await launch(session.key);
  return { session: byKey(session.key)!, key: session.key, handle: handleOf(session.key)! };
}

/** What the agent said in the main thread, block by block. */
function agentTexts(conversation: ReturnType<typeof conversationOf>): string[] {
  return conversation.entries.flatMap((entry) =>
    entry.kind === "agent"
      ? entry.parts.flatMap((part) => (part.kind === "text" ? [part.text] : []))
      : [],
  );
}

/** A past conversation as its transcript reads back: a question, a call
    and an answer, a minute apart, on the model it ran on. */
function written(at: number, words: string, answer: string, message = `m-${at}`) {
  return [
    {
      at,
      event: { type: "message" as const, message, state: "sent" as const, error: null, text: words, images: [] },
    },
    { at, model: "claude-haiku-5-5", event: { type: "turnStarted" as const, messages: [message] } },
    {
      at: at + 1_000,
      event: { type: "toolStarted" as const, call: `c-${at}`, parent: null, name: "Bash", kind: "command" as const },
    },
    {
      at: at + 2_000,
      event: {
        type: "toolFinished" as const,
        call: `c-${at}`,
        parent: null,
        output: "ok",
        error: false,
        truncated: false,
        changes: [],
      },
    },
    { at: at + 3_000, event: { type: "text" as const, block: `b-${at}`, parent: null, text: answer, done: true } },
    {
      at: at + 3_000,
      event: {
        type: "turnEnded" as const,
        outcome: "done" as const,
        error: null,
        totalCostUsd: null,
        durationMs: 3_000,
        usage: null,
      },
    },
  ];
}

beforeEach(async () => {
  resetSeen();
  resetSessions();
  resetIntegrated();
  resetAttention();
  resetLimits();
  resetCatalogs();
  // The window has the workflows, so a resumed row finds out what it
  // follows as it starts.
  resetWorkflows();
  resetAccounts();
  resetGoingOn();
  resetAutoResume();
  pty.spawned = [];
  pty.written = [];
  pty.killed = [];
  pty.onWrite = () => {};
  await install();
});

afterEach(() => {
  stopListening();
  delete (window as unknown as { __CHORD_CORE__?: unknown }).__CHORD_CORE__;
});

describe("a row at rest whose conversation went cold and large", () => {
  /** A core whose judgement waits until `judged` is called with it, or
      fails when it is called with an error; `asked` counts the asking. */
  let asked = 0;
  function judging() {
    let judged: (answer: unknown) => void = () => {};
    asked = 0;
    const core = (window as unknown as { __CHORD_CORE__: Record<string, unknown> }).__CHORD_CORE__;
    core.goingOn = () => {
      asked += 1;
      return new Promise((resolve, reject) => (judged = (answer) => (answer instanceof Error ? reject(answer) : resolve(answer))));
    };
    return (answer: unknown) => judged(answer);
  }
  const COLD = { context: 400_000, idle: 7_200, goesOn: true, briefing: "BRIEFING" };
  const WARM = { context: 400_000, idle: 600, goesOn: false, briefing: null };

  it("lets a message to a warm row go on the one answer, asked once", async () => {
    const judged = judging();
    const { key, handle } = await large();
    // The user sends: the core is asked, and the message held meanwhile.
    const going = goOnIfCold(key, Date.now(), true);
    expect(linkFor(key).restarting).toBe(true);
    // A second send while it is judged asks nothing more.
    expect(await goOnIfCold(key, Date.now(), true)).toBe(false);
    judged(WARM);
    expect(await going).toBe(false);
    expect(linkFor(key).restarting).toBe(false);
    // The held message is sent again at once and goes on that answer.
    expect(await goOnIfCold(key, Date.now(), true)).toBe(false);
    expect(linkFor(key).restarting).toBe(false);
    expect(asked).toBe(1);
    expect(handleOf(key)).toBe(handle);
    expect(fake.calls.filter((call) => call.method === "stop")).toHaveLength(0);
    // Once the answer no longer stands, a later send is judged again.
    const later = goOnIfCold(key, Date.now() + 31_000, true);
    expect(asked).toBe(2);
    judged(WARM);
    expect(await later).toBe(false);
  });

  it("lets a message go once when the core cannot judge", async () => {
    const judged = judging();
    const { key, handle } = await large();
    const going = goOnIfCold(key, Date.now(), true);
    judged(new Error("unreadable"));
    expect(await going).toBe(false);
    expect(await goOnIfCold(key, Date.now(), true)).toBe(false);
    expect(asked).toBe(1);
    expect(handleOf(key)).toBe(handle);
  });

  it("never asks for a harness whose records do not go on from notes", async () => {
    const harness = madeUp("unnoted", { integrated: true, goesOnFromNotes: false });
    describeHarnesses([harness]);
    await install({ harnesses: [harness] });
    judging();
    const session = create(PROJECT, null, harness.id, null, null, null, null, undefined, "integrated");
    await launch(session.key);
    const handle = handleOf(session.key)!;
    fake.emit(handle, { type: "context", used: 400_000, size: 1_000_000 });
    await settled();
    expect(await goOnIfCold(session.key, Date.now(), true)).toBe(false);
    expect(linkFor(session.key).restarting).toBe(false);
    expect(asked).toBe(0);
    expect(handleOf(session.key)).toBe(handle);
  });

  it("asks once for a message to a cold row, which goes to the run that went on", async () => {
    const judged = judging();
    const { key, handle } = await large();
    const going = goOnIfCold(key, Date.now(), true);
    expect(await goOnIfCold(key, Date.now(), true)).toBe(false);
    judged(COLD);
    expect(await going).toBe(true);
    expect(handleOf(key)).not.toBe(handle);
    expect(await goOnIfCold(key, Date.now(), true)).toBe(false);
    expect(asked).toBe(1);
  });

  it.each(["composer", "command", "another device", "another session"])("counts one put away on screen as seen again once the user writes in it (%s)", async (by) => {
    const { key, session } = await large();
    const handle = handleOf(key)!;
    cameOnScreen(session.token);
    forgetSeen(session.token);
    if (by === "composer") send(key, "Go on");
    else if (by === "command") run(key, "ls");
    else if (by === "another session") send(key, "Go on", [], "token-of-another");
    else fake.send(handle, "11111111-1111-4111-8111-111111111111", "Go on");
    expect(seenAt(session.token)).toBe(by === "another session" ? null : 0);
  });

  it.each(["permission", "question", "page", "another device", "a message that settled it"])("counts one put away on screen as seen again once the user answers it (%s)", async (what) => {
    const { key, session } = await large();
    const handle = handleOf(key)!;
    fake.startTurn(handle);
    const request = what === "question"
      ? fake.question(handle, [{ header: null, question: "Which?", options: [{ label: "A", description: null }], multiple: false }])
      : fake.ask(handle, "Bash", { command: "ls" });
    cameOnScreen(session.token);
    forgetSeen(session.token);
    const by = { client: "c", label: "Attic" };
    if (what === "permission") answer(key, request, "allow");
    else if (what === "question") reply(key, request, [["A"]]);
    else if (what === "page") {
      Object.assign((window as unknown as { __CHORD_CORE__: object }).__CHORD_CORE__, { openUrl: async () => {} });
      openPage(key, request, "https://one.example");
    } else fake.emit(handle, { type: "answered", request, choice: "allow", answers: null, message: null, by, ...(what === "another device" ? {} : { inChat: "m" }) });
    expect(seenAt(session.token)).toBe(what === "a message that settled it" ? null : 0);
  });

  it("sends a slash command alone to a run that went on, and briefs the next message that is not one", async () => {
    const judged = judging();
    const { key, session } = await large();
    const before = session.id!;
    const briefing = `${GOING_ON_HEAD}\n\nNo notes.\n${GOING_ON_END}`;
    const going = goOnIfCold(key, Date.now(), true);
    judged({ ...COLD, briefing });
    expect(await going).toBe(true);
    const texts = () => (fake.calls.filter((call) => call.method === "send") as { text: string }[]).map((call) => call.text);
    send(key, "/context");
    expect(texts().at(-1)).toBe("/context");
    fake.turn(handleOf(key)!, "", { output: 0 });
    // The run is still unbriefed and unspoken: the briefing waits, the old
    // conversation can still be resumed whole, and the run is not judged
    // again.
    expect(wentOn(key)).toMatchObject({ from: before, briefing, spoken: false });
    expect(wholeOf(byKey(key)!)).toMatchObject({ from: before });
    expect(await goOnIfCold(key, Date.now() + 3_600_000, true)).toBe(false);
    send(key, "Where are we?");
    expect(texts().at(-1)).toBe(`${briefing}\n\nWhere are we?`);
    expect(wentOn(key)).toMatchObject({ briefing: null, spoken: true });
    expect(wholeOf(byKey(key)!)).toBeNull();
    // The thread draws the briefing under the message that carried it.
    const said = userTextsOf(key);
    expect(said.map((one) => spokenWords(one, true).briefing !== undefined)).toEqual([false, true]);
    expect(said.map((one) => spokenWords(one, true).text)).toEqual(["/context", "Where are we?"]);
  });

  it("goes on and on reading only as its agent, once the window forgot the row", async () => {
    const judged = judging();
    const { key } = await large();
    workAs(key, {
      key: "own:reviewer",
      kind: "own",
      title: "Reviewer",
      firstLine: "Reads the diff",
      text: "Read the diff.",
      model: null,
      effort: null,
      readsOnly: true,
    });
    await settled();
    // A reload leaves the agent kept by the conversation's id only.
    forgetAgentRow(key);
    const at = Date.now();
    for (const hours of [0, 1, 2]) {
      const now = vi.spyOn(Date, "now").mockReturnValue(at + hours * 3_600_000);
      try {
        fake.emit(handleOf(key)!, { type: "context", used: 400_000, size: 1_000_000 });
        await settled();
        const going = goOnIfCold(key, Date.now(), true);
        judged(COLD);
        expect(await going).toBe(true);
        await settled();
        const begun = fake.calls.filter((call) => call.method === "start").at(-1) as unknown as {
          options: { session?: string; readsOnly?: boolean };
        };
        expect(begun.options).toMatchObject({ session: undefined, readsOnly: true });
        send(key, "Where are we?");
        fake.turn(handleOf(key)!, "Here.");
        await settled();
      } finally {
        now.mockRestore();
      }
    }
  });

  /** A row whose run went on from its notes, its briefing not yet gone. */
  async function wentCold() {
    const judged = judging();
    const row = await large();
    const from = row.session.id!;
    const going = goOnIfCold(row.key, Date.now(), true);
    judged(COLD);
    expect(await going).toBe(true);
    await settled();
    return { ...row, from, handle: handleOf(row.key)! };
  }
  const sentTexts = () => (fake.calls.filter((call) => call.method === "send") as { text: string }[]).map((call) => call.text);

  it("keeps the previous window format and sends the briefing to an older remote core", async () => {
    const remote = "chord://build/project";
    const { kept } = storedOnly(() => COLD);
    kept.add("earlier");
    const row = create(remote, "earlier", "claude-code", null, null, null, null, undefined, "integrated");
    await launch(row.key);
    const fresh = byKey(row.key)!.id!;
    expect(JSON.parse(localStorage.getItem("chord.briefings") ?? "{}")[fresh]).toEqual({
      from: "earlier", context: COLD.context, briefing: COLD.briefing, spoken: false, at: expect.any(Number),
    });
    send(row.key, "First");
    send(row.key, "Next");
    expect(sentTexts()).toEqual(["BRIEFING\n\nFirst", "Next"]);
  });

  it("reads the conversation named by a phone resume before the agent reports its id", async () => {
    const { adopt } = await import("$lib/clients.svelte");
    const { workspace } = await import("$lib/workspace.svelte");
    const open = workspace.open;
    workspace.open = [{ path: PROJECT, name: "demo", repository: null, isGit: false }];
    onTestFinished(() => { workspace.open = open; });
    const row = reopened(PROJECT, "old", "claude-code", null, null, null, "integrated", null, true, "held");
    fake.transcript("old", written(1000, "First", "Before"));
    fake.transcript("current", written(5000, "Next", "After"));
    fake.holdReady = true;
    const run = fake.start({ project: PROJECT, agent: row.agent, token: row.token, session: "current" });
    expect(adopt({
      kind: "integrated", id: run.id, sessionId: null, startedBy: { client: "phone", label: "" },
      about: { kind: "integrated", project: PROJECT, id: "current", token: row.token, agent: row.agent },
    })).toBe("adopted");
    expect(await linkOf(row.key)!.attaching).toBe("up");
    expect(agentTexts(conversationOf(row.key))).toContain("After");
    fake.ready(run.id);
    expect(row.id).toBe("current");
    expect(sessions.all).toHaveLength(1);
  });

  it.each(["known", "early", "late", "stale", "reattach"])("links a phone start C to B while the window holds B from A (%s ready)", async (order) => {
    fake.keepsBriefings = true;
    const { key, handle, from: a, session } = await wentCold();
    const b = session.id!;
    fake.send(handle, "11111111-1111-4111-8111-111111111111", "Second");
    fake.turn(handle, "Done");
    fake.end(handle, true);
    await settled();
    fake.holdReady = order === "late";
    const next = fake.start({ project: PROJECT, agent: session.agent, token: session.token,
      briefing: { from: b, context: null, briefing: "From B", spoken: false } });
    const c = next.sessionId!;
    const sendPhone = () => fake.send(next.id, "22222222-2222-4222-8222-222222222222", "From phone");
    if (order !== "late") sendPhone();
    await settled();
    const reported = order === "known" ? c : order === "stale" ? b : null;
    const attached = order === "reattach" ? reattach(key, next.id) : followHeldRun(session, next.id, reported);
    expect(await attached).toBe("up");
    if (order === "late") {
      fake.ready(next.id);
      sendPhone();
      await settled();
    }
    expect(byKey(key)?.id).toBe(c);
    expect(wentOn(key)).toMatchObject({ from: b, id: c });
    expect(lineage()).toMatchObject({ [b]: a, [c]: b });
    expect(going.took[c]).toBe(b);
  });

  it.each([
    ["the row", true, false], ["the run", false, true], ["neither", false, false],
  ])("a row that follows its session to another conversation reads only as %s did", async (_who, row, run) => {
    // The fake gives each conversation the same id, by which it is kept.
    onTestFinished(resetReadsOnly);
    const { key, session, handle } = await large();
    turnedByHand(key, session.id, row, false);
    fake.end(handle, true);
    await settled();
    const next = fake.start({ project: PROJECT, agent: session.agent, token: session.token, readsOnly: run });
    const attached = followHeldRun(session, next.id, next.sessionId!, true, { agent: session.agent, account: "Work" });
    expect(await attached).toBe("up");
    expect(session).toMatchObject({ id: next.sessionId, account: "Work" });
    expect(readsOnlyNext(session)).toBe(row || run);
    expect(readsOnlyByHand("another", next.sessionId!)).toBe(row || run);
  });

  it("keeps nothing of a run that reads only as a precaution, until it is turned to it", async () => {
    // The fake gives each test the same ids, by which both are kept.
    for (const kept of ["chord.readsOnly", "chord.sessionAgents"]) localStorage.removeItem(kept);
    resetReadsOnly();
    resetSessionAgents();
    onTestFinished(resetReadsOnly);
    onTestFinished(resetSessionAgents);
    const { key, session, handle } = await large();
    fake.end(handle, true);
    await settled();
    const next = fake.start({ project: PROJECT, agent: session.agent, token: session.token, readsOnly: true });
    fake.precautions.add(next.id);
    startAs(key, { key: "Developer", title: "Developer", readsOnly: false }, null);
    expect(await followHeldRun(session, next.id, next.sessionId!, true, { agent: session.agent, account: null })).toBe("up");
    expect(conversationOf(key).readsOnly).toBe(true);
    expect(readsOnlyByHand(key, next.sessionId!)).toBeNull();
    // What its start says of itself right after it is ready is no choice.
    fake.emit(next.id, fake.snapshot(next.id).ready!);
    await settled();
    expect(conversationOf(key).readsOnly).toBe(true);
    expect(readsOnlyNext(session)).toBe(false);
    await turnReadsOnly(key, true);
    expect(readsOnlyNext(session)).toBe(true);
    expect(readsOnlyByHand("another", next.sessionId!)).toBe(true);
  });

  async function failedLead(
    agent: HarnessId,
    quit: boolean,
    pick: (key: string, handle: string) => Promise<void>,
    damage?: (first: Record<string, unknown>) => void,
  ) {
    const { workspace } = await import("$lib/workspace.svelte");
    const open = workspace.open;
    workspace.open = [{ path: PROJECT, name: "demo", repository: null, isGit: false }];
    onTestFinished(() => { workspace.open = open; });
    const end = reopen();
    let row;
    try {
      const { session, key, handle } = await started({ agent });
      row = session;
      await pick(key, handle);
      const seam = (window as unknown as { __CHORD_CORE__: { integratedStart: () => Promise<unknown> } }).__CHORD_CORE__;
      vi.spyOn(seam, "integratedStart").mockRejectedValueOnce(new Error("Offline"));
      lead(key, "Review");
      await vi.waitFor(() => expect(session.status).toBe("failed"));
      expect(session.id).toBeNull();
      flushSync();
    } finally { end(); }
    if (!quit) return row;
    if (damage) {
      const saved = JSON.parse(localStorage.getItem("chord.open")!);
      damage(saved.unstarted[0].first);
      localStorage.setItem("chord.open", JSON.stringify(saved));
    }
    resetSessions();
    resetIntegrated();
    resetConductor();
    const stop = reopen();
    flushSync();
    stop();
    return sessions.all[0];
  }

  it.each([false, true])("retries a failed team start in the Plan mode picked before speaking, quit=%s", async quit => {
    adoptLastChosen({ "claude-code": { mode: "auto" } });
    onTestFinished(resetLastChosen);
    const row = await failedLead("claude-code", quit, async key => {
      await configure(key, { mode: "plan" });
      expect(conversationOf(key).settings.mode).toBe("plan");
    });
    await resume(row.key);
    expect(fake.calls.filter(call => call.method === "start").at(-1)).toMatchObject({ options: { mode: "plan" } });
  });

  it("retries a failed team start in the Plan mode picked over its starter's, after a quit", async () => {
    const row = await failedLead("claude-code", true, async key => {
      sessions.all.find(session => session.key === key)!.modeGiven = "auto";
      await configure(key, { mode: "plan" });
    });
    await resume(row.key);
    expect(fake.calls.filter(call => call.method === "start").at(-1)).toMatchObject({ options: { mode: "plan" } });
  });

  describe("a harness whose permissions Chord judges", () => {
    const agent = "judged";
    beforeEach(() => {
      describeMadeUp(agent, { integrated: true, resumable: true }, { conversationPolicies: [
        { id: "plan", label: "Plan", description: "", standing: 0 },
        { id: "askFirst", label: "Ask first", description: "", standing: 1 },
        { id: "auto", label: "Auto", description: "", standing: 4 },
      ] });
      onTestFinished(resetHarnesses);
      onTestFinished(resetModes);
    });

    it.each([false, true])("retries a failed team start with the picked policy and parent limit, quit=%s", async quit => {
      const row = await failedLead(agent, quit, async (key, handle) => {
        fake.emit(handle, { type: "conversationPolicy", policy: {
          selected: "askFirst", effective: "askFirst", parentStanding: 1, readsOnly: false,
        } });
        await configure(key, { policy: "plan" });
        expect(conversationOf(key).settings.policy?.selected).toBe("plan");
      });
      await resume(row.key);
      expect(fake.calls.filter(call => call.method === "start").at(-1)).toMatchObject({
        options: { policy: { selected: "plan", parentStanding: 1 } },
      });
    });

    it.each([
      ["missing policy", { policy: undefined }],
      ["missing parent limit", { policy: { selected: "plan", effective: "plan", readsOnly: false } }],
      ["unknown policy", { policy: { selected: "unknown", effective: "plan", parentStanding: 1, readsOnly: false } }],
    ] as const)("refuses a retry with a damaged first start (%s)", async (_, damage) => {
      const row = await failedLead(agent, true, async key => {
        await configure(key, { policy: "plan" });
      }, first => Object.assign(first, damage));
      await resume(row.key);
      expect(row.error).toContain("could not restore");
      expect(fake.calls.filter(call => call.method === "start")).toHaveLength(1);
    });

    it("keeps the selected policy through a restart, even while reading only", async () => {
      const { handle, session } = await started({ agent });
      fake.emit(handle, { type: "conversationPolicy", policy: {
        selected: "askFirst", effective: "plan", parentStanding: null, readsOnly: true,
      } });
      resetModes();
      expect(modeOf(session.id!)).toBe("askFirst");
    });

    it("keeps a child's policy no wider than its parent allows", async () => {
      const { handle, session } = await started({ agent });
      const policy = { selected: "auto", effective: "askFirst", parentStanding: 1, readsOnly: false } as const;
      fake.emit(handle, { type: "conversationPolicy", policy });
      expect(modeOf(session.id!)).toBe("askFirst");
      fake.emit(handle, { type: "conversationPolicy", policy: { ...policy, effective: "plan", readsOnly: true } });
      expect(modeOf(session.id!)).toBe("askFirst");
    });

    it("leaves the selected policy alone when a terminal shuts down", () => {
      const row = reopened(PROJECT, "terminal-judged", agent, null, null, null, "terminal");
      keepMode(row.id!, "askFirst", true);
      wake(row.key);
      startedTerminal(row.key, "pty-judged", row.id);
      endedTerminal({ id: "pty-judged", code: 0, clean: true });
      resetModes();
      expect(modeOf(row.id!)).toBe("askFirst");
    });

    it("takes the narrower policy on a move and keeps the parent limit", async () => {
      const { handle, session, key } = await started({ agent });
      fake.emit(handle, { type: "conversationPolicy", policy: {
        selected: "auto", effective: "auto", parentStanding: 4, readsOnly: false,
      } });
      fake.end(handle, true);
      await settled();
      storedOnly(() => WARM).kept.add("next");
      keepMode("next", "askFirst", true);
      movedForward(session, { id: "next", agent, account: null });
      await resume(key);
      const start = fake.calls.filter(call => call.method === "start").at(-1);
      expect(start).toMatchObject({ options: { policy: { selected: "askFirst", parentStanding: 4 } } });
    });

    it("keeps the parent's limit when moving to another harness while reading only", async () => {
      const { handle, session } = await started({ agent });
      fake.emit(handle, { type: "conversationPolicy", policy: {
        selected: "auto", effective: "plan", parentStanding: 1, readsOnly: true,
      } });
      fake.end(handle, true);
      await settled();
      movedForward(session, { id: "next-claude", agent: "claude-code", account: null });
      expect(modeOf("next-claude")).toBe("default");
    });

    it("resumes in a policy chosen since the kept one", async () => {
      const { handle, session, key } = await started({ agent });
      keepMode(session.id!, "plan", true);
      fake.emit(handle, { type: "conversationPolicy", policy: {
        selected: "askFirst", effective: "askFirst", parentStanding: null, readsOnly: false,
      } });
      fake.end(handle, true);
      await settled();
      storedOnly(() => WARM).kept.add(session.id!);
      await resume(key);
      expect(fake.calls.filter(call => call.method === "start").at(-1)).toMatchObject({
        options: { policy: { selected: "askFirst" } },
      });
    });
  });

  it("a start on a conversation whose mode is not known names how far it goes", async () => {
    onTestFinished(resetModes);
    storedOnly(() => WARM).kept.add("moved-to");
    keepMost("moved-to", "acceptEdits");
    const { key } = reopened(PROJECT, "moved-to", "claude-code", null, null, null, "integrated");
    wake(key);
    await launch(key);
    const start = fake.calls.filter((call) => call.method === "start").at(-1) as { options: { mode?: string; mostMode?: string } };
    expect(start.options.mode).toBeUndefined();
    expect(start.options.mostMode).toBe("acceptEdits");
  });

  it.each([[null], ["plan"]])("a terminal run not started under how far a conversation goes leaves it as it is (%s)", (under) => {
    onTestFinished(resetModes);
    keepMost("moved-to", "acceptEdits");
    holdMode("moved-to", under);
    resetModes();
    expect(mostOf("moved-to")).toBe("acceptEdits");
    holdMode("moved-to", under);
    terminalEnded("moved-to", true);
    expect(mostOf("moved-to")).toBe("acceptEdits");
  });

  it("a terminal run started under how far a conversation goes lets it go once it shuts down, and not when killed", () => {
    onTestFinished(resetModes);
    keepMost("moved-to", "acceptEdits");
    holdMode("moved-to", "acceptEdits");
    expect([modeOf("moved-to"), mostOf("moved-to")]).toEqual([null, "acceptEdits"]);
    terminalEnded("moved-to", false);
    resetModes();
    expect([modeOf("moved-to"), mostOf("moved-to")]).toEqual([null, "acceptEdits"]);
    holdMode("moved-to", "acceptEdits");
    terminalEnded("moved-to", true);
    expect([modeOf("moved-to"), mostOf("moved-to")]).toEqual([null, null]);
    // The app's quit hangs up on the run.
    keepMost("moved-to", "acceptEdits");
    holdMode("moved-to", "acceptEdits");
    resetModes();
    expect(mostOf("moved-to")).toBeNull();
  });

  it("a reload takes the core's receipt over the window copy left before a phone send", async () => {
    fake.keepsBriefings = true;
    const { key, handle } = await wentCold();
    const id = byKey(key)!.id!;
    stopListening();
    resetSessions();
    resetIntegrated();
    resetGoingOn();
    fake.send(handle, "11111111-1111-4111-8111-111111111111", "Sent while away");
    fake.turn(handle, "Done");
    stopListening = await listenIntegrated();
    const row = reopened(PROJECT, id, "claude-code", null, null, null, "integrated");
    expect(await reattach(row.key, handle)).toBe("up");
    expect(wholeOf(row)).toBeNull();
    expect(wentOn(row.key)).toMatchObject({ briefing: null, given: "BRIEFING", spoken: true });
    expect(JSON.parse(localStorage.getItem("chord.briefings") ?? "{}")[id]).toBeUndefined();
    send(row.key, "Next");
    expect(sentTexts().at(-1)).toBe("Next");
  });

  it("a window sends plain words when its core accepted the briefing", async () => {
    fake.keepsBriefings = true;
    const { key } = await wentCold();
    const message = send(key, "Where are we?")!;
    await settled();
    expect(sentTexts().at(-1)).toBe("Where are we?");
    expect(linkFor(key).conversation.messages[message].text).toBe("BRIEFING\n\nWhere are we?");
    expect(wholeOf(byKey(key)!)).toBeNull();
  });

  it("takes the briefing from the core event when a phone speaks first", async () => {
    fake.keepsBriefings = true;
    const { key, handle } = await wentCold();
    expect(wholeOf(byKey(key)!)).not.toBeNull();
    fake.send(handle, "11111111-1111-4111-8111-111111111111", "From phone");
    await settled();
    expect(wholeOf(byKey(key)!)).toBeNull();
    expect(wentOn(key)).toMatchObject({ briefing: null, given: "BRIEFING", spoken: true });
    send(key, "From window");
    expect(sentTexts().slice(-2)).toEqual(["From phone", "From window"]);
  });

  it("returns the briefing when the agent goes back by its own message id", async () => {
    fake.keepsBriefings = true;
    const { key, handle } = await wentCold();
    const message = "11111111-1111-4111-8111-111111111111";
    fake.send(handle, message, "First");
    fake.turn(handle, "Done");
    await settled();
    expect(wholeOf(byKey(key)!)).toBeNull();
    fake.emit(handle, { type: "rewound", message: "renumbered", briefingReturned: message, conversation: true, files: [] });
    await settled();
    expect(wentOn(key)).toMatchObject({ briefing: "BRIEFING", spoken: false });
    expect(wholeOf(byKey(key)!)).not.toBeNull();
  });

  it("keeps the new briefing carrier when undoing a later rewind", async () => {
    fake.keepsBriefings = true;
    const { key, handle } = await wentCold();
    const first = "11111111-1111-4111-8111-111111111111";
    const next = "33333333-3333-4333-8333-333333333333";
    const back = async (message: string) => {
      fake.emit(handle, { type: "rewound", message, conversation: true, files: [] });
      await settled();
    };
    fake.send(handle, first, "First");
    fake.turn(handle, "Done");
    await settled();
    await back(first);
    fake.emit(handle, { type: "message", message: next, text: "BRIEFING\n\nNext", state: "sent", error: null, images: [] });
    await settled();
    expect(wholeOf(byKey(key)!)).toBeNull();
    await back("later");
    const own = (window as unknown as { __CHORD_CORE__: Record<string, unknown> }).__CHORD_CORE__;
    own.integratedRewindUndo = async () => ({ id: handle, sessionId: byKey(key)!.id });
    expect(await undoGoBack(key)).toBeNull();
    await back(next);
    expect(wholeOf(byKey(key)!)).not.toBeNull();
  });

  it("counts a run a command made answer as spoken to, and still briefs the next message", async () => {
    const { key, handle } = await wentCold();
    send(key, "/review");
    fake.turn(handle, "The diff looks fine.");
    await settled();
    expect(wentOn(key)).toMatchObject({ briefing: "BRIEFING", spoken: true });
    expect(wholeOf(byKey(key)!)).toBeNull();
    // A message that carried the briefing and never reached the agent puts
    // it back, and the run stays spoken to.
    const own = (window as unknown as { __CHORD_CORE__: Record<string, unknown> }).__CHORD_CORE__;
    const through = own.integratedSend;
    own.integratedSend = async () => {
      throw new Error("the pipe broke");
    };
    send(key, "Where are we?");
    await settled();
    own.integratedSend = through;
    expect(wentOn(key)).toMatchObject({ briefing: "BRIEFING", spoken: true });
    expect(wholeOf(byKey(key)!)).toBeNull();
    send(key, "Where are we now?");
    expect(sentTexts().at(-1)).toMatch(/^BRIEFING\n\n/);
  });

  it("counts a run a command made use a tool as spoken to", async () => {
    const { key, handle } = await wentCold();
    send(key, "/init");
    fake.startTurn(handle);
    fake.emit(handle, { type: "toolStarted", call: "t-1", parent: null, name: "Write", kind: "edit" });
    fake.endTurn(handle, "done", undefined, 0);
    await settled();
    expect(wentOn(key)).toMatchObject({ briefing: "BRIEFING", spoken: true });
  });

  it("sends several commands in a row alone, and keeps the briefing where a command never reached the agent", async () => {
    const { key, handle } = await wentCold();
    send(key, "/context");
    fake.turn(handle, "", { output: 0 });
    const own = (window as unknown as { __CHORD_CORE__: Record<string, unknown> }).__CHORD_CORE__;
    const through = own.integratedSend;
    own.integratedSend = async () => {
      throw new Error("the pipe broke");
    };
    send(key, "/compact");
    await settled();
    own.integratedSend = through;
    expect(wentOn(key)).toMatchObject({ briefing: "BRIEFING", spoken: false });
    send(key, "/compact Keep the notes");
    fake.turn(handle, "", { output: 0 });
    send(key, "Where are we?");
    expect(sentTexts()).toEqual(["/context", "/compact Keep the notes", "BRIEFING\n\nWhere are we?"]);
  });

  it.each([
    ["led by a space", "  /context", true],
    ["a path", "/Users/x/file.ts is broken", true],
    ["a name the agent does not list", "/etc is odd", true],
    ["a listed command on many lines", "/review the diff\nand the tests", false],
    ["a listed command naming a file", "/review src/app.ts", false],
  ])("judges a message %s by what the agent runs as a command", async (_, words, carried) => {
    const { key } = await wentCold();
    send(key, words);
    expect(sentTexts().at(-1)).toBe(carried ? `BRIEFING\n\n${words}` : words);
  });

  it("sends a command that mentions a file alone, and goes on no further before the briefing went", async () => {
    const { key, handle } = await wentCold();
    asked = 0;
    send(key, "/review src/app.ts", [], null, [{ start: 8, end: 18, path: "src/app.ts" }]);
    expect(sentTexts().at(-1)).toBe("/review src/app.ts");
    fake.turn(handle, "", { output: 0 });
    await settled();
    // Neither a later message nor the limit going on starts another run.
    expect(await goOnIfCold(key, Date.now() + 86_400_000, true)).toBe(false);
    expect(await goOnAfterLimit(key, Date.now())).toBe(true);
    expect(asked).toBe(0);
    expect(handleOf(key)).toBe(handle);
    expect(wentOn(key)).toMatchObject({ briefing: "BRIEFING", spoken: false });
  });

  it("sends a command by another name the agent takes for it alone, ahead of the briefing", async () => {
    const { key, handle } = await wentCold();
    fake.commands(handle, [
      { name: "rename", aliases: ["name"], description: null, hint: null, skill: false, builtin: true, source: null },
    ]);
    await settled();
    send(key, "/name The plan");
    expect(sentTexts().at(-1)).toBe("/name The plan");
    expect(wentOn(key)).toMatchObject({ briefing: "BRIEFING", spoken: false });
  });

  it("puts the briefing ahead of a command sent with an image, which the agent reads as words", async () => {
    const { key } = await wentCold();
    send(key, "/context", [{ mediaType: "image/png", data: "one" }]);
    expect(sentTexts().at(-1)).toBe("BRIEFING\n\n/context");
    expect(wentOn(key)).toMatchObject({ briefing: null, spoken: true });
  });

  it("keeps the briefing past a stop and a resume, which takes up the fresh run as it is", async () => {
    const { key, handle } = await wentCold();
    const fresh = byKey(key)!.id!;
    send(key, "/context");
    fake.turn(handle, "", { output: 0 });
    fake.end(handle, false);
    await settled();
    // The core is asked only whether the fresh run is stored.
    const { judged, kept } = storedOnly(() => COLD);
    kept.add(fresh);
    await resume(key);
    expect(judged).toEqual([fresh]);
    expect(fake.calls.filter((call) => call.method === "start").at(-1)).toMatchObject({ options: { session: fresh } });
    expect(wentOn(key)).toMatchObject({ briefing: "BRIEFING" });
    send(key, "Where are we?");
    expect(sentTexts().at(-1)).toBe("BRIEFING\n\nWhere are we?");
  });

  it("keeps the briefing past a reload, by the fresh run's id", async () => {
    const { key, handle, from } = await wentCold();
    const fresh = byKey(key)!.id!;
    send(key, "/context");
    fake.turn(handle, "", { output: 0 });
    await settled();
    expect(JSON.parse(localStorage.getItem("chord.briefings") ?? "{}")).toEqual({
      [fresh]: { from, context: 400_000, briefing: "BRIEFING", spoken: false, at: expect.any(Number) },
    });
    stopListening();
    resetSessions();
    resetIntegrated();
    resetGoingOn();
    stopListening = await listenIntegrated();
    const { kept } = storedOnly(() => COLD);
    kept.add(fresh);
    const row = reopened(PROJECT, fresh, "claude-code", null, null, null, "integrated");
    wake(row.key);
    await launch(row.key);
    expect(fake.calls.filter((call) => call.method === "start").at(-1)).toMatchObject({ options: { session: fresh } });
    expect(wentOn(row.key)).toMatchObject({ from, briefing: "BRIEFING" });
    expect(wholeOf(byKey(row.key)!)).toMatchObject({ from });
    send(row.key, "Where are we?");
    expect(sentTexts().at(-1)).toBe("BRIEFING\n\nWhere are we?");
    // Kept until the message carrying it has gone.
    expect(JSON.parse(localStorage.getItem("chord.briefings") ?? "{}")).toMatchObject({
      [fresh]: { briefing: "BRIEFING", spoken: true },
    });
    await settled();
    expect(JSON.parse(localStorage.getItem("chord.briefings") ?? "{}")).toEqual({});
  });

  it("sends a command Codex lists to its run alone, ahead of the briefing", async () => {
    const judged = judging();
    const row = create(PROJECT, null, "codex", null, null, null, null, undefined, "integrated");
    await launch(row.key);
    fake.emit(handleOf(row.key)!, { type: "context", used: 400_000, size: 1_000_000 });
    await settled();
    const going = goOnIfCold(row.key, Date.now(), true);
    judged(COLD);
    expect(await going).toBe(true);
    send(row.key, "/rename ARM64 Containers");
    const sent = fake.calls.filter((call) => call.method === "send").at(-1) as { text: string };
    expect(sent.text).toBe("/rename ARM64 Containers");
    expect(wentOn(row.key)).toMatchObject({ briefing: "BRIEFING", spoken: false });
  });

  it("starts a lead that goes on from its notes again as its team's lead", async () => {
    const judged = judging();
    const row = create(PROJECT, null, "claude-code", null, null, null, null, undefined, "integrated");
    await launch(row.key);
    lead(row.key, "Quick fix");
    await settled();
    const handle = handleOf(row.key)!;
    fake.emit(handle, { type: "context", used: 400_000, size: 1_000_000 });
    await settled();
    const going = goOnIfCold(row.key, Date.now(), true);
    judged(COLD);
    expect(await going).toBe(true);
    expect(handleOf(row.key)).not.toBe(handle);
    const starts = fake.calls.filter((call) => call.method === "start");
    expect(starts.at(-1)).toMatchObject({ options: { session: undefined, team: "Quick fix", again: true } });
  });

  it("starts no Codex run at rest again when a limit resets", async () => {
    const row = create(PROJECT, null, "codex", null, null, null, null, undefined, "integrated");
    await launch(row.key);
    const handle = handleOf(row.key)!;
    send(row.key, "Go");
    fake.turn(handle, "Done.");
    await settled();
    expect(await goOnAfterLimit(row.key, Date.now())).toBe(false);
    expect(handleOf(row.key)).toBe(handle);
  });

  it("goes on with a Codex row as with a Claude Code one", async () => {
    const judged = judging();
    const row = create(PROJECT, null, "codex", null, null, null, null, undefined, "integrated");
    await launch(row.key);
    const handle = handleOf(row.key)!;
    const before = byKey(row.key)!.id;
    fake.emit(handle, { type: "context", used: 400_000, size: 1_000_000 });
    await settled();
    const going = goOnIfCold(row.key, Date.now(), true);
    judged(COLD);
    expect(await going).toBe(true);
    expect(handleOf(row.key)).not.toBe(handle);
    const starts = fake.calls.filter((call) => call.method === "start");
    expect(starts.at(-1)).toMatchObject({ options: { agent: "codex", session: undefined } });
    expect(wentOn(row.key)).toMatchObject({ from: before, briefing: "BRIEFING" });
  });

  it("keeps the row's name for the conversation that went on, after a restart too", async () => {
    const judged = judging();
    const { key, session } = await large();
    const before = session.id!;
    renamed(key, "Login fix");
    const going = goOnIfCold(key, Date.now(), true);
    judged(COLD);
    expect(await going).toBe(true);
    await settled();
    const after = byKey(key)!.id!;
    expect(after).not.toBe(before);
    expect(sessions.names[after]).toBe("Login fix");
    expect(sessions.own[after]).toBe(true);

    // The window reloads: the row comes back by the new conversation's id.
    stopListening();
    resetSessions();
    resetIntegrated();
    resetGoingOn();
    stopListening = await listenIntegrated();
    loadRemembered();
    const back = reopened(PROJECT, after, "claude-code", null, null, null, "integrated");
    expect(label(back)).toBe("Login fix");
    expect(back.ownTitle).toBe(true);
  });

  /** A core that judges each conversation by `judge`, and says of one
      it has no transcript of that it is missing, as the core does: a
      fresh run's id is stored under nothing until a message is sent. */
  function storedOnly(judge: (session: string) => unknown, notes: string | null = null) {
    const core = (window as unknown as { __CHORD_CORE__: Record<string, unknown> }).__CHORD_CORE__;
    const judged: string[] = [];
    core.goingOn = async (options: { session: string }) => {
      judged.push(options.session);
      if (kept.has(options.session)) return judge(options.session);
      return { context: null, idle: null, goesOn: false, briefing: notes, missing: true };
    };
    const kept = new Set<string>();
    return { judged, kept };
  }

  it("goes on from the conversation it went on from where the fresh run's id was never stored, after a restart", async () => {
    fake.transcript("old-conversation", written(1_000_000, "Count the files", "There are 12."));
    let cold = true;
    const { kept } = storedOnly(() => (cold ? COLD : WARM));
    kept.add("old-conversation");
    const { key } = await started({ resumedFrom: "old-conversation" });
    // It went on fresh, and its id is the fresh run's, which nothing was
    // said to.
    const fresh = byKey(key)!.id!;
    expect(fresh).not.toBe("old-conversation");
    expect(wentOn(key)).toMatchObject({ from: "old-conversation" });

    // The app quits and comes back: the row is reopened by the fresh id.
    stopListening();
    resetSessions();
    resetIntegrated();
    resetGoingOn();
    stopListening = await listenIntegrated();
    cold = false;
    const row = reopened(PROJECT, fresh, "claude-code", null, null, null, "integrated");
    wake(row.key);
    await launch(row.key);
    // It resumes the conversation that is stored, never the fresh id.
    const starts = fake.calls.filter((call) => call.method === "start");
    expect(starts.at(-1)).toMatchObject({ options: { session: "old-conversation" } });
    expect(byKey(row.key)!.status).not.toBe("exited");
    // The thread says so, and draws what the stored one said.
    const conversation = conversationOf(row.key);
    expect(conversation.entries.flatMap((entry) => (entry.kind === "note" ? [entry.text] : []))).toEqual([
      `Claude Code kept no record of this session's last run, ${fresh.slice(0, 8)}, so it goes on from the conversation before it. History finds it by ${fresh.slice(0, 8)} if it is stored elsewhere.`,
    ]);
    await vi.waitFor(() => expect(conversation.earlier).toBe("read"));
    expect(agentTexts(conversation)).toEqual(["There are 12."]);
  });

  it("keeps the name and mode of the conversation it went on from, walked back to", async () => {
    let cold = true;
    const { kept } = storedOnly(() => (cold ? COLD : WARM));
    kept.add("old-conversation");
    keepMode("old-conversation", "plan", true);
    const { key } = await started({ resumedFrom: "old-conversation" });
    renamed(key, "Login fix");
    const fresh = byKey(key)!.id!;
    stopListening();
    resetSessions();
    resetIntegrated();
    resetGoingOn();
    stopListening = await listenIntegrated();
    loadRemembered();
    cold = true;
    const row = reopened(PROJECT, fresh, "claude-code", null, null, null, "integrated");
    wake(row.key);
    await launch(row.key);
    // Cold and large, the stored one goes on from its notes, and the row
    // follows it.
    expect(wentOn(row.key)).toMatchObject({ from: "old-conversation" });
    const starting = byKey(row.key)!;
    expect(starting.resumedFrom).toBe("old-conversation");
    expect(label(starting)).toBe("Login fix");
    expect(startMode(starting, linkFor(row.key))).toBe("plan");
  });

  it("runs a conversation taken up again on a row of its own on the model and effort it last ran at", async () => {
    const first = create(PROJECT, null, "claude-code", null, null, "sonnet", null, undefined, "integrated");
    await launch(first.key);
    await configure(first.key, { effort: "high" });
    const id = byKey(first.key)!.id!;
    fake.end(handleOf(first.key)!, true);
    close(first.key);
    // Taken up cold and large, it goes on fresh from its notes.
    let cold = true;
    const { kept } = storedOnly(() => (cold ? COLD : WARM));
    kept.add(id);
    const { key, handle } = await started({ resumedFrom: id });
    const starts = () => fake.calls.filter((call) => call.method === "start");
    expect(starts().at(-1)).toMatchObject({ options: { session: undefined, model: "sonnet", effort: "high" } });
    expect(wentOn(key)).toMatchObject({ from: id });
    // The fresh run keeps them, for its own conversation taken up whole.
    const fresh = byKey(key)!.id!;
    fake.end(handle, true);
    close(key);
    cold = false;
    kept.add(fresh);
    await started({ resumedFrom: fresh });
    expect(starts().at(-1)).toMatchObject({ options: { session: fresh, model: "sonnet", effort: "high" } });
  });

  it("starts a row brought back after a restart fresh where its only id holds nothing", async () => {
    const { judged } = storedOnly(() => WARM);
    const row = reopened(PROJECT, "never-stored", "claude-code", null, null, null, "integrated");
    wake(row.key);
    await launch(row.key);
    // A brand-new row closed before its first message lost nothing: it
    // starts under a new id, says nothing and keeps no dead id.
    const starts = fake.calls.filter((call) => call.method === "start");
    expect(starts.at(-1)).toMatchObject({ options: { session: undefined } });
    expect(judged).toEqual(["never-stored"]);
    expect(byKey(row.key)!.status).toBe("running");
    expect(byKey(row.key)!.id).not.toBe("never-stored");
    expect(wentOn(row.key)).toBeNull();
    expect(conversationOf(row.key).entries.filter((entry) => entry.kind === "note")).toEqual([]);
    expect(lineage()).toEqual({});
  });

  it("goes on fresh from its notes where nothing of its chain is stored, says so, and offers nothing whole", async () => {
    storedOnly(() => WARM, "NOTES ALONE");
    going.lineage["never-stored"] = "gone-too";
    const row = reopened(PROJECT, "never-stored", "claude-code", null, null, null, "integrated");
    wake(row.key);
    await launch(row.key);
    const starts = fake.calls.filter((call) => call.method === "start");
    expect(starts.at(-1)).toMatchObject({ options: { session: undefined } });
    expect(wentOn(row.key)).toMatchObject({ from: "never-stored", lost: true });
    const conversation = conversationOf(row.key);
    expect(conversation.entries.flatMap((entry) => (entry.kind === "note" ? [entry.text] : []))).toEqual([
      "Claude Code kept no record of this session's last run, never-st, nor of the conversations before it, so it goes on as a fresh conversation from its notes. History finds it by never-st if it is stored elsewhere.",
    ]);
    // The row keeps its ancestry even when there is nothing whole to resume.
    expect(wholeOf(byKey(row.key)!)).toBeNull();
    expect(await resumeWhole(row.key)).toBe(false);
    // The user gets on: what they send reaches the fresh run, with the
    // notes ahead of it.
    send(row.key, "Where are we?");
    fake.turn(handleOf(row.key)!, "Here.");
    expect(agentTexts(conversation)).toContain("Here.");
    expect(lineage()).toEqual({
      "never-stored": "gone-too",
      [byKey(row.key)!.id!]: "never-stored",
    });
  });

  it("starts a brand-new row nothing was said in afresh, saying nothing, where its id holds nothing", async () => {
    const { session, handle } = await started();
    const first = byKey(session.key)!.id!;
    fake.end(handle, false);
    storedOnly(() => WARM);
    await resume(session.key);
    const starts = fake.calls.filter((call) => call.method === "start");
    expect(starts.at(-1)).toMatchObject({ options: { session: undefined } });
    expect(byKey(session.key)!.status).toBe("running");
    expect(byKey(session.key)!.id).not.toBe(first);
    expect(wentOn(session.key)).toBeNull();
    const notes = conversationOf(session.key).entries.flatMap((entry) => (entry.kind === "note" ? [entry.text] : []));
    expect(notes).toEqual(["claude ended with code 1"]);
    expect(lineage()).toEqual({});
  });

  it("leaves a running row as it is when its id reads as holding nothing", async () => {
    const { key, handle } = await large();
    const id = byKey(key)!.id!;
    going.lineage[id] = "earlier";
    const { judged, kept } = storedOnly(() => COLD);
    kept.add("earlier");
    expect(await goOnIfCold(key, Date.now(), true)).toBe(false);
    expect(await goOnAfterLimit(key, Date.now())).toBe(false);
    expect(judged).toEqual([id, id]);
    expect(handleOf(key)).toBe(handle);
    expect(byKey(key)!.id).toBe(id);
    expect(wentOn(key)).toBeNull();
    expect(lineage()).toEqual({ [id]: "earlier" });
  });

  async function large() {
    const row = await started();
    fake.emit(row.handle, { type: "context", used: 400_000, size: 1_000_000 });
    await settled();
    return row;
  }

  it("holds what the user sends while the core judges, and goes on before it goes", async () => {
    const judged = judging();
    const { key, handle } = await large();
    const going = goOnIfCold(key);
    // Counted as starting again, so the composer holds a message.
    expect(linkFor(key).restarting).toBe(true);
    judged(COLD);
    expect(await going).toBe(true);
    expect(linkFor(key).restarting).toBe(false);
    expect(handleOf(key)).not.toBe(handle);
    const starts = fake.calls.filter((call) => call.method === "start");
    expect(starts.at(-1)).toMatchObject({ options: { session: undefined } });
    // The fresh run is not judged again before its first message.
    expect(await goOnIfCold(key, Date.now(), true)).toBe(false);
  });

  it("leaves the run as it is when a message reached it while the core judged", async () => {
    const judged = judging();
    const { key, handle } = await large();
    const going = goOnIfCold(key);
    send(key, "Carry on", [], "another-session");
    judged(COLD);
    expect(await going).toBe(false);
    expect(handleOf(key)).toBe(handle);
    expect(linkFor(key).restarting).toBe(false);
    expect(fake.calls.filter((call) => call.method === "stop")).toHaveLength(0);
  });

  it("leaves a run with a wake-up of its own pending", async () => {
    judging();
    const { key, handle } = await large();
    fake.startTurn(handle);
    fake.tool(handle, "ScheduleWakeup", { delaySeconds: 600, prompt: "again" }, "scheduled");
    fake.endTurn(handle);
    await settled();
    expect(await goOnIfCold(key, Date.now() + 3_600_000, true)).toBe(false);
    expect(linkFor(key).restarting).toBe(false);
  });
});

describe("a session the usage limit cut short", () => {
  /** The reset the agent names, two minutes gone, in seconds. Read once per
      test, so a second ticking over never moves it. */
  let named = 0;
  beforeEach(() => {
    named = Math.floor(Date.now() / 1000) - 120;
  });
  const reset = () => named;
  const notes = (conversation: ReturnType<typeof conversationOf>) =>
    conversation.entries.flatMap((entry) => (entry.kind === "note" ? [entry.text] : []));

  /** A core that reads the session window as open since the reset, and
      briefs a conversation asked to go on from its notes. */
  function core(briefing: string | null = "BRIEFING", agent = "claude-code", model?: string) {
    const asked: { always?: boolean }[] = [];
    const own = (window as unknown as { __CHORD_CORE__: Record<string, unknown> }).__CHORD_CORE__;
    own.goingOn = async (options: { always?: boolean }) => {
      asked.push(options);
      return { context: 40_000, idle: 60, goesOn: briefing !== null, briefing, model };
    };
    own.accountLimits = async () => ({
      type: "limits",
      agent,
      plan: "max",
      readAt: Math.floor(Date.now() / 1000),
      takenAt: Math.floor(Date.now() / 1000),
      windows: [{ kind: "session", model: null, percent: 3, resetsAt: reset() + 5 * 3600, severity: "normal" }],
    });
    return asked;
  }

  /** A row with the choice on whose account has a session window. */
  async function chosen(agent: "claude-code" | "codex" = "claude-code") {
    const row = await started({agent});
    fake.limits(row.handle, [{ kind: "session", percent: 100 }], { takenAt: 1_000 });
    chooseResume(row.key, true);
    return row;
  }

  /** A turn of the user's that the agent ends as refused by the limit. */
  function refused(key: string, handle: string, window: "session" | "weekly" | null = "session") {
    send(key, "Build it.");
    fake.startTurn(handle);
    fake.emit(handle, { type: "limitReached", window, resetsAt: reset() });
    fake.endTurn(handle, "failed", "You've hit your limit");
  }

  it.each([true, false])("respects a known default after a limit (record lost: %s)", async (lost) => {
    core("BRIEFING", "claude-code", "claude-opus");
    const { key, handle, session } = await chosen();
    session.model = null;
    if (lost) {
      localStorage.removeItem("chord.models");
      resetModels();
    }
    refused(key, handle);
    await settled();
    await look();
    await settled();
    expect(fake.calls.filter((call) => call.method === "start").at(-1)).toMatchObject({
      options: { session: undefined, model: lost ? "claude-opus" : undefined },
    });
  });

  it.each([null, pluginMark("local", "watch"), WORKBENCH, "starter"])(
    "keeps the wait through an empty automatic turn from %s and resumes once after waking",
    async (from) => {
      vi.useFakeTimers({ toFake: ["Date", "setInterval", "clearInterval"] });
      onTestFinished(() => { vi.useRealTimers(); });
      vi.setSystemTime(new Date("2030-01-02T23:30:00Z"));
      named = Date.now() / 1000 + 3600;
      const asked = core();
      const { key, handle, session } = await chosen();
      refused(key, handle);
      const when = resumesWords(session);
      expect(when).not.toBeNull();
      if (from !== null) send(key, "Watch finished", [], from);
      fake.startTurn(handle);
      fake.endTurn(handle, "done", undefined, 0);
      expect(resumesWords(session)).toBe(when);
      expect(conversationOf(key).stoppedAt?.resetsAt).toBe(named);
      await look();
      expect(asked).toHaveLength(0);
      vi.setSystemTime(named * 1000 + 3_600_000);
      await look();
      await look();
      expect(asked).toHaveLength(1);
      expect(sends().filter((call) => call.text.endsWith(GO_ON)).map((call) => call.text)).toEqual([
        `BRIEFING\n\n${unansweredNote([{ text: "Build it.", images: 0 }])}\n\n${GO_ON}`,
      ]);
    },
  );

  it("ends the wait on main-thread output even without reported usage", async () => {
    const { key, handle, session } = await chosen();
    refused(key, handle);
    fake.startTurn(handle, []);
    fake.emit(handle, { type: "text", block: "reply", parent: null, text: "Finished.", done: true });
    fake.emit(handle, { type: "turnEnded", outcome: "done", error: null, usage: null, durationMs: null, totalCostUsd: null });
    expect(resumesWords(session)).toBeNull();
    expect(conversationOf(key).stoppedAt).toBeNull();
  });

  it("keeps waiting through automatic compaction", async () => {
    const { key, handle, session } = await chosen();
    refused(key, handle);
    expect(await compact(key, "", true)).toBe(true);
    expect(resumesWords(session)).not.toBeNull();
  });

  it.each(["compact", "command", "review"])("ends the wait when the user asks to run %s", async (action) => {
    const { key, handle, session } = await chosen(action === "review" ? "codex" : "claude-code");
    refused(key, handle);
    expect(resumesWords(session)).not.toBeNull();
    if (action === "compact") expect(await compact(key)).toBe(true);
    else if (action === "review") expect(await review(key, { type: "uncommittedChanges" })).toBe(true);
    else expect(run(key, "pwd")).not.toBeNull();
    expect(resumesWords(session)).toBeNull();
    expect(continueAfterLimit(key)).toBe(false);
  });

  it("keeps Continue available through an empty notification with the choice off", async () => {
    const { key, handle, session } = await chosen();
    chooseResume(key, false);
    named = Math.floor(Date.now() / 1000) + 3600;
    refused(key, handle);
    fake.startTurn(handle, []);
    fake.endTurn(handle, "done", undefined, 0);
    expect(resumesWords(session)).toBeNull();
    expect(conversationOf(key).stoppedAt?.resetsAt).toBe(named);
    expect(continueAfterLimit(key)).toBe(true);
    expect(resumesWords(session)).not.toBeNull();
  });

  it("ends the wait when the agent continues working or the user interrupts a background turn", async () => {
    const { key, handle, session } = await chosen();
    refused(key, handle);
    fake.turn(handle, "Finished.");
    expect(resumesWords(session)).toBeNull();
    refused(key, handle);
    fake.startTurn(handle);
    fake.endTurn(handle, "interrupted", undefined, 0);
    expect(resumesWords(session)).toBeNull();
  });

  it.each(["claude-code", "codex"] as const)("%s goes on by itself from its notes once the limit has reset, and says so", async (agent) => {
    const asked = core("BRIEFING",agent);
    const { key, handle, session } = await chosen(agent);
    refused(key, handle);
    await settled();
    expect(resumesWords(session)).toMatch(/^resumes /);
    expect(stateWord(session)).toBe(resumesWords(session));
    await look();
    await settled();
    // Small and warm, it still goes on from its notes, never whole.
    expect(asked).toMatchObject([{ always: true, session: agent === "codex" ? "agent-thread-1" : "integrated-session-1" }]);
    expect(handleOf(key)).not.toBe(handle);
    expect(fake.calls.filter((call) => call.method === "stop")).toHaveLength(1);
    expect(fake.calls.filter((call) => call.method === "start").at(-1)).toMatchObject({
      options: { session: undefined },
    });
    const sent = fake.calls.filter((call) => call.method === "send").at(-1) as { id: string; text: string };
    expect(sent.id).toBe(handleOf(key));
    expect(sent.text).toBe(`BRIEFING\n\n${unansweredNote([{ text: "Build it.", images: 0 }])}\n\n${GO_ON}`);
    expect(conversationOf(key).afterLimit).toBe(reset() * 1000);
    expect(conversationOf(key).wentOn).toBe(true);
    expect(resumesWords(session)).toBeNull();
    // Looked at again, nothing more is sent.
    await look(Date.now() + MARGIN);
    expect(fake.calls.filter((call) => call.method === "send")).toHaveLength(2);
  });

  it("a reviewer handed to the gate never resumes its limited conversation", async () => {
    core();
    const {key, handle, session}=await chosen();
    send(key,"Review it."); fake.startTurn(handle);
    fake.emit(handle,{type:"limitReached",window:"session",resetsAt:reset(),reviewTakeover:true});
    fake.endTurn(handle,"failed","You've hit your limit");
    await settled();
    expect(reviewTakeovers.has(session.token)).toBe(true);
    expect(resumesWords(session)).toBeNull();
    await look(); await settled();
    expect(handleOf(key)).toBe(handle);
    expect(fake.calls.filter(c=>c.method==="start")).toHaveLength(1);
    expect(fake.calls.filter(c=>c.method==="send")).toHaveLength(1);
    // Taken up again by the user, it answers for itself.
    send(key, "Go on.");
    fake.startTurn(handle);
    expect(reviewTakeovers.has(session.token)).toBe(false);
  });

  const sends = () => fake.calls.filter((call) => call.method === "send") as { id: string; text: string; images: IntegratedImage[] }[];
  const image = (data: string): IntegratedImage => ({ mediaType: "image/png", data });
  /** The user's message, refused by the limit in a turn of its own. */
  function refusedToo(key: string, handle: string, words: string, images: IntegratedImage[] = [], from: string | null = null) {
    send(key, words, images, from);
    fake.startTurn(handle);
    fake.emit(handle, { type: "limitReached", window: "session", resetsAt: reset() });
    fake.endTurn(handle, "failed", "You've hit your limit");
  }
  const spokenText = (text: string) => spokenWords(text, true).text;
  const userTexts = (key: string) =>
    conversationOf(key)
      .order.map((id) => conversationOf(key).messages[id])
      .filter((said) => said !== undefined);

  it("carries every message written while the limit held, in order with their images, as it goes on", async () => {
    const briefing = `${GOING_ON_HEAD}\n\nNo notes.\n${GOING_ON_END}`;
    core(briefing);
    const { key, handle } = await chosen();
    refused(key, handle);
    refusedToo(key, handle, "Also add tests.", [image("one")]);
    refusedToo(key, handle, "And the docs.\nBoth of them.", [image("two"), image("three")]);
    // Each refused message carried the ones before it, and only those.
    expect(sends()[1].text).toBe(`${unansweredNote([{ text: "Build it.", images: 0 }])}\n\nAlso add tests.`);
    expect(sends()[2].text).toBe(
      `${unansweredNote([
        { text: "Build it.", images: 0 },
        { text: "Also add tests.", images: 1 },
      ])}\n\nAnd the docs.\nBoth of them.`,
    );
    expect(sends()[2].images).toEqual([image("one"), image("two"), image("three")]);
    await settled();
    await look();
    await settled();
    const sent = sends().at(-1)!;
    expect(sent.id).toBe(handleOf(key));
    expect(sent.text).toBe(
      `${briefing}\n\n${unansweredNote([
        { text: "Build it.", images: 0 },
        { text: "Also add tests.", images: 1 },
        { text: "And the docs.\nBoth of them.", images: 2 },
      ])}\n\n${GO_ON}`,
    );
    expect(sent.images).toEqual([image("one"), image("two"), image("three")]);
    // Answered, nothing is carried again.
    fake.turn(handleOf(key)!, "Done all three.");
    send(key, "Thanks.");
    expect(sends().at(-1)!.text).toBe("Thanks.");
  });

  it("sends a slash command alone, and its turn neither carries nor ends what the limit left unanswered", async () => {
    const { key, handle } = await started();
    refused(key, handle);
    await settled();
    send(key, "/compact Keep the build notes");
    expect(sends().at(-1)!.text).toBe("/compact Keep the build notes");
    // The command's turn ends after the reset, as an answered one would.
    fake.turn(handle, "");
    await settled();
    send(key, "Go on.");
    expect(sends().at(-1)!.text).toBe(`${unansweredNote([{ text: "Build it.", images: 0 }])}\n\nGo on.`);
  });

  it("carries them with a message sent while a command is on its way, or running", async () => {
    const { key, handle } = await started();
    refused(key, handle);
    await settled();
    send(key, "/compact");
    send(key, "Go on.");
    expect(sends().map((one) => one.text).slice(-2)).toEqual([
      "/compact",
      `${unansweredNote([{ text: "Build it.", images: 0 }])}\n\nGo on.`,
    ]);
    const other = await started();
    refused(other.key, other.handle);
    await settled();
    send(other.key, "/compact");
    fake.startTurn(other.handle);
    send(other.key, "Go on.");
    expect(sends().at(-1)!.text).toBe(`${unansweredNote([{ text: "Build it.", images: 0 }])}\n\nGo on.`);
  });

  it("carries a command the limit refused as the words it was", async () => {
    const { key, handle } = await started();
    refused(key, handle);
    refusedToo(key, handle, "/review the diff");
    expect(sends().at(-1)!.text).toBe("/review the diff");
    send(key, "Go on.");
    expect(sends().at(-1)!.text).toBe(
      `${unansweredNote([
        { text: "Build it.", images: 0 },
        { text: "/review the diff", images: 0 },
      ])}\n\nGo on.`,
    );
  });

  it("carries them with a command sent with an image, which goes as words", async () => {
    const { key, handle } = await started();
    refused(key, handle);
    await settled();
    send(key, "/context", [image("one")]);
    expect(sends().at(-1)!.text).toBe(`${unansweredNote([{ text: "Build it.", images: 0 }])}\n\n/context`);
  });

  it("keeps them for the next message after a command that never reached the agent", async () => {
    const { key, handle } = await started();
    refused(key, handle);
    await settled();
    const own = (window as unknown as { __CHORD_CORE__: Record<string, unknown> }).__CHORD_CORE__;
    const send_ = own.integratedSend;
    own.integratedSend = async () => {
      throw new Error("the pipe broke");
    };
    send(key, "/compact");
    await settled();
    own.integratedSend = send_;
    send(key, "Go on.");
    expect(sends().at(-1)!.text).toBe(`${unansweredNote([{ text: "Build it.", images: 0 }])}\n\nGo on.`);
  });

  it("resumes no conversation whole while the agent waits on the user", async () => {
    const { key, handle } = await started();
    going.runs[key] = { from: "earlier", context: null, briefing: null, spoken: false };
    fake.startTurn(handle);
    const request = fake.ask(handle, "commandExecution", { command: "ls" });
    fake.emit(handle, { type: "state", state: "asking" });
    expect(await resumeWhole(key)).toBe(false);
    expect(handleOf(key)).toBe(handle);
    expect(conversationOf(key).open.map((open) => open.request)).toEqual([request]);
  });

  it("goes on as it is, briefed, where its run went on and only a command was refused", async () => {
    core();
    const { key, handle } = await chosen();
    going.runs[key] = { from: "earlier", context: null, briefing: "BRIEFING", spoken: false };
    refusedToo(key, handle, "/review");
    expect(sends().at(-1)!.text).toBe("/review");
    await settled();
    await look();
    await settled();
    expect(handleOf(key)).toBe(handle);
    expect(fake.calls.filter((call) => call.method === "stop")).toHaveLength(0);
    expect(sends().at(-1)!.text).toBe(
      `BRIEFING\n\n${unansweredNote([{ text: "/review", images: 0 }])}\n\n${GO_ON}`,
    );
    expect(wentOn(key)?.briefing).toBeNull();
  });

  it("shows each message once, in the order written, with its own images", async () => {
    core(`${GOING_ON_HEAD}\n\nNo notes.\n${GOING_ON_END}`);
    const { key, handle } = await chosen();
    refused(key, handle);
    refusedToo(key, handle, "Also add tests.", [image("one")]);
    await settled();
    await look();
    await settled();
    const said = userTexts(key);
    expect(said.map((one) => spokenText(one.text))).toEqual([
      "Build it.",
      "Also add tests.",
      GO_ON,
    ]);
    expect(said.map((one) => ownImagesOf(one.text, one.images))).toEqual([[], [image("one")], []]);
  });

  it("carries them with the user's own message where the user wrote to it while it started", async () => {
    core();
    const { key, handle } = await chosen();
    refused(key, handle);
    expect(await goOnAfterLimit(key, reset() * 1000)).toBe(true);
    await settled();
    send(key, "Go on, and keep it small.", [image("mine")]);
    const sent = sends().at(-1)!;
    expect(sent.id).toBe(handleOf(key));
    expect(sent.id).not.toBe(handle);
    expect(sent.text).toBe(
      `BRIEFING\n\n${unansweredNote([{ text: "Build it.", images: 0 }])}\n\nGo on, and keep it small.`,
    );
    expect(sent.images).toEqual([image("mine")]);
    expect(sends().some((one) => one.text.includes(GO_ON))).toBe(false);
  });

  it("carries them where the user chose on the limit's notice to go on", async () => {
    core();
    const { key, handle } = await started();
    fake.limits(handle, [{ kind: "session", percent: 100 }], { takenAt: 1_000 });
    refused(key, handle);
    refusedToo(key, handle, "Also add tests.");
    expect(continueAfterLimit(key)).toBe(true);
    await settled();
    await look();
    await settled();
    expect(sends().at(-1)!.text).toBe(
      `BRIEFING\n\n${unansweredNote([
        { text: "Build it.", images: 0 },
        { text: "Also add tests.", images: 0 },
      ])}\n\n${GO_ON}`,
    );
  });

  it("carries them to the run that holds the conversation where the user writes to it after the reset", async () => {
    const { key, handle } = await started();
    refused(key, handle);
    refusedToo(key, handle, "Also add tests.");
    send(key, "Go on.");
    const sent = sends().at(-1)!;
    expect(sent.id).toBe(handle);
    expect(sent.text).toBe(
      `${unansweredNote([
        { text: "Build it.", images: 0 },
        { text: "Also add tests.", images: 0 },
      ])}\n\nGo on.`,
    );
    // A message sent behind it carries nothing: the first holds them.
    send(key, "And quickly.");
    expect(sends().at(-1)!.text).toBe("And quickly.");
  });

  it("carries them again after a message that carried them never reached the agent", async () => {
    const { key, handle } = await started();
    refused(key, handle);
    const own = (window as unknown as { __CHORD_CORE__: Record<string, unknown> }).__CHORD_CORE__;
    const send_ = own.integratedSend;
    own.integratedSend = async () => {
      throw new Error("the pipe broke");
    };
    send(key, "Go on.");
    await settled();
    own.integratedSend = send_;
    send(key, "Go on, again.");
    expect(sends().at(-1)!.text).toBe(
      `${unansweredNote([
        { text: "Build it.", images: 0 },
        { text: "Go on.", images: 0 },
      ])}\n\nGo on, again.`,
    );
    // Carried, the message that failed is not put back to be sent twice.
    const failed = userTexts(key).find((said) => spokenText(said.text) === "Go on.");
    expect(failed).toMatchObject({ state: "taken", placed: true });
  });

  it("carries a director's message with them but never as the user's", async () => {
    const { key, handle } = await started();
    refused(key, handle);
    refusedToo(key, handle, "Check the build.", [], "Starter");
    expect(sends().at(-1)!.text).toBe(`${unansweredNote([{ text: "Build it.", images: 0 }])}\n\nCheck the build.`);
    send(key, "Go on.");
    expect(sends().at(-1)!.text).toBe(`${unansweredNote([{ text: "Build it.", images: 0 }])}\n\nGo on.`);
  });

  it("leaves out a message whose sender the window lost, and tells the user once to send it again", async () => {
    const before = await started();
    refused(before.key, before.handle);
    refusedToo(before.key, before.handle, "Check the build.", [], "Starter");
    // The window's record of who sent what is lost across a restart.
    localStorage.removeItem("chord.senders");
    resetSessions();
    resetIntegrated();
    resetSenders();
    stopListening();
    stopListening = await listenIntegrated();
    const row = reopened(PROJECT, "integrated-session-1", "claude-code", null, null, null, "integrated");
    expect(await reattach(row.key, before.handle)).toBe("up");
    send(row.key, "Go on.");
    expect(sends().at(-1)!.text).toBe(`${unansweredNote([{ text: "Build it.", images: 0 }])}\n\nGo on.`);
    const going = userTexts(row.key).find((said) => said.text === sends().at(-1)!.text)!;
    expect(leftOutOf(going.id)).toBe(1);
    // Told once: a message sent behind it neither carries nor counts it.
    send(row.key, "And quickly.");
    const quickly = userTexts(row.key).at(-1)!;
    expect(sends().at(-1)!.text).toBe("And quickly.");
    expect(leftOutOf(quickly.id)).toBeNull();
  });

  it("carries them on past a turn after the limit that was stopped, with its own message", async () => {
    const { key, handle } = await started();
    refused(key, handle);
    send(key, "Go on.");
    fake.startTurn(handle);
    fake.endTurn(handle, "interrupted");
    send(key, "Never mind.");
    expect(sends().at(-1)!.text).toBe(
      `${unansweredNote([
        { text: "Build it.", images: 0 },
        { text: "Go on.", images: 0 },
      ])}\n\nNever mind.`,
    );
    fake.startTurn(handle);
    fake.endTurn(handle, "done");
    send(key, "Thanks.");
    expect(sends().at(-1)!.text).toBe("Thanks.");
  });

  it("carries what the user typed of each after a reload, never the notes Chord joined to it", async () => {
    const { key, handle } = await started();
    refused(key, handle);
    send(key, "Go on.");
    fake.startTurn(handle);
    fake.endTurn(handle, "failed", "API Error: 529 overloaded");
    const read = new Conversation(() => 99_000);
    const history = await fake.history({ agent: "claude-code", project: "/repo", session: "integrated-session-1" });
    read.lay(history!, null);
    const backlog = read.unanswered((said) => carriesNote(said.text));
    expect(backlog.map((said) => spokenText(said.text))).toEqual(["Go on."]);
    const carried = backlog.flatMap((said) => [
      ...carriedBy(said.text, said.images),
      typedWords(said.text, said.images, typedOf(said.id))!,
    ]);
    expect(carried.map((said) => said.text)).toEqual(["Build it.", "Go on."]);
  });

  it("a limit refusing the turn it sent at once is said and not waited for", async () => {
    core();
    const { key, handle, session } = await chosen();
    refused(key, handle);
    await look();
    await settled();
    const next = handleOf(key)!;
    fake.startTurn(next);
    fake.emit(next, { type: "limitReached", window: "session", resetsAt: reset() });
    fake.endTurn(next, "failed", "You've hit your limit");
    await settled();
    expect(resumesWords(session)).toBeNull();
    expect(notes(conversationOf(key))).toContain(
      "The usage limit stopped it again. It does not go on by itself until you write to it.",
    );
  });

  it("waits again for a later window's limit that ends the turn it sent", async () => {
    core();
    const { key, handle, session } = await chosen();
    refused(key, handle);
    await look();
    await settled();
    const next = handleOf(key)!;
    fake.startTurn(next);
    fake.emit(next, { type: "limitReached", window: "session", resetsAt: reset() + 5 * 3600 });
    fake.endTurn(next, "failed", "You've hit your limit");
    await settled();
    expect(resumesWords(session)).toMatch(/^resumes /);
    expect(notes(conversationOf(key))).not.toContain(
      "The usage limit stopped it again. It does not go on by itself until you write to it.",
    );
  });

  it("never goes on after a turn that ended any other way", async () => {
    const asked = core();
    const { key, handle, session } = await chosen();
    // A turn that failed with no word from the agent that it was the limit.
    send(key, "One.");
    fake.startTurn(handle);
    fake.endTurn(handle, "failed", "API Error: 529 overloaded");
    expect(resumesWords(session)).toBeNull();
    // A turn the user stopped, though the limit was named in it.
    send(key, "Two.");
    fake.startTurn(handle);
    fake.emit(handle, { type: "limitReached", window: "session", resetsAt: reset() });
    fake.endTurn(handle, "interrupted");
    expect(resumesWords(session)).toBeNull();
    // A turn that finished, and one a week's limit refused.
    send(key, "Three.");
    fake.startTurn(handle);
    fake.emit(handle, { type: "limitReached", window: "session", resetsAt: reset() });
    fake.endTurn(handle, "done");
    expect(resumesWords(session)).toBeNull();
    refused(key, handle, "weekly");
    expect(resumesWords(session)).toBeNull();
    refused(key, handle, null);
    expect(resumesWords(session)).toBeNull();
    await look();
    await settled();
    expect(asked).toHaveLength(0);
    expect(handleOf(key)).toBe(handle);
  });

  it("never goes on with the choice off, once the run ended, or after a turn began", async () => {
    const asked = core();
    const off = await started();
    fake.limits(off.handle, [{ kind: "session", percent: 100 }], { takenAt: 1_000 });
    refused(off.key, off.handle);
    expect(resumesWords(off.session)).toBeNull();
    const over = await chosen();
    refused(over.key, over.handle);
    expect(resumesWords(over.session)).not.toBeNull();
    fake.end(over.handle);
    await settled();
    expect(resumesWords(over.session)).toBeNull();
    const began = await chosen();
    refused(began.key, began.handle);
    send(began.key, "Again.");
    fake.startTurn(began.handle);
    expect(resumesWords(began.session)).toBeNull();
    await look();
    await settled();
    expect(asked).toHaveLength(0);
    expect(handleOf(off.key)).toBe(off.handle);
    expect(handleOf(began.key)).toBe(began.handle);
  });

  it("leaves the run as it is where the core writes no briefing, and says so", async () => {
    const asked = core(null);
    const { key, handle } = await chosen();
    refused(key, handle);
    const sends = fake.calls.filter((call) => call.method === "send").length;
    await look();
    await settled();
    expect(asked).toHaveLength(1);
    expect(handleOf(key)).toBe(handle);
    expect(fake.calls.filter((call) => call.method === "stop")).toHaveLength(0);
    expect(fake.calls.filter((call) => call.method === "send")).toHaveLength(sends);
    expect(notes(conversationOf(key))).toContain(
      "Did not go on by itself: the conversation could not be started again from its notes.",
    );
    expect(conversationOf(key).afterLimit).toBeNull();
  });

  it("goes on whole, the run left as it is, while notes are switched off", async () => {
    const asked = core();
    switches.notes = false;
    try {
      const { key, handle, session } = await chosen();
      refused(key, handle);
      await settled();
      await look();
      await settled();
      // No briefing is asked for and the run is not started again.
      expect(asked).toHaveLength(0);
      expect(handleOf(key)).toBe(handle);
      expect(fake.calls.filter((call) => call.method === "stop")).toHaveLength(0);
      const sent = fake.calls.filter((call) => call.method === "send").at(-1) as { id: string; text: string };
      expect(sent.id).toBe(handle);
      expect(sent.text).toBe(`${unansweredNote([{ text: "Build it.", images: 0 }])}\n\n${GO_ON}`);
      expect(conversationOf(key).wentOn).toBe(false);
      expect(notes(conversationOf(key)).filter((note) => note.startsWith("Did not go on"))).toEqual([]);
      expect(resumesWords(session)).toBeNull();
    } finally {
      switches.notes = true;
    }
  });

  it("carries the messages the limit left unanswered with the line, while notes are switched off", async () => {
    core();
    switches.notes = false;
    try {
      const { key, handle } = await chosen();
      refused(key, handle);
      refusedToo(key, handle, "Also add tests.", [image("one")]);
      refusedToo(key, handle, "Check the build.", [], "Starter");
      await settled();
      await look();
      await settled();
      // The live run is sent the line, and the user's messages go with it,
      // in order with their images; the director's does not.
      const sent = sends().at(-1)!;
      expect(sent.id).toBe(handle);
      expect(sent.text).toBe(
        `${unansweredNote([
          { text: "Build it.", images: 0 },
          { text: "Also add tests.", images: 1 },
        ])}\n\n${GO_ON}`,
      );
      expect(sent.images).toEqual([image("one")]);
      // Answered, nothing is carried again.
      fake.startTurn(handle);
      fake.endTurn(handle, "done");
      send(key, "Thanks.");
      expect(sends().at(-1)!.text).toBe("Thanks.");
    } finally {
      switches.notes = true;
    }
  });
});

describe("an integrated session behind its row", () => {
  it("starts the agent and takes the conversation's id from ready, heard before the start answered", async () => {
    const { session, handle } = await started();
    expect(fake.calls[0]).toMatchObject({
      method: "start",
      options: { agent: "claude-code", project: PROJECT },
    });
    expect(handle).toBe("int-1");
    expect(session.status).toBe("running");
    expect(session.id).toBe("integrated-session-1");
    expect(isMine(PROJECT, "integrated-session-1")).toBe(true);
    expect(conversationOf(session.key).ready?.sessionId).toBe("integrated-session-1");
  });

  it("takes the id from ready for an agent that makes its own", async () => {
    await install({ mints: true });
    const { session } = await started();
    expect(session.id).toBe("agent-thread-1");
  });

  it("resumes a past conversation by its id", async () => {
    const { session } = await started({ resumedFrom: "old-conversation" });
    expect(fake.calls.find((call) => call.method === "start")).toMatchObject({
      options: { session: "old-conversation" },
    });
    expect(session.id).toBe("old-conversation");
  });

  it("runs no message sent to it once it went on on another machine, past its turn here", async () => {
    const { session } = await started();
    chordAccount.overview.movedAway = [
      {
        token: session.token,
        machineId: "d2",
        machine: "Studio MacBook",
        at: Date.now(),
        stage: "done",
        kept: null,

      },
    ];
    onTestFinished(() => {
      chordAccount.overview.movedAway = [];
    });
    expect(send(session.key, "do it")).toBeNull();
    await settled();
    expect(fake.calls.filter((call) => call.method === "send")).toHaveLength(0);
    expect(session.working).toBe(false);
  });

  it.each([false, true])("a requested stop preserves unread=%s through idle and exit", async (unread) => {
    const { session, handle } = await started();
    attention.focused = false;
    send(session.key, "go");
    fake.startTurn(handle);
    if (unread) markUnread(session.key);
    const notify = vi.fn();
    onWaiting(notify);
    onTestFinished(() => onWaiting(null));
    const idle = { id: handle, type: "state", state: "idle", stopped: true } as const;
    heard(idle);
    expect(session.unread).toBe(unread);
    const end = { id: handle, type: "ended", clean: false, code: null, stopped: true } as const;
    heard(end);
    expect(notify).not.toHaveBeenCalled();
    expect(session.unread).toBe(unread);
    expect(session.working).toBe(false);
  });

  it("says on its row what the core's events say: working, asking, idle", async () => {
    const { session, handle } = await started();
    attention.focused = false;
    send(session.key, "do it");
    expect(session.working).toBe(true);
    fake.startTurn(handle);
    const request = fake.ask(handle, "Bash", { command: "ls" });
    expect(session.working).toBe(false);
    expect(session.needs).toBe("permission");
    expect(session.unread).toBe(true);
    fake.answer(handle, request, "allow");
    expect(session.needs).toBeNull();
    expect(session.working).toBe(true);
    fake.emit(handle, { type: "text", block: "b", parent: null, text: "## Done\nAll three files pass.", done: true });
    fake.endTurn(handle);
    expect(session.working).toBe(false);
    expect(session.note).toBe("Done");
  });

  it("settles the question when a new turn takes an earlier queued reply", async () => {
    const { session, handle } = await started();
    fake.startTurn(handle, []);
    const reply = send(session.key, "West")!;
    expect(conversationOf(session.key).messages[reply].state).toBe("queued");
    fake.emit(handle, { type: "turnEnded", outcome: "done", needsUser: { id: 7, line: "East?" }, error: null, usage: null, durationMs: null, totalCostUsd: null });
    expect(waitsOn(session)).toBe("question");
    fake.startTurn(handle, [reply]);
    expect(conversationOf(session.key).messages[reply].state).toBe("taken");
    expect(waitsOn(session)).toBeNull();
    fake.endTurn(handle);
    expect(waitsFor(session)).toBeNull();
  });

  it("takes the host question on a replayed idle end", async () => {
    const { session, handle } = await started();
    session.needsUser = "East?";
    fake.emit(handle, { type: "ended", clean: false, code: null, needsUser: { id: 7, line: "West?" } });
    expect(waitsFor(session)).toBe("West?");
  });

  it("keeps an earlier question after a card answer", async () => {
    const { session, handle } = await started();
    session.needsUser = "East?";
    fake.startTurn(handle, []);
    const request = fake.ask(handle, "Bash", { command: "pwd" });
    fake.answer(handle, request, "allow");
    fake.endTurn(handle);
    expect(waitsFor(session)).toBe("East?");
  });

  it.each([false, true])("keeps the question when the remote run goes away unless stopped (%s)", async stopped => {
    const { session, handle } = await started();
    fake.startTurn(handle, []);
    fake.emit(handle, { type: "turnEnded", outcome: "done", needsUser: { id: 7, line: "East?" }, error: null, usage: null, durationMs: null, totalCostUsd: null });
    viewed(session.key);
    endedAway(session.key, stopped);
    expect(waitsFor(session)).toBe(stopped ? null : "East?");
  });

  it("keeps a turn question after a look and settles it on a message from another device", async () => {
    const { session, handle } = await started();
    send(session.key, "go");
    fake.startTurn(handle);
    noted(session.key, "Build ready");
    fake.emit(handle, { type: "turnEnded", outcome: "done", needsUser: { id: 7, line: "Which region?" }, error: null, usage: null, durationMs: null, totalCostUsd: null });
    viewed(session.key);
    expect(session.unread).toBe(false);
    expect(waitsOn(session)).toBe("question");
    expect(waitsFor(session)).toBe("Which region?");
    expect(conversationOf(session.key).open).toHaveLength(0);
    fake.emit(handle, { type: "message", message: "other", state: "sent", text: "West", error: null, images: [] });
    expect(waitsOn(session)).toBeNull();
    expect(waitsFor(session)).toBeNull();
  });

  it("keeps a line the agent left of its own over its last words", async () => {
    const { session, handle } = await started();
    send(session.key, "go");
    noted(session.key, "Waiting on the review");
    fake.turn(handle, "Finished.");
    expect(session.note).toBe("Waiting on the review");
  });

  it("is read when the user is looking at it", async () => {
    const { session, handle } = await started();
    attention.focused = true;
    sessions.active = session.key;
    send(session.key, "go");
    fake.turn(handle, "ok");
    expect(session.unread).toBe(false);
  });

  // Claude Code compacts a long conversation by itself before its cache
  // expires, in a turn of its own with nothing said: housekeeping, which
  // leaves a read row read and puts no old line back under its name.
  it("takes a compaction the agent does by itself while idle for nothing new", async () => {
    const { session, handle } = await started();
    attention.focused = false;
    send(session.key, "go");
    fake.turn(handle, "All green.");
    expect(session.unread).toBe(true);
    expect(session.note).toBe("All green.");
    attention.focused = true;
    sessions.active = session.key;
    viewed(session.key);
    attention.focused = false;

    fake.emit(handle, { type: "turnStarted", messages: [] });
    fake.compaction(handle);
    fake.context(handle, 20_000, 200_000);
    fake.notice(handle, "Context compacted.");
    fake.endTurn(handle);
    expect(session.working).toBe(false);
    expect(session.unread).toBe(false);
    expect(session.note).toBeNull();

    // A turn of its own that says something is news.
    fake.emit(handle, { type: "turnStarted", messages: [] });
    fake.emit(handle, { type: "text", block: "r", parent: null, text: "The review is back.", done: true });
    fake.endTurn(handle);
    expect(session.unread).toBe(true);
    expect(session.note).toBe("The review is back.");
  });

  it("takes what the agent tells of its goal while idle for nothing new", async () => {
    const { session, handle } = await started();
    attention.focused = false;
    send(session.key, "go");
    fake.turn(handle, "All green.");
    attention.focused = true;
    sessions.active = session.key;
    viewed(session.key);
    attention.focused = false;

    fake.emit(handle, { type: "turnStarted", messages: [] });
    fake.emit(handle, { type: "goal", said: { kind: "shown", text: "No goal set" } });
    fake.emit(handle, { type: "goalReport", conversation: "thread-1", goal: null, order: 1 });
    fake.endTurn(handle);
    expect(session.working).toBe(false);
    expect(session.unread).toBe(false);
    expect(session.note).toBeNull();
  });

  it("shows the line its last turn ended on when marked unread, and none once a message is sent", async () => {
    const { session, handle } = await started();
    attention.focused = false;
    send(session.key, "go");
    fake.turn(handle, "All green.");
    attention.focused = true;
    sessions.active = session.key;
    viewed(session.key);
    sessions.active = null;
    expect(session.note).toBeNull();

    markUnread(session.key);
    expect(session.unread).toBe(true);
    expect(session.note).toBe("All green.");

    viewed(session.key);
    send(session.key, "next");
    markUnread(session.key);
    expect(session.note).toBeNull();
  });

  it("ends a mark when the user writes to the session, and keeps it through a director's message", async () => {
    const { session, handle } = await started();
    attention.focused = true;
    sessions.active = session.key;
    send(session.key, "go");
    fake.turn(handle, "All green.");
    onScreenNow(session.key);
    viewed(session.key);

    // Marked on screen, then a director writes to it: still marked.
    markUnread(session.key);
    send(session.key, "from the starter", [], "Starter");
    viewed(session.key);
    expect(session.unread).toBe(true);

    // The user writes to it: read, and the hold is gone.
    send(session.key, "carry on please");
    expect(session.unread).toBe(false);
    attention.focused = false;
    fake.turn(handle, "Carried on.");
    expect(session.unread).toBe(true);
    expect(session.note).toBe("Carried on.");
    attention.focused = true;
    viewed(session.key);
    expect(session.unread).toBe(false);
  });

  it("announces the turn that ends over a mark with its own words", async () => {
    const { session, handle } = await started();
    attention.focused = false;
    send(session.key, "go");
    fake.turn(handle, "First words.");
    viewed(session.key);
    markUnread(session.key);
    expect(session.note).toBe("First words.");
    fake.emit(handle, { type: "turnStarted", messages: [] });
    fake.emit(handle, { type: "text", block: "n", parent: null, text: "Newer words.", done: true });
    fake.endTurn(handle);
    expect(session.unread).toBe(true);
    expect(session.note).toBe("Newer words.");
  });

  it("names an untitled row after the first line of its first message, and a new message clears the line", async () => {
    const { session } = await started();
    session.note = "old line";
    send(session.key, "\n  Fix the slow startup scan\nmore detail");
    expect(session.title).toBe("Fix the slow startup scan");
    expect(session.note).toBeNull();
    send(session.key, "and another thing");
    expect(session.title).toBe("Fix the slow startup scan");
  });

  it("names nothing after a slash command, and takes the first message that is not one", async () => {
    const { session } = await started();
    send(session.key, "/effort high");
    expect(session.title).toBeNull();
    expect(label(session)).toBe("session 1");
    send(session.key, "  /model sonnet  ");
    expect(session.title).toBeNull();
    send(session.key, "/Users/ada/notes.md has the plan");
    expect(session.title).toBe("/Users/ada/notes.md has the plan");
  });

  it("passes over a first line that is only an address or a path for a later line with words", async () => {
    const one = await started();
    send(one.key, "https://github.com/ada/demo/issues/12\n\nWhy does this crash on start?");
    expect(one.session.title).toBe("Why does this crash on start?");
    const two = await started();
    send(two.key, "  ~/dev/demo/src/app.ts \nTidy this file");
    expect(two.session.title).toBe("Tidy this file");
    const three = await started();
    send(three.key, "https://example.com/page");
    expect(three.session.title).toBe("https://example.com/page");
    const four = await started();
    send(four.key, "C:\\work\\notes.md\n./notes.md\n/srv/plan");
    expect(four.session.title).toBe("C:\\work\\notes.md");
  });

  it("passes over the other shapes an address or a path is pasted in", () => {
    for (const place of [
      "<https://github.com/ada/demo/issues/12>",
      "[the issue](https://github.com/ada/demo/issues/12)",
      "![shot](./shot.png)",
      "www.example.com/page",
      "https://example.com/a https://example.com/b",
      "/Users/ada/My\\ Documents/plan.md",
      "/Users/ada/My Documents/plan.md",
      "'/Users/ada/My Documents/plan.md'",
      "\"C:\\work\\My notes\\plan.md\"",
    ]) {
      expect(onlyAPlace(place), place).toBe(true);
    }
    for (const words of [
      "/Users/ada/notes.md has the plan",
      "https://example.com/a and https://example.com/b",
      "Read www.example.com/page",
      "[Fix the login redirect](https://github.com/ada/demo/issues/12) please",
    ]) {
      expect(onlyAPlace(words), words).toBe(false);
    }
  });

  it("takes the agent's name once, in place of the first line", async () => {
    const { session, key } = await started();
    send(key, "https://example.com/crash.log");
    expect(label(session)).toBe("https://example.com/crash.log");
    agentNamed(key, "Read the crash log");
    expect(label(session)).toBe("Read the crash log");
    agentNamed(key, "Something else");
    expect(label(session)).toBe("Read the crash log");
  });

  it("still takes the agent's name after the row is closed and resumed, or the window restarted, before the agent named it", async () => {
    const one = await started();
    send(one.key, "https://example.com/crash.log\nWhy does it crash?");
    const id = one.session.id!;
    expect(sessions.placeholders[id]).toBe(true);
    close(one.key);
    const resumed = await started({ resumedFrom: id });
    expect(label(resumed.session)).toBe("Why does it crash?");
    agentNamed(resumed.key, "Find the crash");
    expect(label(resumed.session)).toBe("Find the crash");
    expect(sessions.placeholders[resumed.session.id!]).toBeUndefined();

    const two = await started();
    send(two.key, "Tidy the build");
    const kept = two.session.id!;
    stopListening();
    resetSessions();
    resetIntegrated();
    stopListening = await listenIntegrated();
    loadRemembered();
    const back = reopened(PROJECT, kept, "claude-code", null, null, null, "integrated");
    expect(label(back)).toBe("Tidy the build");
    agentNamed(back.key, "Speed up the build");
    expect(label(back)).toBe("Speed up the build");
  });

  it("takes the agent's name before any message names the row, and a first message after it changes nothing", async () => {
    const { session, key } = await started();
    agentNamed(key, "Plan the 2.0 release");
    expect(label(session)).toBe("Plan the 2.0 release");
    send(key, "What is left?");
    expect(label(session)).toBe("Plan the 2.0 release");
  });

  it("keeps a name the user gave over the agent's", async () => {
    const { session, key } = await started();
    send(key, "Look at the build");
    renamed(key, "Build trouble");
    agentNamed(key, "Fix the release build");
    expect(label(session)).toBe("Build trouble");
  });

  it("keeps the name a start gave a session another started over its agent's", async () => {
    const starter = create(PROJECT, "conversation-0", "claude-code", null, null, null, null, undefined, "terminal");
    startedTerminal(starter.key, "pty-7", "conversation-0");
    const { session, key } = await started();
    conductor.startedBy[key] = byKey(starter.key)!.token;
    conductor.started[byKey(starter.key)!.token] = [
      { id: session.id!, project: PROJECT, worktree: null, agent: "claude-code", name: "Flaky test" },
    ];
    try {
      agentNamed(key, "Stabilise the login test");
      expect(label(session)).toBe("Flaky test");
    } finally {
      resetConductor();
    }
  });

  it("drops an agent's name that another live session has or that reads as reserved, keeping the first line", async () => {
    const other = await started();
    send(other.key, "Fix the login redirect");
    const { session, key } = await started();
    send(key, "the login thing again");
    agentNamed(key, "Fix the login redirect");
    expect(label(session)).toBe("the login thing again");
    agentNamed(key, "Claude Code");
    expect(label(session)).toBe("the login thing again");
    agentNamed(key, "Login redirect, second look");
    expect(label(session)).toBe("Login redirect, second look");
  });

  it("leaves a terminal row's name to its agent's own title", () => {
    const row = create(PROJECT, "conversation-2", "claude-code", null, null, null, null, undefined, "terminal");
    agentNamed(row.key, "A name from a call");
    expect(byKey(row.key)!.title).toBeNull();
  });

  it("follows a rename the agent reports, which a later first message does not undo", async () => {
    const { session, handle } = await started();
    send(session.key, "/rename Shared ARM64 metal host");
    fake.emit(handle, { type: "titled", title: "Shared ARM64 metal host" });
    expect(label(session)).toBe("Shared ARM64 metal host");
    expect(session.ownTitle).toBe(true);
    send(session.key, "Now fix the build");
    expect(label(session)).toBe("Shared ARM64 metal host");
    fake.emit(handle, { type: "titled", title: "Container ephemerals" });
    expect(label(session)).toBe("Container ephemerals");
  });

  it("takes a title the agent gives of its own unless the user named the session", async () => {
    const { session, handle } = await started();
    fake.emit(handle, { type: "agentTitled", title: "Fix the flaky test" });
    expect(label(session)).toBe("Fix the flaky test");
    expect(session.ownTitle).toBeFalsy();
    fake.emit(handle, { type: "titled", title: "My own name" });
    fake.emit(handle, { type: "agentTitled", title: "Another title" });
    expect(label(session)).toBe("My own name");
  });

  it("marks a message the core refused as not sent", async () => {
    const { session } = await started();
    const id = send(session.key, "   ");
    expect(id).toBeNull();
    fake.stop("int-1");
    await settled();
    const late = linkFor(session.key);
    late.handle = "int-1";
    const failed = send(session.key, "hello")!;
    await settled();
    expect(conversationOf(session.key).messages[failed]).toMatchObject({ state: "failed", error: "no such session" });
  });

  it("cuts the four arrow controls from a message and nothing else", async () => {
    const { session } = await started();
    send(session.key, "go\u001d on\u001c\n\tnow\f\u0085\u001b[31mok\uf8ff");
    await settled();
    expect(fake.calls.filter((call) => call.method === "send").at(-1)).toMatchObject({
      text: "go on\n\tnow\f\u0085\u001b[31mok\uf8ff",
    });
  });

  it("sends the first prompt of a session another session started", async () => {
    const { session } = await started({ prompt: "Scan the history" });
    expect(fake.calls.find((call) => call.method === "send")).toMatchObject({ text: "Scan the history" });
    expect(conversationOf(session.key).messages[Object.keys(conversationOf(session.key).messages)[0]].text).toBe(
      "Scan the history",
    );
  });

  it.each([
    ["claude-code", "acknowledged"], ["claude-code", "unanswered"],
    ["codex", "acknowledged"], ["codex", "unanswered"],
    ["acp-test", "acknowledged"], ["acp-test", "unanswered"],
  ] as const)("settles a %s %s stop without a turn end", async (agent, answer) => {
    if (agent === "acp-test") {
      describeMadeUp(agent, { integrated: true, acp: true });
      applyDetect({ id: agent, path: "/usr/local/bin/acp-test", caps: { integrated: true, acp: true, resumable: false, titles: false }, fromLoginShell: true }, true);
    }
    const { session, handle } = await started({ agent });
    send(session.key, "go");
    fake.startTurn(handle);
    fake.startTool(handle, "mcp__chord__wait", {});
    fake.task(handle, null, { kind: "shell", background: true, description: "watch" });
    send(session.key, "message during wait");
    vi.spyOn(fake, "interrupt").mockImplementation(() => {
      if (answer === "unanswered") throw new Error("the agent did not answer in time");
    });
    vi.useFakeTimers();
    onTestFinished(() => { vi.useRealTimers(); });
    interrupt(session.key);
    await vi.advanceTimersByTimeAsync(0);
    if (answer === "acknowledged") {
      expect(conversationOf(session.key).interrupting).toBe(true);
      expect(linkFor(session.key).nowError).toBeNull();
      await vi.advanceTimersByTimeAsync(10_000);
    }
    expect(conversationOf(session.key).interrupting).toBe(false);
    expect(conversationOf(session.key).current).not.toBeNull();
    expect(conversationOf(session.key).waiting.some((message) => message.text === "message during wait")).toBe(true);
    expect(linkFor(session.key).nowError).toContain("choose Stop");
  });

  it.each(["ordinary", "late", "next", "reset", "ended", "sendNow"])("clears the stop clock on %s", async (case_) => {
    const { session, handle } = await started();
    send(session.key, "go");
    fake.startTurn(handle);
    vi.spyOn(fake, "interrupt").mockImplementation(() => {});
    vi.useFakeTimers();
    onTestFinished(() => { vi.useRealTimers(); });
    if (case_ === "sendNow") {
      send(session.key, "queued");
      vi.spyOn(fake, "sendNow").mockReturnValue({ sendNow: "stopped" });
      await sendNow(session.key);
    } else interrupt(session.key);
    await vi.advanceTimersByTimeAsync(0);
    const link = linkFor(session.key);
    expect(link.conversation.interrupting).toBe(true);
    expect(link.nowError).toBeNull();
    if (case_ === "late") {
      await vi.advanceTimersByTimeAsync(10_000);
      expect(link.nowError).toContain("choose Stop");
    }
    if (case_ === "reset") resetIntegrated();
    else if (case_ === "ended") fake.emit(handle, { type: "ended", code: 0, clean: true });
    else {
      fake.endTurn(handle);
      if (case_ === "next") fake.startTurn(handle);
    }
    await vi.advanceTimersByTimeAsync(20_000);
    expect(link.conversation.interrupting).toBe(false);
    expect(link.nowError).toBeNull();
  });

  it("gives up on a stop whose request is never answered", async () => {
    const { session, handle } = await started();
    send(session.key, "go");
    fake.startTurn(handle);
    vi.spyOn(fake, "interrupt").mockReturnValue(new Promise(() => {}) as never);
    vi.useFakeTimers();
    onTestFinished(() => { vi.useRealTimers(); });
    interrupt(session.key);
    await vi.advanceTimersByTimeAsync(9_000);
    expect(conversationOf(session.key).interrupting).toBe(true);
    await vi.advanceTimersByTimeAsync(1_000);
    expect(conversationOf(session.key).interrupting).toBe(false);
    expect(linkFor(session.key).nowError).toContain("choose Stop");
  });

  it("settles a stop that races the end of a turn without stopping background work", async () => {
    const { session, handle } = await started();
    send(session.key, "go");
    fake.startTurn(handle);
    fake.task(handle, null, { kind: "shell", background: true, description: "watch" });
    vi.spyOn(fake, "interrupt").mockImplementation(() => fake.endTurn(handle));
    interrupt(session.key);
    await settled();
    expect(conversationOf(session.key).interrupting).toBe(false);
    expect(conversationOf(session.key).current).toBeNull();
    expect(linkFor(session.key).nowError).toBeNull();
    expect(fake.calls.some((call) => call.method === "stop")).toBe(false);
  });

  it("interrupts, answers, replies and changes the model through the core", async () => {
    const { session, handle } = await started();
    send(session.key, "go");
    fake.startTurn(handle);
    const request = fake.ask(handle, "Bash", { command: "ls" });
    answer(session.key, request, "deny", "  not that  ");
    await settled();
    expect(fake.calls.find((call) => call.method === "answer")).toMatchObject({
      request,
      choice: "deny",
      message: "not that",
    });
    const question = fake.question(handle, [{ header: null, question: "Which?", options: [{ label: "A", description: null }], multiple: false }]);
    reply(session.key, question, [["A"]]);
    await settled();
    expect(fake.calls.find((call) => call.method === "reply")).toMatchObject({ answers: [["A"]] });
    interrupt(session.key);
    expect(conversationOf(session.key).interrupting).toBe(true);
    await settled();
    expect(conversationOf(session.key).interrupting).toBe(false);
    expect(conversationOf(session.key).turns[1].outcome).toBe("interrupted");
    await configure(session.key, { model: "haiku" });
    expect(conversationOf(session.key).settings.model).toBe("haiku");
    expect(session.model).toBe("haiku");
  });

  it("sends the waiting messages now by interrupting Claude Code's turn, and they start the next at once", async () => {
    const { session, handle } = await started();
    const conversation = conversationOf(session.key);
    send(session.key, "go");
    fake.startTurn(handle);
    expect(sendNowBlocked(session.key)).toBe("No message waits");
    const first = send(session.key, "and this")!;
    const second = send(session.key, "and that")!;
    await settled();
    expect(sendNowBlocked(session.key)).toBeNull();
    const going = sendNow(session.key);
    // On their way, with nothing said yet of how: the agent decides
    // whether the turn stops.
    expect(onTheirWay(session.key)).toBe(true);
    expect(conversation.interrupting).toBe(false);
    expect(await going).toBe(true);
    await settled();
    expect(conversation.turns[1].outcome).toBe("interrupted");
    // One turn for both, in the order sent.
    expect(conversation.turns[2].messages).toEqual([first, second]);
    expect(conversation.waiting).toEqual([]);
    expect(onTheirWay(session.key)).toBe(false);
  });

  it("leaves the next turn going when the agent says it stopped the last only after the next began", async () => {
    const { session, handle } = await started();
    const conversation = conversationOf(session.key);
    send(session.key, "go");
    fake.startTurn(handle);
    const waiting = send(session.key, "and this")!;
    await settled();
    // The turn's end and the next turn's start are heard before the answer.
    fake.sendNow = (id) => {
      fake.endTurn(id, "interrupted");
      fake.startTurn(id, [waiting]);
      return { sendNow: "stopped" };
    };
    expect(await sendNow(session.key)).toBe(true);
    expect(conversation.turns[2].messages).toEqual([waiting]);
    expect(conversation.current).toBe(2);
    expect(conversation.interrupting).toBe(false);
  });

  it("keeps Codex's steered messages on their way until Codex takes them", async () => {
    await install({ holding: true, mints: true });
    const session = create(PROJECT, null, "codex", null, null, null, null, undefined, "integrated");
    await launch(session.key);
    const handle = handleOf(session.key)!;
    send(session.key, "go");
    fake.startTurn(handle);
    const waiting = send(session.key, "and this")!;
    await settled();
    fake.holdSteers = true;
    expect(await sendNow(session.key)).toBe(true);
    // Answered, and not yet taken: neither sent again nor taken back.
    expect(onTheirWay(session.key)).toBe(true);
    expect(sendNowBlocked(session.key)).toBe("Sending it now");
    fake.releaseSteers();
    expect(conversationOf(session.key).messages[waiting].state).toBe("taken");
    expect(onTheirWay(session.key)).toBe(false);
  });

  it("takes a message as sent now when the machine does not say how it went", async () => {
    const { session, handle } = await started();
    send(session.key, "go");
    fake.startTurn(handle);
    send(session.key, "and this");
    await settled();
    fake.sendNow = () => null as never;
    expect(await sendNow(session.key)).toBe(true);
    expect(linkOf(session.key)!.nowError).toBeNull();
  });

  it("puts a message taken back in the composer when the agent lets go of it, though the answer is lost", async () => {
    const { session, handle } = await started();
    const link = linkFor(session.key);
    send(session.key, "go");
    fake.startTurn(handle);
    const waiting = send(session.key, "a thought to finish")!;
    await settled();
    link.draft = "something new";
    fake.withdrawAnswer = "the agent did not answer in time";
    expect(await takeBack(session.key, waiting)).toBe(true);
    expect(conversationOf(session.key).messages[waiting]).toBeUndefined();
    expect(link.draft).toBe("a thought to finish\n\nsomething new");
    expect(link.nowError).toBeNull();
  });

  it("lets a failed try go once the turn moves on", async () => {
    const { session, handle } = await started();
    const link = linkFor(session.key);
    send(session.key, "go");
    fake.startTurn(handle);
    const taken = send(session.key, "and that")!;
    await settled();
    fake.startTurn(handle, [taken]);
    expect(await takeBack(session.key, taken)).toBe(false);
    expect(link.nowError).not.toBeNull();
    fake.endTurn(handle);
    expect(link.nowError).toBeNull();
  });

  it("says why the waiting messages cannot go now", async () => {
    const { session, handle } = await started();
    send(session.key, "go");
    fake.startTurn(handle);
    send(session.key, "and this");
    await settled();
    fake.ask(handle, "Bash", { command: "ls" });
    expect(sendNowBlocked(session.key)).toBe("Answer the request below first");
    expect(await sendNow(session.key)).toBe(false);
    expect(fake.calls.some((call) => call.method === "sendNow")).toBe(false);
  });

  it("steers the messages held for Codex into its running turn", async () => {
    await install({ holding: true, mints: true });
    const session = create(PROJECT, null, "codex", null, null, null, null, undefined, "integrated");
    await launch(session.key);
    const handle = handleOf(session.key)!;
    const conversation = conversationOf(session.key);
    send(session.key, "go");
    fake.startTurn(handle);
    const waiting = send(session.key, "and this")!;
    await settled();
    expect(await sendNow(session.key)).toBe(true);
    expect(conversation.interrupting).toBe(false);
    await settled();
    expect(conversation.messages[waiting].state).toBe("taken");
    expect(conversation.turns[1].messages).toContain(waiting);
    expect(conversation.current).not.toBeNull();
  });

  it("takes a waiting message back, and says so when the agent took it first", async () => {
    const { session, handle } = await started();
    const conversation = conversationOf(session.key);
    send(session.key, "go");
    fake.startTurn(handle);
    const waiting = send(session.key, "and this")!;
    await settled();
    expect(await takeBack(session.key, waiting)).toBe(true);
    expect(conversation.messages[waiting]).toBeUndefined();
    expect(conversation.waiting).toEqual([]);
    const taken = send(session.key, "and that")!;
    await settled();
    fake.startTurn(handle, [taken]);
    expect(await takeBack(session.key, taken)).toBe(false);
    expect(linkFor(session.key).nowError).toBe("Not taken back: the agent has taken the message already");
  });

  it("runs a line the user typed after a ! through the core, the session staying at rest", async () => {
    const { session, handle } = await started();
    const conversation = conversationOf(session.key);
    expect(run(session.key, "   ")).toBeNull();
    const id = run(session.key, "  npm test ")!;
    await settled();
    expect(fake.calls).toContainEqual({ method: "run", id: handle, command: id, text: "npm test", offered: false });
    expect(conversation.commands[id]).toMatchObject({ text: "npm test", state: "running" });
    expect(byKey(session.key)!.working).toBe(false);
    fake.commandOutput(handle, id, "ok 1\n");
    expect(conversation.commands[id].output).toBe("ok 1\n");
    stopCommand(session.key, id);
    await settled();
    expect(conversation.commands[id]).toMatchObject({ state: "stopped", output: "ok 1\n" });
  });

  it("takes back a command Codex holds behind its turn, putting its line after what the composer holds", async () => {
    await install({ mints: true });
    const session = create(PROJECT, null, "codex", null, null, null, null, undefined, "integrated");
    await launch(session.key);
    const handle = handleOf(session.key)!;
    const link = linkFor(session.key);
    const conversation = conversationOf(session.key);
    send(session.key, "go");
    fake.startTurn(handle);
    const id = run(session.key, "git status")!;
    await settled();
    expect(conversation.commands[id].state).toBe("queued");
    link.draft = "something new";
    expect(await takeBackCommand(session.key, id)).toBe(true);
    expect(conversation.commands[id]).toBeUndefined();
    expect(link.draft).toBe("something new\n\n!git status");
  });

  it("runs a command the agent offered as offered, for Codex as for Claude Code", async () => {
    await install({ mints: true });
    const session = create(PROJECT, null, "codex", null, null, null, null, undefined, "integrated");
    await launch(session.key);
    const handle = handleOf(session.key)!;
    const id = run(session.key, "npm login", true)!;
    await settled();
    expect(fake.calls).toContainEqual({ method: "run", id: handle, command: id, text: "npm login", offered: true });
  });

  it("says why a command it could not take back began first", async () => {
    const { session, handle } = await started();
    const link = linkFor(session.key);
    const id = run(session.key, "npm test")!;
    await settled();
    link.draft = "";
    expect(await takeBackCommand(session.key, id)).toBe(false);
    expect(link.nowError).toBe("Not taken back: the command runs already");
    expect(link.draft).toBe("");
    fake.finishCommand(handle, id);
    expect(conversationOf(session.key).commands[id].state).toBe("done");
    expect(link.nowError).toBeNull();
  });

  it("compacts with what the summary should keep, saying it waits while a turn runs", async () => {
    const { session, handle } = await started();
    const link = linkFor(session.key);
    send(session.key, "go");
    fake.startTurn(handle);
    const asked = compact(session.key, "  keep the API notes ");
    expect(link.compactAsked).toBe(true);
    expect(await asked).toBe(true);
    expect(fake.calls.at(-1)).toEqual({ method: "compact", id: handle, instructions: "keep the API notes" });
    expect(link.compactAsked).toBe(true);
    fake.endTurn(handle);
    expect(link.compactAsked).toBe(false);
    await settled();
    await settled();
    expect(conversationOf(session.key).entries.at(-1)).toMatchObject({ kind: "compaction", done: true, failed: false });
    expect(await compact("no-such-row")).toBe(false);
  });

  it("waits for nothing when no turn runs, and stops waiting when the turn ends with no compaction", async () => {
    const { session, handle } = await started();
    const link = linkFor(session.key);
    const idle = compact(session.key);
    expect(link.compactAsked).toBe(false);
    await idle;
    send(session.key, "go");
    fake.startTurn(handle);
    void compact(session.key);
    expect(link.compactAsked).toBe(true);
    // An agent that answers a compaction of too little with a reply alone.
    fake.endTurn(handle);
    expect(link.compactAsked).toBe(false);
  });

  it("says why a compaction was refused", async () => {
    await install();
    const session = create(PROJECT, null, "codex", null, null, null, null, undefined, "integrated");
    await launch(session.key);
    const link = linkFor(session.key);
    expect(await compact(session.key, "keep it")).toBe(false);
    expect(link.compactAsked).toBe(false);
    expect(link.compactError).toBe("Codex compacts without instructions");
  });

  it("refuses to compact a resumed conversation nothing was said in until a turn of its own is done", async () => {
    const { session } = await started();
    fake.end(handleOf(session.key)!, false);
    await resume(session.key);
    const link = linkFor(session.key);
    expect(await compact(session.key)).toBe(false);
    expect(link.compactError).toBe("Claude Code has nothing to compact yet");
    expect(fake.calls.filter((call) => call.method === "compact")).toEqual([]);
    const handle = handleOf(session.key)!;
    send(session.key, "go");
    fake.startTurn(handle);
    fake.endTurn(handle);
    expect(await compact(session.key)).toBe(true);
    expect(link.compactError).toBeNull();
  });

  it("says why an answer was refused, once no other answer came, and lets it be tried again", async () => {
    const { session, handle } = await started();
    send(session.key, "go");
    fake.startTurn(handle);
    fake.ask(handle, "Bash", { command: "ls" });
    answer(session.key, "no-such-request", "allow");
    conversationOf(session.key).requests.push({
      request: "no-such-request",
      asked: conversationOf(session.key).requests[0].asked,
      state: "open",
      answer: null,
      answering: false,
      error: null,
      at: null,
    });
    answer(session.key, "no-such-request", "allow");
    await settled();
    const refused = conversationOf(session.key).requests.find((known) => known.request === "no-such-request")!;
    // Held a moment for word of an answer from another computer.
    expect(refused.error).toBeNull();
    await vi.waitFor(() => expect(refused.error).toBe("the agent is not waiting on that request"), { timeout: 3000 });
    expect(refused.answering).toBe(false);
  });

  it("is stopped when its row is closed, and its last words are let go", async () => {
    const { session, handle } = await started();
    close(session.key);
    await settled();
    expect(fake.calls.at(-1)).toEqual({ method: "stop", id: handle });
    expect(byKey(session.key)).toBeNull();
  });

  it("stops an agent whose row was closed while it came up", async () => {
    // The core's answer to the start is held until the row has gone.
    const core = (window as unknown as { __CHORD_CORE__: Record<string, unknown> }).__CHORD_CORE__;
    let answer: (() => void) | null = null;
    core.integratedStart = (options: Parameters<FakeIntegrated["start"]>[0]) =>
      new Promise((resolve) => (answer = () => resolve(fake.start(options))));
    const session = create(PROJECT, null, "claude-code", null, null, null, null, undefined, "integrated");
    const coming = launch(session.key);
    await vi.waitFor(() => expect(answer).not.toBeNull());
    close(session.key);
    answer!();
    await coming;
    await settled();
    expect(fake.calls.map((call) => call.method)).toEqual(["start", "stop"]);
  });

  it("starts nothing for a row closed before its start was sent", async () => {
    const session = create(PROJECT, null, "claude-code", null, null, null, null, undefined, "integrated");
    const coming = launch(session.key);
    close(session.key);
    await coming;
    await settled();
    expect(fake.calls).toEqual([]);
  });

  it("ends the start without offering trust when the folder does not answer", async () => {
    fake.untrusted.add(PROJECT);
    const core = (window as unknown as { __CHORD_CORE__: Record<string, unknown> }).__CHORD_CORE__;
    const why = `${PROJECT} did not answer in time. Check the drive and try again.`;
    core.integratedTrustStatus = async () => { throw why; };
    const session = create(PROJECT, null, "codex", null, null, null, null, undefined, "integrated");
    await launch(session.key);
    expect(session).toMatchObject({ status: "failed", error: why });
    expect(linkFor(session.key)).toMatchObject({ busy: false, untrusted: false });
    await trust(session.key);
    expect(fake.calls).toEqual([]);
  });

  it("confirms the folder shown by the core and retries in the original working folder", async () => {
    fake.untrusted.add(PROJECT);
    const core = (window as unknown as { __CHORD_CORE__: Record<string, unknown> }).__CHORD_CORE__;
    core.integratedTrustStatus = async () => ({ trusted: false, resolved: PROJECT, target: "/repo", foreign: null });
    const session = create(PROJECT, null, "codex", null, null, null, null, undefined, "integrated");
    await launch(session.key);
    expect(linkFor(session.key).trustPlace?.target).toBe("/repo");
    expect(linkFor(session.key).trustPlace).toMatchObject({ session: PROJECT, folder: "/repo", repository: true });
    await trust(session.key);
    expect(fake.calls).toMatchObject([
      { method: "trust", options: { project: PROJECT, expected: "/repo" } },
      { method: "start", options: { project: PROJECT } },
    ]);
  });

  it("keeps the session path and resolution from hosts without trust targets", async () => {
    fake.untrusted.add(PROJECT);
    const core = (window as unknown as { __CHORD_CORE__: Record<string, unknown> }).__CHORD_CORE__;
    core.integratedTrustStatus = async () => ({ trusted: false, resolved: "/real", foreign: null });
    const session = create(PROJECT, null, "claude-code", null, null, null, null, undefined, "integrated");
    await launch(session.key);
    expect(linkFor(session.key).trustPlace).toMatchObject({
      folder: PROJECT, resolved: "/real", repository: false, target: undefined,
    });
    await trust(session.key);
    expect(fake.calls.map((call) => call.method)).toEqual(["trust", "start"]);
    expect(fake.calls[0]).toMatchObject({ options: { project: PROJECT, expected: undefined } });
  });

  it("asks before a folder that is not trusted, and starts once trusted", async () => {
    fake.untrusted.add(PROJECT);
    const session = create(PROJECT, null, "claude-code", null, null, null, null, undefined, "integrated");
    await launch(session.key);
    expect(linkFor(session.key).untrusted).toBe(true);
    expect(byKey(session.key)!.status).toBe("failed");
    await trust(session.key);
    expect(fake.calls.map((call) => call.method)).toEqual(["trust", "start"]);
    expect(fake.calls[0]).toMatchObject({ options: { agent: "claude-code", project: PROJECT } });
    expect(linkFor(session.key).untrusted).toBe(false);
    expect(byKey(session.key)!.status).toBe("running");
  });

  it("ends with its process, and resumes its conversation where the thread left off", async () => {
    const { session, handle } = await started();
    send(session.key, "go");
    fake.turn(handle, "first answer");
    fake.end(handle, false);
    expect(session.status).toBe("crashed");
    expect(handleOf(session.key)).toBeNull();
    expect(conversationOf(session.key).ended).toEqual({ code: 1, clean: false });
    await resume(session.key);
    expect(fake.calls.at(-1)).toMatchObject({
      method: "start",
      options: { session: "integrated-session-1" },
    });
    expect(session.status).toBe("running");
    expect(conversationOf(session.key).ended).toBeNull();
    // The thread goes on under what was drawn before, the reason it ended
    // among it.
    expect(conversationOf(session.key).entries.map((entry) => entry.kind)).toEqual([
      "user",
      "agent",
      "note",
    ]);
  });

  it("ends as exited when stopped cleanly, and as crashed when it was not signed in", async () => {
    const { session, handle } = await started();
    fake.emit(handle, { type: "error", kind: "notLoggedIn", message: "Not logged in" });
    fake.end(handle, true);
    expect(session.status).toBe("crashed");
    const other = await started();
    fake.stop(other.handle);
    await settled();
    expect(other.session.status).toBe("exited");
  });

  it("signs in with the agent's own command, then stops the run it could not use and starts again", async () => {
    const { session, handle } = await started();
    fake.emit(handle, { type: "error", kind: "notLoggedIn", message: "Not logged in" });
    const link = linkFor(session.key);
    const signing = signIn(session.key);
    expect(link.signIn.phase).toBe("waiting");
    expect(fake.calls.at(-1)).toMatchObject({ method: "signIn", options: { agent: "claude-code" } });
    fake.signedIn();
    await signing;
    expect(link.signIn.phase).toBe("out");
    expect(fake.calls.map((call) => call.method)).toEqual(["start", "signIn", "stop", "start"]);
    expect(conversationOf(session.key).notLoggedIn).toBe(false);
    expect(handleOf(session.key)).not.toBe(handle);
  });

  it("keeps why a sign-in failed, and goes back to signed out when one is cancelled", async () => {
    const { session, handle } = await started();
    fake.emit(handle, { type: "error", kind: "notLoggedIn", message: "Not logged in" });
    const link = linkFor(session.key);
    const failing = signIn(session.key);
    fake.signedIn(undefined, { outcome: "failed", reason: "Error: port 1455 is in use" });
    await failing;
    expect(link.signIn).toEqual({ phase: "failed", reason: "Error: port 1455 is in use" });
    const cancelled = signIn(session.key);
    cancelSignIn(session.key);
    await cancelled;
    expect(link.signIn).toEqual({ phase: "out" });
    expect(fake.calls.map((call) => call.method)).toEqual(["start", "signIn", "signIn", "signInCancel"]);
    expect(handleOf(session.key)).toBe(handle);
  });

  it("passes over the outcome of a sign-in the card has moved on from", async () => {
    const { session, handle } = await started();
    fake.emit(handle, { type: "error", kind: "notLoggedIn", message: "Not logged in" });
    const link = linkFor(session.key);
    // A cancel the core has taken, whose outcome comes only later.
    const seam = (window as unknown as { __CHORD_CORE__: { signInCancel: (id: string) => Promise<boolean> } }).__CHORD_CORE__;
    seam.signInCancel = async () => true;
    const first = signIn(session.key);
    const firstId = link.signIn.phase === "waiting" ? link.signIn.id : "";
    cancelSignIn(session.key);
    const second = signIn(session.key);
    const secondId = link.signIn.phase === "waiting" ? link.signIn.id : "";
    expect(secondId).not.toBe(firstId);
    fake.signedIn(firstId, { outcome: "failed", reason: "stale" });
    await first;
    expect(link.signIn).toEqual({ phase: "waiting", id: secondId });
    fake.signedIn(secondId);
    await second;
    expect(link.signIn).toEqual({ phase: "out" });
    expect(handleOf(session.key)).not.toBe(handle);
  });

  it("waits on when the core says the sign-in's command has ended already", async () => {
    const { session, handle } = await started();
    fake.emit(handle, { type: "error", kind: "notLoggedIn", message: "Not logged in" });
    const link = linkFor(session.key);
    const seam = (window as unknown as { __CHORD_CORE__: { signInCancel: (id: string) => Promise<boolean> } }).__CHORD_CORE__;
    seam.signInCancel = async () => false;
    const signing = signIn(session.key);
    const waiting = link.signIn;
    cancelSignIn(session.key);
    await vi.waitFor(() => expect(link.signIn).toEqual(waiting));
    fake.signedIn();
    await signing;
    expect(handleOf(session.key)).not.toBe(handle);
  });

  it("starts the account's other sessions waiting on the card once one signs in", async () => {
    const one = await started();
    const two = await started();
    for (const { handle } of [one, two]) fake.emit(handle, { type: "error", kind: "notLoggedIn", message: "Not logged in" });
    const signing = signIn(one.session.key);
    fake.signedIn();
    await signing;
    await vi.waitFor(() => expect(handleOf(two.session.key)).not.toBe(two.handle));
    expect(handleOf(one.session.key)).not.toBe(one.handle);
    expect(fake.calls.filter((call) => call.method === "start")).toHaveLength(4);
    expect(fake.calls.filter((call) => call.method === "signIn")).toHaveLength(1);
  });

  it("cancels the sign-in of a row that is closed", async () => {
    const { session, handle } = await started();
    fake.emit(handle, { type: "error", kind: "notLoggedIn", message: "Not logged in" });
    const signing = signIn(session.key);
    close(session.key);
    await signing;
    expect(fake.calls.map((call) => call.method)).toContain("signInCancel");
  });

  it("starts again once asked, for an account signed in some other way", async () => {
    const { session, handle } = await started();
    fake.emit(handle, { type: "error", kind: "notLoggedIn", message: "Not logged in" });
    await startAgain(session.key);
    expect(fake.calls.map((call) => call.method)).toEqual(["start", "stop", "start"]);
  });

  /** A core too old to tell that nothing is stored, as another machine's
      may be: it finds every conversation and resumes it whole. */
  function coreThatCannotTell(stored: Record<string, unknown> = {}) {
    const core = (window as unknown as { __CHORD_CORE__: Record<string, unknown> }).__CHORD_CORE__;
    core.goingOn = async (options: { session: string }) =>
      stored[options.session] ?? { context: null, idle: null, goesOn: false, briefing: null };
  }
  const startsOf = () => fake.calls.flatMap((call) => (call.method === "start" ? [call.options] : []));
  const sendsOf = () => fake.calls.flatMap((call) => (call.method === "send" ? [call] : []));
  /** A message's turn refused for want of a sign-in, as Claude Code does. */
  function refusesTurn(handle: string) {
    fake.startTurn(handle);
    fake.emit(handle, { type: "error", kind: "notLoggedIn", message: "Not logged in" });
    fake.emit(handle, { type: "text", block: "b-refused", parent: null, text: "Not logged in · Please run /login", done: true });
    fake.endTurn(handle, "failed", "Not logged in", 0);
  }

  it.each(["claude-code", "codex", "antigravity"] as const)(
    "starts a %s conversation never signed in afresh, whatever the core says, and puts its message back",
    async (agent) => {
      coreThatCannotTell();
      const row = create(PROJECT, null, agent, null, null, null, null, undefined, "integrated");
      await launch(row.key);
      const key = row.key;
      const id = byKey(key)!.id;
      send(key, "Count the files");
      refusesTurn(handleOf(key)!);
      await startAgain(key);
      expect(startsOf()).toHaveLength(2);
      expect(startsOf()[1].session).toBeUndefined();
      if (id !== null) expect(byKey(key)!.id).not.toBe(id);
      expect(linkFor(key).draft).toBe("Count the files");
      expect(sendsOf()).toHaveLength(1);
      // Nothing of the refused run stands in the thread.
      expect(conversationOf(key).entries).toEqual([]);
      expect(conversationOf(key).order).toEqual([]);
      expect(conversationOf(key).notLoggedIn).toBe(false);
    },
  );

  it("starts afresh each time it is tried again, with every message back in the order sent", async () => {
    coreThatCannotTell();
    const { key, handle } = await started();
    fake.emit(handle, { type: "error", kind: "notLoggedIn", message: "Not logged in" });
    await startAgain(key);
    send(key, "First");
    refusesTurn(handleOf(key)!);
    send(key, "Second");
    refusesTurn(handleOf(key)!);
    linkFor(key).draft = "Third";
    await startAgain(key);
    expect(startsOf().map((start) => start.session)).toEqual([undefined, undefined, undefined]);
    expect(linkFor(key).draft).toBe("First\n\nSecond\n\nThird");
  });

  it("sends the first prompt and another session's message again once signed in", async () => {
    coreThatCannotTell();
    const { key, handle } = await started({ prompt: "Build the importer" });
    refusesTurn(handle);
    send(key, "And test it", [], "lead-token");
    refusesTurn(handle);
    await startAgain(key);
    expect(sendsOf().map((call) => call.text)).toEqual(["Build the importer", "And test it", "Build the importer", "And test it"]);
    expect(sendsOf().at(-1)!.id).toBe(handleOf(key));
    expect(linkFor(key).draft).toBe("");
  });

  it("goes on where it was when signed out partway through", async () => {
    coreThatCannotTell();
    const { key, handle } = await started();
    const id = byKey(key)!.id;
    send(key, "Count the files");
    fake.turn(handle, "There are 12.");
    send(key, "And the folders");
    refusesTurn(handle);
    await startAgain(key);
    expect(startsOf().at(-1)!.session).toBe(id);
    expect(agentTexts(conversationOf(key))[0]).toBe("There are 12.");
    expect(linkFor(key).draft).toBe("");
  });

  it("goes on where it was when the refused run ended while the window was away, as it may have been answered", async () => {
    coreThatCannotTell();
    const { key, handle } = await started();
    const id = byKey(key)!.id;
    send(key, "Count the files");
    refusesTurn(handle);
    endedAway(key);
    await resume(key);
    expect(startsOf()).toHaveLength(2);
    expect(startsOf()[1].session).toBe(id);
    expect(linkFor(key).draft).toBe("");
    expect(sendsOf()).toHaveLength(1);
  });

  it("goes back to the conversation it went on from where the fresh run was never signed in", async () => {
    const briefing = `${GOING_ON_HEAD}\nBRIEFING\n${GOING_ON_END}`;
    const COLD = { context: 400_000, idle: 7_200, goesOn: true, briefing };
    coreThatCannotTell({ "old-conversation": COLD });
    const { key, handle } = await started({ resumedFrom: "old-conversation" });
    send(key, "Go on");
    expect(sendsOf().at(-1)!.text).toContain("BRIEFING");
    refusesTurn(handle);
    await startAgain(key);
    expect(wentOn(key)).toMatchObject({ from: "old-conversation" });
    expect(linkFor(key).draft).toBe("Go on");
    send(key, "Go on");
    expect(sendsOf().at(-1)!.text).toContain("BRIEFING");
  });

  /** Antigravity CLI turning a run down as it opens: it says so and ends,
      and is never ready. */
  function refusesOpening(handle: string) {
    fake.emit(handle, { type: "error", kind: "notLoggedIn", message: "Antigravity CLI is not signed in." });
    fake.end(handle, false);
  }

  it("goes on from the conversation before it where Antigravity CLI is refused as it opens", async () => {
    const briefing = `${GOING_ON_HEAD}\nBRIEFING\n${GOING_ON_END}`;
    coreThatCannotTell({ "old-conversation": { context: 400_000, idle: 7_200, goesOn: true, briefing } });
    fake.holdReady = true;
    const row = create(PROJECT, "old-conversation", "antigravity", null, null, null, null, undefined, "integrated");
    await launch(row.key);
    const key = row.key;
    expect(startsOf()[0].session).toBeUndefined();
    send(key, "Go on");
    refusesOpening(handleOf(key)!);
    expect(byKey(key)!.id).toBe("old-conversation");
    for (let tries = 0; tries < 2; tries += 1) {
      await startAgain(key);
      expect(wentOn(key)).toMatchObject({ from: "old-conversation", briefing });
      expect(linkFor(key).draft).toBe("Go on");
      refusesOpening(handleOf(key)!);
    }
    fake.holdReady = false;
    await startAgain(key);
    send(key, "Go on");
    expect(sendsOf().at(-1)!.text).toContain("BRIEFING");
    expect(lineage()[byKey(key)!.id!]).toBe("old-conversation");
  });

  it("resumes the conversation before it whole where Antigravity CLI is refused as it opens it", async () => {
    coreThatCannotTell();
    fake.holdReady = true;
    const row = create(PROJECT, "old-conversation", "antigravity", null, null, null, null, undefined, "integrated");
    await launch(row.key);
    refusesOpening(handleOf(row.key)!);
    await startAgain(row.key);
    expect(startsOf().map((start) => start.session)).toEqual(["old-conversation", "old-conversation"]);
  });

  it("puts back what was sent to a new Antigravity CLI session refused as it opens", async () => {
    coreThatCannotTell();
    fake.holdReady = true;
    const row = create(PROJECT, null, "antigravity", null, null, null, null, undefined, "integrated");
    await launch(row.key);
    send(row.key, "Count the files");
    refusesOpening(handleOf(row.key)!);
    expect(byKey(row.key)!.id).toBeNull();
    await startAgain(row.key);
    expect(startsOf()[1].session).toBeUndefined();
    expect(linkFor(row.key).draft).toBe("Count the files");
    expect(conversationOf(row.key).order).toEqual([]);
  });

  it("sends a first prompt and another session's message again where Antigravity CLI was refused as it opened", async () => {
    coreThatCannotTell();
    fake.holdReady = true;
    const row = create(PROJECT, null, "antigravity", null, "Build the importer", null, null, undefined, "integrated");
    await launch(row.key);
    send(row.key, "And test it", [], "lead-token");
    refusesOpening(handleOf(row.key)!);
    fake.holdReady = false;
    await startAgain(row.key);
    expect(sendsOf().slice(2)).toMatchObject([
      { id: handleOf(row.key), text: "Build the importer" },
      { id: handleOf(row.key), text: "And test it" },
    ]);
    expect(linkFor(row.key).draft).toBe("");
  });

  it.each([
    "claude ended with code 1: No conversation found with session ID: old-conversation",
    "Codex could not resume the thread old-conversation: Model provider `corp` not found",
    "Antigravity CLI does not have this conversation: Resource not found",
  ])("resumes a conversation again whatever its agent said of it, where the core cannot tell: %s", async (said) => {
    coreThatCannotTell();
    const { key, handle } = await started({ resumedFrom: "old-conversation" });
    fake.emit(handle, { type: "error", kind: "agent", message: said });
    fake.end(handle, false);
    await resume(key);
    expect(startsOf().map((start) => start.session)).toEqual(["old-conversation", "old-conversation"]);
    expect(wentOn(key)).toBeNull();
  });

  it("asks after a conversation never answered as after any, opened from the past sessions", async () => {
    coreThatCannotTell();
    const { key, handle } = await started();
    const id = byKey(key)!.id!;
    refusesTurn(handle);
    await startAgain(key);
    expect(startsOf()[1].session).toBeUndefined();
    await started({ resumedFrom: id });
    expect(startsOf()[2].session).toBe(id);
  });

  it("fails with the core's reason when the start fails otherwise", async () => {
    const session = create(PROJECT, null, "claude-code", null, null, null, null, undefined, "integrated");
    (window as unknown as { __CHORD_CORE__: { integratedStart: () => Promise<never> } }).__CHORD_CORE__.integratedStart =
      async () => {
        throw new Error("claude was not found on your PATH");
      };
    await launch(session.key);
    expect(byKey(session.key)).toMatchObject({ status: "failed", error: "claude was not found on your PATH" });
    expect(linkFor(session.key).untrusted).toBe(false);
  });
});

describe("the account's limits", () => {
  it("are kept for the account the session runs under, as the newest report", async () => {
    const session = create(PROJECT, null, "claude-code", null, null, null, "Work", undefined, "integrated");
    await launch(session.key);
    const handle = handleOf(session.key)!;
    fake.limits(handle, [{ kind: "session", percent: 11 }], { plan: "team", takenAt: 1_000 });
    expect(limitsOf(null, "claude-code", "Work")).toMatchObject({ plan: "team", windows: [{ percent: 11 }] });
    expect(limitsOf(null, "claude-code", null)).toBeNull();
    // Another session on the account reports later figures; an earlier
    // report arriving after them is let go.
    const other = create(PROJECT, null, "claude-code", null, null, null, "Work", undefined, "integrated");
    await launch(other.key);
    fake.limits(handleOf(other.key)!, [{ kind: "session", percent: 40 }], { takenAt: 2_000 });
    fake.limits(handle, [{ kind: "session", percent: 12 }], { takenAt: 1_500 });
    expect(limitsOf(null, "claude-code", "Work")?.windows[0].percent).toBe(40);
  });

  it("are kept apart for a session on another machine", async () => {
    const remote = "chord://build/home/ada/dev/demo";
    const session = create(remote, null, "claude-code", null, null, null, "Work", undefined, "integrated");
    await launch(session.key);
    fake.limits(handleOf(session.key)!, [{ kind: "weekly", percent: 70 }]);
    expect(limitsOf("chord://build", "claude-code", "Work")?.windows[0].kind).toBe("weekly");
    expect(limitsOf(null, "claude-code", "Work")).toBeNull();
  });

  it("come from the snapshot when the window comes to a session late", async () => {
    const before = await started();
    fake.limits(before.handle, [{ kind: "session", percent: 64 }], { takenAt: 3_000 });
    resetSessions();
    resetIntegrated();
    resetLimits();
    stopListening();
    stopListening = await listenIntegrated();
    const row = reopened(PROJECT, "integrated-session-1", "claude-code", null, null, null, "integrated");
    expect(await reattach(row.key, before.handle)).toBe("up");
    expect(limitsOf(null, "claude-code", null)).toMatchObject({ takenAt: 3_000, windows: [{ percent: 64 }] });
  });
});

describe("what a resumed session said before", () => {
  it("is read from its transcript and drawn above what this run says, with where this run began", async () => {
    fake.transcript("old-conversation", written(1_000_000, "Count the files", "There are 12."));
    const { session, handle } = await started({ resumedFrom: "old-conversation" });
    expect(fake.calls[0]).toEqual({
      method: "history",
      options: { agent: "claude-code", project: PROJECT, session: "old-conversation", imagesApart: true },
    });
    const conversation = conversationOf(session.key);
    await vi.waitFor(() => expect(conversation.earlier).toBe("read"));
    expect(conversation.entries.map((entry) => entry.kind)).toEqual(["user", "agent"]);
    const [said] = Object.values(conversation.messages);
    expect(said).toMatchObject({ text: "Count the files", at: 1_000_000, state: "taken" });
    expect(Object.values(conversation.turns)[0]).toMatchObject({ model: "claude-haiku-5-5", outcome: "done" });
    const line = conversation.began!;
    expect(line.after).toBe(conversation.entries[1].key);
    send(session.key, "And the tests?");
    fake.turn(handle, "Four of them.");
    expect(agentTexts(conversation)).toEqual(["There are 12.", "Four of them."]);
    expect(conversation.entries.findIndex((entry) => entry.key === line.after)).toBe(1);
  });

  it("goes on in the order sent when a message carries an earlier image that is read first", async () => {
    const { session, handle } = await started();
    const seam = (window as unknown as { __CHORD_CORE__: Record<string, unknown> }).__CHORD_CORE__;
    let answer: (found: IntegratedImage[]) => void = () => {};
    seam.historyImages = () => new Promise<IntegratedImage[]>((resolve) => (answer = resolve));
    const earlier: IntegratedImage = {
      mediaType: "image/png",
      data: "",
      ref: "u-0/0",
      from: { agent: "claude-code", project: PROJECT, session: "old-conversation" },
    };
    send(session.key, "This again", [earlier]);
    send(session.key, "And this");
    await settled();
    const sent = () => fake.calls.filter((call) => call.method === "send") as { id: string; text: string; images: IntegratedImage[] }[];
    expect(sent()).toEqual([]);
    answer([{ mediaType: "image/png", data: "aW1hZ2U=" }]);
    await vi.waitFor(() => expect(sent()).toHaveLength(2));
    expect(sent().map((call) => [call.id, call.text, call.images])).toEqual([
      [handle, "This again", [{ mediaType: "image/png", data: "aW1hZ2U=" }]],
      [handle, "And this", []],
    ]);
    delete seam.historyImages;
  });

  it("of an orchestrator, is drawn above as for any session, and the orchestrator is told its workflow afresh", async () => {
    // It was first told other instructions than the workflow has now.
    adoptWorkflows({ list: [defaultWorkflow()], default: null, overrides: {} });
    sessions.workflows["old-orchestrator"] = {
      workflow: defaultWorkflow(),
      told: "1. Direct the work as it was.",
      project: PROJECT,
    };
    fake.transcript("old-orchestrator", written(1_000_000, "Fix the cache", "Started a session for it."));
    const { session } = await started({ resumedFrom: "old-orchestrator" });
    expect(session.workflow?.name).toBe("Build and review");
    expect(fake.calls.find((call) => call.method === "start")).toMatchObject({
      options: {
        session: "old-orchestrator",
        instructions: orchestratorPrompt(defaultWorkflow()),
        startOnly: true,
        afresh: true,
      },
    });
    const conversation = conversationOf(session.key);
    await vi.waitFor(() => expect(conversation.earlier).toBe("read"));
    expect(agentTexts(conversation)).toEqual(["Started a session for it."]);
    expect(conversation.began!.after).toBe(conversation.entries[1].key);
  });

  it("draws the line at once and goes on under it while what it said before is read, which then goes above", async () => {
    fake.transcript("old-conversation", written(1_000_000, "Count the files", "There are 12."));
    fake.holdHistory();
    const before = Date.now();
    const { session, handle } = await started({ resumedFrom: "old-conversation" });
    const conversation = conversationOf(session.key);
    // The session runs and can be written to while the read is out.
    expect(byKey(session.key)!.status).toBe("running");
    expect(conversation.earlier).toBe("loading");
    expect(conversation.began).toMatchObject({ after: null });
    expect(conversation.began!.at).toBeGreaterThanOrEqual(before);
    send(session.key, "And the tests?");
    fake.turn(handle, "Four of them.");
    expect(agentTexts(conversation)).toEqual(["Four of them."]);
    fake.releaseHistory();
    await vi.waitFor(() => expect(conversation.earlier).toBe("read"));
    expect(conversation.entries.map((entry) => entry.kind)).toEqual(["user", "agent", "user", "agent"]);
    expect(agentTexts(conversation)).toEqual(["There are 12.", "Four of them."]);
    expect(conversation.began!.after).toBe(conversation.entries[1].key);
  });

  it("after a restart, lays what it read as all from before, its open turn over and the line where the new run began", async () => {
    // The app quit in the middle of a turn: its call has no result and the
    // turn no end.
    fake.transcript("old-conversation", [
      ...written(1_000_000, "Count the files", "There are 12."),
      {
        at: 2_000_000,
        event: { type: "message", message: "m-2", state: "sent", error: null, text: "Fix the count", images: [] },
      },
      { at: 2_000_000, event: { type: "turnStarted", messages: ["m-2"] } },
      { at: 2_001_000, event: { type: "toolStarted", call: "c-open", parent: null, name: "Edit", kind: "edit" } },
    ]);
    fake.holdHistory();
    const row = reopened(PROJECT, "old-conversation", "claude-code", null, null, null, "integrated");
    // The core it ran in is gone, so its old handle answers nothing.
    expect(await reattach(row.key, "int-9")).toBe("gone");
    const conversation = conversationOf(row.key);
    expect(conversation.earlier).toBe("loading");
    // The row in front starts at once, while the read is still out.
    wake(row.key);
    const before = Date.now();
    await launch(row.key);
    const handle = handleOf(row.key)!;
    expect(conversation.began).toMatchObject({ after: null });
    fake.notice(handle, "Fell back to another model");
    fake.releaseHistory();
    await vi.waitFor(() => expect(conversation.earlier).toBe("read"));
    expect(conversation.entries.map((entry) => entry.kind)).toEqual(["user", "agent", "user", "agent", "note"]);
    expect(conversation.began!.after).toBe(conversation.entries[3].key);
    expect(conversation.began!.at).toBeGreaterThanOrEqual(before);
    expect(conversation.call("c-open")).toMatchObject({ done: true, error: true });
    expect(conversation.current).toBeNull();
    expect(conversation.working).toBe(false);
    expect(byKey(row.key)!.working).toBe(false);
  });

  it("goes on under the run drawn here when it is resumed again, and is not read again", async () => {
    const { session, handle } = await started();
    send(session.key, "go");
    fake.turn(handle, "first answer");
    fake.end(handle, true);
    const conversation = conversationOf(session.key);
    const last = conversation.entries.at(-1)!.key;
    await resume(session.key);
    expect(fake.calls.filter((call) => call.method === "history")).toEqual([]);
    expect(conversation.began?.after).toBe(last);
    expect(conversation.earlier).toBeNull();
  });

  it("is read for Codex from the thread Codex keeps", async () => {
    fake.transcript("codex-thread", written(1_000_000, "Count the files", "There are 12."), "codex");
    const session = create(PROJECT, "codex-thread", "codex", null, null, null, null, undefined, "integrated");
    await launch(session.key);
    const conversation = conversationOf(session.key);
    await vi.waitFor(() => expect(conversation.earlier).toBe("read"));
    expect(agentTexts(conversation)).toEqual(["There are 12."]);
    expect(fake.calls.find((call) => call.method === "history")).toMatchObject({
      options: { agent: "codex", session: "codex-thread" },
    });
  });

  it("is read under the session's account once the settings say where it keeps it, as it is started", async () => {
    fake.transcript("old-conversation", written(1_000_000, "Count the files", "There are 12."), "claude-code", "~/.claude-work");
    // The window does not have the settings yet.
    unknowWorkflows();
    const row = reopened(PROJECT, "old-conversation", "claude-code", "/home/ada/dev/demo/.claude/worktrees/fix", null, "Work", "integrated");
    wake(row.key);
    const launching = launch(row.key);
    await settled();
    expect(fake.calls.filter((call) => call.method === "history" || call.method === "start")).toEqual([]);
    const conversation = conversationOf(row.key);
    expect(conversation.earlier).toBe("loading");
    expect(conversation.began).toMatchObject({ after: null });
    adoptAccounts({ list: { Work: { directories: { "claude-code": "~/.claude-work" } } }, everywhere: null, overrides: {} });
    adoptWorkflows({ list: [defaultWorkflow()], default: null, overrides: {} });
    await launching;
    await vi.waitFor(() => expect(conversation.earlier).toBe("read"));
    const read = { agent: "claude-code", project: PROJECT, cwd: "/home/ada/dev/demo/.claude/worktrees/fix", session: "old-conversation", configDir: "~/.claude-work", imagesApart: true };
    expect(fake.calls.find((call) => call.method === "history")).toEqual({ method: "history", options: read });
    expect(fake.calls.find((call) => call.method === "start")).toMatchObject({
      options: { session: "old-conversation", cwd: read.cwd, configDir: read.configDir },
    });
    expect(agentTexts(conversation)).toEqual(["There are 12."]);
  });

  it("says its earlier messages were not read, and why, when the agent kept no record of a session it resumes", async () => {
    const { session, handle } = await started({ resumedFrom: "never-written" });
    const conversation = conversationOf(session.key);
    await vi.waitFor(() => expect(conversation.earlier).toBe("unread"));
    expect(conversation.earlierWhy).toBe("Claude Code has no transcript of it in ~/.claude");
    // The session goes on, written to as ever.
    send(session.key, "Where are we?");
    fake.turn(handle, "Here.");
    expect(agentTexts(conversation)).toEqual(["Here."]);
    expect(conversation.earlier).toBe("unread");
  });

  it("does not take an empty record of a session it resumes for one with nothing before", async () => {
    fake.transcript("emptied", []);
    const { session } = await started({ resumedFrom: "emptied" });
    const conversation = conversationOf(session.key);
    await vi.waitFor(() => expect(conversation.earlier).toBe("unread"));
    expect(conversation.earlierWhy).toBe("Claude Code's record of it holds no messages");
  });

  it("is not read for a session nothing was said in, which ended and is resumed", async () => {
    const { session, handle } = await started();
    fake.end(handle, false);
    await resume(session.key);
    const conversation = conversationOf(session.key);
    expect(fake.calls.filter((call) => call.method === "history")).toEqual([]);
    expect(conversation.earlier).toBeNull();
    // Nor when it ends again before anything is said.
    fake.end(handleOf(session.key)!, false);
    await resume(session.key);
    expect(fake.calls.filter((call) => call.method === "history")).toEqual([]);
    expect(conversation.earlier).toBeNull();
  });

  it("says why when Codex cannot read the thread, and leaves the session as it is", async () => {
    const session = create(PROJECT, "codex-unknown", "codex", null, null, null, null, undefined, "integrated");
    await launch(session.key);
    const conversation = conversationOf(session.key);
    await vi.waitFor(() => expect(conversation.earlier).toBe("unread"));
    expect(conversation.earlierWhy).toBe("Codex does not have this conversation");
    expect(conversation.entries).toEqual([]);
    expect(conversation.began).toBeNull();
  });

  it("is taken up after a reload with the line where a resumed run began", async () => {
    fake.transcript("old-conversation", written(1_000_000, "Count the files", "There are 12."));
    const before = await started({ resumedFrom: "old-conversation" });
    send(before.key, "And the tests?");
    fake.turn(before.handle, "Four of them.");
    resetSessions();
    resetIntegrated();
    stopListening();
    stopListening = await listenIntegrated();
    const row = reopened(PROJECT, "old-conversation", "claude-code", null, null, null, "integrated");
    expect(await reattach(row.key, before.handle)).toBe("up");
    const conversation = conversationOf(row.key);
    expect(agentTexts(conversation)).toEqual(["There are 12.", "Four of them."]);
    expect(conversation.began!.after).toBe(conversation.entries[1].key);
    expect(conversation.late).toBe(false);
  });
});

describe("the workflow a session follows, kept for it", () => {
  // Both agents are here, so a workflow's orchestrator can start on either.
  beforeEach(() => {
    for (const id of ["claude-code", "codex"])
      applyDetect(
        { id, path: `/usr/local/bin/${id}`, caps: { resumable: true, titles: true, acp: false, integrated: true }, fromLoginShell: true },
        true,
      );
  });
  afterEach(() => {
    resetHarnesses();
    localStorage.removeItem("chord.workflows");
  });

  it("is the copy its last run started on, so a reload after a resume under an edited workflow follows the edit", async () => {
    adoptWorkflows({ list: [defaultWorkflow()], default: null, overrides: {} });
    const row = create(PROJECT, null, "claude-code", null, null, null, null, defaultWorkflow(), "integrated");
    await launch(row.key);
    const id = byKey(row.key)!.id!;
    fake.stop(handleOf(row.key)!);
    await vi.waitFor(() => expect(byKey(row.key)!.status).toBe("exited"));
    // The workflow is edited, and the session resumed in place under it.
    const edited = { ...defaultWorkflow(), startOnly: false };
    adoptWorkflows({ list: [edited], default: null, overrides: {} });
    await resume(row.key);
    const handle = handleOf(row.key)!;
    expect(fake.calls.filter((call) => call.method === "start").at(-1)).toMatchObject({
      options: { session: id, startOnly: false },
    });
    expect(sessions.workflows[id].workflow).toMatchObject({ startOnly: false });

    // The window reloads while the core goes on running it.
    resetSessions();
    resetIntegrated();
    stopListening();
    stopListening = await listenIntegrated();
    loadRemembered();
    const back = reopened(PROJECT, id, "claude-code", null, null, null, "integrated");
    expect(await reattach(back.key, handle)).toBe("up");
    expect(byKey(back.key)!.workflow).toMatchObject({ name: "Build and review", startOnly: false });
  });

  it("is kept for a Codex session once ready names its thread", async () => {
    const codexFlow = { ...defaultWorkflow(), orchestrator: { agent: "codex" as const, model: "default" } };
    adoptWorkflows({ list: [codexFlow], default: null, overrides: {} });
    const row = create(PROJECT, null, "codex", null, null, null, null, codexFlow, "integrated");
    await launch(row.key);
    const id = byKey(row.key)!.id!;
    expect(id).toBe("agent-thread-1");
    expect(sessions.workflows[id]).toMatchObject({
      workflow: { orchestrator: { agent: "codex" } },
      told: orchestratorPrompt(codexFlow),
    });
  });
});

describe("the model a session runs on", () => {
  /** A Codex row started with no model chosen for it, Codex's
      configuration naming gpt-5-codex. */
  async function codexOnItsDefault() {
    const session = create(PROJECT, null, "codex", null, null, null, null, undefined, "integrated");
    await launch(session.key);
    return byKey(session.key)!;
  }

  it("names on a Codex row the model its configuration runs it on, no model being chosen", async () => {
    const session = await codexOnItsDefault();
    expect(session.model).toBeNull();
    expect(session.runsOn).toBe("gpt-5-codex");
    expect(sessionModelName(session)).toBe("GPT-5-Codex");
  });

  it("keeps a Codex session on no model chosen through a change of effort, and a new model as the one chosen", async () => {
    const session = await codexOnItsDefault();
    await configure(session.key, { effort: "high" });
    expect(session.model).toBeNull();
    expect(session.runsOn).toBe("gpt-5-codex");
    await configure(session.key, { model: "gpt-5.1-codex" });
    expect(session.model).toBe("gpt-5.1-codex");
    expect(session.runsOn).toBe("gpt-5.1-codex");
  });

  it("names the model a Codex session runs on again when the window comes to it after a reload", async () => {
    await codexOnItsDefault();
    const handle = handleOf(sessions.all[0].key)!;
    resetSessions();
    resetIntegrated();
    stopListening();
    stopListening = await listenIntegrated();
    const row = reopened(PROJECT, "agent-thread-1", "codex", null, null, null, "integrated");
    expect(await reattach(row.key, handle)).toBe("up");
    const session = byKey(row.key)!;
    expect(session.model).toBeNull();
    expect(session.runsOn).toBe("gpt-5-codex");
  });

  it("keeps the models a Codex session on another machine lists under that machine", async () => {
    const remote = "chord://build/home/ada/dev/demo";
    const session = create(remote, null, "codex", null, null, null, null, undefined, "integrated");
    await launch(session.key);
    expect(catalogOf("codex", "chord://build", null)?.length).toBeGreaterThan(0);
    expect(catalogOf("codex", null, null)).toBeNull();
  });

  it("leaves a Claude Code row naming only the model chosen for it", async () => {
    const { session } = await started();
    expect(session.runsOn).toBeNull();
    expect(sessionModelName(session)).toBeNull();
  });
});

describe("a Codex session under a profile", () => {
  const lastStart = () =>
    (fake.calls.filter((call) => call.method === "start").at(-1) as {
      options: { model?: string; mode?: string; effort?: string; profile?: string };
    }).options;

  beforeEach(() => resetLastChosen());
  afterEach(() => resetLastChosen());

  it("starts under it in the mode last chosen alone, keeping no model or effort and telling the account nothing", async () => {
    adoptLastChosen({ codex: { model: "gpt-5-codex", effort: "high", mode: "read-only" } });
    const session = create(PROJECT, null, "codex", null, null, null, null, undefined, "integrated");
    session.profile = "fast";
    session.model = null;
    await launch(session.key);
    expect(lastStart()).toMatchObject({ agent: "codex", profile: "fast", mode: "read-only" });
    expect(lastStart().model).toBeUndefined();
    expect(lastStart().effort).toBeUndefined();
    expect(catalogOf("codex", null, null)).toBeNull();
    const conversation = conversationOf(session.key);
    choose(session.key, conversation, "effort", "low");
    choose(session.key, conversation, "mode", "auto");
    await vi.waitFor(() => expect(chosenFor("codex").mode).toBe("auto"));
    expect(chosenFor("codex")).toMatchObject({ model: "gpt-5-codex", effort: "high" });
  });
});

describe("a session the core still runs after a reload", () => {
  it("is taken up from its snapshot, with the events heard meanwhile", async () => {
    // The session as the window before the reload left it.
    const before = await started();
    send(before.key, "first");
    fake.startTurn(before.handle);
    const request = fake.ask(before.handle, "Bash", { command: "ls" });
    resetSessions();
    resetIntegrated();
    stopListening();
    stopListening = await listenIntegrated();

    // Heard before the row came back: kept until it claims them.
    fake.emit(before.handle, { type: "text", block: "late", parent: null, text: "meanwhile", done: true });
    const row = reopened(PROJECT, "integrated-session-1", "claude-code", null, null, null, "integrated");
    expect(await reattach(row.key, before.handle)).toBe("up");
    const session = byKey(row.key)!;
    expect(session.status).toBe("running");
    expect(session.needs).toBe("permission");
    const conversation = conversationOf(row.key);
    // What was said before is read back, and what was heard meanwhile is
    // drawn once, in the turn that still runs.
    expect(conversation.late).toBe(false);
    expect(conversation.earlier).toBe("read");
    expect(conversation.entries.map((entry) => entry.kind)).toEqual(["user", "agent"]);
    expect(Object.values(conversation.messages).map((message) => message.text)).toEqual(["first"]);
    expect(agentTexts(conversation)).toEqual(["meanwhile"]);
    expect(conversation.current).not.toBeNull();
    expect(conversation.began).toBeNull();
    expect(conversation.open.map((open) => open.request)).toEqual([request]);
    // A start waits for the attach and starts nothing.
    await launch(row.key);
    expect(fake.calls.filter((call) => call.method === "start")).toHaveLength(1);
    fake.answer(before.handle, request, "allow");
    fake.turn(before.handle, "listed", { messages: [] });
    expect(session.needs).toBeNull();
  });

  it("draws a request asked after the core took its snapshot and heard before the window laid it", async () => {
    const before = await started();
    send(before.key, "check the toolchain");
    fake.startTurn(before.handle);
    resetSessions();
    resetIntegrated();
    stopListening();
    stopListening = await listenIntegrated();
    const seam = (window as unknown as { __CHORD_CORE__: { integratedSnapshot: (id: string) => Promise<unknown> } })
      .__CHORD_CORE__;
    const taken = seam.integratedSnapshot;
    let request = "";
    // The core answers once every event before the snapshot went out; one
    // the agent asks a moment later can reach the window first. Shaped as
    // Codex asks to run a command outside a sandbox that reads only.
    seam.integratedSnapshot = async (id: string) => {
      const snapshot = await taken(id);
      request = fake.ask(id, "commandExecution", {
        command: "/bin/zsh -lc 'swift --version'",
        cwd: "/repo",
        actions: [{ type: "unknown", command: "swift --version" }],
      });
      return snapshot;
    };
    const row = reopened(PROJECT, "integrated-session-1", "claude-code", null, null, null, "integrated");
    expect(await reattach(row.key, before.handle)).toBe("up");
    const conversation = conversationOf(row.key);
    expect(conversation.open.map((open) => open.request)).toEqual([request]);
    expect(byKey(row.key)!.needs).toBe("permission");
    // It is answered as any other.
    await answer(row.key, request, "allow");
    expect(conversation.open).toEqual([]);
  });

  /** A reload while `before` runs: the window keeps nothing, and the core
      runs `meanwhile` once it took the snapshot the window asked for and
      before it answers. */
  async function reloadedAround(before: { handle: string }, meanwhile: (id: string) => void) {
    resetSessions();
    resetIntegrated();
    stopListening();
    stopListening = await listenIntegrated();
    const seam = (window as unknown as { __CHORD_CORE__: { integratedSnapshot: (id: string) => Promise<unknown> } })
      .__CHORD_CORE__;
    const taken = seam.integratedSnapshot;
    seam.integratedSnapshot = async (id: string) => {
      const snapshot = await taken(id);
      meanwhile(id);
      return snapshot;
    };
    const row = reopened(PROJECT, "integrated-session-1", "claude-code", null, null, null, "integrated");
    expect(await reattach(row.key, before.handle)).toBe("up");
    return row;
  }

  it("plays what came after the snapshot over it, where the core marks its place among the events", async () => {
    const before = await started();
    send(before.key, "check the toolchain");
    fake.startTurn(before.handle);
    const request = fake.ask(before.handle, "commandExecution", { command: "ls" });
    fake.task(before.handle, null, { description: "watch" });
    const task = fake.snapshot(before.handle).tasks![0].task;
    const row = await reloadedAround(before, (id) => {
      fake.answer(id, request, "allow");
      fake.emit(id, { type: "readsOnly", on: true });
      fake.finishTask(id, task);
      fake.turn(id, "Done.", { messages: [] });
    });
    const conversation = conversationOf(row.key);
    expect(conversation.open).toEqual([]);
    expect(conversation.readsOnly).toBe(true);
    expect(conversation.tasks.map((known) => known.status)).toEqual(["completed"]);
    expect(conversation.current).toBeNull();
    expect(byKey(row.key)!.needs).toBeNull();
    expect(byKey(row.key)!.working).toBe(false);
  });

  it("does not ring for a request answered after the snapshot, and passes over what the snapshot holds heard late", async () => {
    const before = await started();
    send(before.key, "check the toolchain");
    fake.startTurn(before.handle);
    const request = fake.ask(before.handle, "commandExecution", { command: "ls" });
    const asked = fake.events.findLast((event) => event.type === "permissionAsked")!;
    const row = await reloadedAround(before, (id) => {
      attention.focused = false;
      fake.answer(id, request, "allow");
    });
    await settled();
    const conversation = conversationOf(row.key);
    expect(conversation.open).toEqual([]);
    expect(byKey(row.key)).toMatchObject({ needs: null, working: true, unread: false });
    // The request, held in the snapshot, reaches the window only now.
    heard(asked);
    expect(conversation.open).toEqual([]);
    expect(byKey(row.key)!.needs).toBeNull();
    // What the run says after it is heard as ever.
    const next = fake.ask(handleOf(row.key)!, "commandExecution", { command: "swift --version" });
    expect(conversation.open.map((open) => open.request)).toEqual([next]);
  });

  it("holds only what the core holds open where early events were left out, from a core that does not mark the snapshot", async () => {
    await install({ unmarked: true });
    const before = await started();
    send(before.key, "check the toolchain");
    fake.startTurn(before.handle);
    resetSessions();
    resetIntegrated();
    stopListening();
    stopListening = await listenIntegrated();
    // Heard before the row came back, more than are kept: the answer to
    // the first request is among those left out.
    const first = fake.ask(before.handle, "commandExecution", { command: "ls" });
    for (let n = 0; n < 5_000; n++) fake.emit(before.handle, { type: "text", block: `b${n}`, parent: null, text: ".", done: true });
    fake.answer(before.handle, first, "allow");
    const second = fake.ask(before.handle, "commandExecution", { command: "swift --version" });
    const row = reopened(PROJECT, "integrated-session-1", "claude-code", null, null, null, "integrated");
    expect(await reattach(row.key, before.handle)).toBe("up");
    const conversation = conversationOf(row.key);
    expect(conversation.open.map((open) => open.asked.type === "permissionAsked" && open.asked.input)).toEqual([
      { command: "swift --version" },
    ]);
    expect(conversation.open.map((open) => open.request)).toEqual([second]);
  });

  it("draws a request asked after the snapshot from a core that does not mark it", async () => {
    await install({ unmarked: true });
    const before = await started();
    send(before.key, "check the toolchain");
    fake.startTurn(before.handle);
    let request = "";
    const row = await reloadedAround(before, (id) => {
      request = fake.ask(id, "commandExecution", { command: "/bin/zsh -lc 'swift --version'" });
    });
    expect(conversationOf(row.key).open.map((open) => open.request)).toEqual([request]);
    expect(byKey(row.key)!.needs).toBe("permission");
  });

  it("keeps what it left running in its background, so a later turn's end with it still running keeps it so", async () => {
    const before = await started();
    send(before.key, "run the suite");
    fake.startTurn(before.handle);
    fake.task(before.handle, null, { kind: "shell", description: "Run the unit suite" });
    fake.endTurn(before.handle);
    expect(byKey(before.key)!.background).toEqual(["Run the unit suite"]);
    resetSessions();
    resetIntegrated();
    stopListening();
    stopListening = await listenIntegrated();
    const row = reopened(PROJECT, "integrated-session-1", "claude-code", null, null, null, "integrated");
    expect(await reattach(row.key, before.handle)).toBe("up");
    expect(byKey(row.key)!.background).toEqual(["Run the unit suite"]);
    // A turn of the user's ends while the command still runs.
    send(row.key, "anything else?");
    fake.turn(before.handle, "Still waiting on the suite.");
    expect(byKey(row.key)!.background).toEqual(["Run the unit suite"]);
  });

  it("keeps the time the row was last active when the window takes up a request being asked", async () => {
    const before = await started();
    send(before.key, "first");
    fake.startTurn(before.handle);
    fake.ask(before.handle, "Bash", { command: "ls" });
    resetSessions();
    resetIntegrated();
    stopListening();
    stopListening = await listenIntegrated();
    const row = reopened(PROJECT, "integrated-session-1", "claude-code", null, null, null, "integrated");
    const asked = Date.now() - 3 * 86_400_000;
    row.activeAt = asked;
    expect(await reattach(row.key, before.handle)).toBe("up");
    expect(byKey(row.key)!.needs).toBe("permission");
    expect(byKey(row.key)!.activeAt).toBe(asked);
  });

  // What the turn did before the reload is not heard again: its end is
  // news whatever comes after the window takes it up.
  it("marks a turn that ran across the reload when it ends, with nothing said after it", async () => {
    const before = await started();
    send(before.key, "run the tests");
    fake.startTurn(before.handle);
    fake.emit(before.handle, { type: "text", block: "t", parent: null, text: "All green.", done: true });
    resetSessions();
    resetIntegrated();
    stopListening();
    stopListening = await listenIntegrated();
    const row = reopened(PROJECT, "integrated-session-1", "claude-code", null, null, null, "integrated");
    expect(await reattach(row.key, before.handle)).toBe("up");
    const session = byKey(row.key)!;
    expect(session.working).toBe(true);
    attention.focused = false;

    fake.endTurn(before.handle);
    expect(session.working).toBe(false);
    expect(session.unread).toBe(true);
    expect(session.note).toBe("All green.");
  });

  it("is taken up under the id it was named by only once that run has said the id", async () => {
    // A run the version before named by its id, still going after a reload.
    fake.transcript("old-run", written(1_000_000, "Count the files", "There are 12."));
    const before = await started({ resumedFrom: "old-run" });
    resetSessions();
    resetIntegrated();
    stopListening();
    stopListening = await listenIntegrated();
    const row = reopened(PROJECT, "old-run", "claude-code", null, null, null, "integrated", null, true, "old-run");
    expect(await reattach(row.key, before.handle)).toBe("up");
    expect(byKey(row.key)!.token).toBe("old-run");
    expect(runningByToken("old-run")?.key).toBe(row.key);
    // A newer session the core numbered the same, which has not said its
    // id yet, is not taken for it.
    resetSessions();
    resetIntegrated();
    stopListening();
    stopListening = await listenIntegrated();
    fake.holdReady = true;
    const newer = await started();
    resetSessions();
    resetIntegrated();
    stopListening();
    stopListening = await listenIntegrated();
    const stale = reopened(PROJECT, "old-gone", "claude-code", null, null, null, "integrated", null, true, "old-gone");
    expect(await reattach(stale.key, newer.handle)).toBe("gone");
    expect(byKey(stale.key)!.status).toBe("dormant");
    expect(runningByToken("old-gone")).toBeNull();
  });

  it("is left for a resume when the core has no such session, or another conversation under that id", async () => {
    const row = reopened(PROJECT, "integrated-session-1", "claude-code", null, null, null, "integrated");
    expect(await reattach(row.key, "int-9")).toBe("gone");
    expect(byKey(row.key)!.status).toBe("dormant");
    await started();
    const other = reopened(PROJECT, "another-conversation", "claude-code", null, null, null, "integrated");
    expect(await reattach(other.key, "int-1")).toBe("gone");
    expect(handleOf(other.key)).toBeNull();
  });

  it("says a reattach failed, not that the session is gone, when the core could not answer in time", async () => {
    const before = await started();
    resetSessions();
    resetIntegrated();
    const seam = (window as unknown as { __CHORD_CORE__: { integratedSnapshot: (id: string) => Promise<unknown> } })
      .__CHORD_CORE__;
    seam.integratedSnapshot = async () => {
      throw "the session's news did not go out in time";
    };
    const row = reopened(PROJECT, "integrated-session-1", "claude-code", null, null, null, "integrated");
    expect(await reattach(row.key, before.handle)).toBe("failed");
    expect(byKey(row.key)!.status).toBe("dormant");
  });
});

describe("a session read again when its machine is back", () => {
  it("checks a session starting in Auto once even when its policy is repeated", async () => {
    const seam = window.__CHORD_CORE__!;
    const start = seam.integratedStart;
    const policy = { type: "conversationPolicy", policy: {
      selected: "auto", effective: "auto", readsOnly: false, parentStanding: null,
    } } as const;
    seam.integratedStart = async options => {
      const row = await start(options);
      fake.emit(row.id, policy);
      return row;
    };
    seam.reviewerStatus = vi.fn(async () => ({ supported: false as const }));
    const { handle } = await started();
    expect(seam.reviewerStatus).toHaveBeenCalledExactlyOnceWith(PROJECT, { cached: true });
    fake.emit(handle, policy);
    expect(seam.reviewerStatus).toHaveBeenCalledTimes(1);
    fake.emit(handle, { type: "conversationPolicy", policy: { ...policy.policy, selected: "askFirst", effective: "askFirst" } });
    fake.emit(handle, policy);
    expect(seam.reviewerStatus).toHaveBeenCalledTimes(2);
  });

  it("restores Auto outages once per machine without scanning on each attach", async () => {
    const seam = window.__CHORD_CORE__!;
    const first = await started();
    const second = await started();
    const snapshot = seam.integratedSnapshot;
    seam.integratedSnapshot = async handle => {
      const row = await snapshot(handle);
      if (row) row.settings.policy = { selected: "auto", effective: "auto", readsOnly: false, parentStanding: null };
      return row;
    };
    const pin = { route: "opencode", account: "Work", model: "small" };
    const read = vi.fn(async () => ({
      supported: true as const, routes: [], pending: false, hosted: [], inactive: [], choice: { kind: "automatic" as const },
      automatic: { pin: null, reason: "Unavailable" }, outage: pin,
    }));
    seam.reviewerStatus = read;
    onTestFinished(() => reviewerOutages.clear());
    for (const { key, handle } of [first, second]) expect(await readAgain(key, handle, null)).toBe("up");
    expect(read).toHaveBeenCalledExactlyOnceWith(PROJECT, { cached: true });
    expect(reviewerOutages.get(null)).toEqual(pin);
  });

  it("checks a review on another login before clearing a replayed outage", async () => {
    const { key, handle } = await started({ prompt: "Count the files" });
    const pin = { route: "opencode", account: "Work", model: "small" };
    const notice = { type: "notice", level: "warning", message: "Unavailable", reviewerOutage: "first" } as const;
    const seam = window.__CHORD_CORE__!;
    let recovered = false;
    const read = vi.fn(async () => ({
      supported: true as const, routes: [], pending: false, hosted: [], inactive: [], choice: { kind: "automatic" as const },
      automatic: { pin: recovered ? pin : null, reason: "Unavailable" }, outage: recovered ? null : pin,
    }));
    seam.reviewerStatus = read;
    onTestFinished(() => {
      reviewerOutages.clear();
      dismissedOutages.clear();
    });

    fake.emit(handle, notice);
    await vi.waitFor(() => expect(reviewerOutages.get(null)).toEqual(pin));
    fake.emit(handle, { type: "permissionDecision", call: "other", modeLabel: "Auto", decision: {
      mode: "auto", outcome: "allowed", rule: "execute", targets: [], elapsedMs: 1,
      review: { ...pin, account: "Personal", cached: false, reason: "Allowed" },
    } });
    expect(read).toHaveBeenCalledTimes(2);
    expect(read).toHaveBeenLastCalledWith(PROJECT, { cached: true });
    expect(reviewerOutages.get(null)).toEqual(pin);

    dismissedOutages.add(notice.reviewerOutage);
    recovered = true;
    seam.integratedHistory = async () => ({ items: [{ at: 1, event: notice }], cut: false });
    expect(await readAgain(key, handle, null)).toBe("up");
    await vi.waitFor(() => expect(reviewerOutages.has(null)).toBe(false));
    const replay = conversationOf(key).entries.find(entry => entry.kind === "note");
    expect(replay?.reviewerOutage).toBe(notice.reviewerOutage);
    expect(dismissedOutages.has(replay!.reviewerOutage!)).toBe(true);
    const restarted = new Conversation();
    restarted.lay({ items: [{ at: 1, event: notice }], cut: false }, null);
    expect(reviewerOutages.has(null)).toBe(false);
  });

  it("keeps its handle and its thread when the read does not reach the machine, and reads again next time", async () => {
    const { key, handle } = await started({ prompt: "Count the files" });
    const thread = conversationOf(key);
    const seam = (window as unknown as { __CHORD_CORE__: { integratedSnapshot: (id: string) => Promise<unknown> } })
      .__CHORD_CORE__;
    const snapshot = seam.integratedSnapshot;
    seam.integratedSnapshot = async () => {
      throw "Reconnecting to lab.";
    };
    expect(await readAgain(key, handle, null)).toBe("failed");
    expect(handleOf(key)).toBe(handle);
    expect(conversationOf(key)).toBe(thread);
    expect(byKey(key)!.status).toBe("running");
    // Its events still reach it, and a message is not a second start.
    fake.emit(handle, { type: "turnStarted", messages: [] });
    expect(conversationOf(key).working).toBe(true);
    seam.integratedSnapshot = snapshot;
    expect(await readAgain(key, handle, null)).toBe("up");
    expect(handleOf(key)).toBe(handle);
  });

  it("ends with the thread where it stood, no turn said to have failed", async () => {
    const { key, handle } = await started({ prompt: "Count the files" });
    fake.emit(handle, { type: "turnStarted", messages: [] });
    endedAway(key);
    const thread = conversationOf(key);
    expect(thread.turn?.outcome ?? null).toBeNull();
    expect(thread.ended).not.toBeNull();
  });

  it("stops working where it ended while the window was away", async () => {
    const { key, handle } = await started({ prompt: "Count the files" });
    fake.emit(handle, { type: "turnStarted", messages: [] });
    expect(conversationOf(key).working).toBe(true);
    endedAway(key);
    expect(conversationOf(key).working).toBe(false);
    expect(byKey(key)!.working).toBe(false);
    expect(handleOf(key)).toBeNull();
  });
});

describe("conversations taken up after their machine restarted", () => {
  it("delivers a first prompt and owed work once to the run that won the start", async () => {
    const row = create(PROJECT, null, "claude-code", null, "First prompt", null, null, undefined, "integrated");
    const link = linkFor(row.key);
    link.owed.push({ text: "Owed work", images: [], from: "starter" });
    const { id } = fake.start({ project: PROJECT, agent: row.agent, token: row.token });
    const seam = (window as unknown as { __CHORD_CORE__: { integratedStart: () => Promise<never> } }).__CHORD_CORE__;
    seam.integratedStart = async () => { throw new Error("session already running: " + id); };
    await launch(row.key);
    await launch(row.key);
    expect(handleOf(row.key)).toBe(id);
    await vi.waitFor(() => expect(fake.calls.filter(c => c.method === "send")).toHaveLength(2));
    expect(fake.calls.filter(c => c.method === "send")).toMatchObject([
      { id, text: "First prompt" }, { id, text: "Owed work" },
    ]);
    expect(link.owed).toEqual([]);
  });

  describe("where the live run is a terminal", () => {
    const refusal = "session already running: pty-9";
    afterEach(resetTerminalWork);
    /** A row whose start the host refused for a terminal, as shown. */
    async function wonByTerminal(prompt: string | null) {
      const row = create(PROJECT, "conv-won", "claude-code", null, prompt, null, null, undefined, "integrated");
      const seam = (window as unknown as { __CHORD_CORE__: Record<string, unknown> }).__CHORD_CORE__;
      seam.integratedStart = async () => { throw new Error(refusal); };
      seam.ptyReattach = async () => null;
      seam.resize = async () => {};
      return row;
    }
    const typed = () => pty.written.filter(([id]) => id === "pty-9").map(([, text]) => text);
    const attach = async (key: string) => {
      expect(await launchTerminal(key, 80, 24, () => {})).toBe(true);
      const row = byKey(key)!;
      row.id = "conv-won";
      return row;
    };

    it("types the first prompt and owed work into it, each once a turn of its agent has ended", async () => {
      const row = await wonByTerminal("First prompt");
      linkFor(row.key).owed.push({ text: "Owed\nwork", images: [], from: "starter" });
      await launch(row.key);
      expect(byKey(row.key)!.kind).toBe("terminal");
      expect(waitingFor(row.key)).toEqual(["First prompt", "Owed\nwork"]);
      await attach(row.key);
      // What the terminal is at is not known until a turn ends in it.
      await settled();
      expect(typed()).toEqual([]);
      exact("conv-won", "stop");
      await vi.waitFor(() => expect(typed()).toEqual(["First prompt", "\r"]));
      await vi.waitFor(() => expect(waitingFor(row.key)).toEqual(["Owed\nwork"]));
      exact("conv-won", "prompt");
      exact("conv-won", "stop");
      await vi.waitFor(() => expect(typed()).toEqual(["First prompt", "\r", "Owed work", "\r"]));
      await vi.waitFor(() => expect(waitingFor(row.key)).toEqual([]));
    });

    it("types nothing while it asks for permission, and sends when the user says so", async () => {
      const row = await wonByTerminal("First prompt");
      await launch(row.key);
      await attach(row.key);
      exact("conv-won", "permission");
      await settled();
      expect(typed()).toEqual([]);
      await sendWaitingNow(row.key);
      expect(typed()).toEqual(["First prompt", "\r"]);
      expect(waitingFor(row.key)).toEqual([]);
    });

    it("leaves a line the terminal would run as a command for the user", async () => {
      const row = await wonByTerminal("!rm notes.txt");
      await launch(row.key);
      await attach(row.key);
      exact("conv-won", "stop");
      await settled();
      expect(typed()).toEqual([]);
      dropWaiting(row.key);
      expect(waitingFor(row.key)).toEqual([]);
    });

    it("keeps what waits when the terminal goes before it could be typed", async () => {
      const row = await wonByTerminal("First prompt");
      await launch(row.key);
      await attach(row.key);
      endedTerminal({ id: "pty-9", code: 0, clean: true } as never);
      await settled();
      expect(waitingFor(row.key)).toEqual(["First prompt"]);
      close(row.key);
      await vi.waitFor(() => expect(waitingFor(row.key)).toEqual([]));
    });

    it("holds a message sent while the run started again", async () => {
      const { key, session, handle } = await started({ prompt: "Count the files" });
      await wonByTerminal(null);
      const link = linkFor(key);
      link.restarting = true;
      expect(send(key, "And the tests", [], null, [], { words: "And the tests" })).not.toBeNull();
      link.restarting = false;
      fake.end(handle, true);
      const had = link.queued.length;
      expect(had).toBe(1);
      await resume(key);
      expect(session.kind).toBe("terminal");
      expect(waitingFor(key)).toEqual(["And the tests"]);
    });
  });

  it("keeps a vanished run id out of a refused start's error", async () => {
    const seam = (window as unknown as { __CHORD_CORE__: { integratedStart: () => Promise<never> } }).__CHORD_CORE__;
    seam.integratedStart = async () => { throw "session already running: int-777"; };
    const { session } = await started();
    expect(session.status).toBe("failed");
    expect(session.error).not.toMatch(/session already running:|int-777/);
  });

  it("attaches to the live run named by a refused start", async () => {
    const { session, key, handle } = await started();
    fake.end(handle, true);
    const next = fake.start({ project: PROJECT, agent: session.agent, token: session.token, session: session.id! });
    const seam = (window as unknown as { __CHORD_CORE__: { integratedStart: () => Promise<never> } }).__CHORD_CORE__;
    seam.integratedStart = async () => { throw new Error(`session already running: ${next.id}`); };
    await resume(key);
    expect(handleOf(key)).toBe(next.id);
    expect(session.status).toBe("running");
  });

  it.each(["before", "after"])("stops the run it resumed when the host's report is read %s the start is answered", async (read) => {
    const project = "chord://lab/srv/api";
    fake.transcript("conv-lab", written(1_000_000, "Count the files", "There are 12."));
    const row = reopened(project, "conv-lab", "claude-code", null, null, null, "integrated", null, true, "t-lab");
    const seam = (window as unknown as { __CHORD_CORE__: {
      integratedStart: (options: Parameters<FakeIntegrated["start"]>[0]) => Promise<unknown>;
      integratedSnapshot: (id: string) => Promise<unknown>;
    } }).__CHORD_CORE__;
    const gate = () => {
      let open!: () => void;
      const opened = new Promise<void>((resolve) => { open = resolve; });
      return { open, opened };
    };
    const answer = gate();
    const reading = gate();
    let run: string | null = null;
    seam.integratedStart = async (options) => {
      const up = fake.start(options, "chord://lab");
      run = up.id;
      await answer.opened;
      return up;
    };
    const snapshot = seam.integratedSnapshot;
    seam.integratedSnapshot = async (id) => {
      await reading.opened;
      return snapshot(id);
    };

    const resuming = resume(row.key).then(() => launch(row.key));
    await vi.waitFor(() => expect(run).not.toBeNull());
    const following = followHeldRun(row, run!, "conv-lab");
    if (read === "before") {
      reading.open();
      await following;
      answer.open();
    } else {
      answer.open();
      await vi.waitFor(() => expect(handleOf(row.key)).toBe(run));
      reading.open();
    }
    await Promise.all([resuming, following]);

    expect(handleOf(row.key)).toBe(run);
    expect(byKey(row.key)!.following).toBe(false);
    close(row.key);
    await vi.waitFor(() => expect(fake.calls).toContainEqual(expect.objectContaining({ method: "stop", id: run })));
  });

  it("one whose start fails shows its error under the update line, and the other resumes", async () => {
    const one = await started({ prompt: "Count the files" });
    const two = await started({ prompt: "List the tests" });
    const line = "Stopped for the update · restarted on lab with Chord 0.9.4";
    for (const key of [one.key, two.key]) {
      endedAway(key);
      updateLine(key, line);
    }
    const seam = (window as unknown as { __CHORD_CORE__: { integratedStart: (options: never) => Promise<unknown> } })
      .__CHORD_CORE__;
    const plain = seam.integratedStart;
    let starts = 0;
    seam.integratedStart = async (options: never) => {
      starts += 1;
      if (starts === 1) throw "claude was not found on the PATH there";
      return plain(options);
    };
    await resume(one.key);
    await resume(two.key);
    await settled();
    const failed = byKey(one.key)!;
    expect(failed.status).toBe("failed");
    expect(failed.error).toContain("claude was not found on the PATH there");
    const lines = conversationOf(one.key).entries.filter((entry) => entry.kind === "reread");
    expect(lines.map((entry) => (entry as { text: string }).text)).toContain(line);
    expect(byKey(two.key)!.status).toBe("running");
    expect(handleOf(two.key)).not.toBeNull();
  });
});

describe("a session on a machine out of reach as the window starts", () => {
  it("keeps its handle, starts no second run, and is taken up once the machine is back", async () => {
    const before = await started();
    resetSessions();
    resetIntegrated();
    const seam = (window as unknown as { __CHORD_CORE__: { integratedSnapshot: (id: string) => Promise<unknown> } })
      .__CHORD_CORE__;
    const snapshot = seam.integratedSnapshot;
    seam.integratedSnapshot = async () => {
      throw "Reconnecting to lab.";
    };
    const row = reopened("chord://lab/srv/api", "integrated-session-1", "claude-code", null, null, null, "integrated");
    expect(await reattach(row.key, before.handle)).toBe("failed");
    expect(handleOf(row.key)).toBeNull();
    expect(keptHandle(row.key)).toBe(before.handle);
    // Resumed while the machine is still away, it starts nothing.
    const startsBefore = fake.calls.filter((call) => call.method === "start").length;
    await resume(row.key);
    expect(fake.calls.filter((call) => call.method === "start").length).toBe(startsBefore);
    expect(byKey(row.key)!.status).toBe("dormant");
    expect(keptHandle(row.key)).toBe(before.handle);
    // The machine is back: the session it ran all along is the row's.
    seam.integratedSnapshot = snapshot;
    retakeConversations("chord://lab");
    await vi.waitFor(() => expect(handleOf(row.key)).toBe(before.handle));
    expect(byKey(row.key)!.status).toBe("running");
    expect(keptHandle(row.key)).toBeNull();
    expect(fake.calls.filter((call) => call.method === "start").length).toBe(startsBefore);
  });

  it("starts a run on resume where the machine no longer runs the session", async () => {
    resetSessions();
    resetIntegrated();
    const seam = (window as unknown as { __CHORD_CORE__: { integratedSnapshot: (id: string) => Promise<unknown> } })
      .__CHORD_CORE__;
    const snapshot = seam.integratedSnapshot;
    seam.integratedSnapshot = async () => {
      throw "Reconnecting to lab.";
    };
    const row = reopened("chord://lab/srv/api", "integrated-session-1", "claude-code", null, null, null, "integrated");
    expect(await reattach(row.key, "int-9")).toBe("failed");
    seam.integratedSnapshot = snapshot;
    const startsBefore = fake.calls.filter((call) => call.method === "start").length;
    await resume(row.key);
    expect(keptHandle(row.key)).toBeNull();
    expect(fake.calls.filter((call) => call.method === "start").length).toBe(startsBefore + 1);
  });
});

describe("the last words of a run", () => {
  it("are the first line of the last text in the main thread", () => {
    expect(lastWords([])).toBeNull();
    expect(
      lastWords([
        { kind: "agent", key: "a", turn: 1, at: 0, parts: [{ kind: "text", block: "b", text: "\n> **Done.** The tests pass.\nMore", done: true, gap: false, at: 0, until: 0 }] },
        { kind: "note", key: "n", tone: "info", text: "x", at: 0 },
      ]),
    ).toBe("Done. The tests pass.");
  });

  it("are its latest turn's only, with the thinking drawn in sight among its words", () => {
    const said = (turn: number, parts: Part[]) => ({ kind: "agent" as const, key: `a-${turn}`, turn, at: 0, parts });
    const words = (text: string) => ({ kind: "text" as const, block: text, text, done: true, gap: false, at: 0, until: 0 });
    const thought = (text: string) => ({ ...words(text), kind: "thinking" as const });
    const notify = { kind: "tool", call: "n", name: "mcp__chord__notify", tool: "mcp", done: true, parts: [] } as unknown as Part;
    const user = { kind: "user" as const, key: "u", message: "m" };
    expect(lastWords([said(1, [words("Done.")]), user, said(2, [])])).toBeNull();
    expect(lastWords([said(1, [words("Done.")]), user, said(2, [thought("Shall I fix them?"), notify])])).toBe("Shall I fix them?");
    expect(lastWords([said(2, [thought("Five are wrong."), notify, words("Shall I?")])])).toBe("Shall I?");
    const bash = { kind: "tool", call: "b", name: "Bash", tool: "command", done: true, parts: [] } as unknown as Part;
    expect(lastWords([said(2, [thought("Shall I fix them?"), notify, bash])])).toBe("Shall I fix them?");
    // A turn that ends on work says the thinking its closing work follows.
    expect(lastWords([said(2, [thought("Shall I fix them?"), bash, notify])])).toBe("Shall I fix them?");
    expect(lastWords([said(2, [words("Looking."), thought("It persists."), bash])])).toBe("It persists.");
    expect(lastWords([said(2, [thought("Thinking."), words("Done."), bash])])).toBe("Done.");
    expect(lastWords([said(2, [thought("Shall I fix them?")])])).toBeNull();
    expect(lastWords([said(2, [words("Done.")]), user, said(2, [])])).toBe("Done.");
  });
});

describe("the mode a session starts in", () => {
  const starts = () => fake.calls.filter((call) => call.method === "start");

  beforeEach(async () => {
    localStorage.removeItem("chord.modes");
    resetModes();
    stopListening();
    await install({ defaultMode: "auto" });
  });

  it("is named by none for a new session, so the agent's own settings decide as in a terminal", async () => {
    const { session } = await started();
    expect(starts()[0]).toMatchObject({ method: "start" });
    expect((starts()[0] as { options: { mode?: string } }).options.mode).toBeUndefined();
    // The agent says the mode its settings start it in, and the session
    // runs in it.
    expect(conversationOf(session.key).settings.mode).toBe("auto");
    const codex = create(PROJECT, null, "codex", null, null, null, null, undefined, "integrated");
    await launch(codex.key);
    expect((starts()[1] as { options: { agent: string; mode?: string } }).options).toMatchObject({ agent: "codex" });
    expect((starts()[1] as { options: { mode?: string } }).options.mode).toBeUndefined();
  });

  it("is the one the session last ran in when it starts again", async () => {
    const { session, handle } = await started();
    await configure(session.key, { mode: "plan" });
    expect(startMode(session, linkFor(session.key))).toBe("plan");
    fake.end(handle, true);
    await resume(session.key);
    expect(starts().at(-1)).toMatchObject({ options: { mode: "plan" } });
  });

  it("leaves a mode from the agent's own settings that it does not offer to those settings, rather than one that asks", async () => {
    const { session } = await started();
    linkFor(session.key).conversation.settings.mode = "bypassPermissions";
    expect(startMode(session, linkFor(session.key))).toBeUndefined();
  });

  it("is kept for the conversation across a restart, and goes to no other", async () => {
    const { session, handle } = await started();
    const id = session.id!;
    await configure(session.key, { mode: "acceptEdits" });
    fake.end(handle, true);
    close(session.key);
    // The window starts again: what it keeps in memory is gone.
    resetModes();
    resetIntegrated();
    const again = await started({ resumedFrom: id });
    expect(starts().at(-1)).toMatchObject({ options: { session: id, mode: "acceptEdits" } });
    expect(again.session.id).toBe(id);
    // Another conversation, and a new one another session starts, take
    // none of it: the agent's settings decide for each.
    await started({ resumedFrom: "another-conversation" });
    expect((starts().at(-1) as { options: { mode?: string } }).options.mode).toBeUndefined();
    await started({ prompt: "Fix the flaky test" });
    expect((starts().at(-1) as { options: { mode?: string } }).options.mode).toBeUndefined();
  });

  it("is let go when a mode the agent does not offer replaces it, and once a terminal run of the conversation has shut down", async () => {
    const { session } = await started();
    const id = session.id!;
    await configure(session.key, { mode: "plan" });
    expect(modeOf(id)).toBe("plan");
    fake.emit(handleOf(session.key)!, { type: "configured", model: null, mode: "bypassPermissions", effort: null, efforts: [] });
    expect(modeOf(id)).toBeNull();
    await configure(session.key, { mode: "plan" });
    expect(modeOf(id)).toBe("plan");
    // A terminal run of it holds the record until it ends; shut down by
    // itself, it has written its own mode down.
    const terminal = create(PROJECT, id, "claude-code", null, null, null, null, undefined, "terminal");
    startedTerminal(terminal.key, "pty-1", id);
    expect(modeOf(id)).toBe("plan");
    endedTerminal({ id: "pty-1", code: 0, clean: true });
    expect(modeOf(id)).toBeNull();
  });
});

describe("an interrupt with no turn running", () => {
  it("says nothing is stopping, though a subagent is still at work", async () => {
    const { session, handle } = await started();
    fake.task(handle, null, { kind: "agent", description: "background look" });
    expect(conversationOf(session.key).working).toBe(true);
    interrupt(session.key);
    expect(conversationOf(session.key).interrupting).toBe(false);
    await settled();
    expect(fake.calls.some((call) => call.method === "interrupt")).toBe(true);
    expect(conversationOf(session.key).interrupting).toBe(false);
  });
});

describe("a session reopened the other way", () => {
  beforeEach(() => {
    localStorage.removeItem("chord.modes");
    resetModes();
    resetShells();
    resetConductor();
    applyDetect(
      {
        id: "claude-code",
        path: "/usr/local/bin/claude-code",
        caps: { resumable: true, titles: true, acp: false, integrated: true },
        fromLoginShell: true,
      },
      true,
    );
  });
  afterEach(() => {
    resetHarnesses();
    resetConductor();
    resetShells();
  });

  /** A conversation that was spoken to and answered, so there is a
      conversation to go on with. */
  async function spoken() {
    const made = await started();
    send(made.key, "Go");
    fake.turn(made.handle, "Done.");
    return { ...made, session: byKey(made.key)! };
  }

  /** A terminal row of a conversation, its process up. */
  function terminalRow(id: string) {
    const row = create(PROJECT, id, "claude-code", null, null, null, null, undefined, "terminal");
    startedTerminal(row.key, "pty-7", id);
    return byKey(row.key)!;
  }

  it("keeps what was not sent when it is stopped, for the row that resumes it", async () => {
    const { session, key, handle } = await spoken();
    const id = session.id!;
    send(key, "Again");
    fake.startTurn(handle);
    send(key, "Then the docs");
    await settled();
    linkFor(key).draft = "And the tests";
    expect(await stopSession(key)).toBe(true);
    expect(byKey(key)).toBeNull();
    expect(fake.calls.filter((call) => call.method === "stop")).toHaveLength(1);
    const again = openPast(PROJECT, { id, title: "Go", modified: 1, size: 1, agent: "claude-code", account: null } as never, null, "integrated");
    expect(linkFor(again.key).draft).toBe("Then the docs\n\nAnd the tests");
    // Taken once: the next row that resumes it starts with an empty composer.
    const later = openPast(PROJECT, { id, title: "Go", modified: 1, size: 1, agent: "claude-code", account: null } as never, null, "integrated");
    expect(linkFor(later.key).draft).toBe("");
  });

  it("keeps the words written to a session nothing was said to, for the one started in its place", async () => {
    const { key } = await started();
    linkFor(key).draft = "Not sent yet";
    const stopped = byKey(key)!;
    expect(await stopSession(key)).toBe(true);
    expect(leftUnsent(key)).toBe(true);
    const again = startLike(stopped, 0, true);
    takeLeftUnsent(key, again.key);
    expect(linkFor(again.key).draft).toBe("Not sent yet");
    expect(leftUnsent(key)).toBe(false);
  });

  it("brings the team that waits with the words", async () => {
    const { key } = await started();
    linkFor(key).draft = "Have this reviewed";
    linkFor(key).teamWaiting = "Solo with a review";
    const stopped = byKey(key)!;
    expect(await stopSession(key)).toBe(true);
    expect(linkFor(key).teamWaiting).toBeNull();
    const again = startLike(stopped, 0, true);
    takeLeftUnsent(key, again.key);
    expect(linkFor(again.key).draft).toBe("Have this reviewed");
    expect(linkFor(again.key).teamWaiting).toBe("Solo with a review");
  });

  it("keeps a message that comes in while the stop is on its way, and takes none itself", async () => {
    const seam = (window as unknown as { __CHORD_CORE__: Record<string, unknown> }).__CHORD_CORE__;
    const { session, key } = await spoken();
    const id = session.id!;
    let through = () => {};
    const stop = seam.integratedStop as (handle: string) => Promise<void>;
    seam.integratedStop = async (handle: string) => {
      await new Promise<void>((done) => (through = done));
      return stop(handle);
    };
    const stopping = stopSession(key);
    expect(isStopping(key)).toBe(true);
    expect(send(key, "Too late")).toBeNull();
    linkFor(key).conversation.sending("late", "On its way already", [], undefined);
    linkFor(key).draft = "Typed meanwhile";
    through();
    expect(await stopping).toBe(true);
    expect(isStopping(key)).toBe(false);
    const again = reopened(PROJECT, id, "claude-code", null, null, null, "integrated");
    expect(linkFor(again.key).draft).toBe("On its way already\n\nTyped meanwhile");
  });

  it("puts words no line can bring back in the next new session of the project", async () => {
    const { key } = await started();
    linkFor(key).draft = "A long first message";
    expect(await stopSession(key)).toBe(true);
    keepForNext(key, PROJECT);
    const next = create(PROJECT, null, "claude-code", null, null, null, null, null, "integrated");
    expect(linkFor(next.key).draft).toBe("");
    userStarted(next);
    expect(linkFor(next.key).draft).toBe("A long first message");
    const later = create(PROJECT, null, "claude-code", null, null, null, null, null, "integrated");
    userStarted(later);
    expect(linkFor(later.key).draft).toBe("");
  });

  it("stands as it was when its stop fails, still hearing the run, and closes when the run had gone", async () => {
    const seam = (window as unknown as { __CHORD_CORE__: Record<string, unknown> }).__CHORD_CORE__;
    const { key, handle } = await spoken();
    linkFor(key).draft = "And the tests";
    seam.integratedStop = async () => {
      throw "the machine did not answer";
    };
    expect(await stopSession(key)).toBe(false);
    expect(byKey(key)?.status).toBe("running");
    expect(linkFor(key).draft).toBe("And the tests");
    expect(linkFor(key).handle).toBe(handle);
    send(key, "Again");
    fake.turn(handle, "Still here.");
    expect(JSON.stringify(conversationOf(key).entries)).toContain("Still here.");
    seam.integratedStop = async () => {
      throw "no such session";
    };
    expect(await stopSession(key)).toBe(true);
    expect(byKey(key)).toBeNull();
  });

  it("goes on with a terminal session as a conversation once its process has ended, in the same row", async () => {
    const row = terminalRow("conversation-1");
    const { key, token, ordinal } = row;
    const name = label(row);
    expect(otherWayFor(row)).toBe("integrated");
    const reopening = reopenOtherWay(key);
    // Its process is asked to end, and nothing starts until it has.
    await settled();
    expect(byKey(key)!.kind).toBe("terminal");
    expect(otherWayFor(byKey(key)!)).toBeNull();
    endedTerminal({ id: "pty-7", code: 0, clean: true });
    await reopening;
    const now = byKey(key)!;
    expect(now).toMatchObject({ kind: "integrated", status: "starting", resumedFrom: "conversation-1", token, ordinal });
    expect(label(now)).toBe(name);
    // Its end was the user's doing, and no news.
    expect(now.unread).toBe(false);
    await launch(key);
    expect(fake.calls.find((call) => call.method === "start")).toMatchObject({
      options: { session: "conversation-1", token },
    });
    expect(sessions.all.filter((one) => one.id === "conversation-1")).toHaveLength(1);
  });

  it("goes on from a terminal row only typed into on its conversation for Claude Code unheard, and afresh for Codex", async () => {
    for (const [agent, id, pty, from] of [
      ["claude-code", "conversation-c", "pty-c", "conversation-c"],
      ["codex", "conversation-x", "pty-x", null],
    ] as const) {
      const row = create(PROJECT, id, agent, null, null, null, null, undefined, "terminal");
      startedTerminal(row.key, pty, id);
      byKey(row.key)!.resumedFrom = null;
      byKey(row.key)!.engaged = true;
      const reopening = reopenOtherWay(row.key);
      await settled();
      endedTerminal({ id: pty, code: 0, clean: true });
      await reopening;
      expect(byKey(row.key)!.resumedFrom).toBe(from);
    }
  });

  it("clears a conversation question when stopping to reopen in a terminal", async () => {
    const { session, key } = await spoken();
    session.needsUser = "East?";
    session.questionTold = true;
    await reopenOtherWay(key);
    expect(session.kind).toBe("terminal");
    expect(session.needsUser).toBeUndefined();
    expect(session.questionTold).toBeUndefined();
  });

  it("goes on with a conversation in a terminal once its agent has ended, in the same row", async () => {
    const { session, key } = await spoken();
    const id = session.id!;
    const token = session.token;
    await reopenOtherWay(key);
    const now = byKey(key)!;
    expect(fake.calls.some((call) => call.method === "stop")).toBe(true);
    expect(now).toMatchObject({ kind: "terminal", status: "starting", resumedFrom: id, token, ptyId: null });
    expect(handleOf(key)).toBeNull();
    expect(now.unread).toBe(false);
  });

  it("is offered for a session whose conversation is known and whose agent runs both ways", async () => {
    const { session } = await started();
    expect(otherWayFor(session)).toBe("terminal");
    const fresh = create(PROJECT, null, "claude-code", null, null, null, null, undefined, "terminal");
    expect(otherWayFor(fresh)).toBeNull();
    resetHarnesses();
    expect(otherWayFor(session)).toBeNull();
  });

  it("asks first while a turn runs", async () => {
    const { session, handle } = await started();
    expect(midTurn(session)).toBe(false);
    send(session.key, "Go");
    fake.emit(handle, { type: "state", state: "working" });
    expect(midTurn(byKey(session.key)!)).toBe(true);
  });

  it("is never seen ended: the row goes from its run straight to the next", async () => {
    const row = terminalRow("conversation-1");
    const statuses: string[] = [];
    const reopening = reopenOtherWay(row.key);
    await settled();
    statuses.push(byKey(row.key)!.status);
    endedTerminal({ id: "pty-7", code: 0, clean: true });
    // Inside the end itself the row is already the other way.
    statuses.push(byKey(row.key)!.status);
    expect(await reopening).toBe(true);
    expect(statuses).toEqual(["running", "starting"]);
    expect(reopeningRow(row.key)).toBe(true);
    // Until the next run is up.
    await launch(row.key);
    expect(byKey(row.key)!.status).toBe("running");
    expect(reopeningRow(row.key)).toBe(false);
  });

  it("keeps a row read at rest read, there and back, through what each stopped run does and the agent's notice after", async () => {
    const row = terminalRow("conversation-1");
    attention.focused = true;
    sessions.active = row.key;
    viewed(row.key);
    attention.focused = false;
    // On its way out the terminal's hooks say it stopped, and it rings.
    pty.onWrite = (id) => {
      if (pty.written.filter(([on, data]) => on === id && data === "\x03").length < 2) return;
      exact("conversation-1", "stop");
      belled(row.key);
      endedTerminal({ id, code: 0, clean: true });
    };
    expect(await reopenOtherWay(row.key)).toBe(true);
    expect(byKey(row.key)!.unread).toBe(false);
    await launch(row.key);
    expect(await reopenOtherWay(row.key)).toBe(true);
    await launchTerminal(row.key, 80, 24, () => {});
    expect(byKey(row.key)).toMatchObject({ kind: "terminal", status: "running", unread: false });
    // A minute on, Claude Code says again that it waits, and rings for it.
    exact("conversation-1", "idle");
    belled(row.key);
    expect(byKey(row.key)!.unread).toBe(false);
    // A turn of its own is news.
    exact("conversation-1", "prompt");
    exact("conversation-1", "stop");
    expect(byKey(row.key)!.unread).toBe(true);
  });

  it("goes on in a terminal in the mode the user last chose, and in none the agent does not offer", async () => {
    stopListening();
    await install({ defaultMode: "auto" });
    const { session, key } = await spoken();
    expect(conversationOf(key).settings.mode).toBe("auto");
    await configure(key, { mode: "default" });
    await reopenOtherWay(key);
    await launchTerminal(key, 80, 24, () => {});
    expect(pty.spawned.at(-1)).toMatchObject({ session: session.id, mode: "default" });
    // The terminal run holds the record until it ends.
    expect(modeOf(session.id!)).toBe("default");
    // A run in a mode from the agent's own settings that it offers no
    // switch to names none: the terminal's settings decide again.
    const other = await spoken();
    fake.emit(other.handle, { type: "configured", model: null, mode: "bypassPermissions", effort: null, efforts: [] });
    await reopenOtherWay(other.key);
    await launchTerminal(other.key, 80, 24, () => {});
    expect(pty.spawned.at(-1)!.mode).toBeUndefined();
  });

  /** The integrated start the fake core was last asked for. */
  const lastStart = () =>
    (fake.calls.filter((call) => call.method === "start").at(-1) as { options: { mode?: string; readsOnly?: boolean } }).options;

  it("keeps the mode the user last chose through a terminal run that is killed, and leaves it to the agent once one shuts down", async () => {
    stopListening();
    await install({ defaultMode: "auto" });
    const { session, key } = await spoken();
    const id = session.id!;
    await configure(key, { mode: "default" });
    await reopenOtherWay(key);
    await launchTerminal(key, 80, 24, () => {});
    // Killed, as a stop on Windows or a crash ends it, the terminal wrote
    // no mode down: the conversation goes on in the user's last choice.
    endedTerminal({ id: byKey(key)!.ptyId!, code: 1, clean: false });
    expect(byKey(key)!.status).toBe("crashed");
    expect(modeOf(id)).toBe("default");
    await reopenOtherWay(key);
    await launch(key);
    expect(lastStart().mode).toBe("default");
    // Shut down by a quit or a hang-up, it wrote its own: the agent's
    // record of that run decides.
    for (const shutdown of [
      { code: 0, clean: true },
      { code: 129, clean: false },
    ]) {
      await configure(key, { mode: "default" });
      await reopenOtherWay(key);
      await launchTerminal(key, 80, 24, () => {});
      expect(modeOf(id)).toBe("default");
      const pid = byKey(key)!.ptyId!;
      pty.onWrite = (on) => {
        if (on === pid && pty.written.filter(([at, data]) => at === pid && data === "\x03").length === 2)
          endedTerminal({ id: pid, ...shutdown });
      };
      expect(await reopenOtherWay(key)).toBe(true);
      expect(modeOf(id)).toBeNull();
      await launch(key);
      expect(lastStart().mode).toBeUndefined();
    }
  });

  it("lets the end of a closed row's terminal run decide, and lets go at the window's start of a mode a run still held", async () => {
    stopListening();
    await install({ defaultMode: "auto" });
    for (const [end, kept] of [
      [{ code: 1, clean: false }, "plan"],
      [{ code: 0, clean: true }, null],
    ] as const) {
      const { session, key } = await spoken();
      const id = session.id!;
      await configure(key, { mode: "plan" });
      await reopenOtherWay(key);
      await launchTerminal(key, 80, 24, () => {});
      const ptyId = byKey(key)!.ptyId!;
      close(key);
      expect(modeOf(id)).toBe("plan");
      expect(endedTerminal({ id: ptyId, ...end })).toBe(true);
      expect(modeOf(id)).toBe(kept);
    }
    // A terminal run still up when the window goes, as at a quit, which
    // hangs up on it: its agent writes its own down.
    const { session, key } = await spoken();
    const id = session.id!;
    await configure(key, { mode: "acceptEdits" });
    const other = await spoken();
    await configure(other.key, { mode: "plan" });
    await reopenOtherWay(key);
    await launchTerminal(key, 80, 24, () => {});
    resetModes();
    expect(modeOf(id)).toBeNull();
    // A record no terminal run held is kept.
    expect(modeOf(other.session.id!)).toBe("plan");
  });

  it("goes on in the mode chosen while it is being reopened, or asked just before and not answered", async () => {
    stopListening();
    await install({ defaultMode: "auto" });
    const seam = (window as unknown as { __CHORD_CORE__: Record<string, (...args: never[]) => unknown> })
      .__CHORD_CORE__;
    const stopNow = seam.integratedStop;
    let release = () => {};
    seam.integratedStop = (async (handle: string) => {
      release = () => void stopNow(handle as never);
    }) as never;
    const { session, key } = await spoken();
    const reopening = reopenOtherWay(key);
    await settled();
    // The run is on its way out, and the user turns the chip.
    const asked = fake.calls.filter((call) => call.method === "configure").length;
    await configure(key, { mode: "default" });
    expect(conversationOf(key).settings.mode).toBe("default");
    expect(fake.calls.filter((call) => call.method === "configure")).toHaveLength(asked);
    expect(modeOf(session.id!)).toBe("default");
    release();
    expect(await reopening).toBe(true);
    await launchTerminal(key, 80, 24, () => {});
    expect(pty.spawned.at(-1)).toMatchObject({ session: session.id, mode: "default" });

    // A change asked of the run that it has not answered when the reopen
    // stops it.
    const other = await spoken();
    const configureNow = seam.integratedConfigure;
    seam.integratedConfigure = (() => new Promise(() => {})) as never;
    void configure(other.key, { mode: "plan" });
    await settled();
    const again = reopenOtherWay(other.key);
    await settled();
    release();
    expect(await again).toBe(true);
    await launchTerminal(other.key, 80, 24, () => {});
    expect(pty.spawned.at(-1)).toMatchObject({ session: other.session.id, mode: "plan" });
    seam.integratedConfigure = configureNow;
    seam.integratedStop = stopNow;
  });

  it("keeps reading only as it is turned while it is being reopened, or just before and not answered", async () => {
    resetReadsOnly();
    const seam = (window as unknown as { __CHORD_CORE__: Record<string, (...args: never[]) => unknown> })
      .__CHORD_CORE__;
    const stopNow = seam.integratedStop;
    const configureNow = seam.integratedConfigure;
    let release = () => {};
    seam.integratedStop = (async (handle: string) => {
      release = () => void stopNow(handle as never);
    }) as never;
    /** Goes on with the row in a terminal, then as a conversation again,
        and answers what that run was started with. */
    const thereAndBack = async (key: string, reopening: Promise<boolean>) => {
      release();
      expect(await reopening).toBe(true);
      await launchTerminal(key, 80, 24, () => {});
      const back = reopenOtherWay(key);
      await settled();
      endedTerminal({ id: byKey(key)!.ptyId!, code: 0, clean: true });
      expect(await back).toBe(true);
      await launch(key);
      return lastStart();
    };
    const { session, key } = await spoken();
    const reopening = reopenOtherWay(key);
    await settled();
    const asked = fake.calls.filter((call) => call.method === "configure").length;
    await turnReadsOnly(key, true);
    expect(conversationOf(key).readsOnly).toBe(true);
    expect(fake.calls.filter((call) => call.method === "configure")).toHaveLength(asked);
    expect(readsOnlyByHand(key, session.id)).toBe(true);
    expect((await thereAndBack(key, reopening)).readsOnly).toBe(true);

    // A turn the run had not answered when the reopen stops it.
    seam.integratedConfigure = (() => new Promise(() => {})) as never;
    void turnReadsOnly(key, false);
    await settled();
    expect(readsOnlyByHand(key, session.id)).toBe(true);
    const again = reopenOtherWay(key);
    await settled();
    expect(readsOnlyByHand(key, session.id)).toBe(false);
    release();
    expect(await again).toBe(true);
    seam.integratedConfigure = configureNow;
    seam.integratedStop = stopNow;
    resetReadsOnly();
  });

  it("starts a session another started in the mode its starter gave it, integrated and in a terminal", async () => {
    const given = create(PROJECT, null, "claude-code", null, "Fix it", null, null, undefined, "integrated");
    given.modeGiven = "auto";
    await launch(given.key);
    expect(lastStart().mode).toBe("auto");
    expect(conversationOf(given.key).settings.mode).toBe("auto");
    // Started again before anything was said, it takes that mode again.
    expect(startMode(byKey(given.key)!, linkFor(given.key))).toBe("auto");
    const term = create(PROJECT, null, "claude-code", null, "Fix it", null, null, undefined, "terminal");
    term.modeGiven = "acceptEdits";
    await launchTerminal(term.key, 80, 24, () => {});
    expect(pty.spawned.at(-1)).toMatchObject({ mode: "acceptEdits" });
    expect(byKey(term.key)!.modeNamed).toBe("acceptEdits");
    // A resumed one goes on in the mode its conversation last ran in.
    const back = create(PROJECT, "old-1", "claude-code", null, null, null, null, undefined, "terminal");
    back.modeGiven = "acceptEdits";
    await launchTerminal(back.key, 80, 24, () => {});
    expect(pty.spawned.at(-1)!.mode).toBeUndefined();
  });

  it("runs one whose agent does not take the mode it was given in the nearest narrower one", async () => {
    stopListening();
    // The agent starts in Default whatever it is asked, as where the
    // account has no auto.
    await install({ ownMode: "default" });
    const row = create(PROJECT, null, "claude-code", null, "Fix it", null, null, undefined, "integrated");
    row.modeGiven = "auto";
    await launch(row.key);
    await vi.waitFor(() => expect(conversationOf(row.key).settings.mode).toBe("acceptEdits"));
    expect(fake.calls.filter((call) => call.method === "configure").at(-1)).toMatchObject({ settings: { mode: "acceptEdits" } });
    await vi.waitFor(() =>
      expect(conversationOf(row.key).entries.at(-1)).toMatchObject({
        kind: "note",
        text: "The session that started it runs in Auto mode, so it runs in Accept edits mode, the nearest below that it can take.",
      }),
    );
    // One the user started is left in the mode its agent chose.
    const own = await started();
    expect(conversationOf(own.key).settings.mode).toBe("default");
    expect(fake.calls.filter((call) => call.method === "configure")).toHaveLength(1);
  });

  it("leaves no line on the row from what the run it stops says on its way out", async () => {
    const { key, handle } = await started();
    // Nobody looks at it.
    attention.focused = false;
    send(key, "Go");
    fake.startTurn(handle);
    fake.emit(handle, { type: "state", state: "working" });
    fake.emit(handle, { type: "text", block: "b-1", parent: null, text: "Halfway through the fix", done: true });
    const seam = (window as unknown as { __CHORD_CORE__: Record<string, (...args: never[]) => unknown> })
      .__CHORD_CORE__;
    const stopNow = seam.integratedStop;
    let release = () => {};
    seam.integratedStop = (async (id: string) => {
      release = () => void stopNow(id as never);
    }) as never;
    const reopening = reopenOtherWay(key);
    await settled();
    // Its turn ends as it goes, and it comes to rest.
    fake.endTurn(handle, "interrupted");
    fake.emit(handle, { type: "state", state: "idle" });
    release();
    expect(await reopening).toBe(true);
    seam.integratedStop = stopNow;
    await launchTerminal(key, 80, 24, () => {});
    expect(byKey(key)).toMatchObject({ kind: "terminal", note: null, unread: false });

    // A terminal's stop hook on its way out says the same.
    const row = terminalRow("conversation-1");
    pty.onWrite = (id) => {
      if (pty.written.filter(([on, data]) => on === id && data === "\x03").length < 2) return;
      exact("conversation-1", "stop", "Fixed the flaky test");
      endedTerminal({ id, code: 0, clean: true });
    };
    expect(await reopenOtherWay(row.key)).toBe(true);
    expect(byKey(row.key)).toMatchObject({ kind: "integrated", note: null, unread: false });
  });

  it("quits a terminal Claude Code session as the user would, and kills it only if it does not go", async () => {
    const row = terminalRow("conversation-1");
    // It quits on the second Ctrl+C, as Claude Code does at its prompt.
    pty.onWrite = (id) => {
      if (pty.written.filter(([on, data]) => on === id && data === "\x03").length === 2)
        endedTerminal({ id, code: 0, clean: true });
    };
    expect(await reopenOtherWay(row.key)).toBe(true);
    expect(pty.written).toEqual([
      ["pty-7", "\x03"],
      ["pty-7", "\x03"],
    ]);
    expect(pty.killed).toEqual([]);
    expect(byKey(row.key)!.kind).toBe("integrated");
  });

  it("hangs up on a terminal session that the presses do not end, and on Codex at once", async () => {
    applyDetect(
      { id: "codex", path: "/usr/local/bin/codex", caps: { resumable: true, titles: true, acp: false, integrated: true }, fromLoginShell: true },
      true,
    );
    const codex = create(PROJECT, "thread-1", "codex", null, null, null, null, undefined, "terminal");
    startedTerminal(codex.key, "pty-8", "thread-1");
    const reopening = reopenOtherWay(codex.key);
    await settled();
    expect(pty.written).toEqual([]);
    expect(pty.killed).toEqual(["pty-8"]);
    endedTerminal({ id: "pty-8", code: 0, clean: true });
    expect(await reopening).toBe(true);
  });

  it("hangs up at once on a terminal of a harness that takes no presses to quit", async () => {
    const plain = describeMadeUp("unpressed", { resumable: true, integrated: true });
    applyDetect(
      { id: plain, path: "/usr/local/bin/unpressed", caps: { resumable: true, titles: false, acp: false, integrated: true }, fromLoginShell: true },
      true,
    );
    const row = create(PROJECT, "plain-1", plain, null, null, null, null, undefined, "terminal");
    startedTerminal(row.key, "pty-9", "plain-1");
    const reopening = reopenOtherWay(row.key);
    await settled();
    expect(pty.written).toEqual([]);
    expect(pty.killed).toEqual(["pty-9"]);
    endedTerminal({ id: "pty-9", code: 0, clean: true });
    expect(await reopening).toBe(true);
  });

  it("is given up, leaving the row as it was, when the run does not stop in time", async () => {
    vi.useFakeTimers();
    try {
      const row = terminalRow("conversation-1");
      const reopening = reopenOtherWay(row.key);
      await vi.advanceTimersByTimeAsync(25_000);
      expect(await reopening).toBe(false);
      // Pressed, then hung up on, and still there.
      expect(pty.written.length).toBeGreaterThan(0);
      expect(pty.killed).toEqual(["pty-7"]);
      expect(byKey(row.key)).toMatchObject({ kind: "terminal", status: "running", ptyId: "pty-7" });
      expect(reopeningRow(row.key)).toBe(false);
      expect(otherWayFor(byKey(row.key)!)).toBe("integrated");
      // An end that comes later is an end like any other.
      endedTerminal({ id: "pty-7", code: 0, clean: true });
      expect(byKey(row.key)).toMatchObject({ kind: "terminal", status: "exited" });
    } finally {
      vi.useRealTimers();
    }
  });

  it("keeps the shells beside the session and the sessions it started", async () => {
    const row = terminalRow("conversation-1");
    const shell = createShell({ project: PROJECT, session: row.key });
    const kid = create(PROJECT, null, "claude-code", null, null, null, null, undefined, "terminal");
    conductor.startedBy[kid.key] = row.token;
    const reopening = reopenOtherWay(row.key);
    await settled();
    endedTerminal({ id: "pty-7", code: 0, clean: true });
    await reopening;
    expect(forOwner({ project: PROJECT, session: row.key }).map((one) => one.key)).toEqual([shell.key]);
    expect(startedFor(kid.key)).toBe(byKey(row.key)!.token);
    expect(byToken(byKey(row.key)!.token)?.key).toBe(row.key);
    expect(byKey(kid.key)).not.toBeNull();
  });

  it("reopens a session another started, which stays its starter's", async () => {
    const starter = terminalRow("conversation-0");
    const { session, key } = await started({ prompt: "Fix the flaky test" });
    conductor.startedBy[key] = starter.token;
    const token = session.token;
    expect(await reopenOtherWay(key)).toBe(true);
    expect(byKey(key)).toMatchObject({ kind: "terminal", status: "starting", token });
    expect(startedFor(key)).toBe(starter.token);
    // The prompt it was started with is not given again.
    await launchTerminal(key, 80, 24, () => {});
    expect(pty.spawned.at(-1)).toMatchObject({ session: session.id });
    expect((pty.spawned.at(-1) as { prompt?: string }).prompt).toBeUndefined();
  });
});

describe("a new conversation put under a workflow", () => {
  // Both agents are here and can run as conversations, so a workflow's
  // orchestrator can be either.
  beforeEach(() => {
    for (const id of ["claude-code", "codex"])
      applyDetect(
        { id, path: `/usr/local/bin/${id}`, caps: { resumable: true, titles: true, acp: false, integrated: true }, fromLoginShell: true },
        true,
      );
    adoptWorkflows({ list: [defaultWorkflow()], default: null, overrides: {} });
  });
  afterEach(() => {
    resetHarnesses();
    localStorage.removeItem("chord.workflows");
    localStorage.removeItem("chord.tokens");
  });

  const starts = () => fake.calls.filter((call) => call.method === "start");

  /** Holds every start the core is asked for until the test lets it go. */
  function holdStarts() {
    const core = (window as unknown as { __CHORD_CORE__: { integratedStart: (options: never) => unknown } })
      .__CHORD_CORE__;
    const plain = core.integratedStart;
    const waiting: (() => void)[] = [];
    core.integratedStart = (options: never) =>
      new Promise((resolve, reject) =>
        waiting.push(() => {
          try {
            resolve(plain(options));
          } catch (error) {
            reject(error);
          }
        }),
      );
    return {
      waiting: () => waiting.length,
      next: async () => {
        await vi.waitFor(() => expect(waiting.length).toBeGreaterThan(0));
        waiting.shift()!();
        await settled();
      },
    };
  }

  it("starts it again as the workflow's orchestrator, on the same row and token, told what a session started under it is", async () => {
    const { session, key, handle } = await started();
    const token = session.token;
    const first = session.id!;
    expect(unspoken(session)).toBe(true);

    follow(key, "Build and review");
    // The run it leaves is stopped at once, so nothing can reach it.
    expect(handleOf(key)).toBeNull();
    expect(fake.calls.some((call) => call.method === "stop" && call.id === handle)).toBe(true);
    await vi.waitFor(() => expect(handleOf(key)).toBe("int-2"));

    const row = byKey(key)!;
    expect(sessions.all).toHaveLength(1);
    expect(row.token).toBe(token);
    expect(row.status).toBe("running");
    expect(row.workflow?.name).toBe("Build and review");
    expect(row.model).toBe("fable");
    expect(starts().at(-1)).toMatchObject({
      options: {
        agent: "claude-code",
        model: "fable",
        token,
        instructions: orchestratorPrompt(defaultWorkflow()),
        startOnly: true,
      },
    });
    expect((starts().at(-1)!.options as { session?: string }).session).toBeUndefined();
    // A new conversation, kept under its own id alone.
    expect(row.id).toBe("integrated-session-2");
    expect(sessions.tokens[first]).toBeUndefined();
    expect(sessions.workflows[first]).toBeUndefined();
    expect(sessions.workflows[row.id!].workflow).toMatchObject({ name: "Build and review" });
    // Nothing the run it left said stands; the ended run is not the row's.
    expect(row.status).toBe("running");
    expect(conversationOf(key).sessionId).toBe("integrated-session-2");
  });

  it("is told what a new session under the workflow is told", async () => {
    const plain = create(PROJECT, null, undefined, null, null, null, null, defaultWorkflow(), "integrated");
    await launch(plain.key);
    const direct = starts().at(-1)!.options;
    const { key } = await started();
    follow(key, "Build and review");
    await vi.waitFor(() => expect(starts()).toHaveLength(3));
    const picked = starts().at(-1)!.options;
    const without = ({ token: _token, ...rest }: Record<string, unknown>) => rest;
    expect(without(picked as never)).toEqual(without(direct as never));
  });

  it("goes back to the agent alone, on its own default model", async () => {
    const { key } = await started();
    follow(key, "Build and review");
    await vi.waitFor(() => expect(handleOf(key)).toBe("int-2"));
    follow(key, null);
    await vi.waitFor(() => expect(handleOf(key)).toBe("int-3"));
    const { options } = starts().at(-1) as Extract<(typeof fake.calls)[number], { method: "start" }>;
    expect(options.instructions).toBeUndefined();
    expect(options.startOnly).toBeUndefined();
    expect(options.model).toBeUndefined();
    expect(byKey(key)!.workflow).toBeNull();
    expect(byKey(key)!.model).toBeNull();
  });

  it("does nothing for the workflow it follows already", async () => {
    const { key } = await started();
    follow(key, null);
    await settled();
    expect(starts()).toHaveLength(1);
    expect(handleOf(key)).toBe("int-1");
  });

  it("is never started again once a message was sent", async () => {
    const { key, handle } = await started();
    send(key, "Fix the scan");
    expect(unspoken(byKey(key)!)).toBe(false);
    follow(key, "Build and review");
    await settled();
    expect(byKey(key)!.workflow).toBeNull();
    expect(starts()).toHaveLength(1);
    expect(handleOf(key)).toBe(handle);
  });

  it("is not offered for a resumed session, or one another session started", async () => {
    const resumed = await started({ resumedFrom: "past-1" });
    expect(unspoken(resumed.session)).toBe(false);
    const prompted = await started({ prompt: "Fix the scan" });
    expect(unspoken(prompted.session)).toBe(false);
  });

  it("waits for a start on its way, then starts it again once, under the last pick", async () => {
    const gate = holdStarts();
    const row = create(PROJECT, null, "claude-code", null, null, null, null, undefined, "integrated");
    const launching = launch(row.key);
    await vi.waitFor(() => expect(gate.waiting()).toBe(1));
    follow(row.key, "Build and review");
    follow(row.key, null);
    follow(row.key, "Build and review");
    // The start on its way was asked for before the pick.
    await gate.next();
    await launching;
    expect(starts()).toHaveLength(1);
    expect(starts()[0].options).not.toHaveProperty("instructions");
    // Once it is up it is started again, under what was picked last.
    await gate.next();
    await vi.waitFor(() => expect(handleOf(row.key)).toBe("int-2"));
    expect(starts()).toHaveLength(2);
    expect(starts()[1].options).toMatchObject({ instructions: orchestratorPrompt(defaultWorkflow()) });
    expect(fake.calls.filter((call) => call.method === "stop")).toEqual([{ method: "stop", id: "int-1" }]);
  });

  it("counts as ready while it starts again, and makes a change of mode asked for meanwhile on the new run", async () => {
    const gate = holdStarts();
    const row = create(PROJECT, null, "claude-code", null, null, null, null, undefined, "integrated");
    const launching = launch(row.key);
    await gate.next();
    await launching;
    follow(row.key, "Build and review");
    const link = linkFor(row.key);
    expect(link.restarting).toBe(true);
    expect(handleOf(row.key)).toBeNull();
    // Nothing reaches the run being left, or the one not up yet: a message
    // sent meanwhile waits for the new run, and goes once the change of
    // mode asked meanwhile is made on it.
    const early = send(row.key, "too soon");
    expect(early).not.toBeNull();
    expect(fake.calls.filter((call) => call.method === "send")).toEqual([]);
    await configure(row.key, { mode: "plan" });
    await gate.next();
    await vi.waitFor(() => expect(link.restarting).toBe(false));
    await vi.waitFor(() => expect(conversationOf(row.key).settings.mode).toBe("plan"));
    expect(
      fake.calls.filter((call) => call.method === "configure" || call.method === "send").map((call) => call.method),
    ).toEqual(["configure", "send"]);
    expect(fake.calls.filter((call) => call.method === "configure")).toEqual([
      { method: "configure", id: "int-2", settings: { mode: "plan" } },
    ]);
    expect(fake.calls.find((call) => call.method === "send")).toMatchObject({ id: "int-2", text: "too soon" });
  });

  it("keeps the mode chosen with the same agent, and starts another agent as its own settings say", async () => {
    const codexFlow = { ...defaultWorkflow(), name: "Codex directs", orchestrator: { agent: "codex" as const, model: "default" } };
    adoptWorkflows({ list: [defaultWorkflow(), codexFlow], default: null, overrides: {} });
    const { key } = await started();
    await configure(key, { mode: "plan" });
    follow(key, "Build and review");
    await vi.waitFor(() => expect(handleOf(key)).toBe("int-2"));
    expect(starts().at(-1)).toMatchObject({ options: { mode: "plan" } });
    follow(key, "Codex directs");
    await vi.waitFor(() => expect(handleOf(key)).toBe("int-3"));
    expect(starts().at(-1)).toMatchObject({ options: { agent: "codex", startOnly: true } });
    expect(starts().at(-1)!.options.mode).toBeUndefined();
    expect(byKey(key)!.agent).toBe("codex");
    expect(byKey(key)!.model).toBeNull();
    expect(conversationOf(key).ready?.models.map((model) => model.value)).toEqual(["gpt-5-codex"]);
    // What Codex listed names its models everywhere they are shown.
    expect(catalogName("codex", "gpt-5-codex", byKey(key)!.account)).toBe("GPT-5-Codex");
  });

  /** Holds every change of the settings the core is asked for until the
      test answers it, with what the core would answer or what it is told
      to answer. */
  function holdConfigures() {
    const core = (window as unknown as { __CHORD_CORE__: { integratedConfigure: (id: string, change: never) => unknown } })
      .__CHORD_CORE__;
    const plain = core.integratedConfigure;
    const waiting: ((answer?: unknown) => void)[] = [];
    core.integratedConfigure = (id: string, change: never) =>
      new Promise((resolve, reject) =>
        waiting.push((answer) => {
          if (answer !== undefined) return resolve(answer);
          try {
            resolve(plain(id, change));
          } catch (error) {
            reject(error);
          }
        }),
      );
    return {
      answer: async (answer?: unknown) => {
        await vi.waitFor(() => expect(waiting.length).toBeGreaterThan(0));
        waiting.shift()!(answer);
        await settled();
      },
      plain: () => (core.integratedConfigure = plain),
    };
  }

  it("starts the new run in a mode asked of the run it leaves and not answered yet, and takes nothing that run answers later", async () => {
    const { key } = await started();
    await configure(key, { mode: "acceptEdits" });
    const held = holdConfigures();
    void configure(key, { mode: "default" });
    follow(key, "Build and review");
    await vi.waitFor(() => expect(handleOf(key)).toBe("int-2"));
    expect(starts().at(-1)).toMatchObject({ options: { mode: "default" } });
    expect(conversationOf(key).settings.mode).toBe("default");
    // The run left behind answers late, by its old mode or by having gone:
    // neither reaches the composer.
    await held.answer({ model: "claude-sonnet-5-5", mode: "acceptEdits", effort: null });
    expect(conversationOf(key).settings.mode).toBe("default");
    void configure(key, { mode: "plan" });
    follow(key, null);
    await vi.waitFor(() => expect(handleOf(key)).toBe("int-3"));
    expect(starts().at(-1)).toMatchObject({ options: { mode: "plan" } });
    await held.answer();
    expect(linkFor(key).configureError).toBeNull();
    expect(conversationOf(key).settings.mode).toBe("plan");
  });

  it("keeps what is asked while it starts again for the run after, when another pick starts it again at once", async () => {
    const gate = holdStarts();
    const row = create(PROJECT, null, "claude-code", null, null, null, null, undefined, "integrated");
    const launching = launch(row.key);
    await gate.next();
    await launching;
    follow(row.key, "Build and review");
    await configure(row.key, { effort: "high" });
    await configure(row.key, { mode: "plan" });
    follow(row.key, null);
    // The run for the first pick comes up and is left at once for the
    // second: nothing asked meanwhile goes to it.
    await gate.next();
    await vi.waitFor(() => expect(fake.calls.some((call) => call.method === "stop" && call.id === "int-2")).toBe(true));
    await gate.next();
    await vi.waitFor(() => expect(linkFor(row.key).restarting).toBe(false));
    expect(starts().at(-1)).toMatchObject({ options: { mode: "plan" } });
    expect(handleOf(row.key)).toBe("int-3");
    expect(fake.calls.filter((call) => call.method === "configure")).toEqual([
      { method: "configure", id: "int-3", settings: { effort: "high" } },
    ]);
  });

  it("goes back to the agent it was started on under no workflow", async () => {
    const codexFlow = { ...defaultWorkflow(), name: "Codex directs", orchestrator: { agent: "codex" as const, model: "default" } };
    adoptWorkflows({ list: [codexFlow], default: null, overrides: {} });
    const { key } = await started();
    follow(key, "Codex directs");
    await vi.waitFor(() => expect(handleOf(key)).toBe("int-2"));
    expect(byKey(key)!.agent).toBe("codex");
    follow(key, null);
    await vi.waitFor(() => expect(handleOf(key)).toBe("int-3"));
    expect(byKey(key)!.agent).toBe("claude-code");
    expect(starts().at(-1)).toMatchObject({ options: { agent: "claude-code" } });
    expect(starts().at(-1)!.options.mode).toBeUndefined();
    expect(conversationOf(key).ready?.models.map((model) => model.value)).toContain("sonnet");
  });

  it("refuses a workflow whose orchestrator's agent is not here", async () => {
    resetHarnesses();
    applyDetect(
      { id: "claude-code", path: "/usr/local/bin/claude", caps: { resumable: true, titles: true, acp: false, integrated: true }, fromLoginShell: true },
      true,
    );
    const codexFlow = { ...defaultWorkflow(), name: "Codex directs", orchestrator: { agent: "codex" as const, model: "default" } };
    adoptWorkflows({ list: [codexFlow], default: null, overrides: {} });
    const { key } = await started();
    follow(key, "Codex directs");
    await settled();
    expect(byKey(key)!.workflow).toBeNull();
    expect(starts()).toHaveLength(1);
  });

  it("fails on its row with the core's reason when the new run will not start", async () => {
    const { key } = await started();
    const core = (window as unknown as { __CHORD_CORE__: { integratedStart: () => unknown } }).__CHORD_CORE__;
    core.integratedStart = async () => {
      throw new Error("no tool server to give the orchestrator its start tool");
    };
    follow(key, "Build and review");
    await vi.waitFor(() => expect(byKey(key)!.status).toBe("failed"));
    expect(byKey(key)!.error).toBe("no tool server to give the orchestrator its start tool");
    expect(linkFor(key).restarting).toBe(false);
  });
});

describe("what a new session starts on from the user's last choices", () => {
  const lastStart = () =>
    (fake.calls.filter((call) => call.method === "start").at(-1) as {
      options: { model?: string; mode?: string; effort?: string };
    }).options;
  const configures = () => fake.calls.filter((call) => call.method === "configure");

  beforeEach(() => resetLastChosen());

  it("starts a new one on what was last chosen on the chips, and shows it before the agent says", async () => {
    const first = await started();
    const conversation = conversationOf(first.key);
    choose(first.key, conversation, "model", "sonnet");
    choose(first.key, conversation, "effort", "high");
    choose(first.key, conversation, "mode", "acceptEdits");
    await vi.waitFor(() => expect(chosenFor("claude-code")).toEqual({ model: "sonnet", effort: "high", mode: "acceptEdits" }));
    fake.holdReady = true;
    const next = create(PROJECT, null, "claude-code", null, null, null, null, undefined, "integrated");
    expect(next.model).toBe("sonnet");
    // The chips have it from the first frame.
    expect(conversationOf(next.key).settings).toEqual({ model: "sonnet", mode: "acceptEdits", effort: "high" });
    void launch(next.key);
    await vi.waitFor(() => expect(lastStart()).toMatchObject({ model: "sonnet", mode: "acceptEdits", effort: "high" }));
    fake.holdReady = false;
  });

  it("keeps no default the agent started on, nor a mode a run fell back to, and none of Plan", async () => {
    stopListening();
    await install({ ownMode: "default" });
    const first = await started();
    expect(anyChosen("claude-code")).toBe(false);
    const conversation = conversationOf(first.key);
    choose(first.key, conversation, "mode", "auto");
    await vi.waitFor(() => expect(chosenFor("claude-code").mode).toBe("auto"));
    choose(first.key, conversation, "mode", "plan");
    await settled();
    expect(chosenFor("claude-code").mode).toBe("auto");
    // Where auto is not taken, the next runs in the nearest below, says so,
    // and what is kept stays.
    const next = await started();
    expect(lastStart().mode).toBe("auto");
    await vi.waitFor(() => expect(conversationOf(next.key).settings.mode).toBe("acceptEdits"));
    expect(configures().at(-1)).toMatchObject({ settings: { mode: "acceptEdits" } });
    await vi.waitFor(() =>
      expect(conversationOf(next.key).entries.at(-1)).toMatchObject({
        kind: "note",
        text: "Auto mode, last chosen, is not available here, so it runs in Accept edits mode, the nearest below that it can take.",
      }),
    );
    expect(chosenFor("claude-code").mode).toBe("auto");
  });

  it("starts on the agent's default where the model last chosen is not offered, keeping the choice", async () => {
    adoptLastChosen({ "claude-code": { model: "opus" } });
    const next = await started();
    expect(lastStart().model).toBe("opus");
    await vi.waitFor(() => expect(configures().at(-1)).toMatchObject({ settings: { model: "default" } }));
    await vi.waitFor(() =>
      expect(conversationOf(next.key).entries.at(-1)).toMatchObject({
        kind: "note",
        text: "Opus is not offered here, so the session runs on Default.",
      }),
    );
    expect(chosenFor("claude-code").model).toBe("opus");
    // The account was heard, so its next session starts on the default.
    const after = create(PROJECT, null, "claude-code", null, null, null, null, undefined, "integrated");
    expect(after.model).toBeNull();
  });

  it("starts nothing in a stored Plan, bypassing permissions or full access, integrated or in a terminal", async () => {
    // Written to the store past every check, as a later version or a hand
    // might write the file.
    for (const [agent, mode] of [
      ["claude-code", "bypassPermissions"],
      ["claude-code", "plan"],
      ["codex", "full-access"],
    ] as const) {
      lastChosen.byAgent = { [agent]: { mode } };
      const row = create(PROJECT, null, agent, null, null, null, null, undefined, "integrated");
      expect(conversationOf(row.key).settings.mode).toBeNull();
      await launch(row.key);
      expect(lastStart().mode).toBeUndefined();
      const term = create(PROJECT, null, agent, null, null, null, null, undefined, "terminal");
      await launchTerminal(term.key, 80, 24, () => {});
      expect(pty.spawned.at(-1)!.mode).toBeUndefined();
    }
  });

  it("keeps no model pick the agent did not switch to", async () => {
    const first = await started();
    const seam = (window as unknown as { __CHORD_CORE__: Record<string, unknown> }).__CHORD_CORE__;
    const configureNow = seam.integratedConfigure;
    // The agent answers, still on the model it ran on.
    seam.integratedConfigure = async () => conversationOf(first.key).settings;
    choose(first.key, conversationOf(first.key), "model", "haiku");
    await settled();
    await settled();
    expect(chosenFor("claude-code").model).toBeUndefined();
    seam.integratedConfigure = configureNow;
    choose(first.key, conversationOf(first.key), "model", "haiku");
    await vi.waitFor(() => expect(chosenFor("claude-code").model).toBe("haiku"));
  });

  it("gives nothing kept to a session another started, a resumed one, or a workflow's model", async () => {
    adoptLastChosen({ "claude-code": { model: "sonnet", effort: "low", mode: "acceptEdits" } });
    const given = create(PROJECT, null, "claude-code", null, "Fix it", "haiku", null, undefined, "integrated");
    given.modeGiven = "default";
    await launch(given.key);
    expect(lastStart()).toMatchObject({ model: "haiku", mode: "default" });
    expect(lastStart().effort).toBeUndefined();
    await started({ resumedFrom: "old-1" });
    expect(lastStart().model).toBeUndefined();
    expect(lastStart().mode).toBeUndefined();
    expect(lastStart().effort).toBeUndefined();
    // A pick on a chip of a session another started is still the user's.
    choose(given.key, conversationOf(given.key), "mode", "dontAsk");
    await vi.waitFor(() => expect(chosenFor("claude-code").mode).toBe("dontAsk"));
  });

  it("launches a terminal on the kept model and mode, and keeps a mode its hooks say it switched to", async () => {
    adoptLastChosen({ "claude-code": { model: "sonnet", effort: "high", mode: "acceptEdits" } });
    const row = create(PROJECT, null, "claude-code", null, null, null, null, undefined, "terminal");
    await launchTerminal(row.key, 80, 24, () => {});
    expect(pty.spawned.at(-1)).toMatchObject({ model: "sonnet", mode: "acceptEdits" });
    startedTerminal(row.key, "pty-1", "conversation-t");
    // The mode it says it began in is not a choice. A switch after it is
    // kept only where it narrows what is kept, since any process can
    // write what the hooks report.
    exact("conversation-t", "prompt", null, false, { mode: "auto" });
    expect(chosenFor("claude-code").mode).toBe("acceptEdits");
    exact("conversation-t", "stop", null, false, { mode: "default" });
    expect(chosenFor("claude-code").mode).toBe("default");
    exact("conversation-t", "prompt", null, false, { mode: "auto" });
    exact("conversation-t", "stop", null, false, { mode: "plan" });
    expect(chosenFor("claude-code").mode).toBe("default");
    // One resumed goes on as its conversation did.
    const back = create(PROJECT, "old-2", "claude-code", null, null, null, null, undefined, "terminal");
    await launchTerminal(back.key, 80, 24, () => {});
    expect(pty.spawned.at(-1)).toMatchObject({ session: "old-2" });
    expect((pty.spawned.at(-1) as { model?: string }).model).toBeUndefined();
    expect(pty.spawned.at(-1)!.mode).toBeUndefined();
  });
});

describe("the agent a session works as", () => {
  const reviewer = {
    key: "own:reviewer",
    kind: "own" as const,
    title: "Reviewer",
    firstLine: "Reads the diff",
    text: "Read the diff.",
    model: { harness: "claude-code" as const, model: "sonnet" },
    effort: "high",
    readsOnly: true,
  };

  it("runs the session on the agent's model and effort, reading only, and puts its note ahead of the next message once", async () => {
    const { session } = await started();
    workAs(session.key, reviewer);
    await settled();
    expect(fake.calls.filter((call) => call.method === "configure").at(-1)).toMatchObject({
      settings: { model: "sonnet", effort: "high", readsOnly: true },
    });
    expect(conversationOf(session.key).readsOnly).toBe(true);
    send(session.key, "Look at the cache change");
    send(session.key, "And the tests");
    await settled();
    const sent = fake.calls.filter((call) => call.method === "send") as { text: string }[];
    expect(sent[0].text).toMatch(/^From Chord, not the user: from this message on, work as the agent "Reviewer"/);
    expect(sent[0].text.endsWith("Look at the cache change")).toBe(true);
    expect(sent.slice(1).every((call) => !call.text.includes("work as the agent"))).toBe(true);
  });

  it("sends a slash command alone and keeps the agent's note for the next message", async () => {
    const { session } = await started();
    workAs(session.key, reviewer);
    await settled();
    send(session.key, "/context");
    send(session.key, "Look at the cache change");
    await settled();
    const sent = fake.calls.filter((call) => call.method === "send") as { text: string }[];
    expect(sent[0].text).toBe("/context");
    expect(sent[1].text).toMatch(/^From Chord, not the user: from this message on, work as the agent "Reviewer"/);
    expect(sent[1].text.endsWith("Look at the cache change")).toBe(true);
  });

  it("takes back what a pick set while agents are switched off, and sets it again once they are on", async () => {
    const { session } = await started();
    const before = conversationOf(session.key).settings;
    workAs(session.key, reviewer);
    await settled();
    try {
      setAgentsOn(false);
      await settled();
      const back = fake.calls.filter((call) => call.method === "configure").at(-1) as { settings: Record<string, unknown> };
      expect(back.settings.readsOnly).toBe(false);
      if (before.model !== null) expect(back.settings.model).toBe(before.model);
      if (before.effort !== null) expect(back.settings.effort).toBe(before.effort);
      expect(conversationOf(session.key).readsOnly).toBe(false);
      setAgentsOn(true);
      await settled();
      expect(fake.calls.filter((call) => call.method === "configure").at(-1)).toMatchObject({
        settings: { model: "sonnet", effort: "high", readsOnly: true },
      });
      expect(conversationOf(session.key).readsOnly).toBe(true);
      send(session.key, "Look at the cache change");
      await settled();
      const sent = fake.calls.filter((call) => call.method === "send") as { text: string }[];
      expect(sent[0].text).toMatch(/work as the agent "Reviewer"/);
    } finally {
      setAgentsOn(true);
    }
  });

  it("starts a row not yet begun on the agent's model and effort, and takes them back once agents are switched off", async () => {
    resetLastChosen();
    const session = create(PROJECT, null, "claude-code", null, null, null, null, undefined, "integrated");
    expect(session.model).toBeNull();
    keepLastAgent("composer", null);
    workAs(session.key, { ...reviewer, effort: "low" }, null);
    expect(lastAgent("composer")).toBeNull();
    expect(session.model).toBe("sonnet");
    await launch(session.key);
    await settled();
    expect(fake.calls.filter((call) => call.method === "start").at(-1)).toMatchObject({
      options: { model: "sonnet", effort: "low", readsOnly: true },
    });
    try {
      setAgentsOn(false);
      await settled();
      const back = fake.calls.filter((call) => call.method === "configure").at(-1) as { settings: Record<string, unknown> };
      expect(back.settings.readsOnly).toBe(false);
      expect(back.settings.model).toBe("default");
      expect(conversationOf(session.key).readsOnly).toBe(false);
      setAgentsOn(true);
      await settled();
      expect(fake.calls.filter((call) => call.method === "configure").at(-1)).toMatchObject({
        settings: { model: "sonnet", effort: "low", readsOnly: true },
      });
    } finally {
      setAgentsOn(true);
    }
  });

  it("starts a row on the effort and model chosen before its first run is asked for", async () => {
    resetLastChosen();
    const session = create(PROJECT, null, "claude-code", null, null, null, null, undefined, "integrated");
    linkFor(session.key);
    await configure(session.key, { effort: "high" });
    await configure(session.key, { model: "haiku" });
    expect(session.model).toBe("haiku");
    expect(conversationOf(session.key).settings).toMatchObject({ model: "haiku", effort: "high" });
    await launch(session.key);
    await settled();
    expect(fake.calls.filter((call) => call.method === "start").at(-1)).toMatchObject({
      options: { model: "haiku", effort: "high" },
    });
  });

  it("starts a row on the effort chosen over the one the agent it works as sets", async () => {
    resetLastChosen();
    const session = create(PROJECT, null, "claude-code", null, null, null, null, undefined, "integrated");
    workAs(session.key, { ...reviewer, effort: "low" }, null);
    await configure(session.key, { effort: "high" });
    await launch(session.key);
    await settled();
    expect(fake.calls.filter((call) => call.method === "start").at(-1)).toMatchObject({
      options: { model: "sonnet", effort: "high", readsOnly: true },
    });
  });

  it("lets a Codex profile row keep its profile's model and effort whatever is chosen before its run", async () => {
    resetLastChosen();
    const session = create(PROJECT, null, "codex", null, null, null, null, undefined, "integrated");
    session.profile = "fast";
    forgetAgentRow(session.key);
    linkFor(session.key);
    await configure(session.key, { effort: "high" });
    await configure(session.key, { model: "gpt-5.1-codex" });
    await launch(session.key);
    await settled();
    const begun = fake.calls.filter((call) => call.method === "start").at(-1) as unknown as {
      options: Record<string, unknown>;
    };
    expect(begun.options.model).toBeUndefined();
    expect(begun.options.effort).toBeUndefined();
  });

  it("applies an effort chosen while the first run is starting once it is up", async () => {
    resetLastChosen();
    const session = create(PROJECT, null, "claude-code", null, null, null, null, undefined, "integrated");
    const starting = launch(session.key);
    await configure(session.key, { effort: "high" });
    await starting;
    await settled();
    expect(fake.calls.filter((call) => call.method === "configure").at(-1)).toMatchObject({
      settings: { effort: "high" },
    });
  });

  it("starts a row saying whether its agent reads only, and leaving it to the core for a row with none", async () => {
    resetLastChosen();
    const begun = () =>
      (fake.calls.filter((call) => call.method === "start").at(-1) as unknown as { options: { readsOnly?: boolean } })
        .options;
    const writer = create(PROJECT, null, "claude-code", null, null, null, null, undefined, "integrated");
    workAs(writer.key, { ...reviewer, readsOnly: false }, null);
    await launch(writer.key);
    await settled();
    expect(begun().readsOnly).toBe(false);
    await started();
    expect(begun()).not.toHaveProperty("readsOnly", expect.anything());
  });

  it("starts a row as no agent where agents are switched off before its first run is asked for", async () => {
    resetLastChosen();
    const session = create(PROJECT, null, "claude-code", null, null, null, null, undefined, "integrated");
    workAs(session.key, { ...reviewer, effort: "low" }, null);
    try {
      setAgentsOn(false);
      expect(session.model).toBeNull();
      await launch(session.key);
      await settled();
      const begun = fake.calls.filter((call) => call.method === "start").at(-1) as unknown as {
        options: Record<string, unknown>;
      };
      expect(begun.options.model).toBeUndefined();
      expect(begun.options.effort).not.toBe("low");
      expect(begun.options.readsOnly).toBeUndefined();
    } finally {
      setAgentsOn(true);
    }
  });

  it("starts as an agent on the model and mode last chosen, at the agent's effort and not the one last chosen", async () => {
    type Begun = { options: { model?: string; mode?: string; effort?: string; readsOnly?: boolean } };
    const begun = () => (fake.calls.filter((call) => call.method === "start").at(-1) as unknown as Begun).options;
    const modelless = { ...reviewer, model: null, effort: "low" };
    try {
      adoptLastChosen({ "claude-code": { model: "haiku", effort: "high", mode: "acceptEdits" } });
      const session = create(PROJECT, null, "claude-code", null, null, null, null, undefined, "integrated");
      workAs(session.key, modelless, null);
      expect(session.model).toBe("haiku");
      expect(conversationOf(session.key).settings).toEqual({ model: "haiku", mode: "acceptEdits", effort: "low" });
      await launch(session.key);
      await settled();
      expect(begun()).toMatchObject({ model: "haiku", mode: "acceptEdits", effort: "low", readsOnly: true });
    } finally {
      resetLastChosen();
    }
  });

  it("gives a Codex session under a profile neither the agent's model nor its effort, and still has it read only", async () => {
    resetLastChosen();
    const session = create(PROJECT, null, "codex", null, null, null, null, undefined, "integrated");
    session.profile = "fast";
    session.model = null;
    workAs(session.key, { ...reviewer, model: { harness: "codex", model: "gpt-5-codex" }, effort: "low" }, null);
    expect(session.model).toBeNull();
    expect(conversationOf(session.key).settings).toMatchObject({ model: null, effort: null });
    await launch(session.key);
    await settled();
    const begun = fake.calls.filter((call) => call.method === "start").at(-1) as unknown as {
      options: Record<string, unknown>;
    };
    expect(begun.options).toMatchObject({ agent: "codex", profile: "fast", readsOnly: true });
    expect(begun.options.model).toBeUndefined();
    expect(begun.options.effort).toBeUndefined();
  });

  it("lets a pick go with a message sent while agents are switched off", async () => {
    const { session } = await started();
    workAs(session.key, reviewer);
    await settled();
    try {
      setAgentsOn(false);
      await settled();
      send(session.key, "Look at the cache change");
      await settled();
      const asked = fake.calls.filter((call) => call.method === "configure").length;
      setAgentsOn(true);
      await settled();
      send(session.key, "And the tests");
      await settled();
      const sent = fake.calls.filter((call) => call.method === "send") as { text: string }[];
      expect(sent.every((call) => !call.text.includes("work as the agent"))).toBe(true);
      expect(fake.calls.filter((call) => call.method === "configure")).toHaveLength(asked);
      expect(conversationOf(session.key).readsOnly).toBe(false);
    } finally {
      setAgentsOn(true);
    }
  });

  it("lowers the agent's effort to the nearest its model takes", async () => {
    const { session } = await started();
    workAs(session.key, { ...reviewer, effort: "max" });
    await settled();
    expect(fake.calls.filter((call) => call.method === "configure").at(-1)).toMatchObject({
      settings: { model: "sonnet", effort: "high", readsOnly: true },
    });
  });

  it("leaves the model and effort of another harness's agent alone", async () => {
    const codex = create(PROJECT, null, "codex", null, null, null, null, undefined, "integrated");
    await launch(codex.key);
    workAs(codex.key, { ...reviewer, readsOnly: false });
    await settled();
    const asked = fake.calls.filter((call) => call.method === "configure").at(-1) as { settings: object };
    expect(asked.settings).toEqual({ readsOnly: false });
  });
});

describe("when a session was last active", () => {
  const DAY = 24 * 60 * 60 * 1000;

  it("is not moved by bringing the session back and its run coming up", async () => {
    const before = Date.now() - 3 * DAY;
    sessions.history[PROJECT] = [
      { id: "old", title: null, modified: Math.floor(before / 1000), size: 1, cwd: null, agent: "claude-code", account: null },
    ];
    const row = reopened(PROJECT, "old", "claude-code", null, null, null, "integrated");
    expect(lastActive(row)).toBe(Math.floor(before / 1000) * 1000);
    wake(row.key);
    await launch(row.key);
    expect(byKey(row.key)!.status).toBe("running");
    expect(lastActive(byKey(row.key)!)).toBe(Math.floor(before / 1000) * 1000);
  });

  it("moves when the user writes to it and when its agent works a turn", async () => {
    const before = Date.now() - 3 * DAY;
    sessions.history[PROJECT] = [
      { id: "old", title: null, modified: Math.floor(before / 1000), size: 1, cwd: null, agent: "claude-code", account: null },
    ];
    const row = reopened(PROJECT, "old", "claude-code", null, null, null, "integrated");
    wake(row.key);
    await launch(row.key);
    send(row.key, "Where are we?");
    expect(Date.now() - lastActive(byKey(row.key)!)).toBeLessThan(5000);

    byKey(row.key)!.activeAt = before;
    fake.emit(handleOf(row.key)!, { type: "state", state: "idle" });
    await settled();
    byKey(row.key)!.activeAt = before;
    fake.emit(handleOf(row.key)!, { type: "state", state: "working" });
    await settled();
    expect(Date.now() - lastActive(byKey(row.key)!)).toBeLessThan(5000);
  });
});

describe("a running Claude Code session whose figure to compact at changed", () => {
  const starts = () =>
    fake.calls.filter((call) => call.method === "start") as unknown as { options: Record<string, unknown>; id: string }[];
  const sends = () => fake.calls.filter((call) => call.method === "send") as { id: string; text: string }[];
  const stops = () => fake.calls.filter((call) => call.method === "stop");

  beforeEach(() => {
    resetCompactAt();
    resetConductor();
  });

  afterEach(() => {
    resetCompactAt();
    resetHarnesses();
  });

  /** A row of the user's own, its first turn over and its run at rest. */
  async function resting() {
    const row = await started();
    send(row.key, "first");
    fake.turn(row.handle, "done");
    await settled();
    return row;
  }

  it("sends to the run as it is while the figure is the one it was started on", async () => {
    compactAt.own = 400_000;
    const { key, handle } = await resting();
    expect(starts()[0].options.compactAt).toBe(400_000);
    send(key, "next");
    await settled();
    expect(starts()).toHaveLength(1);
    expect(sends().at(-1)).toMatchObject({ id: handle, text: "next" });
    expect(stops()).toHaveLength(0);
  });

  it("gives no figure to a harness that does not compact at one, nor starts it again when the figure changes", async () => {
    compactAt.own = 400_000;
    const session = create(PROJECT, null, "antigravity" as HarnessId, null, null, null, null, undefined, "integrated");
    await launch(session.key);
    const handle = handleOf(session.key)!;
    expect(starts()[0].options.compactAt).toBeUndefined();
    send(session.key, "first");
    fake.turn(handle, "done");
    await settled();
    compactAt.own = 300_000;
    send(session.key, "next");
    await settled();
    expect(starts()).toHaveLength(1);
    expect(sends().at(-1)).toMatchObject({ id: handle, text: "next" });
  });

  it("starts the run again as a resume with the new figure before the next message, which goes to the new run", async () => {
    const { key, handle, session } = await resting();
    expect(starts()[0].options.compactAt).toBeUndefined();
    compactAt.own = 400_000;
    send(key, "next");
    // The composer holds what the user sends until the new run is up.
    expect(linkFor(key).restarting).toBe(true);
    await vi.waitFor(() => expect(sends().at(-1)?.text).toBe("next"));
    expect(stops()).toMatchObject([{ id: handle }]);
    expect(starts()).toHaveLength(2);
    expect(starts()[1].options).toMatchObject({ session: session.id, compactAt: 400_000 });
    expect(sends().at(-1)!.id).toBe(handleOf(key));
    expect(handleOf(key)).not.toBe(handle);
    expect(linkFor(key).restarting).toBe(false);
    expect(byKey(key)!.status).toBe("running");
    const notes = conversationOf(key).entries.flatMap((entry) => (entry.kind === "note" ? [entry.text] : []));
    expect(notes).toContain(
      "Claude Code started again on this conversation to compact at 400,000 tokens, as the settings now say.",
    );
    // Once started on it, the figure is the run's: no further start.
    fake.turn(handleOf(key)!, "ok");
    await settled();
    send(key, "and again");
    await settled();
    expect(starts()).toHaveLength(2);
    // None chosen starts it again without the figure.
    fake.turn(handleOf(key)!, "ok");
    await settled();
    compactAt.own = "none";
    send(key, "last");
    await vi.waitFor(() => expect(starts()).toHaveLength(3));
    expect(starts()[2].options.compactAt).toBeUndefined();
  });

  it("never cuts a turn under way short, nor starts again a run nothing is sent to", async () => {
    const { key, handle } = await resting();
    compactAt.own = 400_000;
    await settled();
    expect(starts()).toHaveLength(1);
    fake.startTurn(handle);
    await settled();
    send(key, "while it works");
    await settled();
    expect(starts()).toHaveLength(1);
    expect(stops()).toHaveLength(0);
    expect(sends().at(-1)).toMatchObject({ id: handle, text: "while it works" });
  });

  it("leaves the run as it is where the user's own Claude Code figure wins", async () => {
    await install({ compactsAsSet: true });
    const { key, handle } = await resting();
    compactAt.own = 400_000;
    send(key, "next");
    await settled();
    expect(starts()).toHaveLength(1);
    expect(sends().at(-1)).toMatchObject({ id: handle, text: "next" });
  });

  it("takes the started sessions' figure for a session another started, and the user's own for theirs", async () => {
    const starter = create(PROJECT, "conversation-0", "claude-code", null, null, null, null, undefined, "terminal");
    startedTerminal(starter.key, "pty-7", "conversation-0");
    const row = create(PROJECT, null, "claude-code", null, null, null, null, undefined, "integrated");
    conductor.startedBy[row.key] = byKey(starter.key)!.token;
    await launch(row.key);
    const handle = handleOf(row.key)!;
    // It goes on from its notes at the figure, and Claude Code compacts
    // above it.
    expect(starts()[0].options.compactAt).toBe(400_000);
    send(row.key, "first", [], "Starter");
    fake.turn(handle, "done");
    await settled();
    // The user's own figure is not this session's.
    compactAt.own = 500_000;
    send(row.key, "next", [], "Starter");
    await settled();
    expect(starts()).toHaveLength(1);
    fake.turn(handle, "done");
    await settled();
    compactAt.started = 200_000;
    send(row.key, "after", [], "Starter");
    await vi.waitFor(() => expect(sends().at(-1)?.text).toContain("after"));
    expect(starts()[1].options).toMatchObject({ session: byKey(row.key)!.id, compactAt: 300_000 });
  });

  it("starts the run again on what a resume of it starts on", async () => {
    applyDetect(
      {
        id: "claude-code",
        path: "/usr/local/bin/claude-code",
        caps: { resumable: true, titles: true, acp: false, integrated: true },
        fromLoginShell: true,
      },
      true,
    );
    adoptAccounts({ list: { Work: { directories: { "claude-code": "~/.claude-work" } } }, everywhere: null, overrides: {} });
    const worktree = `${PROJECT}/.claude/worktrees/fix`;
    const made = create(PROJECT, null, "claude-code", worktree, null, "sonnet", "Work", defaultWorkflow(), "integrated");
    await launch(made.key);
    const handle = handleOf(made.key)!;
    await configure(made.key, { effort: "high", mode: "plan" });
    send(made.key, "first");
    fake.turn(handle, "done");
    await settled();
    compactAt.own = 400_000;
    send(made.key, "next");
    await vi.waitFor(() => expect(sends().at(-1)?.text).toBe("next"));
    const again = starts()[1].options;
    expect(again).toMatchObject({
      session: byKey(made.key)!.id,
      cwd: worktree,
      model: "sonnet",
      effort: "high",
      mode: "plan",
      configDir: "~/.claude-work",
      compactAt: 400_000,
    });
    expect(again.instructions).toBe(starts()[0].options.instructions);
    expect(again.instructions).toEqual(expect.any(String));
    // A resume of the run once it ended starts on the same, its token
    // made new as every resume's is.
    fake.end(handleOf(made.key)!, true);
    await resume(made.key);
    const resumed = starts()[2].options;
    const { token: _again, ...kept } = again;
    const { token: _resumed, ...same } = resumed;
    expect(same).toEqual(kept);
  });

  /** The core's seam, for a test to hold or fail what it answers. */
  const seam = () =>
    (window as unknown as { __CHORD_CORE__: Record<string, (...args: never[]) => unknown> }).__CHORD_CORE__;

  /** Says whether the run was started again, after a message sent once
      the figure changed. */
  async function relaunchedBy(key: string, words = "next") {
    compactAt.own = 400_000;
    send(key, words);
    await settled();
    await settled();
    return starts().length > 1;
  }

  it("sends what is sent while it starts again after the message that started it, in the order sent", async () => {
    const { key } = await resting();
    const sendNow = seam().integratedSend;
    const restartingAt: boolean[] = [];
    seam().integratedSend = ((...args: never[]) => {
      restartingAt.push(linkFor(key).restarting);
      return sendNow(...args);
    }) as never;
    compactAt.own = 400_000;
    send(key, "next");
    expect(linkFor(key).restarting).toBe(true);
    expect(takesMessage(key)).toBe(true);
    // Another session's line, and the user's, wait for the new run.
    expect(send(key, "from the starter", [], "Starter")).not.toBeNull();
    expect(send(key, "and mine")).not.toBeNull();
    await vi.waitFor(() => expect(linkFor(key).restarting).toBe(false));
    const after = sends().slice(1);
    expect(after.map((call) => call.text.split("\n\n").at(-1))).toEqual(["next", "from the starter", "and mine"]);
    expect(after.every((call) => call.id === handleOf(key))).toBe(true);
    // All went before the row took messages as before, so a message the
    // composer held for the new run goes after them.
    expect(restartingAt).toEqual([true, true, true]);
    expect(starts()).toHaveLength(2);
  });

  it("starts the new run in a mode asked of the old one and not answered, and makes an effort asked so on it", async () => {
    const { key } = await resting();
    const configureNow = seam().integratedConfigure;
    seam().integratedConfigure = (() => new Promise(() => {})) as never;
    void configure(key, { mode: "plan" });
    void configure(key, { effort: "low" });
    await settled();
    seam().integratedConfigure = configureNow;
    compactAt.own = 400_000;
    send(key, "next");
    await vi.waitFor(() => expect(sends().at(-1)?.text).toBe("next"));
    expect(starts()[1].options.mode).toBe("plan");
    expect(conversationOf(key).settings.mode).toBe("plan");
    const handle = handleOf(key)!;
    const made = fake.calls.filter((call) => call.method === "configure" || call.method === "send").slice(-2);
    expect(made).toMatchObject([
      { method: "configure", id: handle, settings: { effort: "low" } },
      { method: "send", id: handle, text: "next" },
    ]);
  });

  it("makes a change asked while it starts again on the new run before the message goes", async () => {
    const { key } = await resting();
    const startNow = seam().integratedStart;
    let release = () => {};
    seam().integratedStart = ((options: never) =>
      new Promise((resolve) => (release = () => resolve(startNow(options))))) as never;
    compactAt.own = 400_000;
    send(key, "next");
    await vi.waitFor(() => expect(starts()).toHaveLength(1));
    await settled();
    await configure(key, { effort: "low" });
    expect(linkFor(key).after).toEqual({ effort: "low" });
    release();
    await vi.waitFor(() => expect(sends().at(-1)?.text).toBe("next"));
    const handle = handleOf(key)!;
    const made = fake.calls.filter((call) => call.method === "configure" || call.method === "send").slice(-2);
    expect(made).toMatchObject([
      { method: "configure", id: handle, settings: { effort: "low" } },
      { method: "send", id: handle },
    ]);
    expect(linkFor(key).after).toBeNull();
  });

  it("starts the new run only once the old one has ended", async () => {
    const { key, handle } = await resting();
    const stopNow = seam().integratedStop;
    let end = () => {};
    seam().integratedStop = (async (id: string) => {
      fake.calls.push({ method: "stop", id } as never);
      end = () => fake.end(id, true);
    }) as never;
    compactAt.own = 400_000;
    send(key, "next");
    await settled();
    await settled();
    expect(stops()).toMatchObject([{ id: handle }]);
    expect(starts()).toHaveLength(1);
    end();
    await vi.waitFor(() => expect(sends().at(-1)?.text).toBe("next"));
    expect(starts()).toHaveLength(2);
    expect(byKey(key)!.status).toBe("running");
    seam().integratedStop = stopNow;
  });

  /** Holds the old run's stop: `end()` ends it, as the core would. */
  function heldStop() {
    const held = { end: () => {} };
    seam().integratedStop = (async (id: string) => {
      fake.calls.push({ method: "stop", id } as never);
      held.end = () => fake.end(id, true);
    }) as never;
    return held;
  }

  it("fails the start again where the old run does not end in time, and lets its late end go", async () => {
    const { key, handle } = await resting();
    const held = heldStop();
    vi.useFakeTimers();
    try {
      compactAt.own = 400_000;
      const mine = send(key, "next", [], null, [], { words: "next" })!;
      const theirs = send(key, "from the starter", [], "Starter")!;
      await vi.advanceTimersByTimeAsync(19_000);
      expect(linkFor(key).restarting).toBe(true);
      await vi.advanceTimersByTimeAsync(2_000);
      expect(starts()).toHaveLength(1);
      expect(handleOf(key)).toBeNull();
      expect(sends().filter((call) => call.id === handle)).toHaveLength(1);
      expect(linkFor(key).restarting).toBe(false);
      const why = "Claude Code did not stop in time to start again";
      const conversation = conversationOf(key);
      expect(conversation.messages[mine]).toBeUndefined();
      expect(linkFor(key).draft).toBe("next");
      expect(linkFor(key).nowError).toBe(`Not sent: ${why}`);
      expect(conversation.messages[theirs]).toMatchObject({ state: "failed", error: why });
      expect(byKey(key)).toMatchObject({ status: "failed", error: why });
      // The end the core still owes is one this window asked for.
      held.end();
      await vi.advanceTimersByTimeAsync(1_000);
      expect(byKey(key)).toMatchObject({ status: "failed", error: why });
      expect(conversation.messages[theirs]).toMatchObject({ state: "failed", error: why });
    } finally {
      vi.useRealTimers();
    }
  });

  it("sends a line sent while a carried change is made on the new run after the line that started it", async () => {
    const { key } = await resting();
    const configureNow = seam().integratedConfigure;
    seam().integratedConfigure = (() => new Promise(() => {})) as never;
    void configure(key, { effort: "low" });
    await settled();
    let release: (() => void) | null = null;
    seam().integratedConfigure = ((...args: never[]) =>
      new Promise((resolve) => (release = () => resolve(configureNow(...args))))) as never;
    compactAt.own = 400_000;
    send(key, "next");
    // The carried effort is being made on the new run.
    await vi.waitFor(() => expect(release).not.toBeNull());
    expect(handleOf(key)).not.toBeNull();
    expect(send(key, "from the starter", [], "Starter")).not.toBeNull();
    await settled();
    release!();
    await vi.waitFor(() => expect(linkFor(key).restarting).toBe(false));
    const after = sends().slice(1);
    expect(after.map((call) => call.text.split("\n\n").at(-1))).toEqual(["next", "from the starter"]);
  });

  it("is not reopened the other way while it starts again", async () => {
    applyDetect(
      {
        id: "claude-code",
        path: "/usr/local/bin/claude-code",
        caps: { resumable: true, titles: true, acp: false, integrated: true },
        fromLoginShell: true,
      },
      true,
    );
    const { key } = await resting();
    expect(otherWayFor(byKey(key)!)).toBe("terminal");
    const held = heldStop();
    compactAt.own = 400_000;
    send(key, "next");
    await settled();
    expect(linkFor(key).restarting).toBe(true);
    expect(otherWayFor(byKey(key)!)).toBeNull();
    expect(await reopenOtherWay(key)).toBe(false);
    held.end();
    await vi.waitFor(() => expect(sends().at(-1)?.text).toBe("next"));
    expect(starts()).toHaveLength(2);
    expect(byKey(key)).toMatchObject({ kind: "integrated", status: "running" });
    expect(otherWayFor(byKey(key)!)).toBe("terminal");
  });

  it("starts nothing for a row no longer the integrated row it began for once the old run ends", async () => {
    const { key } = await resting();
    const held = heldStop();
    compactAt.own = 400_000;
    const theirs = send(key, "next", [], "Starter")!;
    await settled();
    // Turned the other way meanwhile by a path that does not ask.
    byKey(key)!.kind = "terminal";
    held.end();
    await vi.waitFor(() => expect(linkFor(key).restarting).toBe(false));
    expect(starts()).toHaveLength(1);
    expect(handleOf(key)).toBeNull();
    expect(conversationOf(key).messages[theirs]).toMatchObject({
      state: "failed",
      error: "the session was reopened another way",
    });
    expect(byKey(key)!.error).toBeNull();
  });

  it("says in the thread once the new run is up, and that what was allowed for the last run is asked again", async () => {
    const { key } = await resting();
    linkFor(key).granted = ["Bash(npm test)"];
    compactAt.own = 400_000;
    send(key, "next");
    // Nothing is said while the new run is not up.
    expect(conversationOf(key).entries.filter((entry) => entry.kind === "note")).toHaveLength(0);
    await vi.waitFor(() => expect(sends().at(-1)?.text).toBe("next"));
    const notes = conversationOf(key).entries.flatMap((entry) => (entry.kind === "note" ? [entry.text] : []));
    expect(notes).toEqual([
      "Claude Code started again on this conversation to compact at 400,000 tokens, as the settings now say. What was allowed for the rest of the last run is asked again.",
    ]);
  });

  it("fails the messages with why the new run did not start, and puts the user's words back in the composer", async () => {
    const { key } = await resting();
    seam().integratedStart = (async () => {
      throw new Error("resume refused");
    }) as never;
    compactAt.own = 400_000;
    const mine = send(key, "next", [], null, [], { words: "next" })!;
    const theirs = send(key, "from the starter", [], "Starter")!;
    await vi.waitFor(() => expect(linkFor(key).restarting).toBe(false));
    const conversation = conversationOf(key);
    expect(conversation.messages[mine]).toBeUndefined();
    expect(linkFor(key).draft).toBe("next");
    expect(linkFor(key).nowError).toBe("Not sent: resume refused");
    expect(conversation.messages[theirs]).toMatchObject({ state: "failed", error: "resume refused" });
    expect(conversation.entries.filter((entry) => entry.kind === "note")).toHaveLength(0);
    expect(byKey(key)!.error).toBe("resume refused");
  });

  it("puts the mode back where the new run carrying a mode did not start", async () => {
    const { key } = await resting();
    const before = conversationOf(key).settings.mode;
    seam().integratedConfigure = (() => new Promise(() => {})) as never;
    void configure(key, { mode: "plan" });
    await settled();
    seam().integratedStart = (async () => {
      throw new Error("resume refused");
    }) as never;
    compactAt.own = 400_000;
    send(key, "next");
    await vi.waitFor(() => expect(linkFor(key).restarting).toBe(false));
    expect(conversationOf(key).settings.mode).toBe(before);
  });

  it("leaves the run as it is where the core says nothing of what it was given", async () => {
    const startNow = seam().integratedStart;
    seam().integratedStart = (async (options: never) => {
      const { compactAt: _at, compactsAsSet: _set, ...older } = (await startNow(options)) as Record<string, unknown>;
      return older;
    }) as never;
    const { key, handle } = await resting();
    expect(await relaunchedBy(key)).toBe(false);
    expect(sends().at(-1)).toMatchObject({ id: handle, text: "next" });
  });

  describe("leaves a run that is not at rest as it is", () => {
    it("while a permission asked waits", async () => {
      const { key, handle } = await resting();
      fake.ask(handle, "Bash", { command: "ls" });
      await settled();
      expect(await relaunchedBy(key)).toBe(false);
    });

    it("while a question asked waits", async () => {
      const { key, handle } = await resting();
      fake.question(handle, [{ question: "Which?", header: "Pick", options: [{ label: "A" }, { label: "B" }], multiSelect: false }] as never);
      await settled();
      expect(await relaunchedBy(key)).toBe(false);
    });

    it("while a task of its own runs in the background", async () => {
      const { key, handle } = await resting();
      fake.task(handle, null, { kind: "shell", background: true, description: "watch" });
      await settled();
      expect(await relaunchedBy(key)).toBe(false);
    });

    it("while a wake-up its last turn scheduled is pending", async () => {
      const { key, handle } = await resting();
      send(key, "wake later");
      fake.startTurn(handle);
      fake.tool(handle, "ScheduleWakeup", { delaySeconds: 600, prompt: "again" }, "scheduled");
      fake.endTurn(handle);
      await settled();
      expect(await relaunchedBy(key)).toBe(false);
    });

    it("while a message waits for it", async () => {
      const { key } = await resting();
      const sendNow = seam().integratedSend;
      seam().integratedSend = (() => new Promise(() => {})) as never;
      send(key, "waiting");
      seam().integratedSend = sendNow;
      await settled();
      expect(conversationOf(key).waiting.length).toBeGreaterThan(0);
      expect(await relaunchedBy(key)).toBe(false);
    });

    it("while a command of the user's runs", async () => {
      const { key } = await resting();
      run(key, "sleep 10");
      await settled();
      expect(await relaunchedBy(key)).toBe(false);
    });

    it("while going back is on its way", async () => {
      const { key } = await resting();
      seam().integratedRewind = (() => new Promise(() => {})) as never;
      const first = conversationOf(key).order[0];
      void goBack(key, first, "conversation", []);
      await settled();
      expect(linkFor(key).goingBack).not.toBeNull();
      expect(await relaunchedBy(key)).toBe(false);
    });

    it("while a briefing from its notes is owed", async () => {
      const { key, handle } = await started();
      seam().goingOn = (async () => ({ context: 400_000, idle: 7_200, goesOn: true, briefing: "BRIEFING" })) as never;
      fake.emit(handle, { type: "context", used: 400_000, size: 1_000_000 });
      await settled();
      expect(await goOnIfCold(key, Date.now(), true)).toBe(true);
      await settled();
      expect(wentOn(key)).toMatchObject({ briefing: "BRIEFING" });
      const before = starts().length;
      compactAt.own = 400_000;
      send(key, "next");
      await settled();
      await settled();
      expect(starts()).toHaveLength(before);
      expect(sends().at(-1)!.text).toContain("BRIEFING");
    });
  });
});

describe("a started Claude Code conversation whose context reached its figure", () => {
  const starts = () =>
    fake.calls.filter((call) => call.method === "start") as unknown as { options: Record<string, unknown>; id: string }[];
  const sends = () => fake.calls.filter((call) => call.method === "send") as { id: string; text: string }[];
  const stops = () => fake.calls.filter((call) => call.method === "stop");
  const compacts = () => fake.calls.filter((call) => call.method === "compact");
  const BRIEFING = `${GOING_ON_HEAD}\n\nThe brief and the notes.\n${GOING_ON_END}`;
  let kept = { standing: 2, brief: true, open: 1, page: null };
  let judged: Record<string, unknown>[] = [];
  let judgement: Record<string, unknown> = {};

  beforeEach(() => {
    resetCompactAt();
    resetConductor();
    kept = { standing: 2, brief: true, open: 1, page: null };
    judged = [];
    judgement = { context: 310_000, idle: 4, goesOn: true, briefing: BRIEFING, missing: false };
    const core = (window as unknown as { __CHORD_CORE__: Record<string, unknown> }).__CHORD_CORE__;
    core.notesKept = async () => kept;
    core.goingOn = async (options: Record<string, unknown>) => {
      judged.push(options);
      return judgement;
    };
    core.usageLog = async () => {};
  });

  afterEach(() => {
    resetCompactAt();
    switches.notes = true;
  });

  /** A Claude Code conversation in Chord that a session in a terminal
      started, sent its first line. */
  async function startedRow(agent: "claude-code" | "codex" = "claude-code") {
    const starter = create(PROJECT, "conversation-0", "claude-code", null, null, null, null, undefined, "terminal");
    startedTerminal(starter.key, "pty-7", "conversation-0");
    const row = create(PROJECT, null, agent, null, null, null, null, undefined, "integrated");
    conductor.startedBy[row.key] = byKey(starter.key)!.token;
    await launch(row.key);
    send(row.key, "first", [], "Starter");
    return { key: row.key, handle: handleOf(row.key)! };
  }

  /** The run's turn ends with its context at `used`, and the window has
      weighed the rest. */
  async function endsAt(handle: string, used: number) {
    fake.emit(handle, { type: "context", used, size: 1_000_000 });
    fake.turn(handle, "done");
    await settled();
    await settled();
  }

  /** Says whether the next line went to the run as it was, unbriefed. */
  async function wentAsItWas(key: string, handle: string, words = "next") {
    const [started, stopped] = [starts().length, stops().length];
    send(key, words, [], "Starter");
    await settled();
    await settled();
    const last = sends().at(-1)!;
    return (
      starts().length === started && stops().length === stopped && last.id === handle && !last.text.includes(BRIEFING)
    );
  }

  it("tells Claude Code to compact above the figure, the user's own sessions and terminals at theirs", async () => {
    expect(backstopFor(300_000)).toBe(400_000);
    expect(backstopFor(950_000)).toBe(1_000_000);
    const { key } = await startedRow();
    expect(starts()[0].options.compactAt).toBe(400_000);
    expect(goesOnAt(byKey(key)!)).toBe(300_000);
    compactAt.started = 200_000;
    expect(compactsAt(byKey(key)!)).toBe(300_000);
    // With notes off it compacts at the figure itself.
    switches.notes = false;
    expect(goesOnAt(byKey(key)!)).toBeNull();
    expect(compactsAt(byKey(key)!)).toBe(200_000);
    switches.notes = true;
    // The user's own conversation compacts where theirs says.
    compactAt.own = 500_000;
    const own = create(PROJECT, null, "claude-code", null, null, null, null, undefined, "integrated");
    expect(goesOnAt(own)).toBeNull();
    expect(compactsAt(own)).toBe(500_000);
    // A started session in a terminal cannot be started fresh under its row.
    const terminal = create(PROJECT, null, "claude-code", null, null, null, null, undefined, "terminal");
    conductor.startedBy[terminal.key] = conductor.startedBy[key];
    expect(goesOnAt(terminal)).toBeNull();
    expect(compactsAt(terminal)).toBe(200_000);
    // Decided by capabilities: any harness with compactsAtFigure and
    // goesOnFromNotes gets the figure, and one lacking either does not.
    const both = describeMadeUp("notes-both", { integrated: true, compactsAtFigure: true, goesOnFromNotes: true });
    const onlyFigure = describeMadeUp("notes-figure", { integrated: true, compactsAtFigure: true, goesOnFromNotes: false });
    const onlyNotes = describeMadeUp("notes-only", { integrated: true, compactsAtFigure: false, goesOnFromNotes: true });
    for (const [id, expected] of [
      [both, 200_000],
      [onlyFigure, null],
      [onlyNotes, null],
    ] as const) {
      const row = create(PROJECT, null, id, null, null, null, null, undefined, "integrated");
      conductor.startedBy[row.key] = conductor.startedBy[key];
      expect(goesOnAt(row)).toBe(expected);
    }
  });

  it("tells a started conversation the figure to wrap up at, and no other session", async () => {
    const { key } = await startedRow();
    expect(starts()[0].options.wrapUpAt).toBe(300_000);
    compactAt.started = 250_000;
    expect(toldFor(byKey(key)!).wrapUpAt).toBe(250_000);
    // With notes off there is nothing to go on from, so nothing to wrap up.
    switches.notes = false;
    expect(toldFor(byKey(key)!).wrapUpAt).toBeUndefined();
    switches.notes = true;
    // The user's own conversation compacts as before and is told nothing.
    const own = create(PROJECT, null, "claude-code", null, null, null, null, undefined, "integrated");
    await launch(own.key);
    expect(starts().at(-1)!.options).not.toHaveProperty("wrapUpAt");
    // Nor is a started Codex conversation.
    await startedRow("codex");
    expect(starts().at(-1)!.options).not.toHaveProperty("wrapUpAt");
  });

  it("tells the run that goes on from its notes the figure to wrap up at too", async () => {
    const { key, handle } = await startedRow();
    await endsAt(handle, 335_000);
    send(key, "next", [], "Starter");
    await vi.waitFor(() => expect(linkFor(key).restarting).toBe(false));
    expect(starts()[1].options).toMatchObject({ session: undefined, compactAt: 400_000, wrapUpAt: 300_000 });
  });

  it("goes on from its notes before its starter's next line, which carries the briefing", async () => {
    const { key, handle } = await startedRow();
    const before = byKey(key)!;
    const from = before.id!;
    const { token, title } = before;
    await endsAt(handle, 310_000);
    // Nothing is started again while nothing is sent.
    expect(judged).toMatchObject([{ session: from, always: true, token }]);
    expect(starts()).toHaveLength(1);
    expect(stops()).toHaveLength(0);
    send(key, "next", [], "Starter");
    expect(linkFor(key).restarting).toBe(true);
    await vi.waitFor(() => expect(linkFor(key).restarting).toBe(false));
    expect(stops()).toMatchObject([{ id: handle }]);
    expect(starts()).toHaveLength(2);
    expect(starts()[1].options).toMatchObject({ session: undefined, token, compactAt: 400_000 });
    const last = sends().at(-1)!;
    expect(last.id).toBe(handleOf(key));
    expect(last.text.startsWith(`${BRIEFING}\n\n`)).toBe(true);
    expect(last.text.endsWith("next")).toBe(true);
    // The same row, which says it went on from its notes, above the line.
    const row = byKey(key)!;
    expect(row.token).toBe(token);
    expect(row.title).toBe(title);
    expect(row.resumedFrom).toBe(from);
    const conversation = conversationOf(key);
    expect(conversation.wentOn).toBe(true);
    expect(conversation.afterLimit).toBeNull();
    const entries = conversation.entries;
    expect(entries.findIndex((entry) => entry.key === conversation.began?.after)).toBe(entries.length - 2);
    expect(wentOn(key)).toMatchObject({ from, briefing: null, spoken: true });
    expect(wholeOf(row)).toBeNull();
    // The fresh run is weighed afresh: its context is not known yet.
    fake.turn(handleOf(key)!, "ok");
    await settled();
    expect(await wentAsItWas(key, handleOf(key)!, "after")).toBe(true);
    expect(starts()).toHaveLength(2);
  });

  it("briefs the user's message and Chord's own as it does the starter's", async () => {
    const { key, handle } = await startedRow();
    await endsAt(handle, 400_000);
    send(key, "From me");
    await vi.waitFor(() => expect(sends().at(-1)?.text).toBe(`${BRIEFING}\n\nFrom me`));
    expect(starts()).toHaveLength(2);
  });

  it("sends a slash command to the run as it is, and goes on before the next line", async () => {
    const { key, handle } = await startedRow();
    await endsAt(handle, 310_000);
    send(key, "/context");
    expect(sends().at(-1)).toMatchObject({ id: handle, text: "/context" });
    fake.turn(handle, "", { output: 0 });
    await settled();
    await settled();
    send(key, "next", [], "Starter");
    await vi.waitFor(() => expect(sends().at(-1)?.text.startsWith(BRIEFING)).toBe(true));
    expect(stops()).toMatchObject([{ id: handle }]);
  });

  it("is never started again for a session that is done", async () => {
    const { handle } = await startedRow();
    await endsAt(handle, 500_000);
    await settled();
    expect(starts()).toHaveLength(1);
    expect(stops()).toHaveLength(0);
  });

  it("compacts as Claude Code does below the figure", async () => {
    const { key, handle } = await startedRow();
    await endsAt(handle, 299_999);
    expect(judged).toHaveLength(0);
    expect(await wentAsItWas(key, handle)).toBe(true);
  });

  it("compacts at the figure, at rest, with no brief, note or item", async () => {
    kept = { standing: 0, brief: false, open: 0, page: null };
    const { key, handle } = await startedRow();
    await endsAt(handle, 310_000);
    expect(compacts()).toMatchObject([{ id: handle }]);
    expect(await wentAsItWas(key, handle)).toBe(true);
  });

  it("asks a run to compact at its figure once until its context is seen below it", async () => {
    kept = { standing: 0, brief: false, open: 0, page: null };
    const core = (window as unknown as { __CHORD_CORE__: Record<string, unknown> }).__CHORD_CORE__;
    const asked: string[] = [];
    core.integratedCompact = async (id: string) => {
      asked.push(id);
      throw new Error("not now");
    };
    const { handle } = await startedRow();
    await endsAt(handle, 310_000);
    expect(asked).toEqual([handle]);
    await endsAt(handle, 320_000);
    expect(asked).toEqual([handle]);
    await endsAt(handle, 40_000);
    await endsAt(handle, 330_000);
    expect(asked).toEqual([handle, handle]);
  });

  it("compacts as Claude Code does where the core finds nothing to go on from or cannot judge", async () => {
    judgement = { ...judgement, missing: true };
    const first = await startedRow();
    await endsAt(first.handle, 310_000);
    expect(compacts()).toMatchObject([{ id: first.handle }]);
    expect(await wentAsItWas(first.key, first.handle)).toBe(true);
    const core = (window as unknown as { __CHORD_CORE__: Record<string, unknown> }).__CHORD_CORE__;
    core.goingOn = async () => {
      throw new Error("unreadable");
    };
    fake.turn(first.handle, "done");
    await settled();
    await settled();
    expect(await wentAsItWas(first.key, first.handle, "again")).toBe(true);
  });

  it("leaves a turn under way to Claude Code's own compaction, and goes on once it has ended", async () => {
    const { key, handle } = await startedRow();
    fake.startTurn(handle);
    fake.emit(handle, { type: "context", used: 350_000, size: 1_000_000 });
    await settled();
    send(key, "while it works", [], "Starter");
    await settled();
    expect(judged).toHaveLength(0);
    expect(sends().at(-1)).toMatchObject({ id: handle, text: "while it works" });
    fake.endTurn(handle);
    await settled();
    await settled();
    // The message that waited opened a turn of its own.
    fake.turn(handle, "done");
    await settled();
    await settled();
    send(key, "next", [], "Starter");
    await vi.waitFor(() => expect(sends().at(-1)?.text.startsWith(BRIEFING)).toBe(true));
  });

  it("leaves a run with a subagent at work as it is", async () => {
    const { key, handle } = await startedRow();
    const call = fake.startTool(handle, "Agent", {});
    fake.task(handle, call, { kind: "agent", background: true });
    await endsAt(handle, 310_000);
    expect(await wentAsItWas(key, handle)).toBe(true);
  });

  it("leaves the user's own sessions, a Codex session, notes off and the user's own Claude Code figure as they are", async () => {
    // The user's own.
    const own = await started();
    send(own.key, "first");
    await endsAt(own.handle, 900_000);
    send(own.key, "next");
    await settled();
    expect(starts()).toHaveLength(1);
    expect(judged).toHaveLength(0);
    // A Codex session another started.
    const codex = await startedRow("codex");
    await endsAt(codex.handle, 900_000);
    expect(await wentAsItWas(codex.key, codex.handle)).toBe(true);
    expect(judged).toHaveLength(0);
  });

  it("leaves a run as it is with notes off", async () => {
    switches.notes = false;
    const { key, handle } = await startedRow();
    expect(starts()[0].options.compactAt).toBe(300_000);
    await endsAt(handle, 310_000);
    expect(await wentAsItWas(key, handle)).toBe(true);
    expect(judged).toHaveLength(0);
  });

  it("leaves a run as it is where the user's own Claude Code figure wins", async () => {
    await install({ compactsAsSet: true });
    const core = (window as unknown as { __CHORD_CORE__: Record<string, unknown> }).__CHORD_CORE__;
    core.notesKept = async () => kept;
    core.goingOn = async (options: Record<string, unknown>) => {
      judged.push(options);
      return judgement;
    };
    const { key, handle } = await startedRow();
    await endsAt(handle, 310_000);
    expect(await wentAsItWas(key, handle)).toBe(true);
    expect(judged).toHaveLength(0);
  });
  it("compacts at the figure, keeping a shell at work in its background or a wake-up it set", async () => {
    const shell = await startedRow();
    const call = fake.startTool(shell.handle, "Bash", { command: "npm run dev" });
    fake.task(shell.handle, call, { kind: "shell", background: true });
    await endsAt(shell.handle, 310_000);
    expect(judged).toHaveLength(0);
    expect(compacts()).toMatchObject([{ id: shell.handle }]);
    expect(await wentAsItWas(shell.key, shell.handle)).toBe(true);
    // A timed prompt never deleted keeps the run too.
    const timed = await startedRow();
    fake.startTurn(timed.handle);
    fake.tool(timed.handle, "CronCreate", { cron: "*/5 * * * *", prompt: "check" }, "ok");
    fake.endTurn(timed.handle);
    await settled();
    await endsAt(timed.handle, 310_000);
    expect(compacts().at(-1)).toMatchObject({ id: timed.handle });
    expect(await wentAsItWas(timed.key, timed.handle)).toBe(true);
  });

  it("weighs the rest again once a subagent at work in its background is done", async () => {
    const { key, handle } = await startedRow();
    const call = fake.startTool(handle, "Agent", {});
    const task = fake.task(handle, call, { kind: "agent", background: true });
    await endsAt(handle, 310_000);
    expect(judged).toHaveLength(0);
    fake.finishTask(handle, task, "completed", "done", { reports: false });
    await settled();
    await settled();
    expect(judged).toHaveLength(1);
    send(key, "next", [], "Starter");
    await vi.waitFor(() => expect(sends().at(-1)?.text.startsWith(BRIEFING)).toBe(true));
    expect(stops()).toMatchObject([{ id: handle }]);
  });

  it("holds a line sent while the rest is weighed, which goes on from the notes once it is", async () => {
    const core = (window as unknown as { __CHORD_CORE__: Record<string, unknown> }).__CHORD_CORE__;
    let answer: () => void = () => {};
    core.goingOn = (options: Record<string, unknown>) => {
      judged.push(options);
      return new Promise((resolve) => (answer = () => resolve(judgement)));
    };
    const { key, handle } = await startedRow();
    await endsAt(handle, 310_000);
    expect(judged).toHaveLength(1);
    const [sent, stopped] = [sends().length, stops().length];
    const id = send(key, "next", [], "Starter");
    expect(id).not.toBeNull();
    await settled();
    expect(sends()).toHaveLength(sent);
    expect(stops()).toHaveLength(stopped);
    answer();
    await vi.waitFor(() => expect(sends().at(-1)?.text).toBe(`${BRIEFING}\n\nnext`));
    expect(stops()).toMatchObject([{ id: handle }]);
    expect(conversationOf(key).messages[id!]).toBeDefined();
  });

  it("judges again before the line where the rest was weighed a while ago", async () => {
    const { key, handle } = await startedRow();
    await endsAt(handle, 310_000);
    expect(judged).toHaveLength(1);
    const later = `${GOING_ON_HEAD}\n\nThe notes as they are now.\n${GOING_ON_END}`;
    judgement = { ...judgement, briefing: later };
    const now = Date.now();
    const clock = vi.spyOn(Date, "now").mockReturnValue(now + 60_000);
    try {
      send(key, "next", [], "Starter");
      await vi.waitFor(() => expect(sends().at(-1)?.text).toBe(`${later}\n\nnext`));
    } finally {
      clock.mockRestore();
    }
    expect(judged).toHaveLength(2);
  });

  it("leaves a run started on the figure itself as it is, and names the user's figure where it starts again", async () => {
    // Started before Claude Code was told the figure above.
    switches.notes = false;
    const { key, handle } = await startedRow();
    expect(starts()[0].options.compactAt).toBe(300_000);
    switches.notes = true;
    await endsAt(handle, 100_000);
    expect(await wentAsItWas(key, handle)).toBe(true);
    fake.turn(handle, "ok");
    await settled();
    // A figure the user changes starts it again, said in the user's figure.
    compactAt.started = 250_000;
    send(key, "again", [], "Starter");
    await vi.waitFor(() => expect(sends().at(-1)?.text).toBe("again"));
    expect(starts().at(-1)!.options).toMatchObject({ compactAt: 350_000 });
    const notes = conversationOf(key).entries.flatMap((entry) => (entry.kind === "note" ? [entry.text] : []));
    expect(notes).toContain(
      "Claude Code started again on this conversation to go on from its notes at 250,000 tokens, as the settings now say.",
    );
  });

  it("tells a run on another machine the figure itself until that machine's core says what a run was told", async () => {
    const remote = "chord://build/home/ada/dev/demo";
    const starter = create(PROJECT, "conversation-0", "claude-code", null, null, null, null, undefined, "terminal");
    startedTerminal(starter.key, "pty-7", "conversation-0");
    const row = create(remote, null, "claude-code", null, null, null, null, undefined, "integrated");
    conductor.startedBy[row.key] = byKey(starter.key)!.token;
    expect(backstopsOn("chord://build")).toBe(false);
    expect(compactsAt(byKey(row.key)!)).toBe(300_000);
    await launch(row.key);
    expect(starts().at(-1)!.options.compactAt).toBe(300_000);
    expect(starts().at(-1)!.options.wrapUpAt).toBeUndefined();
    // Its core said, so the next start there is told the figure above.
    expect(backstopsOn("chord://build")).toBe(true);
    expect(compactsAt(byKey(row.key)!)).toBe(400_000);
    send(row.key, "first", [], "Starter");
    await settled();
    send(row.key, "next", [], "Starter");
    await settled();
    expect(starts()).toHaveLength(1);
  });

  it("keeps the briefing past a reload before the line carrying it has gone", async () => {
    const core = (window as unknown as { __CHORD_CORE__: Record<string, unknown> }).__CHORD_CORE__;
    const through = core.integratedSend as (...args: unknown[]) => Promise<void>;
    const { key, handle } = await startedRow();
    await endsAt(handle, 310_000);
    // The line reaches the core, which has not answered before the reload.
    core.integratedSend = (...args: unknown[]) => {
      void through(...args);
      return new Promise<void>(() => {});
    };
    send(key, "next", [], "Starter");
    await vi.waitFor(() => expect(sends().at(-1)?.text).toBe(`${BRIEFING}\n\nnext`));
    core.integratedSend = through;
    const fresh = handleOf(key)!;
    const id = byKey(key)!.id!;
    expect(JSON.parse(localStorage.getItem("chord.briefings") ?? "{}")).toMatchObject({ [id]: { briefing: BRIEFING } });
    const starterToken = conductor.startedBy[key];
    stopListening();
    resetSessions();
    resetIntegrated();
    resetGoingOn();
    stopListening = await listenIntegrated();
    const row = reopened(PROJECT, id, "claude-code", null, null, null, "integrated");
    conductor.startedBy[row.key] = starterToken;
    expect(await reattach(row.key, fresh)).toBe("up");
    expect(wentOn(row.key)).toMatchObject({ briefing: BRIEFING });
    send(row.key, "again", [], "Starter");
    expect(sends().at(-1)).toMatchObject({ id: fresh, text: `${BRIEFING}\n\nagain` });
  });

  it("weighs a run taken up after a reload by what its transcript says, and goes on before its next line", async () => {
    const { key, handle } = await startedRow();
    fake.turn(handle, "done");
    await settled();
    const id = byKey(key)!.id!;
    const starterToken = conductor.startedBy[key];
    stopListening();
    resetSessions();
    resetIntegrated();
    resetGoingOn();
    stopListening = await listenIntegrated();
    const row = reopened(PROJECT, id, "claude-code", null, null, null, "integrated");
    conductor.startedBy[row.key] = starterToken;
    judged = [];
    expect(await reattach(row.key, handle)).toBe("up");
    await settled();
    await settled();
    expect(judged).toMatchObject([{ session: id, always: true }]);
    send(row.key, "next", [], "Starter");
    await vi.waitFor(() => expect(sends().at(-1)?.text).toBe(`${BRIEFING}\n\nnext`));
    expect(stops()).toMatchObject([{ id: handle }]);
  });

  it("fails the row, and the line that waited, where the fresh run does not start", async () => {
    const core = (window as unknown as { __CHORD_CORE__: Record<string, unknown> }).__CHORD_CORE__;
    const { key, handle } = await startedRow();
    await endsAt(handle, 310_000);
    const through = core.integratedStart;
    core.integratedStart = async () => {
      throw new Error("no room");
    };
    const used: Record<string, unknown>[] = [];
    core.usageLog = async (entry: Record<string, unknown>) => {
      used.push(entry);
    };
    const id = send(key, "next", [], "Starter")!;
    await vi.waitFor(() => expect(byKey(key)!.status).toBe("failed"));
    core.integratedStart = through;
    expect(byKey(key)!.error).toContain("no room");
    expect(conversationOf(key).messages[id].state).toBe("failed");
    // Nothing went on, so nothing is counted as having.
    expect(JSON.stringify(used)).not.toContain("atFigure");
  });
});

describe("a harness the window knows by its description alone", () => {
  it("names on a row the model the harness says it runs on only where default is the one model it takes", async () => {
    const plain = madeUp("plain", { integrated: true });
    const own = madeUp("own", { integrated: true, defaultModelOnly: true });
    describeHarnesses([plain, own]);
    await install({ harnesses: [plain, own] });
    const one = create(PROJECT, null, plain.id, null, null, null, null, undefined, "integrated");
    await launch(one.key);
    expect(byKey(one.key)!.runsOn).toBeNull();
    const two = create(PROJECT, null, own.id, null, null, null, null, undefined, "integrated");
    await launch(two.key);
    expect(byKey(two.key)!.model).toBeNull();
    expect(byKey(two.key)!.runsOn).toBe("claude-sonnet-5-5");
  });
});

describe("a team's lead", () => {
  const starts = () => fake.calls.flatMap((call) => (call.method === "start" ? [call.options] : []));

  it("begins its team's run on its first start", async () => {
    const { session } = await started();
    resetHints();
    lead(session.key, "Quick fix");
    expect(wasShown("team"), "the hint about teams is over").toBe(true);
    await settled();
    expect(byKey(session.key)!.team).toBe("Quick fix");
    expect(starts().at(-1)).toMatchObject({ team: "Quick fix", token: session.token });
    expect(starts().at(-1)!.again).toBeUndefined();
  });

  it("starts a team that gives its lead no model on the model and effort last chosen", async () => {
    adoptLastChosen({ "claude-code": { model: "sonnet", effort: "low" } });
    try {
      const { key } = await started();
      expect(starts().at(-1)).toMatchObject({ model: "sonnet", effort: "low" });
      lead(key, "Quick fix");
      await settled();
      expect(starts().at(-1)).toMatchObject({
        team: "Quick fix",
        model: "sonnet",
        effort: "low",
        lastChosen: { model: true, effort: true },
      });
      await vi.waitFor(() => expect(conversationOf(key).settings.model).toBe("sonnet"));
      expect(byKey(key)!.model).toBe("sonnet");
    } finally {
      resetLastChosen();
    }
  });

  it("starts a team that gives its lead a model on it, and taken off again goes back to the last chosen", async () => {
    adoptLastChosen({ "claude-code": { model: "sonnet", effort: "low" } });
    const teams: Record<string, unknown> = {
      Opus: { lead: { models: [{ harness: "claude-code", model: "opus" }] } },
    };
    (globalThis as { __teamOf?: (name: string) => unknown }).__teamOf = (name) => teams[name];
    try {
      const { key } = await started();
      lead(key, "Opus");
      await settled();
      expect(starts().at(-1)).toMatchObject({ team: "Opus", model: "sonnet", lastChosen: { model: true } });
      await vi.waitFor(() => expect(byKey(key)!.model).toBe("opus"));
      // Taken off before the first message, the row goes back to the
      // model last chosen.
      const core = (window as unknown as { __CHORD_CORE__: Record<string, unknown> }).__CHORD_CORE__;
      core.runEnd = async () => true;
      const before = starts().length;
      lead(key, null);
      await settled();
      expect(byKey(key)!.model).toBe("sonnet");
      await vi.waitFor(() => expect(starts().length).toBe(before + 1));
      expect(starts().at(-1)).toMatchObject({ model: "sonnet" });
      expect(starts().at(-1)!.team).toBeUndefined();
      expect(starts().at(-1)!.lastChosen).toBeUndefined();
    } finally {
      delete (globalThis as { __teamOf?: unknown }).__teamOf;
      resetLastChosen();
    }
  });

  it("keeps the model the team gave its lead for the conversation taken up again", async () => {
    adoptLastChosen({ "claude-code": { model: "sonnet", effort: "low" } });
    const teams: Record<string, unknown> = {
      Opus: { lead: { models: [{ harness: "claude-code", model: "opus" }] } },
    };
    (globalThis as { __teamOf?: (name: string) => unknown }).__teamOf = (name) => teams[name];
    try {
      const { key } = await started();
      lead(key, "Opus");
      await settled();
      await vi.waitFor(() => expect(byKey(key)!.model).toBe("opus"));
      const id = byKey(key)!.id!;
      expect(ranOn(id, "claude-code")).toEqual({ model: "opus", effort: "low", agentSettings: {} });
      fake.end(handleOf(key)!, true);
      close(key);
      await started({ resumedFrom: id });
      expect(starts().at(-1)).toMatchObject({ session: id, model: "opus", effort: "low" });
    } finally {
      delete (globalThis as { __teamOf?: unknown }).__teamOf;
      resetLastChosen();
    }
  });

  it("keeps a model and an effort picked before the first message when a team is picked after", async () => {
    adoptLastChosen({ "claude-code": { model: "sonnet" } });
    try {
      const { key } = await started();
      choose(key, conversationOf(key), "model", "haiku");
      choose(key, conversationOf(key), "effort", "high");
      await settled();
      lead(key, "Quick fix");
      await settled();
      expect(starts().at(-1)).toMatchObject({ team: "Quick fix", model: "haiku", effort: "high" });
      expect(starts().at(-1)!.lastChosen).toEqual({ model: false, effort: false });
    } finally {
      resetLastChosen();
    }
  });

  it("taken up again with its token, starts again as its team's lead so an ended run holds again", async () => {
    sessions.tokens["lead-conversation"] = { token: "lead-token", project: PROJECT, team: "Quick fix" };
    const { session } = await started({ resumedFrom: "lead-conversation" });
    expect(session.token).toBe("lead-token");
    expect(session.team).toBe("Quick fix");
    expect(starts().at(-1)).toMatchObject({ token: "lead-token", team: "Quick fix", again: true });
  });

  it("taken up again under a token not kept for it, starts leading no team", async () => {
    sessions.tokens["lead-conversation"] = { token: "lead-token", project: PROJECT };
    const { session } = await started({ resumedFrom: "lead-conversation" });
    expect(session.team).toBeNull();
    expect(starts().at(-1)!.team).toBeUndefined();
    expect(starts().at(-1)!.again).toBeUndefined();
  });

  it("starts again leading no team while agents are switched off, and says so on every start", async () => {
    sessions.tokens["lead-conversation"] = { token: "lead-token", project: PROJECT, team: "Quick fix" };
    try {
      setAgentsOn(false);
      const { key, handle } = await started({ resumedFrom: "lead-conversation" });
      expect(starts().at(-1)!.team).toBeUndefined();
      fake.end(handle, true);
      await settled();
      await resume(key);
      await settled();
      expect(starts().at(-1)!.team).toBeUndefined();
      expect(notesOf(key).filter((text) => text === OFF)).toHaveLength(2);
      // The row keeps the team, for when agents are on again.
      expect(byKey(key)!.team).toBe("Quick fix");
    } finally {
      setAgentsOn(true);
    }
  });

  const OFF = "Started without the team Quick fix: agents and teams are switched off.";
  const notesOf = (key: string) => conversationOf(key).entries.flatMap((entry) => (entry.kind === "note" ? [entry.text] : []));
  /** Has the core answer every start that it led none, and why. */
  function ledNone(why: string) {
    const core = (window as unknown as { __CHORD_CORE__: Record<string, unknown> }).__CHORD_CORE__;
    core.integratedStart = async (start: Parameters<FakeIntegrated["start"]>[0]) => ({ ...fake.start(start), ledNone: why });
  }

  it("leads none once the core says its team is gone, says so, and stops naming the team", async () => {
    sessions.tokens["lead-conversation"] = { token: "lead-token", project: PROJECT, team: "Quick fix" };
    ledNone("gone");
    const { key, handle } = await started({ resumedFrom: "lead-conversation" });
    expect(notesOf(key)).toContain("Started without the team Quick fix: it is no longer in use.");
    expect(byKey(key)!.team).toBeNull();
    expect(sessions.tokens[byKey(key)!.id!]?.team).toBeUndefined();
    // Its next start leads none and says nothing more of the team.
    fake.end(handle, true);
    await settled();
    await resume(key);
    await settled();
    expect(starts().at(-1)!.team).toBeUndefined();
    expect(notesOf(key).filter((text) => text.startsWith("Started without the team"))).toHaveLength(1);
  });

  it("says so on every start the core leads none for a run no longer kept, or agents off", async () => {
    sessions.tokens["lead-conversation"] = { token: "lead-token", project: PROJECT, team: "Quick fix" };
    ledNone("off");
    const { key, handle } = await started({ resumedFrom: "lead-conversation" });
    expect(notesOf(key)).toEqual([OFF]);
    expect(byKey(key)!.team).toBe("Quick fix");
    fake.end(handle, true);
    await settled();
    ledNone("notKept");
    await resume(key);
    await settled();
    expect(starts().at(-1)).toMatchObject({ team: "Quick fix", again: true });
    expect(notesOf(key)).toEqual([OFF, "Started without the team Quick fix: its run is no longer kept."]);
    expect(byKey(key)!.team).toBeNull();
  });

  /** A row something was said in, at rest. */
  async function spoken() {
    const row = await started();
    send(row.key, "Add refresh tokens");
    fake.turn(row.handle, "Done.");
    await settled();
    return row;
  }
  const lines = (key: string) => conversationOf(key).entries.flatMap((entry) => (entry.kind === "team" ? [entry.text] : []));

  it("takes no team up while the agent waits on the user, and draws only what the run it goes on with asks", async () => {
    const { key } = await spoken();
    // Both runs number their requests from 0, as Codex does in each
    // process; the core keys them apart, and the window goes by content.
    const asked = (command: string) => ({
      type: "permissionAsked" as const,
      request: "0",
      call: null,
      parent: null,
      tool: "commandExecution" as const,
      input: { command },
      truncated: false,
      description: null,
      path: null,
      readsOnly: false,
      choices: [
        { choice: "allow" as const, remembers: null, message: false },
        { choice: "deny" as const, remembers: null, message: true },
      ],
    });
    const old = handleOf(key)!;
    fake.startTurn(old);
    fake.emit(old, asked("ls"));
    expect(teamTakesNow(key)).toBe(false);
    expect(await leadFromHere(key, "Quick fix")).toBe(false);
    expect(handleOf(key)).toBe(old);
    answer(key, "0", "allow");
    fake.turn(old, "Listed.", { messages: [] });
    await settled();
    expect(await leadFromHere(key, "Quick fix")).toBe(true);
    const now = handleOf(key)!;
    expect(now).not.toBe(old);
    fake.startTurn(now);
    fake.emit(now, asked("rm -rf build"));
    const conversation = conversationOf(key);
    expect(conversation.open.map((open) => open.asked.type === "permissionAsked" && open.asked.input)).toEqual([
      { command: "rm -rf build" },
    ]);
    answer(key, "0", "deny");
    expect(fake.calls.filter((call) => call.method === "answer").map((call) => [call.id, call.choice])).toEqual([
      [old, "allow"],
      [now, "deny"],
    ]);
  });

  it("takes a team up partway through, resuming its conversation for the core to begin the run from there", async () => {
    const { key } = await spoken();
    const { id, token } = byKey(key)!;
    expect(await leadFromHere(key, "Quick fix")).toBe(true);
    expect(byKey(key)!.team).toBe("Quick fix");
    expect(starts().at(-1)).toMatchObject({ team: "Quick fix", session: id, token });
    expect(starts().at(-1)!.again).toBeUndefined();
    expect(lines(key)).toEqual(["Leads Quick fix from here"]);
    // A later start of the row leads it again, as any lead's does.
    fake.end(handleOf(key)!, true);
    await settled();
    await resume(key);
    await settled();
    expect(starts().at(-1)).toMatchObject({ team: "Quick fix", again: true });
  });

  it("switches, or leaves for none, only once the run it led is ended after the stop", async () => {
    const { key } = await spoken();
    await leadFromHere(key, "Quick fix");
    const core = (window as unknown as { __CHORD_CORE__: Record<string, unknown> }).__CHORD_CORE__;
    const order: string[] = [];
    const stop = core.integratedStop as (id: string) => Promise<void>;
    core.integratedStop = async (id: string) => {
      order.push("stop");
      await stop(id);
    };
    core.runEnd = async () => {
      order.push("runEnd");
      return true;
    };
    const start = core.integratedStart as (options: { team?: string }) => Promise<unknown>;
    core.integratedStart = (options: { team?: string }) => {
      order.push(`start:${options.team ?? "none"}`);
      return start(options);
    };
    expect(await leadFromHere(key, "Ship with checks")).toBe(true);
    expect(order).toEqual(["stop", "runEnd", "start:Ship with checks"]);
    expect(await leadFromHere(key, null)).toBe(true);
    expect(order.slice(3)).toEqual(["stop", "runEnd", "start:none"]);
    expect(starts().at(-1)!.team).toBeUndefined();
    expect(lines(key)).toEqual(["Leads Quick fix from here", "Left Quick fix, leads Ship with checks from here", "Left Ship with checks here"]);
  });

  it("keeps the team it takes up or leaves for its conversation, so a reload goes on with it", async () => {
    const { key } = await spoken();
    const { id, token } = byKey(key)!;
    await leadFromHere(key, "Quick fix");
    expect(sessions.tokens[id!]).toMatchObject({ token, team: "Quick fix" });
    expect(starts().at(-1)!.fromHere).toBe(true);
    (window as unknown as { __CHORD_CORE__: Record<string, unknown> }).__CHORD_CORE__.runEnd = async () => true;
    expect(await leadFromHere(key, null)).toBe(true);
    expect(byKey(key)!.team).toBeNull();
    expect(sessions.tokens[id!].token).toBe(token);
    expect(sessions.tokens[id!].team).toBeUndefined();
  });

  it("takes the team up from here at the next start where the start after the switch failed", async () => {
    const { key } = await spoken();
    await leadFromHere(key, "Quick fix");
    const core = (window as unknown as { __CHORD_CORE__: Record<string, unknown> }).__CHORD_CORE__;
    core.runEnd = async () => true;
    const start = core.integratedStart as (options: unknown) => Promise<unknown>;
    core.integratedStart = async () => {
      core.integratedStart = start;
      throw new Error("not signed in");
    };
    expect(await leadFromHere(key, "Ship with checks")).toBe(false);
    expect(byKey(key)!.status).toBe("failed");
    await resume(key);
    await settled();
    expect(starts().at(-1)).toMatchObject({ team: "Ship with checks", fromHere: true });
    expect(starts().at(-1)!.again).toBeUndefined();
    // Once a start went through, later ones lead the run it began.
    fake.end(handleOf(key)!, true);
    await settled();
    await resume(key);
    await settled();
    expect(starts().at(-1)).toMatchObject({ team: "Ship with checks", again: true });
  });

  it("still leads the team it led where its run could not be ended", async () => {
    const { key } = await spoken();
    await leadFromHere(key, "Quick fix", 3);
    const { id, token } = byKey(key)!;
    const kept = takenUpOf(token);
    expect(kept).toMatchObject({ begun: true, held: 3, fromHere: false });
    const core = (window as unknown as { __CHORD_CORE__: Record<string, unknown> }).__CHORD_CORE__;
    core.runEnd = async () => {
      throw new Error("the runs cannot be read");
    };
    expect(await leadFromHere(key, null)).toBe(false);
    expect(byKey(key)!.team).toBe("Quick fix");
    expect(sessions.tokens[id!].team).toBe("Quick fix");
    // Its run stands as it did, and the thread says nothing of a leave.
    expect(takenUpOf(token)).toEqual(kept);
    expect(beganHere(token)).toBe(true);
    expect(heldBefore(token)).toBe(3);
    expect(lines(key)).toEqual(["Leads Quick fix from here"]);
    // Nor of a switch.
    expect(await leadFromHere(key, "Ship with checks", 5)).toBe(false);
    expect(byKey(key)!.team).toBe("Quick fix");
    expect(takenUpOf(token)).toEqual(kept);
    expect(lines(key)).toEqual(["Leads Quick fix from here"]);
    await resume(key);
    await settled();
    expect(starts().at(-1)).toMatchObject({ team: "Quick fix", again: true });
    expect(starts().at(-1)!.fromHere).toBeUndefined();
  });

  it("begins the team it switched to from here after a restart where the start after the switch failed", async () => {
    const { key } = await spoken();
    await leadFromHere(key, "Quick fix");
    const { id, token } = byKey(key)!;
    const core = (window as unknown as { __CHORD_CORE__: Record<string, unknown> }).__CHORD_CORE__;
    core.runEnd = async () => true;
    const start = core.integratedStart;
    core.integratedStart = async () => {
      throw new Error("not signed in");
    };
    expect(await leadFromHere(key, "Ship with checks")).toBe(false);
    expect(startsFromHere(token)).toBe(true);
    core.integratedStart = start;
    // The app is quit and opened again before any retry.
    resetSessions();
    resetIntegrated();
    stopListening();
    stopListening = await listenIntegrated();
    loadRemembered();
    const row = reopened(PROJECT, id!, "claude-code", null, null, null, "integrated");
    expect(row.token).toBe(token);
    expect(row.team).toBe("Ship with checks");
    const before = starts().length;
    await resume(row.key);
    await settled();
    expect(starts().length).toBe(before + 1);
    expect(starts().at(-1)).toMatchObject({ team: "Ship with checks", fromHere: true, token });
    expect(starts().at(-1)!.again).toBeUndefined();
    expect(startsFromHere(token)).toBe(false);
  });

  it("draws its team lines again after a restart, each where it stood in the thread", async () => {
    const { key, handle } = await spoken();
    const { id } = byKey(key)!;
    const core = (window as unknown as { __CHORD_CORE__: Record<string, unknown> }).__CHORD_CORE__;
    core.runEnd = async () => true;
    // A line is laid by its time among what was said, and one made in
    // the same millisecond as the message before it would stand above it.
    const nextMillisecond = async () => {
      const said = Date.now();
      await vi.waitFor(() => expect(Date.now()).toBeGreaterThan(said));
    };
    await nextMillisecond();
    await leadFromHere(key, "Quick fix");
    send(key, "Plan it");
    fake.turn(handleOf(key)!, "Planned.");
    await settled();
    await nextMillisecond();
    await leadFromHere(key, null);
    expect(handle).not.toBe(handleOf(key));
    const before = conversationOf(key).entries.map((entry) => (entry.kind === "team" ? entry.text : entry.kind));
    expect(before.filter((kind) => kind !== "note")).toEqual([
      "user",
      "agent",
      "Leads Quick fix from here",
      "user",
      "agent",
      "Left Quick fix here",
    ]);
    const last = handleOf(key)!;
    resetSessions();
    resetIntegrated();
    stopListening();
    stopListening = await listenIntegrated();
    loadRemembered();
    const row = reopened(PROJECT, id!, "claude-code", null, null, null, "integrated");
    expect(await reattach(row.key, last)).toBe("up");
    const conversation = conversationOf(row.key);
    expect(conversation.entries.map((entry) => (entry.kind === "team" ? entry.text : entry.kind))).toEqual(
      before.filter((kind) => kind !== "note"),
    );
  });

  it("does not take a team up while a turn runs", async () => {
    const { key, handle } = await spoken();
    send(key, "Keep going");
    fake.startTurn(handle);
    await settled();
    const before = starts().length;
    expect(await leadFromHere(key, "Quick fix")).toBe(false);
    expect(starts().length).toBe(before);
    expect(byKey(key)!.team).toBeNull();
  });

  it("closed for good, ends its run only once the core has its stop", async () => {
    const { session } = await started();
    lead(session.key, "Quick fix");
    await settled();
    const core = (window as unknown as { __CHORD_CORE__: Record<string, unknown> }).__CHORD_CORE__;
    const order: string[] = [];
    let stopped: () => void = () => {};
    core.integratedStop = (id: string) =>
      new Promise<void>((resolve) => {
        order.push("stop");
        stopped = () => {
          fake.stop(id);
          resolve();
        };
      });
    core.runEnd = async () => {
      order.push("runEnd");
      return true;
    };
    close(session.key);
    await settled();
    expect(order).toEqual(["stop"]);
    stopped();
    await vi.waitFor(() => expect(order).toEqual(["stop", "runEnd"]));
  });
});

describe("the line a continued session is told", () => {
  const sentTexts = () => (fake.calls.filter((call) => call.method === "send") as { text: string }[]).map((call) => call.text);

  beforeEach(() => {
    localStorage.removeItem("chord.continuedLines");
    rereadLines();
  });

  it("goes ahead of one message only, and waits again when that message never arrives", async () => {
    const { session, handle } = await started();
    keepLine(session.token, "MOVED HERE");
    const own = (window as unknown as { __CHORD_CORE__: Record<string, unknown> }).__CHORD_CORE__;
    const through = own.integratedSend;
    own.integratedSend = async () => {
      throw new Error("the pipe broke");
    };
    send(session.key, "first");
    await settled();
    own.integratedSend = through;
    expect(lineFor(session.token)).toBe("MOVED HERE");

    const carrying = send(session.key, "second")!;
    expect(sentTexts().at(-1)).toBe("MOVED HERE\n\nsecond");
    // A message sent while the line is on its way goes without it.
    send(session.key, "third");
    expect(sentTexts().filter((text) => text.startsWith("MOVED HERE"))).toHaveLength(1);
    fake.startTurn(handle, [carrying]);
    await settled();
    expect(lineFor(session.token)).toBeNull();
    send(session.key, "fourth");
    expect(sentTexts().filter((text) => text.startsWith("MOVED HERE"))).toHaveLength(1);
  });

  it("waits again after a restart while the message carrying it was on its way", async () => {
    const { session } = await started();
    keepLine(session.token, "MOVED HERE");
    send(session.key, "first");
    expect(sentTexts().at(-1)).toBe("MOVED HERE\n\nfirst");
    // A restart reads the line back from what was kept, and the message
    // that carried it is not known to have arrived.
    rereadLines();
    expect(lineFor(session.token)).toBe("MOVED HERE");
    expect(takeLine(session.token, "after-restart")).toBe("MOVED HERE");
  });

  it("goes ahead of the next message again once the conversation goes back on the message that told it", async () => {
    const { session, handle } = await started();
    keepLine(session.token, "MOVED HERE");
    const carrying = send(session.key, "first")!;
    fake.startTurn(handle, [carrying]);
    await settled();
    expect(lineFor(session.token)).toBeNull();
    // A restart keeps a line told as told.
    rereadLines();
    expect(lineFor(session.token)).toBeNull();
    send(session.key, "second");
    expect(sentTexts().filter((text) => text.startsWith("MOVED HERE"))).toHaveLength(1);
    fake.emit(handle, { type: "rewound", message: carrying, conversation: true, files: [] });
    await settled();
    expect(lineFor(session.token)).toBe("MOVED HERE");
    send(session.key, "again");
    expect(sentTexts().at(-1)).toBe("MOVED HERE\n\nagain");
  });

  it("goes ahead of the next message again when the conversation goes back on the message that told it after a reload", async () => {
    const before = await started();
    keepLine(before.session.token, "MOVED HERE");
    const carrying = send(before.key, "first")!;
    fake.startTurn(before.handle, [carrying]);
    fake.endTurn(before.handle);
    await settled();
    expect(lineFor(before.session.token)).toBeNull();
    // The window reloads while the core goes on running the session.
    resetSessions();
    resetIntegrated();
    rereadLines();
    stopListening();
    stopListening = await listenIntegrated();
    const row = reopened(
      PROJECT,
      "integrated-session-1",
      "claude-code",
      null,
      null,
      null,
      "integrated",
      null,
      true,
      before.session.token,
    );
    expect(await reattach(row.key, before.handle)).toBe("up");
    const token = byKey(row.key)!.token;
    expect(token).toBe(before.session.token);
    expect(lineFor(token)).toBeNull();
    expect(Object.keys(conversationOf(row.key).messages)).toContain(carrying);
    fake.emit(before.handle, { type: "rewound", message: carrying, conversation: true, files: [] });
    await settled();
    expect(lineFor(token)).toBe("MOVED HERE");
    send(row.key, "again");
    expect(sentTexts().at(-1)).toBe("MOVED HERE\n\nagain");
  });
});

describe("reading only turned by hand", () => {
  // The fake gives each conversation the same id, by which it is kept.
  beforeEach(() => {
    resetSessionAgents();
    resetReadsOnly();
  });
  afterEach(() => resetReadsOnly());

  const reviewer = {
    key: "own:reviewer",
    kind: "own" as const,
    title: "Reviewer",
    firstLine: "Reads the diff",
    text: "Read the diff.",
    model: null,
    effort: null,
    readsOnly: true,
  };
  const texts = () => fake.calls.flatMap((call) => (call.method === "send" ? [(call as { text: string }).text] : []));
  const configured = () => fake.calls.flatMap((call) => (call.method === "configure" ? [call.settings] : []));
  const starts = () =>
    fake.calls.flatMap((call) => (call.method === "start" ? [call.options as unknown as Record<string, unknown>] : []));
  const ON = /^From Chord, not the user: this session reads only from here\. .*\n\n/;
  const OFF = /^From Chord, not the user: this session no longer reads only\. .*\n\n/;

  it("stands beside the mode, and is told ahead of the next message, once each way", async () => {
    const { session } = await started();
    await turnReadsOnly(session.key, true);
    expect(configured()).toEqual([{ readsOnly: true }]);
    expect(conversationOf(session.key).readsOnly).toBe(true);
    await configure(session.key, { mode: "auto" });
    expect(conversationOf(session.key).readsOnly).toBe(true);
    send(session.key, "/context");
    send(session.key, "one");
    send(session.key, "two");
    await turnReadsOnly(session.key, false);
    send(session.key, "three");
    expect(texts()[0]).toBe("/context");
    expect(texts()[1]).toMatch(ON);
    expect(texts()[1]).toContain('Commands go by the mode "Auto".\n\none');
    expect(texts()[2]).toBe("two");
    expect(texts()[3]).toMatch(OFF);
    expect(texts()[3].endsWith("\n\nthree")).toBe(true);
  });

  it("is said by the waiting note of an agent picked, with no line of its own", async () => {
    const { session } = await started();
    workAs(session.key, { ...reviewer, readsOnly: false });
    await settled();
    await turnReadsOnly(session.key, true);
    send(session.key, "one");
    expect(texts()[0]).toContain("You read only:");
    expect(texts()[0]).not.toContain("reads only from here");
  });

  it("starts the next run as it was left, over what its agent does, until another is picked", async () => {
    const { session } = await started();
    workAs(session.key, reviewer);
    await settled();
    expect(readsOnlyByHand(session.key, session.id)).toBeNull();
    await turnReadsOnly(session.key, false);
    const id = byKey(session.key)!.id!;
    await close(session.key);
    const again = create(PROJECT, id, "claude-code", null, null, null, null, undefined, "integrated");
    await launch(again.key);
    expect(starts().at(-1)).toMatchObject({ session: id, readsOnly: false });
    workAs(again.key, reviewer);
    await settled();
    expect(readsOnlyByHand(again.key, id)).toBeNull();
    expect(configured().at(-1)).toMatchObject({ readsOnly: true });
  });

  it("is not kept where the core refuses the switch", async () => {
    const { session } = await started();
    vi.spyOn(fake, "configure").mockImplementation(() => {
      throw new Error("the team Ship it keeps its lead reading only until its run ends");
    });
    await turnReadsOnly(session.key, false);
    expect(readsOnlyByHand(session.key, session.id)).toBeNull();
    expect(linkFor(session.key).configureError).toContain("keeps its lead reading only");
  });

  it("stays as no agent is picked, whether or not there was one", async () => {
    const { session } = await started();
    await turnReadsOnly(session.key, true);
    workAs(session.key, null);
    await settled();
    expect(conversationOf(session.key).readsOnly).toBe(true);
    expect(readsOnlyByHand(session.key, session.id)).toBe(true);

    // An agent that says either way goes before it, and leaving one that
    // was not turned by hand since ends what it said.
    workAs(session.key, { ...reviewer, readsOnly: false });
    await settled();
    expect(conversationOf(session.key).readsOnly).toBe(false);
    expect(readsOnlyByHand(session.key, session.id)).toBeNull();
    await turnReadsOnly(session.key, true);
    workAs(session.key, null);
    await settled();
    expect(configured().at(-1)).toEqual({ readsOnly: true });
    expect(conversationOf(session.key).readsOnly).toBe(true);
    expect(readsOnlyByHand(session.key, session.id)).toBe(true);
    workAs(session.key, reviewer);
    await settled();
    expect(readsOnlyByHand(session.key, session.id)).toBeNull();
    workAs(session.key, null);
    await settled();
    expect(conversationOf(session.key).readsOnly).toBe(false);
  });

  it.each([
    ["auto-review", "What a command needs beyond the sandbox is put to the user."],
    ["auto", "What a command needs beyond the sandbox is put to the user."],
    ["full-access", "What a command needs beyond the sandbox is put to the user."],
  ])("tells Codex in %s what decides on its commands", async (mode, says) => {
    const session = create(PROJECT, null, "codex", null, null, null, null, undefined, "integrated");
    await launch(session.key);
    await configure(session.key, { mode });
    await turnReadsOnly(session.key, true);
    send(session.key, "one");
    expect(texts()[0]).toMatch(ON);
    expect(texts()[0]).toContain(`${says}\n\none`);
  });
});

describe("an installed agent that runs as itself", () => {
  // The fake gives each conversation the same id, by which a pick is kept.
  beforeEach(() => resetSessionAgents());

  const starts = () =>
    fake.calls.filter((call) => call.method === "start") as unknown as { options: Record<string, unknown>; id: string }[];
  const sends = () => fake.calls.filter((call) => call.method === "send") as { id: string; text: string }[];
  const fixer = (harness: HarnessId) => ({
    key: "antigravity:Fixer",
    kind: "installed" as const,
    title: "Fixer",
    firstLine: "Fixes bugs.",
    text: "Fixes bugs.\n\nYou fix them.",
    model: null,
    effort: null,
    readsOnly: false,
    harness,
    runsAs: "Fixer",
    ownModel: { harness, model: "gemini-4-neon" },
  });

  it("starts the run as the agent before anything is said, and tells it nothing", async () => {
    const session = create(PROJECT, null, "antigravity" as HarnessId, null, null, null, null, undefined, "integrated");
    await launch(session.key);
    expect(starts()[0].options.harnessAgent).toBeUndefined();
    workAs(session.key, fixer("antigravity" as HarnessId));
    await vi.waitFor(() => expect(starts()).toHaveLength(2));
    expect(starts()[1].options.harnessAgent).toBe("Fixer");
    await settled();
    send(session.key, "The cache is stale");
    await settled();
    expect(sends().at(-1)).toMatchObject({ id: handleOf(session.key), text: "The cache is stale" });
    expect(fake.calls.some((call) => call.method === "configure" && "model" in call.settings)).toBe(false);
  });

  it("starts a run partway through again as a resume as the agent, before the next message", async () => {
    const session = create(PROJECT, null, "antigravity" as HarnessId, null, null, null, null, undefined, "integrated");
    await launch(session.key);
    const handle = handleOf(session.key)!;
    send(session.key, "first");
    fake.turn(handle, "done");
    await settled();
    workAs(session.key, fixer("antigravity" as HarnessId));
    await settled();
    expect(starts()).toHaveLength(1);
    send(session.key, "next");
    await vi.waitFor(() => expect(sends().at(-1)?.text).toBe("next"));
    expect(starts()).toHaveLength(2);
    expect(starts()[1].options).toMatchObject({ session: byKey(session.key)!.id, harnessAgent: "Fixer" });
    expect(sends().at(-1)!.id).not.toBe(handle);
    const notes = conversationOf(session.key).entries.flatMap((entry) => (entry.kind === "note" ? [entry.text] : []));
    expect(notes).toContain('Antigravity CLI started again on this conversation as its agent "Fixer".');
    // Once started as it, the run is the agent's: no further start.
    fake.turn(handleOf(session.key)!, "ok");
    await settled();
    send(session.key, "and again");
    await settled();
    expect(starts()).toHaveLength(2);
  });

  it("starts a terminal of its harness as the agent", async () => {
    const row = create(PROJECT, null, "antigravity" as HarnessId, null, null, null, null, undefined, "terminal");
    startAs(row.key, fixer("antigravity" as HarnessId), null);
    await launchTerminal(row.key, 80, 24, () => {});
    expect(pty.spawned.at(-1)).toMatchObject({ agent: "antigravity", harnessAgent: "Fixer" });
    const plain = create(PROJECT, null, "antigravity" as HarnessId, null, null, null, null, undefined, "terminal");
    await launchTerminal(plain.key, 80, 24, () => {});
    expect((pty.spawned.at(-1) as { harnessAgent?: string }).harnessAgent).toBeUndefined();
  });

  it("is told to a session on another harness as any other agent is", async () => {
    const { session } = await started();
    workAs(session.key, fixer("antigravity" as HarnessId));
    await settled();
    expect(starts()).toHaveLength(1);
    send(session.key, "The cache is stale");
    await settled();
    expect(sends().at(-1)!.text).toMatch(/^From Chord, not the user: from this message on, work as the agent "Fixer"/);
  });
});

describe("the agent's own settings a run starts on", () => {
  const starts = () => fake.calls.flatMap((call) => (call.method === "start" ? [call.options] : []));
  const SPEED = {
    key: "speed",
    name: "Speed",
    value: "priority",
    default: "default",
    unchosen: "default",
    chosen: "priority",
    choices: [
      { value: "default", name: "Standard", description: null },
      { value: "priority", name: "Fast", description: null },
    ],
  };

  it("takes those the conversation last ran with, taken up again", async () => {
    const { key, handle } = await started();
    expect(starts().at(-1)!.agentSettings).toBeUndefined();
    fake.emit(handle, { type: "agentSettings", settings: [SPEED] });
    await vi.waitFor(() => expect(conversationOf(key).agentSettings).toEqual([SPEED]));
    const id = byKey(key)!.id!;
    expect(ranOn(id, "claude-code")?.agentSettings).toEqual({ speed: "priority" });
    fake.end(handle, true);
    close(key);
    await started({ resumedFrom: id });
    expect(starts().at(-1)).toMatchObject({ session: id, agentSettings: { speed: "priority" } });
  });

  it("keeps a default chosen over an earlier value, and nothing the configuration sets", async () => {
    const { key, handle } = await started();
    const id = byKey(key)!.id!;
    const { chosen: _, ...configured } = SPEED;
    fake.emit(handle, { type: "agentSettings", settings: [{ ...configured, unchosen: "priority" }] });
    await vi.waitFor(() => expect(conversationOf(key).agentSettings).toHaveLength(1));
    expect(ranOn(id, "claude-code")?.agentSettings ?? {}).toEqual({});
    const standard = { ...SPEED, value: "default", chosen: "default" };
    fake.emit(handle, { type: "agentSettings", settings: [standard] });
    await vi.waitFor(() => expect(conversationOf(key).agentSettings).toEqual([standard]));
    fake.end(handle, true);
    close(key);
    await started({ resumedFrom: id });
    expect(starts().at(-1)).toMatchObject({ session: id, agentSettings: { speed: "default" } });
  });

  it("takes none last chosen for a conversation gone on with that chose none", async () => {
    adoptLastChosen({ "claude-code": { agentSettings: { speed: "priority" } } });
    try {
      await started({ resumedFrom: "never-kept" });
      expect(starts().at(-1)!.agentSettings).toBeUndefined();
    } finally {
      resetLastChosen();
    }
  });

  it("takes those last chosen for the agent on a new session, never on one given a prompt", async () => {
    adoptLastChosen({ "claude-code": { agentSettings: { speed: "priority" } } });
    try {
      await started();
      expect(starts().at(-1)!.agentSettings).toEqual({ speed: "priority" });
      await started({ prompt: "Go." });
      expect(starts().at(-1)!.agentSettings).toBeUndefined();
    } finally {
      resetLastChosen();
    }
  });
});
