import { readFileSync } from "node:fs";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { flushSync } from "svelte";
import { clearOutboxes, followOutgoing, outboxOf, outgoing } from "../../src/outbox.svelte";
import { lock } from "../../src/gate.svelte";
import { Talk, closeTalk } from "../../src/talk.svelte";
import { type SessionsList } from "../../src/phone";
import { resetPairing } from "../../src/pairing.svelte";
import { resetSessions, following } from "../../src/sessions.svelte";
import { fakePhone } from "./fakePhone";
import { session } from "../lists";
import { relaySnapshot } from "../conversations";

const UP: SessionsList = { inAccount: true, relay: { state: "connected" }, sessions: [session("s", "Conversation", { machine: "m" })], machines: [{ device: "m", name: "Studio", platform: "linux", state: "online", lastSeen: 0, follows: "held" }] };
const DOWN: SessionsList = { ...UP, machines: [{ ...UP.machines[0], state: "asleep", follows: "synced" }] } as SessionsList;
beforeEach(() => { vi.useFakeTimers(); clearOutboxes(); });
afterEach(() => { closeTalk(); clearOutboxes(); resetSessions(); resetPairing(); lock.state = "starting"; vi.useRealTimers(); });
const empty = { cut: false, items: [] };
const FILE = JSON.stringify({ version: 1, boxes: [{ machine: "m", token: "s", text: "old draft", images: [], missingImages: false, unsent: [], doubts: [] }] });
const flaky = (fake: ReturnType<typeof fakePhone>) => { let file = FILE; let first = true;
  fake.phone.outgoing = async (w?: string) => { if (w !== undefined) { file = w; return null; } if (first) { first = false; throw { message: "busy" }; } return file; };
  return () => file; };

test("typed while the read is retried is kept", async () => {
  const fake = fakePhone(); const file = flaky(fake);
  const stop = followOutgoing(fake.phone); await vi.advanceTimersByTimeAsync(0);
  expect(outgoing.ready).toBe(true); // the app shows its pages
  outboxOf("m", "s").text = "new words";
  await vi.advanceTimersByTimeAsync(6000); flushSync(); await vi.advanceTimersByTimeAsync(4000);
  const now = outboxOf("m", "s").text; stop();
  expect(now).toContain("new words"); expect(file()).toContain("new words");
});

test("sent while the read is retried, machine away, still goes", async () => {
  const fake = fakePhone(); flaky(fake); fake.setSessions(DOWN); await fake.phone.conversationFollow("m", "s");
  fake.answerCall("integrated_snapshot", () => relaySnapshot(false)); fake.answerCall("integrated_history", () => empty); fake.answerCall("integrated_send", () => null);
  const stop = followOutgoing(fake.phone); await vi.advanceTimersByTimeAsync(0);
  void outboxOf("m", "s").send(fake.phone, "11111111-1111-4111-8111-111111111111", "important", [], 0);
  await vi.advanceTimersByTimeAsync(3000); fake.setSessions(UP); await vi.advanceTimersByTimeAsync(10000);
  const sent = fake.calls.filter((c) => c.method === "integrated_send").length; const kept = outboxOf("m", "s").unsent.length; stop();
  expect({ sent, kept }).toEqual({ sent: 1, kept: 1 });
});

test("written to a sleeping machine, session left, goes when it is back", async () => {
  const fake = fakePhone(); fake.setSessions(DOWN); following.list = DOWN;
  // Native delivery also admits a destination from the phone’s own list.
  const opened = new Set<string>();
  const follow = fake.phone.conversationFollow; fake.phone.conversationFollow = vi.fn(async (m: string, t: string) => { opened.add(m + t); return follow(m, t); }) as never;
  const call = fake.phone.conversationCall; fake.phone.conversationCall = (async (m: string, t: string, ...rest: unknown[]) => { if (!opened.has(m + t) && !following.list?.sessions.some((row) => row.machine === m && row.token === t)) throw { message: "That conversation is not open." }; return (call as never as (...a: unknown[]) => unknown)(m, t, ...rest); }) as never;
  fake.answerCall("integrated_snapshot", () => relaySnapshot(false)); fake.answerCall("integrated_history", () => empty); fake.answerCall("integrated_send", () => null);
  const a = new Talk(fake.phone, "m", "s"); await a.open();
  void a.send("one"); await vi.advanceTimersByTimeAsync(0); await a.close();
  fake.setSessions(UP); fake.tell({ state: "open", ask: false }); await vi.advanceTimersByTimeAsync(10000);
  const m = outboxOf("m", "s").unsent[0];
  expect({ opened: [...opened], state: m?.state, error: m?.error }).toMatchObject({ state: "held", error: null });
});

