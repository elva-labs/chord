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

test("3 an unreadable copy leaves the app usable", async () => {
  vi.useRealTimers();
  const fake = fakePhone(); fake.setGate({ state: "open", ask: false }); fake.setPairing({ state: "paired", login: "maja" }); fake.setSessions(UP);
  fake.phone.outgoing = async (w?: string) => (w === undefined ? '{"version":2,"boxes":[]}' : null);
  window.__CHORD_PHONE__ = fake.phone;
  const app = render(App);
  await waitFor(() => expect(app.queryByTestId("sessions")).not.toBeNull());
  expect(app.queryByTestId("sessions")).not.toBeNull();
});


test("4 a paired phone whose list fails still gets a page", async () => {
  vi.useRealTimers();
  const fake = fakePhone(); fake.setGate({ state: "open", ask: false }); fake.setPairing({ state: "paired", login: "maja" });
  fake.phone.sessions = async () => { throw new Error("no list"); };
  window.__CHORD_PHONE__ = fake.phone;
  const app = render(App);
  await waitFor(() => expect(app.queryByTestId("sessions")).not.toBeNull());
  expect(app.queryByTestId("starting")).toBeNull();
});

