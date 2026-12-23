import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { flushSync } from "svelte";
import { render, waitFor } from "@testing-library/svelte";
import App from "../../src/App.svelte";
import { Outbox, clearOutboxes, followOutgoing, outboxOf, savedOutboxes, deliveryDecision } from "../../src/outbox.svelte";
import { followGate, lock } from "../../src/gate.svelte";
import { Talk, closeTalk } from "../../src/talk.svelte";
import { AWAY, LOCKED, NOT_RUNNING, type SessionsList } from "../../src/phone";
import { resetPairing } from "../../src/pairing.svelte";
import { resetSessions } from "../../src/sessions.svelte";
import { fakePhone } from "./fakePhone";
import beta35 from "../fixtures/outgoing-beta35.json";

const UP: SessionsList = { inAccount: true, relay: { state: "connected" }, sessions: [], machines: [{ device: "m", name: "Studio", platform: "linux", state: "online", lastSeen: 0, follows: "held" }] };
const DOWN: SessionsList = { ...UP, machines: [{ ...UP.machines[0], state: "asleep", follows: "synced" }] } as SessionsList;
const ID = "11111111-1111-4111-8111-111111111111";
const boxes: Outbox[] = [];
const box = () => { const b = new Outbox("m", "s"); boxes.push(b); return b; };
beforeEach(() => { vi.useFakeTimers(); clearOutboxes(); });
afterEach(() => { for (const b of boxes.splice(0)) b.clear(); closeTalk(); clearOutboxes(); resetSessions(); resetPairing(); lock.state = "starting"; delete window.__CHORD_PHONE__; vi.useRealTimers(); });
const sends = (fake: ReturnType<typeof fakePhone>) => fake.calls.filter((c) => c.method === "integrated_send").length;
const empty = { cut: false, items: [] };

test("a lost image reply followed by a new run and text-only history does not send twice", async () => {
  const fake = fakePhone();
  fake.setSessions(UP);
  await fake.phone.conversationFollow("m", "s");
  fake.answerCall("integrated_snapshot", () => ({ run: sends(fake) ? "new" : "old", instance: "boot", messages: [] }));
  fake.answerCall("integrated_send", () => { if (sends(fake) === 1) throw { message: "lost", unsure: true }; });
  fake.answerCall("integrated_history", () => ({ cut: false, items: [{ at: 1, event: {
    type: "message", message: "item-1", text: "Check this", images: [], state: "sent", error: null,
  } }] }));
  const b = box();
  const delivery = b.send(fake.phone, ID, "Check this", [{ mediaType: "image/png", data: "AAAA" }], 0);
  await vi.advanceTimersByTimeAsync(2000);
  await delivery;
  expect(sends(fake)).toBe(1);
  expect(b.unsent).toEqual([]);
});

test.each([true, false])("Remove waits for withdrawal after a lost reply, confirmed %s", async confirmed => {
  const fake = fakePhone();
  fake.setSessions(UP);
  await fake.phone.conversationFollow("m", "s");
  fake.answerCall("integrated_send", () => { throw { message: "lost", unsure: true }; });
  let finish!: () => void;
  const reply = new Promise<void>(resolve => { finish = resolve; });
  fake.answerCall("integrated_withdraw", async () => {
    await reply;
    if (!confirmed) throw { message: "unreachable" };
  });
  const b = box();
  const images = [{ mediaType: "image/png", data: "AAAA" }];
  void b.send(fake.phone, ID, "", images, 0);
  await vi.advanceTimersByTimeAsync(0);
  const removal = b.requestRemoval(fake.phone, ID);
  await vi.advanceTimersByTimeAsync(3000);
  expect(fake.calls.filter(c => c.method === "integrated_withdraw")).toHaveLength(1);
  expect(b.undoable).toBeUndefined();
  expect(b.removed).toEqual([]);
  finish();
  await removal;
  expect(sends(fake)).toBe(1);
  if (confirmed) {
    expect(b.removed).toEqual([ID]);
    expect(b.undoable?.images).toEqual(images);
    expect(b.unsent).toEqual([]);
  } else {
    expect(b.undoable).toBeUndefined();
    expect(b.unsent[0]).toMatchObject({ state: "dropped", images, error: expect.stringContaining("may still arrive") });
  }
});

const TAKEN_ALREADY = { message: "the agent has taken the message already", refused: true };
const said = (text: string, message = "item-1") => ({ cut: false, items: [{ at: 1, event: { type: "message", message, text, images: [], state: "sent", error: null } }] });

