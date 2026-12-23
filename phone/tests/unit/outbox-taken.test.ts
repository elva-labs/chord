import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { CANT_TELL, Outbox, clearOutboxes, type TakenStates } from "../../src/outbox.svelte";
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
  fake.setSessions({ ...UP, machines: [{ ...UP.machines[0], state: "asleep", follows: "synced" }] } as SessionsList);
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

test("a message the computer can't tell of is sent again only by the user, as another message", async () => {
  const { fake, sent } = await computer({ [ID]: "unknown" });
  const talk = new Talk(fake.phone, "m", "s");
  const { outboxOf } = await import("../../src/outbox.svelte");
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

test("words the harness renumbered are found behind the note on a late message", async () => {
  const { fake, sent } = await computer(null);
  const note = "From Chord, not the user: the user wrote the message below on their phone at 07:48 (2025-12-23T07:48+01:00), 9 minutes before it reached you. Read it as said at that time. If what it asks is already done, answered or changed by something later, say so briefly and do not do it again. If you can't tell, ask before you do anything that is hard to undo.";
  fake.answerCall("integrated_history", () => ({ cut: false, items: [{ at: 1, event: { type: "message", message: "item-1", text: `${note}\n\nOpen a PR`, images: [], state: "sent", error: null } }] }));
  const b = box();
  b.restore(fake.phone, kept("waiting") as never);
  await vi.advanceTimersByTimeAsync(3000);
  expect(sent).toEqual([]);
  expect(b.unsent).toEqual([]);
});
