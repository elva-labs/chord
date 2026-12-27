import { GOING_ON_HEAD, GOING_ON_END } from "$lib/instructions";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { CANT_TELL, MAY_ARRIVE, Outbox, clearOutboxes, outboxOf, type TakenStates } from "../../src/outbox.svelte";
import { lock } from "../../src/gate.svelte";
import { Talk } from "../../src/talk.svelte";
import { NOT_RUNNING, type SessionsList } from "../../src/phone";
import { fakePhone } from "./fakePhone";

const UP: SessionsList = { inAccount: true, relay: { state: "connected" }, sessions: [], machines: [{ device: "m", name: "Studio", platform: "linux", state: "online", lastSeen: 0, follows: "held" }] };
const ID = "11111111-1111-4111-8111-111111111111";
const LAGS = { cut: false, items: [] };
const boxes: Outbox[] = [];
const box = () => { const b = new Outbox("m", "s"); boxes.push(b); return b; };
beforeEach(() => { vi.useFakeTimers(); vi.setSystemTime(1_766_472_480_000); clearOutboxes(); });
afterEach(() => { for (const b of boxes.splice(0)) b.clear(); clearOutboxes(); lock.state = "starting"; vi.useRealTimers(); });

/** A computer that keeps `states`, or one from before it did. */
async function computer(states: TakenStates | null, running = true) {
  const fake = fakePhone();
  fake.setSessions(UP);
  await fake.phone.conversationFollow("m", "s");
  let runs = running;
  fake.answerCall("integrated_snapshot", () => {
    if (!runs) throw { message: NOT_RUNNING };
    return { run: "new", instance: "boot-2", messages: [] };
  });
  fake.answerCall("integrated_history", () => LAGS);
  fake.answerCall("integrated_taken", () => {
    if (states === null) throw { message: "no such method: integrated_taken", refused: true };
    return { states };
  });
  fake.answerCall("sessions_held_resume", () => { runs = true; return { machine: "m", token: "s" }; });
  const sent: Record<string, unknown>[] = [];
  fake.answerCall("integrated_send", (params) => {
    if (!runs) throw { message: NOT_RUNNING };
    sent.push(params as Record<string, unknown>);
    if (states !== null && params.message as string in states) throw { message: "that message was sent already", refused: true };
  });
  return { fake, sent };
}

/** What a phone kept of a message whose answer was lost. */
function kept(state: "waiting" | "held") {
  const message = { id: ID, text: "Open a PR", images: [], state, error: null, alike: 0, doubtful: true, asked: false, at: 1_766_472_000_000, run: "old", instance: "boot-1" };
  return { machine: "m", token: "s", text: "", images: [], missingImages: false, unsent: [message], doubts: [] };
}

test("a message says when it was written, however late it goes", async () => {
  const { fake, sent } = await computer({});
  const written = Date.now();
  fake.setSessions({ ...UP, machines: [{ ...UP.machines[0], state: "asleep", follows: "away" }] } as SessionsList);
  void box().send(fake.phone, ID, "Open a PR", [], 0);
  await vi.advanceTimersByTimeAsync(3_600_000);
  expect(sent).toEqual([]);
  fake.setSessions(UP);
  await vi.advanceTimersByTimeAsync(3000);
  expect(sent).toEqual([{ message: ID, text: "Open a PR", images: [], written }]);
});

test.each(["given", "held", "handing"] as const)("a message the computer says is %s is not sent again, also where the history lags", async (state) => {
  const { fake, sent } = await computer({ [ID]: state });
  const b = box();
  b.restore(fake.phone, kept("held") as never);
  await vi.advanceTimersByTimeAsync(3000);
  expect(sent).toEqual([]);
  expect(b.unsent.map((message) => message.state)).toEqual(state === "given" ? [] : ["held"]);
});

test("a message the computer never had goes under the id it had", async () => {
  const { fake, sent } = await computer({});
  const b = box();
  b.restore(fake.phone, kept("waiting") as never);
  await vi.advanceTimersByTimeAsync(3000);
  expect(sent.map((params) => params.message)).toEqual([ID]);
});

test("a message that waits at a computer with no run has the session started and is counted once", async () => {
  const { fake, sent } = await computer({ [ID]: "held" }, false);
  const b = box();
  b.restore(fake.phone, kept("held") as never);
  await vi.advanceTimersByTimeAsync(3000);
  expect(fake.calls.filter((call) => call.method === "sessions_held_resume")).toHaveLength(1);
  expect(sent.map((params) => params.message)).toEqual([ID]);
  expect(b.unsent.map((message) => message.state)).toEqual(["held"]);
});