test.each([
  ["never arrived", TAKEN_ALREADY, [], empty, "removed"],
  ["never arrived and nothing runs", { message: NOT_RUNNING }, null, empty, "removed"],
  ["is in the history", TAKEN_ALREADY, [], said("Look"), "settled"],
  ["has a taken receipt", TAKEN_ALREADY, [{ message: ID, state: "taken" }], empty, "settled"],
  ["is with the agent", TAKEN_ALREADY, [{ message: ID, state: "sent" }], empty, "held"],
  ["cannot be looked up", { message: NOT_RUNNING }, null, { cut: true, items: [] }, "uncertain"],
] as const)("a refused withdrawal of a message that %s", async (_, refusal, receipts, history, outcome) => {
  const fake = fakePhone();
  fake.setSessions(UP);
  await fake.phone.conversationFollow("m", "s");
  fake.answerCall("integrated_send", () => { throw { message: "lost", unsure: true }; });
  fake.answerCall("integrated_withdraw", () => { throw refusal; });
  fake.answerCall("integrated_snapshot", () => {
    if (receipts === null && sends(fake)) throw { message: NOT_RUNNING };
    return { run: "run", instance: "boot", messages: receipts ?? [] };
  });
  fake.answerCall("integrated_history", () => history);
  const b = box();
  const readAgain = vi.fn();
  b.shown = { failed() {}, starting() {}, started() {}, readAgain };
  void b.send(fake.phone, ID, "Look", [{ mediaType: "image/png", data: "AAAA" }], 0);
  await vi.advanceTimersByTimeAsync(0);
  await b.requestRemoval(fake.phone, ID);
  expect(b.removed).toEqual(outcome === "removed" ? [ID] : []);
  expect(b.unsent.map(item => item.state)).toEqual(outcome === "held" ? ["held"] : outcome === "uncertain" ? ["dropped"] : []);
  expect(readAgain).toHaveBeenCalledTimes(outcome === "settled" || outcome === "held" ? 1 : 0);
  if (outcome === "uncertain") {
    expect(b.unsent[0].error).toContain("may still arrive");
    await b.requestRemoval(fake.phone, ID);
    expect(b.unsent).toEqual([]);
    expect(b.removed).toEqual([ID]);
  }
  await vi.advanceTimersByTimeAsync(10_000);
  expect(sends(fake)).toBe(1);
});

test("a second Remove clears the message while the computer has yet to answer the first", async () => {
  const fake = fakePhone();
  fake.setSessions(UP);
  await fake.phone.conversationFollow("m", "s");
  fake.answerCall("integrated_send", () => { throw { message: "lost", unsure: true }; });
  let refuse!: (error: unknown) => void;
  fake.answerCall("integrated_withdraw", () => new Promise((_, reject) => { refuse = reject; }));
  const b = box();
  void b.send(fake.phone, ID, "Look", [], 0);
  await vi.advanceTimersByTimeAsync(0);
  const first = b.requestRemoval(fake.phone, ID);
  await vi.advanceTimersByTimeAsync(0);
  await b.requestRemoval(fake.phone, ID);
  expect(b.unsent).toEqual([]);
  refuse(TAKEN_ALREADY);
  await first;
  expect(b.unsent).toEqual([]);
  expect(b.removed).toEqual([ID]);
  expect(fake.calls.filter(c => c.method === "integrated_withdraw")).toHaveLength(1);
});

test("a failed removal save retries without another edit before offering Undo", async () => {
  const fake = fakePhone();
  let sealed = JSON.stringify(beta35);
  let refuse = true;
  fake.phone.outgoing = async words => {
    if (words === undefined) return sealed;
    if (refuse) throw new Error("storage full");
    sealed = words;
    return null;
  };
  const stop = followOutgoing(fake.phone);
  try {
    await vi.advanceTimersByTimeAsync(0);
    const saved = beta35.boxes[0];
    const b = outboxOf(saved.machine, saved.token);
    b.remove(ID);
    await vi.advanceTimersByTimeAsync(6000);
    expect(b.undoable).toBeUndefined();
    expect(JSON.parse(sealed).boxes[0].unsent.length).toBeGreaterThan(0);
    refuse = false;
    await vi.advanceTimersByTimeAsync(2000);
    expect(b.undoable?.id).toBe(ID);
    const restored = box();
    restored.restore(fake.phone, JSON.parse(sealed).boxes[0]);
    expect(restored.unsent).toEqual([]);
    expect(restored.removed).toContain(ID);
  } finally { stop(); }
});

