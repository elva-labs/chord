import { afterEach, expect, test } from "vitest";
import { Talk } from "../../src/talk.svelte";
import { Conversation } from "$lib/conversation.svelte";
import type { ReadHistory } from "../../src/historyParts";
import { clearOutboxes, outboxOf } from "../../src/outbox.svelte";
import { NOT_RUNNING } from "../../src/phone";
import { relaySnapshot } from "../conversations";
import { fakePhone } from "./fakePhone";

type Items = ReadHistory["items"];
const turn = (n: number, extra: Items = []): Items => [
  { at: n * 10, event: { type: "message", message: `m${n}`, state: "sent", error: null, text: `Question ${n}`, images: [] } },
  { at: n * 10 + 1, event: { type: "turnStarted", messages: [`m${n}`] } },
  ...extra,
  { at: n * 10 + 5, event: { type: "text", block: `b${n}`, parent: null, text: `Answer ${n}`, done: true } },
  { at: n * 10 + 6, event: { type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: null, usage: null } },
];
const win = (all: Items, from: number, to: number): ReadHistory => ({
  items: all.slice(from, to), cut: from > 0,
  part: { cursor: to > 0 ? `i${to - 1}` : undefined, ids: all.slice(from, to).map((_, i) => `i${from + i}`), keys: all.slice(from, to).map((_, i) => `i${from + i}`), before: from > 0, after: to < all.length, missing: false, shortened: false },
});
const talks: Talk[] = [];
afterEach(() => { talks.splice(0).forEach((t) => t.close()); clearOutboxes(); });
function setup() {
  const fake = fakePhone();
  fake.answerCall("integrated_snapshot", () => { throw { message: NOT_RUNNING }; });
  const talk = new Talk(fake.phone, "m", "s"); talks.push(talk);
  return { fake, talk };
}
const shape = (c: Conversation) => c.entries.flatMap((e): string[] =>
  e.kind === "user" ? [`user ${c.messages[e.message].text}`] : e.kind === "agent" ? e.parts.map((p) => p.kind === "text" ? `text ${p.text}` : p.kind) : [e.kind]);

const doubled: [string, Items][] = [
  ["a plan", [{ at: 22, event: { type: "plan", call: null, parent: null, text: "The plan", steps: [] } }]],
  ["a compaction", [{ at: 22, event: { type: "compacted", reason: "auto", tokensBefore: 9, tokensAfter: 1 } as never }]],
  ["a notice", [{ at: 22, event: { type: "notice", level: "info", message: "Note" } }]],
  ["a review", [{ at: 22, event: { type: "reviewStarted", target: "x" } }, { at: 23, event: { type: "reviewed", review: "Fine" } }]],
];
for (const [name, extra] of doubled) test(`${name} stands once after earlier parts are read`, async () => {
  const { fake, talk } = setup();
  const all = [...turn(0), ...turn(1), ...turn(2, extra)];
  fake.answerCall("integrated_history", ({ part }) => {
    const { before } = part as { before?: string };
    if (!before) return win(all, 8, all.length);
    const at = Number(before.slice(1)); return win(all, at - 4, at);
  });
  await talk.open(); await talk.earlier(); await talk.earlier();
  const whole = new Conversation(); whole.lay({ items: all, cut: false }, null);
  expect(shape(talk.conversation)).toEqual(shape(whole));
});

test("a conversation first read empty still tells that earlier parts are unread", async () => {
  const { fake, talk } = setup(); let all: Items = [];
  fake.answerCall("integrated_history", () => win(all, 0, 0));
  await talk.open();
  all = [...turn(0), ...turn(1), ...turn(2)];
  fake.answerCall("integrated_history", () => win(all, 8, 12));
  await talk.retry();
  expect([talk.hasEarlier, talk.conversation.earlierCut]).not.toEqual([false, false]);
});

test("a taken first message above the last part is not said to be not taken", async () => {
  const { fake, talk } = setup(); const outbox = outboxOf("m", "s");
  fake.answerCall("integrated_snapshot", () => relaySnapshot(false));
  fake.answerCall("integrated_send", () => null);
  fake.answerCall("integrated_history", () => win([], 0, 0));
  await talk.open();
  await talk.send("Do this");
  expect(outbox.unsent[0].state).toBe("held");
  const id = outbox.unsent[0].id;
  const all: Items = [
    { at: 1, event: { type: "message", message: id, state: "sent", error: null, text: "Do this", images: [] } },
    { at: 2, event: { type: "turnStarted", messages: [id] } }, ...turn(1), ...turn(2)];
  fake.answerCall("integrated_history", () => win(all, 6, 10));
  await talk.retry();
  expect(outbox.unsent.filter((m) => !m.doubtful).map((m) => [m.state, m.error])).toEqual([]);
});