test("the same with the session still on screen", async () => {
  const fake = fakePhone(); fake.setSessions(DOWN); following.list = DOWN;
  const opened = new Set<string>();
  const follow = fake.phone.conversationFollow; fake.phone.conversationFollow = vi.fn(async (m: string, t: string) => { opened.add(m + t); return follow(m, t); }) as never;
  const call = fake.phone.conversationCall; fake.phone.conversationCall = (async (m: string, t: string, ...rest: unknown[]) => { if (!opened.has(m + t) && !following.list?.sessions.some((row) => row.machine === m && row.token === t)) throw { message: "That conversation is not open." }; return (call as never as (...a: unknown[]) => unknown)(m, t, ...rest); }) as never;
  const got: unknown[] = []; fake.answerCall("integrated_snapshot", () => ({ ...relaySnapshot(false), messages: got })); fake.answerCall("integrated_history", () => empty); fake.answerCall("integrated_send", (p) => { got.push({ message: p.message, state: "queued", error: null, text: p.text, images: [] }); return null; });
  const a = new Talk(fake.phone, "m", "s"); await a.open();
  void a.send("one"); await vi.advanceTimersByTimeAsync(0);
  fake.setSessions(UP); fake.tell({ state: "open", ask: false }); await vi.advanceTimersByTimeAsync(10000);
  const state = outboxOf("m", "s").unsent[0]?.state; a.close();
  expect(state).toBe("held");
});

test("take back answered by the reply, the event twice, and a second tap: words once", async () => {
  const fake = fakePhone(); fake.setSessions(UP); following.list = UP;
  fake.answerCall("integrated_snapshot", () => relaySnapshot(false)); fake.answerCall("integrated_history", () => empty); fake.answerCall("integrated_send", () => null);
  let n = 0; fake.answerCall("integrated_withdraw", () => { if (++n > 1) throw { message: "that message is not waiting" }; return null; });
  const talk = new Talk(fake.phone, "m", "s"); await talk.open(); await talk.send("words");
  const o = outboxOf("m", "s"); const id = o.unsent[0].id; const message = talk.conversation.messages[id];
  const both = [talk.takeBack(message), talk.takeBack(message)]; await Promise.allSettled(both);
  for (let i = 0; i < 2; i++) o.heard({ type: "message", message: id, state: "withdrawn", error: null, text: null, images: [] } as never);
  const text = o.text; talk.close();
  expect(text).toBe("words"); expect(o.unsent.length).toBe(0);
});


test("restored messages precede newer queued messages without losing either draft or live images", async () => {
  const fake = fakePhone(); fake.setSessions(DOWN);
  await fake.phone.conversationFollow("m", "s");
  const old = { id: "old", text: "saved first", images: [], state: "waiting", error: null, alike: 0, doubtful: false, asked: false };
  let first = true;
  fake.phone.outgoing = async (words?: string) => {
    if (words !== undefined) return null;
    if (first) { first = false; throw { message: "busy" }; }
    return JSON.stringify({ version: 1, boxes: [{ machine: "m", token: "s", text: "saved draft", images: [], missingImages: false, unsent: [old], doubts: [] }] });
  };
  fake.answerCall("integrated_snapshot", () => relaySnapshot(false)); fake.answerCall("integrated_send", () => null);
  const stop = followOutgoing(fake.phone); await vi.advanceTimersByTimeAsync(0);
  const box = outboxOf("m", "s"); box.text = "new draft";
  const image = { mime: "image/png", data: "aGVsbG8=" }; box.images = [image] as never;
  void box.send(fake.phone, "new", "newer second", [], 0);
  await vi.advanceTimersByTimeAsync(3000); fake.setSessions(UP); await vi.advanceTimersByTimeAsync(10000);
  expect(box.text).toBe("saved draft\nnew draft"); expect(box.images).toEqual([image]);
  expect(fake.calls.filter((call) => call.method === "integrated_send").map((call) => call.params.text)).toEqual(["saved first", "newer second"]);
  expect(new Set(box.unsent.map((message) => message.id)).size).toBe(2);
  stop();
});


test("closing and reopening the loader keeps sends behind the successful restore", async () => {
  const fake = fakePhone(); flaky(fake); fake.setSessions(UP);
  await fake.phone.conversationFollow("m", "s");
  fake.answerCall("integrated_snapshot", () => relaySnapshot(false)); fake.answerCall("integrated_send", () => null);
  const stop = followOutgoing(fake.phone); await vi.advanceTimersByTimeAsync(0);
  void outboxOf("m", "s").send(fake.phone, "new", "Keep while locked", [], 0);
  stop(); await vi.advanceTimersByTimeAsync(0);
  expect(fake.calls.filter((call) => call.method === "integrated_send")).toHaveLength(0);
  const reopen = followOutgoing(fake.phone); await vi.advanceTimersByTimeAsync(0);
  expect(outboxOf("m", "s").text).toBe("old draft");
  expect(fake.calls.filter((call) => call.method === "integrated_send")).toHaveLength(1);
  reopen();
});

test("saved words that cannot be read do not hold up what is sent, and nothing is saved over them", async () => {
  const fake = fakePhone(); fake.setSessions(UP);
  await fake.phone.conversationFollow("m", "s");
  const writes: string[] = [];
  fake.phone.outgoing = async (words?: string) => {
    if (words !== undefined) { writes.push(words); return null; }
    throw { message: "busy" };
  };
  fake.answerCall("integrated_snapshot", () => relaySnapshot(false)); fake.answerCall("integrated_send", () => null);
  const stop = followOutgoing(fake.phone); await vi.advanceTimersByTimeAsync(0);
  void outboxOf("m", "s").send(fake.phone, "new", "Goes all the same", [], 0);
  await vi.advanceTimersByTimeAsync(10000); stop();
  expect(fake.calls.filter((call) => call.method === "integrated_send")).toHaveLength(1);
  expect(writes).toEqual([]);
});
