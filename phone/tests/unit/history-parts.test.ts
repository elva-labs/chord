import { afterEach, expect, test, vi } from "vitest";
import { Talk } from "../../src/talk.svelte";
import { joinHistory, type ReadHistory } from "../../src/historyParts";
import { clearOutboxes, outboxOf } from "../../src/outbox.svelte";
import { NOT_RUNNING } from "../../src/phone";
import { fakePhone } from "./fakePhone";

function part(n: number, before = n > 0): ReadHistory {
  return { cut: before, items: [
    { at: n * 10, event: { type: "message", message: `m${n}`, state: "sent", error: null, text: `Question ${n}`, images: [] } },
    { at: n * 10 + 1, event: { type: "turnStarted", messages: [`m${n}`] } },
    { at: n * 10 + 2, event: { type: "text", block: `b${n}`, parent: null, text: `Answer ${n}`, done: true } },
    { at: n * 10 + 3, event: { type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: null, usage: null } },
  ], part: { ids: [0,1,2,3].map(i => `${n}:${i}`), before, after: false, missing: false, shortened: false } };
}
const talks: Talk[] = [];
afterEach(() => { talks.splice(0).forEach(t => t.close()); clearOutboxes(); });
function setup() {
  const fake = fakePhone();
  fake.answerCall("integrated_snapshot", () => { throw { message: NOT_RUNNING }; });
  const talk = new Talk(fake.phone, "m", "s"); talks.push(talk);
  return { fake, talk };
}
const questions = (talk: Talk) => talk.conversation.entries.filter(e => e.kind === "user").map(e => talk.conversation.messages[e.message].text);

test("tail, earlier turns and reconnect join once with the right cursors", async () => {
  const { fake, talk } = setup();
  fake.answerCall("integrated_history", ({ part: request }) => {
    const cursor = request as { before?: string; after?: string };
    if (cursor.before) { expect(cursor.before).toBe("2:0"); return part(1); }
    if (cursor.after) { expect(cursor.after).toBe("2:3"); return part(3); }
    return part(2);
  });
  await talk.open(); expect(questions(talk)).toEqual(["Question 2"]);
  await talk.earlier(); expect(questions(talk)).toEqual(["Question 1", "Question 2"]);
  await talk.retry(); expect(questions(talk)).toEqual(["Question 1", "Question 2", "Question 3"]);
});

test("a drop in an earlier read retains both the thread and the cursor", async () => {
  const { fake, talk } = setup(); let dropped = true;
  fake.answerCall("integrated_history", ({ part: request }) => {
    if ((request as {before?: string}).before) { if (dropped) throw new Error("away"); return part(0); }
    return part(1);
  });
  await talk.open(); const shown = talk.conversation;
  await talk.earlier(); expect(talk.conversation).toBe(shown); expect(talk.hasEarlier).toBe(true);
  dropped = false; await talk.earlier(); expect(questions(talk)).toEqual(["Question 0", "Question 1"]);
});

test("a rewind or compaction that forgot the cursor replaces the thread", async () => {
  const { fake, talk } = setup(); let rewind = false;
  fake.answerCall("integrated_history", () => { const read = part(rewind ? 0 : 2); read.part!.missing = rewind; return read; });
  await talk.open(); rewind = true; await talk.retry();
  expect(questions(talk)).toEqual(["Question 0"]); expect(talk.hasEarlier).toBe(false);
});

test("an unread part never makes a held outgoing message look unsent", async () => {
  const { fake, talk } = setup(); const outbox = outboxOf("m", "s");
  const { relaySnapshot } = await import("../conversations");
  fake.answerCall("integrated_snapshot", () => relaySnapshot(false));
  fake.answerCall("integrated_send", () => null);
  await fake.phone.conversationFollow("m", "s");
  await outbox.send(fake.phone, "old", "Older than this part", [], 0);
  fake.answerCall("integrated_history", () => part(2)); await talk.open();
  expect(outbox.unsent[0]).toMatchObject({ state: "held", error: null });
  expect(talk.conversation.messages.old.state).toBe("sent");
});

test("whole replies from an older desktop retain the whole-read behaviour", async () => {
  const { fake, talk } = setup(); const { part: _part, ...whole } = part(0);
  fake.answerCall("integrated_history", () => whole); await talk.open();
  expect(talk.hasEarlier).toBe(false); expect(questions(talk)).toEqual(["Question 0"]);
});

test("an overlapping in-progress turn replaces its suffix", () => {
  const kept = joinHistory(part(0), part(1), "after");
  const read = part(1); read.items[2] = { ...read.items[2], event: { type: "text", block: "b1", parent: null, text: "Updated", done: true } };
  expect(joinHistory(kept, read, "after").items).toHaveLength(8);
});

test("kept history opens offline without waiting for any machine call", async () => {
  const { fake, talk } = setup();
  fake.phone.historyCache = vi.fn(async () => part(1));
  fake.phone.conversationFollow = vi.fn(() => new Promise<number>(() => {}));
  void talk.open();
  await vi.waitFor(() => expect(talk.phase).toBe("open"));
  expect(questions(talk)).toEqual(["Question 1"]); expect(talk.asLastRead).toBe(true);
});
