import { afterEach, expect, test, vi } from "vitest";
import { Talk } from "../../src/talk.svelte";
import { joinHistory, type ReadHistory } from "../../src/historyParts";
import { clearOutboxes, outboxOf } from "../../src/outbox.svelte";
import { NOT_RUNNING } from "../../src/phone";
import { relaySnapshot } from "../conversations";
import { fakePhone } from "./fakePhone";

function part(n: number, before = n > 0): ReadHistory {
  return { cut: before, items: [
    { at: n * 10, event: { type: "message", message: `m${n}`, state: "sent", error: null, text: `Question ${n}`, images: [] } },
    { at: n * 10 + 1, event: { type: "turnStarted", messages: [`m${n}`] } },
    { at: n * 10 + 2, event: { type: "text", block: `b${n}`, parent: null, text: `Answer ${n}`, done: true } },
    { at: n * 10 + 3, event: { type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: null, usage: null } },
  ], part: { ids: [0, 1, 2, 3].map((i) => `${n}:${i}`), before, after: false, missing: false, shortened: false } };
}
const none = (): ReadHistory => ({ items: [], cut: true, part: { ids: [], before: true, after: false, missing: false, shortened: false } });
const talks: Talk[] = [];
afterEach(() => { talks.splice(0).forEach((t) => t.close()); clearOutboxes(); });
function setup() {
  const fake = fakePhone();
  fake.answerCall("integrated_snapshot", () => { throw { message: NOT_RUNNING }; });
  const talk = new Talk(fake.phone, "m", "s"); talks.push(talk);
  return { fake, talk };
}
const questions = (talk: Talk) => talk.conversation.entries.filter((e) => e.kind === "user").map((e) => talk.conversation.messages[e.message].text);

// Harness that numbers its messages itself, so they are told by their words.
test("shortened_receipt_requires_confirmation", async () => {
  const { fake, talk } = setup(); const outbox = outboxOf("m", "s");
  fake.answerCall("integrated_snapshot", () => relaySnapshot(false));
  fake.answerCall("integrated_send", () => null);
  fake.answerCall("integrated_history", () => part(0));
  await talk.open();
  const words = "x".repeat(20_000);
  await talk.send(words);
  expect(outbox.unsent[0]).toMatchObject({ state: "held", alike: 0 });
  // The phone was away as the turn ran; the host shortens it.
  fake.answerCall("integrated_history", () => {
    const read = part(1, true); read.part!.shortened = true;
    read.items[0].event = { type: "message", message: "item-9", state: "sent", error: null, text: `${"x".repeat(8192)}…`, images: [] };
    read.items[1].event = { type: "turnStarted", messages: ["item-9"] };
    return read;
  });
  await talk.retry();
  expect(outbox.unsent[0]).toMatchObject({ state: "dropped", doubtful: true });
  fake.answerCall("integrated_history", none);
  await talk.retry();
  expect(outbox.unsent[0]).toMatchObject({ state: "dropped", doubtful: true });
});

test("earlier_joins_preserve_shortened", () => {
  const shortened = part(1); shortened.part!.shortened = true; shortened.cut = true;
  const tail = part(2);
  const joined = joinHistory(joinHistory(tail, shortened, "before"), part(0), "before");
  expect(joined.part!.shortened || joined.cut).toBe(true);
});

test("cursor_coverage_proves_dropped_delivery", async () => {
  const { fake, talk } = setup(); const outbox = outboxOf("m", "s");
  fake.answerCall("integrated_snapshot", () => relaySnapshot(false));
  fake.answerCall("integrated_send", () => null);
  fake.answerCall("integrated_history", () => part(2));
  await talk.open();
  await talk.send("Do this too");
  expect(outbox.unsent[0].state).toBe("held");
  // The computer restarts: no run has it, and all said since the cursor, which
  // was read before it was sent, does not have it.
  fake.answerCall("integrated_snapshot", () => { throw { message: NOT_RUNNING }; });
  fake.answerCall("integrated_history", none);
  for (let n = 0; n < 5; n++) await talk.retry();
  expect(outbox.unsent[0].state).toBe("dropped");
});