test("beta.35 drops the empty image record and removes the caption before Undo expires", async () => {
  const fake = fakePhone();
  fake.setSessions(UP);
  let sealed = JSON.stringify(beta35);
  fake.phone.outgoing = async words => {
    if (words === undefined) return sealed;
    sealed = words;
    return null;
  };
  const stop = followOutgoing(fake.phone);
  try {
    await vi.advanceTimersByTimeAsync(0);
    const saved = beta35.boxes[0];
    const b = outboxOf(saved.machine, saved.token);
    expect(b.unsent).toHaveLength(1);
    expect(b.unsent[0]).toMatchObject({ state: "dropped", id: ID, text: saved.unsent[0].text });
    expect(b.remove(ID)).toBe(true);
    await vi.advanceTimersByTimeAsync(0);
    expect(JSON.parse(sealed).boxes[0].unsent).toEqual([]);
    expect(sealed).not.toContain(saved.unsent[0].text);
    expect(b.undoable?.id).toBe(ID);
    b.undoRemoval(fake.phone);
    await vi.advanceTimersByTimeAsync(0);
    expect(JSON.parse(sealed).boxes[0].unsent).toHaveLength(1);
    expect(b.unsent[0].at).toEqual(saved.unsent[0].at);
    b.remove(ID);
    await vi.advanceTimersByTimeAsync(5000);
    expect(b.undoable).toBeUndefined();
    b.undoRemoval(fake.phone);
    expect(b.unsent).toHaveLength(0);
    expect(sends(fake)).toBe(0);
  } finally { stop(); }
});

test.each([true, false])("removing a waiting photo stops its delivery, undo=%s", async undo => {
  const fake = fakePhone();
  fake.setSessions(DOWN);
  const b = box();
  const images = [{ mediaType: "image/png", data: "private" }];
  void b.send(fake.phone, ID, "", images, 0);
  await vi.advanceTimersByTimeAsync(0);
  expect(b.remove(ID)).toBe(true);
  expect(JSON.stringify(b.saved())).not.toContain("private");
  if (undo) b.undoRemoval(fake.phone);
  fake.setSessions(UP);
  await vi.advanceTimersByTimeAsync(5000);
  const delivered = fake.calls.filter(call => call.method === "integrated_send");
  expect(delivered.map(call => call.params.images)).toEqual(undo ? [images] : []);
});

test.each([true, false])("a restart after losing an image reply respects the receipt (%s) and sends the next photo once", async (received) => {
  const fake = fakePhone();
  fake.setSessions(UP);
  await fake.phone.conversationFollow("m", "s");
  const first = { data: "AAAA", mediaType: "image/png" };
  const second = { data: "BBBB", mediaType: "image/png" };
  const another = "22222222-2222-4222-8222-222222222222";
  const snapshot = { messages: [], run: "run", instance: "boot" };
  fake.answerCall("integrated_snapshot", () => snapshot);
  fake.answerCall("integrated_send", () => {
    fake.setSessions(DOWN);
    throw { message: "no answer", unsure: true };
  });
  const before = box();
  void before.send(fake.phone, ID, "Look", [first], 0);
  void before.send(fake.phone, another, "", [second], 0);
  await vi.advanceTimersByTimeAsync(0);
  expect(before.unsent.map(item => item.state)).toEqual(["waiting", "waiting"]);
  const saved = JSON.parse(JSON.stringify(before.saved()));
  before.clear();

  fake.answerCall("integrated_snapshot", () => ({
    ...snapshot, messages: received ? [{ message: ID, state: "taken" }] : [],
  }));
  fake.answerCall("integrated_history", () => empty);
  const sent: unknown[] = [];
  fake.answerCall("integrated_send", params => { sent.push(params); });
  const restored = box();
  restored.restore(fake.phone, saved);
  await vi.advanceTimersByTimeAsync(0);
  expect(restored.unsent.map(item => item.images)).toEqual([[first], [second]]);
  expect(sent).toEqual([]);
  fake.setSessions(UP);
  await vi.advanceTimersByTimeAsync(2000);
  expect(sent).toEqual([
    ...(received ? [] : [{ message: ID, text: "Look", images: [first], written: expect.any(Number) }]),
    { message: another, text: "", images: [second], written: expect.any(Number) },
  ]);
  restored.heard({ type: "turnStarted", messages: [ID, another] } as never);
  expect(restored.saved().unsent).toEqual([]);
  expect(restored.saved().doubts).toEqual([]);
});

