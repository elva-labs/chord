import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { flushSync } from "svelte";
import { render, waitFor } from "@testing-library/svelte";
import App from "../../src/App.svelte";
import { Outbox, clearOutboxes, followOutgoing, outboxOf, savedOutboxes } from "../../src/outbox.svelte";
import { followGate, lock } from "../../src/gate.svelte";
import { Talk, closeTalk } from "../../src/talk.svelte";
import { AWAY, LOCKED, NOT_RUNNING, type SessionsList } from "../../src/phone";
import { resetPairing } from "../../src/pairing.svelte";
import { resetSessions } from "../../src/sessions.svelte";
import { fakePhone } from "./fakePhone";

const UP: SessionsList = { inAccount: true, relay: { state: "connected" }, sessions: [], machines: [{ device: "m", name: "Studio", platform: "linux", state: "online", lastSeen: 0, follows: "held" }] };
const DOWN: SessionsList = { ...UP, machines: [{ ...UP.machines[0], state: "asleep", follows: "synced" }] } as SessionsList;
const ID = "11111111-1111-4111-8111-111111111111";
const boxes: Outbox[] = [];
const box = () => { const b = new Outbox("m", "s"); boxes.push(b); return b; };
beforeEach(() => { vi.useFakeTimers(); clearOutboxes(); });
afterEach(() => { for (const b of boxes.splice(0)) b.clear(); closeTalk(); clearOutboxes(); resetSessions(); resetPairing(); lock.state = "starting"; delete window.__CHORD_PHONE__; vi.useRealTimers(); });
const sends = (fake: ReturnType<typeof fakePhone>) => fake.calls.filter((c) => c.method === "integrated_send").length;
const empty = { cut: false, items: [] };

test("6 pressed send, the lock refuses the follow: the words are in the sealed copy", async () => {
  const fake = fakePhone(); fake.setSessions(UP);
  const unfollow = followGate(fake.phone); await vi.advanceTimersByTimeAsync(0); // locked
  const real = fake.phone.conversationFollow;
  fake.phone.conversationFollow = async (m, t) => { if (lock.state !== "open") throw { message: LOCKED }; return real(m, t); };
  const talk = new Talk(fake.phone, "m", "s");
  void talk.send("A long message"); // the composer clears its field here
  await vi.advanceTimersByTimeAsync(1000);
  const saved = savedOutboxes(); unfollow(); talk.close();
  expect(saved).toContain("A long message");
});


test("Talk refreshes connection state after an unlock with no sessions event", async () => {
  const { following } = await import("../../src/sessions.svelte");
  const { relaySnapshot } = await import("../conversations");
  const fake = fakePhone(); let list = DOWN;
  following.list = DOWN;
  fake.phone.sessions = vi.fn(async () => list);
  fake.answerCall("integrated_snapshot", () => relaySnapshot(false));
  fake.answerCall("integrated_history", () => empty);
  const talk = new Talk(fake.phone, "m", "s"); await talk.open();
  expect(fake.calls).toEqual([]);
  fake.tell({ state: "locked", ask: false }); list = UP;
  fake.tell({ state: "open", ask: false });
  await vi.advanceTimersByTimeAsync(0);
  expect(talk.phase).toBe("open");
  expect(fake.phone.sessions).toHaveBeenCalled(); talk.close();
});

test("sending uses the admitted destination without changing the follow", async () => {
  const fake = fakePhone(); fake.setSessions(UP);
  fake.phone.conversationFollow = vi.fn(async () => { throw { message: "follow refused" }; });
  const talk = new Talk(fake.phone, "m", "s");
  await talk.send("Keep this despite a refused follow");
  expect(outboxOf("m", "s").unsent[0]).toMatchObject({ text: "Keep this despite a refused follow", state: "held" });
  expect(savedOutboxes()).toContain("Keep this despite a refused follow"); talk.close();
});

