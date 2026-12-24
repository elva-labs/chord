import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { flushSync } from "svelte";
import { fromStore, writable } from "svelte/store";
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

test("5 sealing fails: the message still goes", async () => {
  const fake = fakePhone(); fake.setSessions(UP);
  fake.phone.outgoing = async (w?: string) => { if (w !== undefined) throw { message: "keychain failed" }; return null; };
  const stop = followOutgoing(fake.phone); await vi.advanceTimersByTimeAsync(0);
  const b = outboxOf("m", "s"); void b.send(fake.phone, ID, "Hi", [], 0);
  await vi.advanceTimersByTimeAsync(600_000);
  const n = sends(fake); stop();
  expect(n).toBe(1);
});


test("14 continuous typing is saved now and then", async () => {
  const fake = fakePhone(); let sealed: string | null = null;
  fake.phone.outgoing = async (w?: string) => { if (w !== undefined) sealed = w; return null; };
  const stop = followOutgoing(fake.phone); await vi.advanceTimersByTimeAsync(0);
  const b = outboxOf("m", "s");
  for (let i = 0; i < 100; i++) { b.text += "a"; flushSync(); await vi.advanceTimersByTimeAsync(250); }
  const got = sealed; stop();
  expect(got).toContain("aaa");
});


test("15 one image pending retry is counted once", async () => {
  const fake = fakePhone(); fake.setSessions(UP); await fake.phone.conversationFollow("m", "s");
  fake.answerCall("integrated_send", () => { throw { message: "no answer", unsure: true }; });
  const b = outboxOf("m", "s");
  void b.send(fake.phone, ID, "Hi", [{ data: "x".repeat(2.5 * 1024 * 1024), mediaType: "image/png" } as never], 0);
  await vi.advanceTimersByTimeAsync(0);
  savedOutboxes();
  expect(b.notice).toBeNull();
});

test("a withdrawal shares the image budget with drafts edited while it waits", () => {
  const b = outboxOf("m", "s");
  const image = { mediaType: "image/png", data: "AAAA" };
  const message = { id: ID, text: "notes", images: [image, image] };
  expect(b.withdrawing(message)).toBe(true);
  outboxOf("m", "another").images = Array(11).fill(image);
  b.withdrawn(ID);
  expect(b.images).toHaveLength(1);
  expect(b.text).toBe("notes");
  expect(b.attachments.problem).toContain("image 2");
  expect(b.attachments.needsChoice).toBe(true);
});

test("a missing row keeps pictures until the computer confirms removal", async () => {
  const fake = fakePhone();
  fake.setSessions(DOWN);
  const live = writable(UP);
  const list = fromStore(live);
  const stop = followOutgoing(fake.phone, () => list.current);
  await vi.advanceTimersByTimeAsync(0);
  const b = outboxOf("m", "s");
  b.text = "a draft";
  b.images = [{ mediaType: "image/png", data: "private" }];
  void b.send(fake.phone, ID, "queued", b.images, 0);
  flushSync();
  await vi.advanceTimersByTimeAsync(60_000);
  expect(savedOutboxes()).toContain("private");
  live.set({ ...UP, machines: [{ ...UP.machines[0], removed: ["s"] }] });
  flushSync();
  expect(savedOutboxes()).not.toContain("private");
  expect(b.text).toBe("a draft");
  expect(b.unsent[0]).toMatchObject({ text: "queued", state: "dropped", missingImages: true });
  stop();
});

test("a save failure names only the new attachment and clears on success", async () => {
  const fake = fakePhone();
  let refuse = false;
  fake.phone.outgoing = async () => {
    if (refuse) throw new Error("storage full");
    return null;
  };
  const stop = followOutgoing(fake.phone);
  await vi.advanceTimersByTimeAsync(0);
  const draft = outboxOf("m", "s");
  const photo = { data: "AAAA", mediaType: "image/png" };
  draft.images = [photo];
  flushSync();
  await vi.advanceTimersByTimeAsync(0);
  refuse = true;
  draft.images = [...draft.images, { ...photo, data: "BBBB" }];
  flushSync();
  await vi.advanceTimersByTimeAsync(0);
  expect(draft.notice).toMatch(/^Image 2 /);
  refuse = false;
  draft.images = draft.images.slice(0, 1);
  flushSync();
  await vi.advanceTimersByTimeAsync(0);
  expect(draft.notice).toBeNull();
  stop();
});

