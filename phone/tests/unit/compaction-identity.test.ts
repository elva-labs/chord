import { afterEach, expect, test, vi } from "vitest";
import { Talk } from "../../src/talk.svelte";
import { clearOutboxes } from "../../src/outbox.svelte";
import type { ReadHistory } from "../../src/historyParts";
import { fakePhone } from "./fakePhone";
import { relaySnapshot } from "../conversations";
const a = { at: 1000, event: { type: "compacted", reason: "asked", tokensBefore: 9000, tokensAfter: 1000 } } as const;
const b = { at: 100000, event: { ...a.event, tokensBefore: 19000 } } as const;
const talks: Talk[] = [];
afterEach(async () => { for (const t of talks.splice(0)) await t.close(); clearOutboxes(); vi.restoreAllMocks(); });
for (const scenario of ["reset tail", "already read", "first read"] as const) test(`boundary identity: ${scenario}`, async () => {
  vi.spyOn(Date, "now").mockReturnValue(b.at);
  const fake = fakePhone();
  fake.answerCall("integrated_snapshot", () => relaySnapshot(false));
  let saved: ReadHistory | null = scenario === "first read" ? { items: [], cut: false, live: [b] } : null;
  fake.phone.historyCache = async (_m, _s, value) => { if (value) { saved = structuredClone(value); return null; } return saved; };
  let history: ReadHistory = { items: scenario === "already read" ? [b] : [a], cut: false };
  fake.answerCall("integrated_history", () => history);
  const talk = new Talk(fake.phone, "m", "s"); talks.push(talk);
  await talk.open();
  if (scenario !== "first read") {
    history = { items: [b], cut: true };
    fake.tellItem({ event: { ...b.event, id: "run-2" } });
    await talk.retry();
  }
  expect(talk.conversation.entries.filter(e => e.kind === "compaction" && e.tokensBefore === b.event.tokensBefore)).toHaveLength(1);
  await talk.close();
  expect([...(saved?.items ?? []), ...(saved?.live ?? [])].filter(i => i.event.type === "compacted" && i.event.tokensBefore === b.event.tokensBefore)).toHaveLength(1);
});

for (const late of [90000, 600000]) test(`clock-independent boundary after ${late}ms`, async () => {
  const clock = vi.spyOn(Date, "now").mockReturnValue(b.at);
  const fake = fakePhone();
  fake.answerCall("integrated_snapshot", () => relaySnapshot(false));
  let history: ReadHistory = { items: [a], cut: false };
  fake.answerCall("integrated_history", () => history);
  let saved: ReadHistory | null = null;
  fake.phone.historyCache = async (_m, _s, value) => { if (value) saved = structuredClone(value); return null; };
  const talk = new Talk(fake.phone, "m", "s"); talks.push(talk); await talk.open();
  history = { items: [a, b], cut: false };
  fake.tellItem({ event: { ...b.event, id: "run-2" } }, true);
  clock.mockReturnValue(b.at + late);
  await talk.catchUp(); await talk.retry(); await talk.close();
  expect(talk.conversation.entries.filter(e => e.kind === "compaction")).toHaveLength(2);
  const copy = saved as ReadHistory | null;
  expect([...(copy?.items ?? []), ...(copy?.live ?? [])].filter(i => i.event.type === "compacted")).toHaveLength(2);
});

test("reason-only boundaries never consume an older boundary and settle once", async () => {
  const { unmatchedCompactions, boundaryKey } = await import("../../src/historyParts");
  const old = { at: 1, event: { type: "compacted", reason: null, tokensBefore: null, tokensAfter: null } } as const;
  const next = { ...old, at: 2 };
  const pending = { ...old, at: 900000, boundaryHistory: [boundaryKey(old)] };
  expect(unmatchedCompactions([pending], [old])).toEqual([pending]);
  expect(unmatchedCompactions([pending, pending], [old, next])).toHaveLength(1);
});