test.each(["passed", "refused"] as const)("a message the computer says was %s has its words here", async (state) => {
  const { fake, sent } = await computer({ [ID]: state });
  const b = box();
  b.restore(fake.phone, kept("held") as never);
  await vi.advanceTimersByTimeAsync(3000);
  expect(sent).toEqual([]);
  expect(b.unsent.map(({ state, doubtful }) => ({ state, doubtful }))).toEqual([{ state: "dropped", doubtful: false }]);
});

test.each(["passed", "refused", "unknown"] as const)("a message the history has under its id was read, though the computer says it was %s", async (state) => {
  const { fake, sent } = await computer({ [ID]: state });
  fake.answerCall("integrated_history", () => ({ cut: false, items: [{ at: 1, event: { type: "message", message: ID, text: "Open a PR", images: [], state: "sent", error: null } }] }));
  const b = box();
  b.restore(fake.phone, kept("held") as never);
  await vi.advanceTimersByTimeAsync(3000);
  expect(sent).toEqual([]);
  expect(b.unsent).toEqual([]);
});

// The core answers with these exact words.
test("the computer's words for a message it can't tell of do not say that it stopped", () => {
  expect(CANT_TELL).toBe("Chord can't tell whether the agent read the message");
});

test("a message the computer can't tell of is sent again only by the user, as another message", async () => {
  const { fake, sent } = await computer({ [ID]: "unknown" });
  const talk = new Talk(fake.phone, "m", "s");
  const b = outboxOf("m", "s");
  boxes.push(b);
  b.restore(fake.phone, kept("held") as never);
  await talk.open();
  await vi.advanceTimersByTimeAsync(3000);
  expect(sent).toEqual([]);
  expect(b.unsent.map(({ error, state }) => ({ error, state }))).toEqual([{ error: CANT_TELL, state: "dropped" }]);
  talk.retryMessage(ID);
  await vi.advanceTimersByTimeAsync(3000);
  expect(sent).toHaveLength(1);
  expect(sent[0].message).not.toBe(ID);
  expect(sent[0].text).toBe("Open a PR");
  talk.close();
});

test("a computer that keeps nothing is read by its history as before", async () => {
  const { fake, sent } = await computer(null);
  const b = box();
  b.restore(fake.phone, kept("held") as never);
  await vi.advanceTimersByTimeAsync(3000);
  expect(sent).toEqual([]);
  expect(b.unsent.map((message) => message.state)).toEqual(["dropped"]);
});

test.each(["", `${GOING_ON_HEAD}\nNotes\n${GOING_ON_END}\n\n`])("renumbered words behind a late note and optional briefing (%#)", async (briefing) => {
  const { fake, sent } = await computer(null);
  const note = "From Chord, not the user: the user wrote the message below on their phone at 07:48 (2025-12-23T07:48+01:00), 9 minutes before it reached you. Read it as said at that time. If what it asks is already done, answered or changed by something later, say so briefly and do not do it again. If you can't tell, ask before you do anything that is hard to undo.";
  fake.answerCall("integrated_history", () => ({ cut: false, items: [{ at: 1, event: { type: "message", message: "item-1", text: `${note}\n\n${briefing}Open a PR`, images: [], state: "sent", error: null } }] }));
  const b = box();
  b.restore(fake.phone, kept("waiting") as never);
  await vi.advanceTimersByTimeAsync(3000);
  expect(sent).toEqual([]);
  expect(b.unsent).toEqual([]);
});

// Issue #1038.

const LATER = "22222222-2222-4222-8222-222222222222";
const renumbered = (count: number) => ({ cut: false, items: Array.from({ length: count }, (_, at) => ({ at, event: { type: "message", message: `item-${at}`, text: "Go on", images: [], state: "sent", error: null } })) });

/** An earlier message that may still arrive, and a later one of the same
    words whose answer was lost, on a phone that starts again. */
function twins() {
  const later = { ...kept("waiting").unsent[0], id: LATER, text: "Go on" };
  return { ...kept("waiting"), unsent: [{ ...later, id: ID, state: "dropped", error: MAY_ARRIVE }, later] };
}

test.each([[0, [LATER], ["dropped", "held"]], [1, [], ["dropped", "dropped"]], [2, [], ["dropped"]]] as const)(
  "with the words of two messages %i times in a history that numbers its own, the later is sent %j",
  async (count, expected, states) => {
    const { fake, sent } = await computer(null);
    fake.answerCall("integrated_history", () => renumbered(count));
    const b = box();
    b.restore(fake.phone, twins() as never);
    await vi.advanceTimersByTimeAsync(3000);
    expect(sent.map((params) => params.message)).toEqual(expected);
    expect(b.unsent.map((message) => message.state)).toEqual(states);
    if (count === 1) expect(b.unsent[1]).toMatchObject({ asked: true });
  },
);

