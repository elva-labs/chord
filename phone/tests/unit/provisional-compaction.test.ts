import { afterEach, expect, test, vi } from "vitest";
import { Talk } from "../../src/talk.svelte";
import { clearOutboxes } from "../../src/outbox.svelte";
import { fakePhone } from "./fakePhone";
import { relayDone, relaySnapshot } from "../conversations";
import type { ReadHistory } from "../../src/historyParts";
const boundary = { at: 1000, event: { type: "compacted", reason: null, tokensBefore: null, tokensAfter: null } } as const;
const talks: Talk[] = [];
afterEach(async () => { for (const t of talks.splice(0)) await t.close(); clearOutboxes(); vi.restoreAllMocks(); });
for (const mode of ["never recorded", "read before event", "two close compactions", "during first read", "ninety seconds late"] as const) test(`transcript owns dividers: ${mode}`, async () => {
  const fake = fakePhone(); fake.answerCall("integrated_snapshot", () => relaySnapshot(false));
  let history: ReadHistory = relayDone(); let saved: ReadHistory | null = null;
  fake.phone.historyCache = async (_m, _s, value) => { if (value) saved = structuredClone(value); return null; };
  let release: (() => void) | null = null; let first = mode === "during first read";
  fake.answerCall("integrated_history", () => { if (!first) return history; first = false; return new Promise(resolve => { release = () => resolve(history); }); });
  const talk = new Talk(fake.phone, "m", "s"); talks.push(talk);
  const opening = talk.open();
  if (mode === "during first read") {
    await vi.waitFor(() => expect(release).not.toBeNull());
    history = { ...history, items: [...history.items, boundary] };
    fake.tellItem({ event: { ...boundary.event, id: "run-2" } }); (release as unknown as () => void)();
  }
  await opening;
  if (mode !== "during first read") {
    const count = mode === "two close compactions" ? 2 : 1;
    if (mode !== "never recorded") history = { ...history, items: [...history.items, ...Array.from({ length: count }, (_, n) => ({ ...boundary, at: 1000 + n }))] };
    if (mode === "read before event" || mode === "two close compactions") await talk.retry();
    for (let i = 0; i < count; i++) fake.tellItem({ event: { ...boundary.event, id: "run-2" } }, mode === "ninety seconds late");
    if (mode === "ninety seconds late") { vi.spyOn(Date, "now").mockReturnValue(91000); await talk.catchUp(); }
  }
  await talk.retry(); await talk.close();
  const expected = mode === "never recorded" ? 0 : mode === "two close compactions" ? 2 : 1;
  expect(talk.conversation.entries.filter(e => e.kind === "compaction")).toHaveLength(expected);
  const copy = saved as ReadHistory | null;
  expect(copy?.live?.filter(i => i.event.type === "compacted") ?? []).toHaveLength(0);
  expect(copy?.items.filter(i => i.event.type === "compacted")).toHaveLength(expected);
});

test("an older page read retires an unwritten provisional divider", async () => {
  const fake = fakePhone(); fake.answerCall("integrated_snapshot", () => relaySnapshot(false));
  let fail = false;
  const item = relayDone().items[0];
  fake.answerCall("integrated_history", ({ part }) => {
    if ((part as { before?: string })?.before) return { items: [{ ...item, at: 0 }], cut: false, part: { ids: ["old"], before: false, after: false, missing: false, shortened: false } };
    if (fail) throw new Error("Temporarily unavailable");
    return { items: [item], cut: true, part: { ids: ["tail"], before: true, after: false, missing: false, shortened: false } };
  });
  const talk = new Talk(fake.phone, "m", "s"); talks.push(talk); await talk.open();
  fail = true; fake.tellItem({ event: { ...boundary.event, id: "run-2" } }); await talk.retry();
  expect(talk.conversation.entries.filter(e => e.kind === "compaction")).toHaveLength(1);
  await talk.earlier();
  expect(talk.conversation.entries.filter(e => e.kind === "compaction")).toHaveLength(0);
});

test("an earlier transcript compaction does not hide a new live divider", async () => {
  const fake = fakePhone(); fake.answerCall("integrated_snapshot", () => relaySnapshot(false));
  fake.answerCall("integrated_history", () => ({ ...relayDone(), items: [...relayDone().items, boundary] }));
  const talk = new Talk(fake.phone, "m", "s"); talks.push(talk); await talk.open();
  fake.answerCall("integrated_history", () => new Promise(() => {}));
  fake.tellItem({ event: { ...boundary.event, id: "run-2" } });
  expect(talk.conversation.entries.filter(e => e.kind === "compaction")).toHaveLength(2);
});