test("taking back during a retry waits for machine withdrawal before drafting", async () => {
  const { relaySnapshot } = await import("../conversations");
  const fake = fakePhone(); fake.setSessions(UP);
  fake.answerCall("integrated_snapshot", () => relaySnapshot(false));
  fake.answerCall("integrated_history", () => empty);
  let attempts = 0;
  let accept!: () => void; let withdraw!: () => void;
  fake.answerCall("integrated_send", () => { if (++attempts === 1) throw { message: AWAY }; return new Promise<void>((done) => { accept = done; }); });
  fake.answerCall("integrated_withdraw", () => new Promise<void>((done) => { withdraw = done; }));
  const talk = new Talk(fake.phone, "m", "s"); await talk.open();
  const sending = talk.send("Withdraw this retry"); await vi.advanceTimersByTimeAsync(2000);
  const outbox = outboxOf("m", "s"); const message = talk.conversation.messages[outbox.unsent[0].id];
  expect(message.state).toBe("sending");
  const taking = talk.takeBack(message); await vi.advanceTimersByTimeAsync(0);
  expect(outbox.text).toBe(""); expect(outbox.unsent).toHaveLength(1);
  accept(); await sending; withdraw(); await taking;
  expect(fake.calls.filter((call) => call.method === "integrated_withdraw")).toHaveLength(1);
  expect(outbox.text).toBe("Withdraw this retry"); expect(outbox.unsent).toEqual([]);
  expect(talk.conversation.messages[message.id]).toBeUndefined(); talk.close();
});

test("a restored held message is withdrawn at the machine before its words return", async () => {
  const { relaySnapshot } = await import("../conversations");
  const fake = fakePhone(); fake.setSessions(UP); await fake.phone.conversationFollow("m", "s");
  const receipt = { message: ID, state: "queued", error: null, text: "Held elsewhere", images: [] };
  fake.answerCall("integrated_snapshot", () => ({ ...relaySnapshot(false), messages: [receipt] }));
  fake.answerCall("integrated_history", () => empty);
  const outbox = outboxOf("m", "s");
  outbox.restore(fake.phone, { machine: "m", token: "s", text: "", images: [], missingImages: false, doubts: [], unsent: [{ id: ID, text: "Held elsewhere", images: [], state: "held", error: null, alike: 0, doubtful: false, asked: false, missingImages: false }] });
  const talk = new Talk(fake.phone, "m", "s"); await talk.open(); await vi.advanceTimersByTimeAsync(0);
  let finish!: () => void;
  fake.answerCall("integrated_withdraw", () => new Promise<void>((done) => { finish = done; }));
  const taking = talk.takeBack(talk.conversation.messages[ID]); await vi.advanceTimersByTimeAsync(0);
  expect(outbox.text).toBe(""); finish(); await taking;
  expect(outbox.text).toBe("Held elsewhere"); expect(sends(fake)).toBe(0); talk.close();
});

test("a withdrawal refusal never copies a possibly taken message into the composer", async () => {
  const { relaySnapshot } = await import("../conversations");
  const fake = fakePhone(); fake.setSessions(UP);
  fake.answerCall("integrated_snapshot", () => relaySnapshot(false)); fake.answerCall("integrated_history", () => empty);
  fake.answerCall("integrated_send", () => null); fake.answerCall("integrated_withdraw", () => { throw { message: "the agent took it" }; });
  const talk = new Talk(fake.phone, "m", "s"); await talk.open(); await talk.send("Already taken");
  const outbox = outboxOf("m", "s");
  await expect(talk.takeBack(talk.conversation.messages[outbox.unsent[0].id])).rejects.toMatchObject({ message: "the agent took it" });
  expect(outbox.text).toBe(""); expect(talk.answerNotice).toBe("the agent took it"); talk.close();
});

test("a late unlock snapshot cannot pause a follow that has already returned", async () => {
  const { following } = await import("../../src/sessions.svelte");
  const fake = fakePhone();
  following.list = DOWN;
  let resolve!: (list: SessionsList) => void;
  const snapshot = new Promise<SessionsList>(done => { resolve = done; });
  fake.phone.sessions = vi.fn(async () => snapshot).mockResolvedValueOnce(DOWN);
  fake.answerCall("integrated_history", () => empty);
  fake.answerCall("integrated_snapshot", () => { throw { message: NOT_RUNNING }; });
  const talk = new Talk(fake.phone, "m", "s");
  await talk.open();
  fake.tell({ state: "locked", ask: false });
  fake.tell({ state: "open", ask: false });
  fake.setSessions(UP);
  await vi.advanceTimersByTimeAsync(0);
  resolve(DOWN);
  await vi.advanceTimersByTimeAsync(0);
  const reads = () => fake.calls.filter(call => call.method === "integrated_history").length;
  const before = reads();
  await talk.retry();
  expect(reads()).toBe(before + 1);
  talk.close();
});

test("a return during the saved read reaches the new conversation without another event", async () => {
  const { following } = await import("../../src/sessions.svelte");
  const fake = fakePhone();
  following.list = DOWN;
  fake.setSessions(DOWN);
  fake.phone.historyCache = async () => {
    fake.setSessions(UP);
    return null;
  };
  fake.answerCall("integrated_history", () => empty);
  fake.answerCall("integrated_snapshot", () => { throw { message: NOT_RUNNING }; });
  const talk = new Talk(fake.phone, "m", "s");
  await talk.open();
  await vi.advanceTimersByTimeAsync(0);
  expect(talk.phase).toBe("open");
  expect(fake.phone.conversationFollow).toHaveBeenCalledTimes(1);
  talk.close();
});