test("the words of a later message are not taken for an earlier one that may still arrive as the conversation is read", async () => {
  const { fake, sent } = await computer(null);
  fake.answerCall("integrated_history", () => renumbered(1));
  const b = box();
  b.restore(fake.phone, twins() as never);
  // The page reads the history before the later one is looked at.
  b.reconcile([], { history: renumbered(1) as never, waiting: [], taken: null });
  expect(b.unsent.map(({ id, error }) => ({ id, error }))).toEqual([{ id: ID, error: MAY_ARRIVE }, { id: LATER, error: null }]);
  await vi.advanceTimersByTimeAsync(3000);
  expect(sent).toEqual([]);
  expect(b.unsent[1]).toMatchObject({ id: LATER, state: "dropped", asked: true });
});

test("an earlier message that may still arrive stays once the later one of the same words is known to be taken", async () => {
  const { fake } = await computer(null);
  const b = box();
  const { unsent, ...rest } = twins();
  b.restore(fake.phone, { ...rest, unsent: [unsent[0]] } as never);
  void b.send(fake.phone, LATER, "Go on", [], 0);
  await vi.advanceTimersByTimeAsync(0);
  b.heard({ type: "turnStarted", messages: [LATER] } as never);
  b.reconcile([], { history: renumbered(1) as never, waiting: [], taken: null });
  expect(b.unsent.map(({ id, error }) => ({ id, error }))).toEqual([{ id: ID, error: MAY_ARRIVE }]);
  b.reconcile([], { history: renumbered(2) as never, waiting: [], taken: null });
  expect(b.unsent).toEqual([]);
});

test("a message the computer had is not called untaken where its words may be an earlier one's", async () => {
  const { fake } = await computer(null);
  const b = box();
  const { unsent, ...rest } = twins();
  b.restore(fake.phone, { ...rest, unsent: [unsent[0]] } as never);
  void b.send(fake.phone, LATER, "Go on", [], 0);
  await vi.advanceTimersByTimeAsync(0);
  expect(b.held).toEqual([LATER]);
  b.reconcile([LATER], { history: renumbered(1) as never, waiting: [], taken: null });
  expect(b.unsent[1]).toMatchObject({ id: LATER, state: "dropped", doubtful: true, error: "whether the agent took it is not known" });
});

test("a message removed while the history lags keeps its id through Undo and Try again", async () => {
  const { fake, sent } = await computer(null);
  // The run has it, and its history does not say so yet.
  fake.answerCall("integrated_snapshot", () => ({ run: "run", instance: "boot", messages: [] }));
  fake.answerCall("integrated_send", (params) => {
    sent.push(params as Record<string, unknown>);
    throw { message: "lost", unsure: true };
  });
  fake.answerCall("integrated_withdraw", () => { throw { message: "the agent took that message", refused: true }; });
  const talk = new Talk(fake.phone, "m", "s");
  const b = outboxOf("m", "s");
  boxes.push(b);
  await talk.open();
  void talk.send("Go on", [], ID);
  await vi.advanceTimersByTimeAsync(0);
  expect(b.unsent[0]).toMatchObject({ state: "waiting", doubtful: true });
  talk.removeMessage(ID);
  await vi.advanceTimersByTimeAsync(0);
  expect(b.unsent).toEqual([]);
  talk.undoRemoval();
  talk.retryMessage(ID);
  await vi.advanceTimersByTimeAsync(0);
  expect(sent.map((params) => params.message)).toEqual([ID, ID]);
  talk.close();
});

/** A computer the session left for `n`, which answers what `there` says of
    the message once it is up. */
async function moved(there: { up: boolean; states: TakenStates; moved?: Record<string, string> }) {
  const { fake, sent } = await computer({});
  const list = () => ({ ...UP, machines: [UP.machines[0], { ...UP.machines[0], device: "n", name: "Juniper", ...(there.up ? {} : { state: "asleep", follows: "away" }) }] }) as SessionsList;
  const tell = () => fake.setSessions(list());
  tell();
  await fake.phone.conversationFollow("n", "s");
  await fake.phone.conversationFollow("m", "s");
  const asked: string[] = [];
  fake.answerCall("integrated_snapshot", () => { throw { message: NOT_RUNNING }; });
  fake.answerCall("integrated_history", () => { throw { message: "That session is no longer on the machine." }; });
  fake.answerCall("integrated_taken", (_, of) => {
    asked.push(of!.machine);
    return of!.machine === "m" ? { states: { [ID]: "unknown" }, moved: { [ID]: "n" } } : { states: there.states, moved: there.moved ?? {} };
  });
  const [here, next] = [outboxOf("m", "s"), outboxOf("n", "s")];
  here.restore(fake.phone, kept("held") as never);
  await vi.advanceTimersByTimeAsync(3000);
  return { fake, sent, here, next, asked, tell };
}
const stands = (b: Outbox) => b.unsent.map(({ id, state, error }) => ({ id, state, error }));
const HELD = [{ id: ID, state: "held", error: null }];

