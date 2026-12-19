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


const held = (id: string, text: string, more = {}) => ({ id, text, images: [], state: "held" as const, error: null, alike: 0, doubtful: false, asked: false, missingImages: false, ...more });
const saved = (unsent: unknown[], doubts: unknown[] = []) => ({ machine: "m", token: "s", text: "", images: [], missingImages: false, doubts, unsent }) as never;
const ID2 = "22222222-2222-4222-8222-222222222222";

test("two restored held messages the run let go of: neither is sent by itself", async () => {
  const fake = fakePhone(); fake.setSessions(UP); await fake.phone.conversationFollow("m", "s");
  fake.answerCall("integrated_send", () => null);
  fake.answerCall("integrated_snapshot", () => ({ messages: [] })); fake.answerCall("integrated_history", () => empty);
  const c = box(); c.restore(fake.phone, saved([held(ID, "one"), held(ID2, "two")]));
  await vi.advanceTimersByTimeAsync(5000);
  expect(fake.calls.filter((x) => x.method === "integrated_send").map((x) => x.params.text)).toEqual([]);
});

test("two restored held messages, history cut: the second is not sent unasked", async () => {
  const fake = fakePhone(); fake.setSessions(UP); await fake.phone.conversationFollow("m", "s");
  fake.answerCall("integrated_send", () => null);
  fake.answerCall("integrated_snapshot", () => { throw { message: NOT_RUNNING }; }); fake.answerCall("integrated_history", () => ({ cut: true, items: [] }));
  fake.answerCall("integrated_send", () => null);
  const c = box(); c.restore(fake.phone, saved([held(ID, "one"), held(ID2, "two")]));
  await vi.advanceTimersByTimeAsync(5000);
  expect(fake.calls.filter((x) => x.method === "integrated_send").map((x) => x.params.text)).toEqual([]);
});

test("after an unsure send and then an away check, take back still withdraws", async () => {
  const fake = fakePhone(); fake.setSessions(UP); await fake.phone.conversationFollow("m", "s");
  fake.answerCall("integrated_send", () => { throw { message: "the connection closed", unsure: true }; });
  let s = 0;
  fake.answerCall("integrated_snapshot", () => { if (++s === 1) return { messages: [], run: "r", instance: "i" }; throw { message: AWAY }; });
  const b = box(); void b.send(fake.phone, ID, "Hi", [], 0);
  await vi.advanceTimersByTimeAsync(2500);
  expect(b.unsent[0].state).toBe("waiting");
  expect(b.unsent[0].doubtful).toBe(true); // the page puts it back with no withdrawal when false
});

test("a message with images the machine holds is not called unsent after a restart", async () => {
  const fake = fakePhone(); fake.setSessions(UP); await fake.phone.conversationFollow("m", "s");
  fake.answerCall("integrated_snapshot", () => ({ messages: [{ message: ID, state: "queued" }] })); fake.answerCall("integrated_history", () => empty);
  const b = box(); b.restore(fake.phone, saved([held(ID, "look", { missingImages: true })]));
  await vi.advanceTimersByTimeAsync(5000);
  expect(b.unsent[0]?.state ?? "gone").toBe("held");
});