for (const changed of ["instance", "request", "content", "legacy"]) {
  test(`a delayed permission cannot authorize a different request or uncertain identity: ${changed}`, async () => {
    const { relaySnapshot, ASKS_TO_RUN } = await import("../conversations");
    const fake = fakePhone();
    fake.setSessions(UP);
    const snapshot = { ...relaySnapshot(), instance: changed === "legacy" ? null : "boot", requests: [ASKS_TO_RUN] };
    fake.answerCall("integrated_history", () => empty);
    fake.answerCall("integrated_snapshot", () => snapshot);
    const talk = new Talk(fake.phone, "m", "s");
    await talk.open();
    fake.setSessions(DOWN);
    await talk.answer(ASKS_TO_RUN.request, "allow");
    if (changed === "instance") snapshot.instance = "other";
    if (changed === "content") snapshot.requests = [{ ...ASKS_TO_RUN, input: { command: "different" } }];
    if (changed === "request") snapshot.requests = [{ ...ASKS_TO_RUN, request: "other" }];
    fake.setSessions(UP);
    await vi.advanceTimersByTimeAsync(0);
    expect(fake.calls.filter(c => c.method === "integrated_answer")).toEqual([]);
    expect(talk.conversation.open[0].answering).toBeFalsy();
    talk.close();
  });
}

test("a retained held row cannot send until the relay returns", async () => {
  const fake = fakePhone();
  fake.setSessions({ ...UP, relay: { state: "waiting" } });
  await fake.phone.conversationFollow("m", "s");
  fake.answerCall("integrated_send", () => null);
  const outbox = box();
  void outbox.send(fake.phone, ID, "During a relay retry", [], 0);
  await vi.advanceTimersByTimeAsync(5000);
  expect(sends(fake)).toBe(0);
  fake.setSessions(UP);
  await vi.advanceTimersByTimeAsync(2000);
  expect(sends(fake)).toBe(1);
});

test("a queued secret stays out of storage and is cleared by a lock", async () => {
  const { relaySnapshot } = await import("../conversations");
  const fake = fakePhone();
  fake.setSessions(UP);
  fake.answerCall("integrated_history", () => empty);
  fake.answerCall("integrated_snapshot", () => ({ ...relaySnapshot(), instance: "boot", requests: [
    { type: "questionAsked", request: "q", call: null, parent: null, questions: [{ question: "Secret?", secret: true, options: [], other: true, multiple: false, header: null }] },
  ] }));
  const talk = new Talk(fake.phone, "m", "s");
  await talk.open();
  fake.setSessions(DOWN);
  await talk.reply("q", [["private answer"]]);
  expect(savedOutboxes()).not.toContain("private answer");
  fake.tell({ state: "locked", ask: false });
  fake.setSessions(UP);
  fake.tell({ state: "open", ask: false });
  await vi.advanceTimersByTimeAsync(0);
  expect(outboxOf("m", "s").waitingAnswers.size).toBe(0);
  expect(fake.calls.some(c => c.method === "integrated_reply")).toBe(false);
  expect(talk.conversation.open[0].answering).toBe(false);
  talk.close();
});

test("a streamed permission matches its fresh snapshot without the stream sequence", async () => {
  const { relaySnapshot, ASKS_TO_RUN } = await import("../conversations");
  const fake = fakePhone();
  fake.setSessions(UP);
  const snapshot = { ...relaySnapshot(), instance: "boot" };
  fake.answerCall("integrated_history", () => empty);
  fake.answerCall("integrated_snapshot", () => snapshot);
  fake.answerCall("integrated_answer", () => null);
  const talk = new Talk(fake.phone, "m", "s");
  await talk.open();
  fake.tellItem({ event: { ...ASKS_TO_RUN, id: "run-2", seq: 5 } });
  fake.setSessions(DOWN);
  await talk.answer(ASKS_TO_RUN.request, "allow");
  await talk.answer(ASKS_TO_RUN.request, "allow");
  snapshot.requests = [ASKS_TO_RUN];
  fake.setSessions(UP);
  const answers = () => fake.calls.filter(call => call.method === "integrated_answer");
  await vi.waitFor(() => expect(answers()).toHaveLength(1));
  await talk.retry();
  expect(answers()).toHaveLength(1);
  talk.close();
});
