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

test("a load that fails for a moment does not cost the saved words", async () => {
  const fake = fakePhone();
  let file = JSON.stringify({ version: 1, boxes: [{ machine: "m", token: "s", text: "A long draft from before", images: [], missingImages: false, unsent: [], doubts: [] }] });
  let first = true;
  fake.phone.outgoing = async (w?: string) => { if (w !== undefined) { file = w; return null; } if (first) { first = false; throw { message: "The keychain is locked." }; } return file; };
  const stop = followOutgoing(fake.phone); await vi.advanceTimersByTimeAsync(0);
  outboxOf("m", "other"); // another session is opened, nothing typed
  await vi.advanceTimersByTimeAsync(4000); flushSync(); await vi.advanceTimersByTimeAsync(4000);
  const end = file; stop();
  expect(end).toContain("A long draft from before");
});



test("saving waits for a successful read and retries while the key is unavailable", async () => {
  const fake = fakePhone(); let reads = 0; let writes = 0;
  fake.phone.outgoing = async (words?: string) => {
    if (words !== undefined) { writes++; return null; }
    reads++; throw { message: "Key unavailable" };
  };
  const stop = followOutgoing(fake.phone);
  await vi.advanceTimersByTimeAsync(0);
  outboxOf("m", "s").text = "Keep editing"; flushSync();
  await vi.advanceTimersByTimeAsync(5000);
  stop();
  expect(reads).toBeGreaterThan(1);
  expect(writes).toBe(0);
});