test("a photo waiting for its first attempt is not settled by someone else's captionless picture", async () => {
  const fake = fakePhone();
  fake.setSessions(DOWN);
  const b = box();
  void b.send(fake.phone, ID, "", [{ mediaType: "image/png", data: "AAAA" }], 0);
  await vi.advanceTimersByTimeAsync(0);
  b.reconcile([], { waiting: [], history: { cut: false, items: [{ at: 1, event: {
    type: "message", message: "item-1", text: "", images: [{ mediaType: "image/png", data: "BBBB" }],
    state: "sent", error: null,
  } }] } });
  expect(b.unsent[0]).toMatchObject({ id: ID, state: "waiting" });
});

test("1 machine back while the app is locked: goes after unlock", async () => {
  const fake = fakePhone();
  let gate = "open"; let list = DOWN;
  const heard = new Set<(l: SessionsList) => void>();
  fake.phone.onSessions = async (l) => { heard.add(l); return () => void heard.delete(l); };
  fake.phone.sessions = vi.fn(async () => { if (gate !== "open") throw { message: LOCKED }; return list; });
  const b = box();
  void b.send(fake.phone, ID, "Hi", [], 0);
  await vi.advanceTimersByTimeAsync(0);
  expect(b.unsent[0].state).toBe("waiting");
  gate = "locked"; fake.tell({ state: "locked", ask: false }); list = UP; // Rust drops the event while locked
  await vi.advanceTimersByTimeAsync(1000);
  gate = "open"; fake.tell({ state: "open", ask: false }); await fake.phone.sessions(); // the page asks for the list as it opens
  await vi.advanceTimersByTimeAsync(3_600_000);
  expect(sends(fake)).toBe(1);
});


test("2 the machine's real words for a duplicate are not shown as not sent", async () => {
  const fake = fakePhone(); fake.setSessions(UP); await fake.phone.conversationFollow("m", "s");
  let n = 0;
  fake.answerCall("integrated_send", () => { if (++n === 1) throw { message: "no answer", unsure: true }; throw { message: "that message was sent already", refused: true }; });
  fake.answerCall("integrated_snapshot", () => ({ messages: [] }));
  fake.answerCall("integrated_history", () => empty);
  const b = box(); void b.send(fake.phone, ID, "Hi", [], 0);
  await vi.advanceTimersByTimeAsync(2000);
  expect(b.unsent[0]?.state).toBe("held");
});


test("7 a check answered after the lock is not a refusal", async () => {
  const fake = fakePhone(); fake.setSessions(UP); await fake.phone.conversationFollow("m", "s");
  let n = 0, s = 0;
  fake.answerCall("integrated_send", () => { if (++n === 1) throw { message: "no answer", unsure: true }; return null; });
  fake.answerCall("integrated_snapshot", () => { if (++s === 1) throw { message: "The command answered after Chord locked. Open it again to see what happened.", completed: true }; return { messages: [] }; });
  fake.answerCall("integrated_history", () => empty);
  const b = box(); void b.send(fake.phone, ID, "Hi", [], 0);
  await vi.advanceTimersByTimeAsync(10_000);
  expect(b.unsent[0].state).toBe("held");
});


test("8 an away answer that comes after the lock keeps waiting", async () => {
  const fake = fakePhone(); fake.setSessions(UP); await fake.phone.conversationFollow("m", "s");
  let n = 0;
  fake.answerCall("integrated_send", () => { if (++n === 1) throw { message: "The command answered after Chord locked. Open it again to see what happened." }; return null; });
  const b = box(); void b.send(fake.phone, ID, "Hi", [], 0);
  await vi.advanceTimersByTimeAsync(10_000);
  expect(b.unsent[0].state).toBe("held");
});


test("9 the session is gone for good: it says so", async () => {
  const fake = fakePhone(); fake.setSessions(UP); await fake.phone.conversationFollow("m", "s");
  fake.answerCall("integrated_send", () => { throw { message: NOT_RUNNING }; });
  fake.answerCall("sessions_held_resume", () => { throw { message: "That session is no longer on the machine." }; });
  const b = box(); void b.send(fake.phone, ID, "Hi", [], 0);
  await vi.advanceTimersByTimeAsync(600_000);
  expect(b.unsent[0].state).not.toBe("waiting");
});