test("a new image takes the room of the oldest images of sessions a connected computer has long not listed", async () => {
  const fake = fakePhone();
  let sealed: string | null = null;
  fake.phone.outgoing = async (words?: string) => {
    if (words === undefined) return sealed;
    sealed = words;
    return null;
  };
  const row = { machine: "m", token: "listed", held: true } as SessionsList["sessions"][number];
  const away = { ...DOWN.machines[0], device: "away" };
  let live: SessionsList = { ...UP, sessions: [row], machines: [...UP.machines, away] };
  let stop = followOutgoing(fake.phone, () => live);
  await vi.advanceTimersByTimeAsync(0);
  const image = (name: string) => ({ mediaType: "image/png", data: name });
  const pictures = (name: string, count: number) => Array.from({ length: count }, (_, n) => image(`${name}-${n}`));
  const waiting = (id: string, at: number, name: string) => ({
    id, at, text: "", images: [image(name)], state: "failed" as const, error: "refused", alike: 0, doubtful: false, asked: false,
  });
  const saved = { text: "", images: [], missingImages: false, unsent: [], doubts: [] };
  const newer = "22222222-2222-4222-8222-222222222222";
  outboxOf("m", "gone").restore(fake.phone, { ...saved, machine: "m", token: "gone", images: pictures("draft", 3), addedAt: 20, unlistedSince: 1,
    unsent: [waiting(ID, 10, "oldest"), waiting(newer, 30, "newest")] });
  outboxOf("m", "listed").restore(fake.phone, { ...saved, machine: "m", token: "listed", images: pictures("listed", 3), addedAt: 1 });
  outboxOf("away", "s").restore(fake.phone, { ...saved, machine: "away", token: "s", images: pictures("away", 4), addedAt: 1 });
  const writing = outboxOf("m", "listed");
  const gone = outboxOf("m", "gone");

  const fits = (count: number) => writing.withdrawing({ id: "taken back", text: "", images: pictures("new", count), sender: null });
  // Everything that can go would still be too little, so nothing goes.
  expect(fits(6)).toBe(false);
  expect(gone.unsent.map(item => item.images.length)).toEqual([1, 1]);
  expect(gone.images).toHaveLength(3);

  expect(fits(1)).toBe(true);
  expect(gone.unsent.map(item => item.images.length)).toEqual([0, 1]);
  expect(gone.images).toHaveLength(3);
  expect(fits(2)).toBe(true);
  expect(gone.unsent.map(item => item.images.length)).toEqual([0, 1]);
  expect(gone.images).toEqual([]);
  expect(writing.images).toHaveLength(3);
  expect(outboxOf("away", "s").images).toHaveLength(4);

  // The loss is kept through a restart, for when the session comes back.
  flushSync();
  await vi.advanceTimersByTimeAsync(1000);
  stop();
  clearOutboxes();
  live = { ...live, sessions: [row, { ...row, token: "gone" }] };
  stop = followOutgoing(fake.phone, () => live);
  await vi.advanceTimersByTimeAsync(0);
  const back = outboxOf("m", "gone");
  expect(back.unsent[0]).toMatchObject({ id: ID, state: "dropped", released: true, missingImages: true });
  expect(back.unsent[1]).toMatchObject({ id: newer, images: [image("newest")] });
  expect(back.attachments).toMatchObject({ released: true, needsChoice: true });
  // Someone else's captionless picture is not this one.
  back.reconcile([], { waiting: [], history: { cut: false, items: [{ at: 1, event: { type: "message", message: "item-1", text: "", images: [], state: "sent", error: null } }] } as never });
  expect(back.unsent.map(item => item.id)).toContain(ID);
  stop();
});

// Issue #1038.
test("a session only just off the list keeps its images, also as its computer quits", async () => {
  const DAY = 24 * 60 * 60_000;
  const fake = fakePhone();
  let sealed: string | null = null;
  fake.phone.outgoing = async (words?: string) => {
    if (words === undefined) return sealed;
    sealed = words;
    return null;
  };
  const row = (token: string) => ({ machine: "m", token, held: true }) as SessionsList["sessions"][number];
  const live = writable<SessionsList>({ ...UP, sessions: [row("open"), row("closed")] });
  const list = fromStore(live);
  let stop = followOutgoing(fake.phone, () => list.current);
  await vi.advanceTimersByTimeAsync(0);
  const image = { mediaType: "image/png", data: "AAAA" };
  outboxOf("m", "closed").draft("", Array(12).fill(image));
  const fits = () => outboxOf("m", "open").withdrawing({ id: "taken back", text: "", images: [image], sender: null });
  /** The clock moves on, and with it one look at the computers. */
  const pass = async (days: number) => {
    vi.setSystemTime(Date.now() + days * DAY);
    await vi.advanceTimersByTimeAsync(20_000);
  };
  const tell = async (sessions: SessionsList["sessions"], days: number) => {
    live.set({ ...UP, sessions });
    flushSync();
    await pass(days);
  };

  // It lists none for as long as it quits, which says nothing of any.
  await tell([], 8);
  expect(fits()).toBe(false);
  await tell([row("open")], 6);
  expect(fits()).toBe(false);
  // Listed again, the week begins again.
  await tell([row("open"), row("closed")], 0);
  await tell([row("open")], 6);
  expect(fits()).toBe(false);
  expect(outboxOf("m", "closed").images).toHaveLength(12);

  // The week goes on through a restart.
  stop();
  await vi.advanceTimersByTimeAsync(0);
  clearOutboxes();
  stop = followOutgoing(fake.phone, () => list.current);
  await vi.advanceTimersByTimeAsync(0);
  await pass(2);
  expect(outboxOf("m", "closed").images).toHaveLength(12);
  expect(fits()).toBe(true);
  expect(outboxOf("m", "closed").images).toEqual([]);
  stop();
});