test("earlier_page_survives_reread", async () => {
  const { fake, talk } = setup();
  let giveEarlier!: (read: ReadHistory) => void; let giveNew!: (read: ReadHistory) => void;
  fake.answerCall("integrated_history", () => part(2));
  await talk.open();
  fake.answerCall("integrated_history", ({ part: request }) => (request as { before?: string }).before
    ? new Promise<ReadHistory>((r) => { giveEarlier = r; }) : new Promise<ReadHistory>((r) => { giveNew = r; }));
  const earlier = talk.earlier();
  await Promise.resolve();
  const again = talk.retry();
  while (giveNew === undefined) await new Promise((r) => setTimeout(r, 0));
  giveEarlier(part(1)); await earlier;
  expect(questions(talk)).toEqual(["Question 1", "Question 2"]);
  giveNew(none()); await again;
  expect(questions(talk)).toEqual(["Question 1", "Question 2"]);
});

test("streaming_saves_are_rate_limited", async () => {
  vi.useFakeTimers();
  const { fake, talk } = setup();
  try { let saves = 0; let bytes = 0;
  const large = part(1); large.items[2].event = { type: "text", block: "b1", parent: null, text: "y".repeat(500_000), done: true };
  fake.phone.historyCache = async (_m, _t, history) => { if (history) { saves++; bytes += JSON.stringify(history).length; } return null; };
  fake.answerCall("integrated_history", () => large);
  await talk.open();
  fake.tellItem({ event: { type: "turnStarted", messages: [], id: "r" } });
  saves = 0; bytes = 0;
  for (let n = 0; n < 100; n++) {
    fake.tellItem({ event: { type: "text", block: "live", parent: null, text: "word ", done: false, id: "r" } });
    await vi.advanceTimersByTimeAsync(5);
  }
  console.log(`100 pieces over half a second: ${saves} saves, ${bytes} bytes`);
  expect(saves).toBeLessThan(10);
  } finally { talk.close(); vi.useRealTimers(); }
});

test("earlier_failure_is_visible", async () => {
  const { fake, talk } = setup();
  fake.answerCall("integrated_history", ({ part: request }) => {
    if ((request as { before?: string }).before) throw { message: "The turn has too many events to read in one part." };
    return part(2);
  });
  await talk.open(); await talk.earlier();
  expect(talk.conversation.earlierMoreWhy).not.toBeNull();
});

test("saves_at_turn_end_and_when_hidden", async () => {
  vi.useFakeTimers();
  const { fake, talk } = setup(); let saves = 0;
  fake.phone.historyCache = async (_m, _t, history) => { if (history) saves++; return null; };
  fake.answerCall("integrated_history", () => part(2));
  try {
    await talk.open();
    await vi.advanceTimersByTimeAsync(2999); expect(saves).toBe(0);
    await vi.advanceTimersByTimeAsync(1); expect(saves).toBe(1);
    fake.tellItem({ event: { type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: null, usage: null, id: "r" } });
    expect(saves).toBe(2);
    vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
    document.dispatchEvent(new Event("visibilitychange"));
    expect(saves).toBe(3);
  } finally { talk.close(); vi.restoreAllMocks(); vi.useRealTimers(); }
});

test("earlier_failure_waits_before_retrying", async () => {
  const { fake, talk } = setup(); let reads = 0;
  fake.answerCall("integrated_history", ({ part: request }) => {
    if ((request as { before?: string }).before) { reads++; throw new Error("away"); }
    return part(2);
  });
  await talk.open(); await talk.earlier(); await talk.earlier(); expect(reads).toBe(1);
  const now = Date.now(); vi.spyOn(Date, "now").mockReturnValue(now + 3001);
  try { await talk.earlier(); expect(reads).toBe(2); } finally { vi.restoreAllMocks(); }
});