test("10 a long conversation's undelivered message goes by itself", async () => {
  const fake = fakePhone(); fake.setSessions(UP); await fake.phone.conversationFollow("m", "s");
  let n = 0;
  fake.answerCall("integrated_send", () => { if (++n === 1) throw { message: "the connection closed", unsure: true }; return null; });
  fake.answerCall("integrated_snapshot", () => ({ messages: [], run: "r", instance: "desktop-1" }));
  fake.answerCall("integrated_history", () => ({ cut: true, items: [{ at: 1, event: { type: "message", message: "22222222-1111-4111-8111-111111111111", text: "Earlier" } }] }));
  const b = box(); void b.send(fake.phone, ID, "Hi", [], 0);
  await vi.advanceTimersByTimeAsync(10_000);
  expect(b.unsent[0].state).toBe("held");
});


test("11 taken back during the retry: not delivered as well", async () => {
  const fake = fakePhone(); fake.setSessions(UP); await fake.phone.conversationFollow("m", "s");
  let n = 0; let arrive = () => {};
  fake.answerCall("integrated_send", () => { if (++n === 1) throw { message: AWAY }; return new Promise((r) => (arrive = () => r(null))); });
  const b = box(); void b.send(fake.phone, ID, "Hi", [], 0);
  await vi.advanceTimersByTimeAsync(2000);
  expect(n).toBe(2);
  expect(b.unsent[0].state).toBe("sending");
  arrive();
});


test("12 written while away, taken under another id: not said untaken", async () => {
  const fake = fakePhone(); fake.setSessions(UP); await fake.phone.conversationFollow("m", "s");
  fake.answerCall("integrated_send", () => null);
  const b = box(); await b.send(fake.phone, ID, "Hi", [], -1);
  b.reconcile(b.held, { waiting: [], history: { cut: false, items: [{ at: 1, event: { type: "message", message: "item-7", text: "Hi" } }] } as never });
  expect(b.unsent[0]?.error ?? null).not.toBe("the agent did not take it");
});


test("13 a message the machine held, let go of meanwhile, is not sent by itself after a restart", async () => {
  const fake = fakePhone(); fake.setSessions(UP); await fake.phone.conversationFollow("m", "s");
  fake.answerCall("integrated_send", () => null);
  const b = box(); await b.send(fake.phone, ID, "Hi", [], 0);
  const saved = JSON.parse(JSON.stringify(b.saved()));
  fake.answerCall("integrated_snapshot", () => ({ messages: [] })); fake.answerCall("integrated_history", () => empty);
  const c = box(); c.restore(fake.phone, saved);
  await vi.advanceTimersByTimeAsync(5000);
  expect(sends(fake)).toBe(1);
});


test.each([
  ["taken", null, false, false, 0, "taken"],
  ["withdrawn", null, false, false, 0, "taken"],
  ["queued", null, false, false, 0, "held"],
  ["dropped", null, false, false, 0, "dropped"],
  [null, "taken", false, false, 0, "taken"],
  [null, "empty", true, false, 0, "dropped"],
  [null, "cut", false, true, 0, "retry"],
  [null, null, false, false, 0, "ask"],
  [null, "legacy", false, false, -1, "ask"],
  [null, "empty", false, false, 0, "retry"],
] as const)("delivery evidence row %s/%s/%s/%s/%s gives %s", (receipt, history, heldBefore, sameRun, alike, expected) => {
  const message = { id: ID, text: "Hi", images: [], state: "waiting" as const, error: null, alike, doubtful: true, asked: false, heldBefore };
  const items = history === "taken" ? [{ at: 1, event: { type: "turnStarted", messages: [ID] } }] : history === "legacy" ? [{ at: 1, event: { type: "message", message: "item-1", text: "Hi" } }] : [];
  expect(deliveryDecision(message, {
    waiting: receipt === null ? [] : [{ message: ID, state: receipt, error: null } as never],
    history: history === null ? null : { cut: history === "cut", items } as never,
  }, sameRun)).toBe(expected);
});

test("a desktop withdrawal receipt settles a restored held message without another send", async () => {
  const fake = fakePhone(); fake.setSessions(UP); await fake.phone.conversationFollow("m", "s");
  fake.answerCall("integrated_snapshot", () => ({ messages: [{ message: ID, state: "withdrawn" }] }));
  fake.answerCall("integrated_history", () => empty);
  const restored = box();
  restored.restore(fake.phone, { machine: "m", token: "s", text: "", images: [], missingImages: false, doubts: [], unsent: [{ id: ID, text: "Returned on desktop", images: [], state: "held", error: null, alike: 0, doubtful: false, asked: false, missingImages: false }] });
  await vi.advanceTimersByTimeAsync(0);
  expect(restored.unsent).toEqual([]); expect(sends(fake)).toBe(0); expect(restored.text).toBe("");
});