test("a message that went along with its session is kept until the computer the session is on says what became of it", async () => {
  const there = { up: false, states: {} as TakenStates };
  const { here, next, asked, sent, tell } = await moved(there);
  expect(stands(here)).toEqual([]);
  expect(stands(next)).toEqual(HELD);
  await vi.advanceTimersByTimeAsync(3_600_000);
  expect(stands(next)).toEqual(HELD);
  expect(asked).not.toContain("n");
  // It took the session and not yet what came along.
  there.up = true;
  tell();
  await vi.advanceTimersByTimeAsync(120_000);
  expect(asked).toContain("n");
  next.reconcile([ID], { history: LAGS as never, waiting: [], taken: {} });
  expect(stands(next)).toEqual(HELD);
  there.states = { [ID]: "given" };
  await vi.advanceTimersByTimeAsync(60_000);
  expect(stands(next)).toEqual([]);
  expect(sent).toEqual([]);
});

test.each([["refused", "the agent did not take it"], ["unknown", CANT_TELL]] as const)("a message the computer it went to says was %s is not said to be taken", async (state, error) => {
  const { here, next } = await moved({ up: true, states: { [ID]: state } });
  expect(stands(here)).toEqual([]);
  expect(stands(next)).toEqual([{ id: ID, state: "dropped", error }]);
});

test("a message the computer it went to never knows does not wait for good", async () => {
  const { next } = await moved({ up: true, states: {} });
  expect(stands(next)).toEqual(HELD);
  await vi.advanceTimersByTimeAsync(12 * 60_000);
  expect(stands(next)).toEqual([{ id: ID, state: "dropped", error: CANT_TELL }]);
});

test("the time a computer is away does not count as time it does not know the message", async () => {
  const there = { up: true, states: {} as TakenStates };
  const { next, tell } = await moved(there);
  for (let round = 0; round < 3; round += 1) {
    await vi.advanceTimersByTimeAsync(3 * 60_000);
    there.up = false;
    tell();
    await vi.advanceTimersByTimeAsync(3_600_000);
    there.up = true;
    tell();
  }
  expect(stands(next)).toEqual(HELD);
  await vi.advanceTimersByTimeAsync(12 * 60_000);
  expect(stands(next)).toEqual([{ id: ID, state: "dropped", error: CANT_TELL }]);
});

test("the time the app is suspended does not count as time the computer does not know the message", async () => {
  const { next } = await moved({ up: true, states: {} });
  vi.setSystemTime(Date.now() + 3_600_000);
  await vi.advanceTimersByTimeAsync(3 * 60_000);
  expect(stands(next)).toEqual(HELD);
});

test("a message that went on with its session once more is asked about there", async () => {
  const { next } = await moved({ up: true, states: { [ID]: "unknown" }, moved: { [ID]: "o" } });
  expect(stands(next)).toEqual([]);
  expect(stands(outboxOf("o", "s"))).toEqual(HELD);
});

test("a message that went along is still asked about after the app was closed", async () => {
  const there = { up: false, states: { [ID]: "given" } as TakenStates };
  const { fake, next, tell } = await moved(there);
  const saved = JSON.parse(JSON.stringify(next.saved()));
  clearOutboxes();
  const again = outboxOf("n", "s");
  again.restore(fake.phone, saved);
  await vi.advanceTimersByTimeAsync(5000);
  expect(stands(again)).toEqual(HELD);
  there.up = true;
  tell();
  await vi.advanceTimersByTimeAsync(60_000);
  expect(stands(again)).toEqual([]);
});

test("a message taken back as it went along is taken back where it went", async () => {
  const there = { up: false, states: {} as TakenStates };
  const { fake, here, next, tell } = await moved(there);
  expect(stands(here)).toEqual([]);
  const withdrawn: string[] = [];
  fake.answerCall("integrated_withdraw", (_, of) => { withdrawn.push(of!.machine); });
  await fake.phone.conversationFollow("n", "s");
  // As one that was left in the account, whose take-back was under way.
  fake.phone.mail = async () => "taken";
  const [message] = JSON.parse(JSON.stringify(next.saved())).unsent;
  clearOutboxes();
  const again = outboxOf("n", "s");
  there.up = true;
  tell();
  again.restore(fake.phone, { ...kept("held"), machine: "n", unsent: [{ ...message, mail: { from: "phone", written: 1, reached: "computer", tried: true, back: true } }] } as never);
  await vi.advanceTimersByTimeAsync(3000);
  expect(withdrawn).toEqual(["n"]);
  expect(again.unsent).toEqual([]);
  expect(again.text).toBe("Open a PR");
});