test("the next turn end reads a boundary written after the short retries", async () => {
  vi.useFakeTimers();
  try {
    const fake = fakePhone(); fake.answerCall("integrated_snapshot", () => relaySnapshot(false));
    let history: ReadHistory = relayDone(); fake.answerCall("integrated_history", () => history);
    const talk = new Talk(fake.phone, "m", "s"); talks.push(talk); await talk.open();
    fake.tellItem({ event: { ...boundary.event, id: "run-2" } }); await talk.retry();
    await vi.advanceTimersByTimeAsync(8000);
    history = { ...history, items: [...history.items, boundary] };
    fake.tellItem({ event: { type: "turnEnded", id: "run-2", outcome: "done", error: null, totalCostUsd: null, durationMs: null, usage: null } });
    await vi.advanceTimersByTimeAsync(0);
    expect(talk.conversation.entries.filter(e => e.kind === "compaction")).toHaveLength(1);
    await talk.close();
  } finally { vi.useRealTimers(); }
});

test("restarting an in-flight read preserves compaction retry intent", async () => {
  vi.useFakeTimers();
  try {
    const fake = fakePhone(); fake.answerCall("integrated_snapshot", () => relaySnapshot(false));
    let release!: () => void; let first = true;
    fake.answerCall("integrated_history", () => {
      if (!first) return relayDone(); first = false;
      return new Promise(resolve => { release = () => resolve(relayDone()); });
    });
    const talk = new Talk(fake.phone, "m", "s"); talks.push(talk);
    const opening = talk.open(); await vi.advanceTimersByTimeAsync(0);
    fake.tellItem({ event: { ...boundary.event, id: "run-2" } });
    fake.tellItem({ again: "missed" });
    release(); await opening;
    const reads = fake.calls.filter(c => c.method === "integrated_history").length;
    await vi.advanceTimersByTimeAsync(1000);
    expect(fake.calls.filter(c => c.method === "integrated_history").length).toBeGreaterThan(reads);
    await talk.close();
  } finally { vi.useRealTimers(); }
});

test("turn-end history retries recover an answer written after the first read", async () => {
  vi.useFakeTimers();
  try {
    const fake = fakePhone(); fake.answerCall("integrated_snapshot", () => relaySnapshot(false));
    let history: ReadHistory = relayDone(); fake.answerCall("integrated_history", () => history);
    const talk = new Talk(fake.phone, "m", "s"); talks.push(talk); await talk.open();
    fake.tellItem({ event: { ...boundary.event, id: "run-2" } }); await talk.retry(); await vi.advanceTimersByTimeAsync(8000);
    fake.tellItem({ event: { type: "turnStarted", id: "run-2", messages: ["answer"] } });
    const text = { type: "text", block: "final-answer", parent: null, text: "The final answer", done: true } as const;
    fake.tellItem({ event: { ...text, id: "run-2" } });
    const end = { type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: null, usage: null } as const;
    fake.tellItem({ event: { ...end, id: "run-2" } }); await vi.advanceTimersByTimeAsync(0);
    history = { ...history, items: [...history.items, { at: 9000, event: { type: "turnStarted", messages: [] } }, { at: 9001, event: text }, { at: 9002, event: end }] };
    await vi.advanceTimersByTimeAsync(1000);
    expect(talk.conversation.entries.some(e => e.kind === "agent" && e.parts.some(p => p.kind === "text" && p.text === "The final answer"))).toBe(true);
    await talk.close();
  } finally { vi.useRealTimers(); }
});

test("a manual compact turn leaves a history read for the following answer turn", async () => {
  vi.useFakeTimers();
  try {
    const fake = fakePhone(); fake.answerCall("integrated_snapshot", () => relaySnapshot(false));
    let history: ReadHistory = relayDone(); fake.answerCall("integrated_history", () => history);
    const talk = new Talk(fake.phone, "m", "s"); talks.push(talk); await talk.open();
    fake.tellItem({ event: { type: "turnStarted", id: "run-2", messages: [] } });
    fake.tellItem({ event: { type: "compacting", id: "run-2" } });
    fake.tellItem({ event: { ...boundary.event, reason: "asked", id: "run-2" } });
    const end = { type: "turnEnded", id: "run-2", outcome: "done", error: null, totalCostUsd: null, durationMs: null, usage: null } as const;
    fake.tellItem({ event: end }); await vi.advanceTimersByTimeAsync(8000);
    fake.tellItem({ event: { type: "turnStarted", id: "run-2", messages: ["follow-up"] } });
    history = { ...history, items: [...history.items, boundary] };
    fake.tellItem({ event: end }); await vi.advanceTimersByTimeAsync(0);
    expect(talk.conversation.entries.filter(e => e.kind === "compaction")).toHaveLength(1);
    await talk.close();
  } finally { vi.useRealTimers(); }
});
