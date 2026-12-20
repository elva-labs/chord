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

test("the same words written again while the first waits unsure are a message of their own", async () => {
  const { relaySnapshot } = await import("../conversations");
  const fake = fakePhone(); fake.setSessions(UP);
  fake.answerCall("integrated_snapshot", () => relaySnapshot(false)); fake.answerCall("integrated_history", () => empty);
  let n = 0;
  fake.answerCall("integrated_send", () => { if (++n === 1) throw { message: "the connection closed", unsure: true }; return null; });
  const talk = new Talk(fake.phone, "m", "s"); await talk.open();
  void talk.send("continue"); await vi.advanceTimersByTimeAsync(0);
  void talk.send("continue"); await vi.advanceTimersByTimeAsync(10000);
  const ids = outboxOf("m", "s").unsent.map((m) => m.id); talk.close();
  expect(new Set(ids).size).toBe(2);
});

test("a take back whose answer was lost does not lose the words", async () => {
  const { relaySnapshot } = await import("../conversations");
  const fake = fakePhone(); fake.setSessions(UP);
  fake.answerCall("integrated_snapshot", () => relaySnapshot(false)); fake.answerCall("integrated_history", () => empty);
  fake.answerCall("integrated_send", () => null);
  fake.answerCall("integrated_withdraw", () => { throw { message: "the connection closed", unsure: true }; });
  const talk = new Talk(fake.phone, "m", "s"); await talk.open(); await talk.send("A long message");
  const o = outboxOf("m", "s"); const id = o.unsent[0].id;
  await talk.takeBack(talk.conversation.messages[id]).catch(() => {});
  o.heard({ type: "message", message: id, state: "withdrawn", error: null, text: null, images: [] } as never);
  const kept = o.text + o.unsent.map((m) => m.text).join(); talk.close();
  expect(kept).toContain("A long message");
});

test("a message queued on a session that was left does not take the follow from the one on screen", async () => {
  const { relaySnapshot } = await import("../conversations");
  const { following } = await import("../../src/sessions.svelte");
  const fake = fakePhone(); fake.setSessions(DOWN); following.list = DOWN;
  fake.answerCall("integrated_snapshot", () => relaySnapshot(false)); fake.answerCall("integrated_history", () => empty);
  fake.answerCall("integrated_send", () => null);
  const a = new Talk(fake.phone, "m", "s"); await a.open();
  void a.send("one"); void a.send("two"); await vi.advanceTimersByTimeAsync(0); await a.close();
  await fake.phone.conversationFollow("lab", "b"); // the session on screen now
  const at = vi.mocked(fake.phone.conversationFollow).mock.calls.length;
  fake.setSessions(UP); fake.tell({ state: "open", ask: false });
  await vi.advanceTimersByTimeAsync(10000);
  expect(vi.mocked(fake.phone.conversationFollow).mock.calls.slice(at)).toEqual([]);
});

test("a taken back message written again unchanged goes out", async () => {
  const { relaySnapshot } = await import("../conversations");
  const fake = fakePhone(); fake.setSessions(UP);
  let receipts: unknown[] = []; let n = 0;
  fake.answerCall("integrated_snapshot", () => ({ ...relaySnapshot(false), messages: receipts })); fake.answerCall("integrated_history", () => empty);
  fake.answerCall("integrated_send", (p) => { if (++n === 1) { receipts = [{ message: p.message, state: "queued", error: null, text: "Hi", images: [] }]; throw { message: "the connection closed", unsure: true }; } return null; });
  fake.answerCall("integrated_withdraw", (p) => { receipts = [{ message: p.message, state: "withdrawn", error: null, text: "Hi", images: [] }]; return null; });
  const talk = new Talk(fake.phone, "m", "s"); await talk.open();
  void talk.send("Hi"); await vi.advanceTimersByTimeAsync(0);
  const o = outboxOf("m", "s");
  await talk.takeBack(talk.conversation.messages[o.unsent[0].id]);
  expect(o.text).toBe("Hi"); o.text = "";
  void talk.send("Hi"); await vi.advanceTimersByTimeAsync(5000); 
  const left = o.unsent.length; talk.close();
  expect([n, left]).toEqual([2, 1]);
});



test("a withdrawal event before its reply returns the words exactly once and retires the id", async () => {
  const { relaySnapshot } = await import("../conversations");
  const fake = fakePhone(); fake.setSessions(UP);
  fake.answerCall("integrated_snapshot", () => relaySnapshot(false));
  fake.answerCall("integrated_history", () => empty);
  fake.answerCall("integrated_send", () => null);
  let finish!: () => void;
  fake.answerCall("integrated_withdraw", () => new Promise<void>((resolve) => { finish = resolve; }));
  const talk = new Talk(fake.phone, "m", "s"); await talk.open(); await talk.send("Keep once");
  const o = outboxOf("m", "s"); const id = o.unsent[0].id;
  const pending = talk.takeBack(talk.conversation.messages[id]);
  await vi.advanceTimersByTimeAsync(0);
  o.heard({ type: "message", message: id, state: "withdrawn", error: null, text: null, images: [] } as never);
  expect(o.text).toBe("Keep once");
  finish(); await pending;
  expect(o.text).toBe("Keep once");
  expect(o.idFor("Keep once", [])).not.toBe(id);
  talk.close();
});