test("reattached images retain the original retry id across repeated restarts", async () => {
  const fake = fakePhone(); fake.setSessions(UP); await fake.phone.conversationFollow("m", "s");
  const words = box();
  words.restore(fake.phone, { machine: "m", token: "s", text: "", images: [], missingImages: false, doubts: [], unsent: [{ id: ID, text: "With this picture", images: [], state: "waiting", error: null, alike: 0, doubtful: true, asked: false, missingImages: true }] });
  const restored = box(); restored.restore(fake.phone, words.saved());
  const message = { id: ID, text: "With this picture", images: [] } as never;
  restored.putBack(message);
  expect(restored.idFor("With this picture", [{ data: "image", mediaType: "image/png" } as never])).toBe(ID);
  fake.answerCall("integrated_snapshot", () => ({ messages: [{ message: ID, state: "taken" }] }));
  await restored.send(fake.phone, ID, "With this picture", [{ data: "image", mediaType: "image/png" } as never], 0);
  expect(sends(fake)).toBe(0); expect(restored.unsent).toEqual([]);
});

test("a resumed run's ledger is used when its first message's reply is lost", async () => {
  const fake = fakePhone(); fake.setSessions(UP); await fake.phone.conversationFollow("m", "s");
  let runs = false, attempts = 0;
  fake.answerCall("integrated_snapshot", () => { if (!runs) throw { message: NOT_RUNNING }; return { messages: [], run: "new-run", instance: "same-desktop" }; });
  fake.answerCall("integrated_history", () => null);
  fake.answerCall("sessions_held_resume", () => { runs = true; return { machine: "m", token: "s" }; });
  fake.answerCall("integrated_send", () => { attempts++; if (!runs) throw { message: NOT_RUNNING }; if (attempts === 2) throw { message: "no answer", unsure: true }; return null; });
  const outbox = box(); const sent = outbox.send(fake.phone, ID, "After restart", [], 0);
  await vi.advanceTimersByTimeAsync(2000); await sent;
  expect(attempts).toBe(3); expect(outbox.unsent[0].state).toBe("held");
  expect(fake.calls.filter((call) => call.method === "integrated_send").every((call) => call.params.message === ID)).toBe(true);
});

test.each([
  ["held", 1, 2], ["held", 2, 1], ["taken", 1, 2], ["taken", 2, 1],
] as const)("with the first of two photos without words %s, %i in the history has the second go %i times", async (first, arrived, times) => {
  const fake = fakePhone();
  fake.setSessions(UP);
  await fake.phone.conversationFollow("m", "s");
  const another = "22222222-2222-4222-8222-222222222222";
  const attempts = () => fake.calls.filter(call => call.method === "integrated_send" && call.params.message === another).length;
  fake.answerCall("integrated_snapshot", () => ({ run: attempts() ? "new" : "old", instance: "boot", messages: [] }));
  fake.answerCall("integrated_history", () => ({ cut: false, items: Array.from({ length: arrived }, (_, n) => said("", `item-${n}`).items[0]) }));
  fake.answerCall("integrated_send", ({ message }) => { if (message === another && attempts() === 1) throw { message: "lost", unsure: true }; });
  const b = box();
  const photo = (data: string) => [{ mediaType: "image/png", data }];
  void b.send(fake.phone, ID, "", photo("AAAA"), 0);
  void b.send(fake.phone, another, "", photo("BBBB"), 0);
  await vi.advanceTimersByTimeAsync(0);
  if (first === "taken") b.heard({ type: "turnStarted", messages: [ID] } as never);
  await vi.advanceTimersByTimeAsync(2000);
  expect(attempts()).toBe(times);
});

test("reading one of two photos without words settles only the first", async () => {
  const fake = fakePhone();
  fake.setSessions(UP);
  await fake.phone.conversationFollow("m", "s");
  const another = "22222222-2222-4222-8222-222222222222";
  const b = box();
  await b.send(fake.phone, ID, "", [{ mediaType: "image/png", data: "AAAA" }], 0);
  await b.send(fake.phone, another, "", [{ mediaType: "image/png", data: "BBBB" }], 0);
  b.reconcile(b.held, { waiting: [], history: said("") as never });
  expect(b.unsent).toMatchObject([{ id: another, state: "dropped", images: [{ data: "BBBB" }] }]);
});
