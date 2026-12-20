import { display, followSessions, following, resetSessions, take } from "../../src/sessions.svelte";
import { Grace } from "../../src/recovery.svelte";
import type { SessionsList } from "../../src/phone";
import { machine, session, STUDIO, LAB } from "../lists";
import { fakePhone } from "./fakePhone";

const live: SessionsList = {
  inAccount: true, relay: { state: "connected" },
  machines: [machine(STUDIO, "Studio"), machine(LAB, "Lab")],
  sessions: [session("one", "Live title")],
};
const looking = machine(STUDIO, "Studio", { state: "looking", follows: "synced" });
const shown = () => display.list(following.list)!;

beforeEach(() => { vi.useFakeTimers(); });
afterEach(() => { resetSessions(); vi.useRealTimers(); });

test("grace expires at twelve seconds and can be cancelled", () => {
  const first = new Grace();
  const stopped = new Grace();
  stopped.cancel();
  vi.advanceTimersByTime(11999);
  expect(first.pending).toBe(true);
  vi.advanceTimersByTime(1);
  expect(first.pending).toBe(false);
  expect(stopped.pending).toBe(true);
});

test("resume, discovery and failed opens share a deadline without masking the link", async () => {
  const fake = fakePhone();
  fake.setSessions(live);
  const stop = await followSessions(fake.phone);
  fake.setSessions({ ...live, relay: { state: "starting" }, machines: [], sessions: [] });
  expect(shown().sessions).toEqual(live.sessions);
  expect(shown().relay.state).toBe("connected");
  vi.advanceTimersByTime(7000);
  fake.setSessions({ ...live, machines: [looking, live.machines[1]], sessions: [] });
  vi.advanceTimersByTime(4000);
  const opening = machine(STUDIO, "Studio", { follows: "connecting" });
  const lab = machine(LAB, "Lab", { state: "offline", follows: "synced" });
  fake.setSessions({ ...live, machines: [lab, opening], sessions: [] });
  expect(following.list?.sessions).toEqual([]);
  expect(shown().sessions).toEqual(live.sessions);
  vi.advanceTimersByTime(1000);
  expect(shown().sessions).toEqual([]);
  expect(display.pending(STUDIO)).toBe(false);
  expect(display.pending(LAB)).toBe(true);
  fake.setSessions(live);
  fake.setSessions({ ...live, machines: [looking], sessions: [] });
  vi.advanceTimersByTime(11000);
  expect(shown().sessions).toEqual(live.sessions);
  stop();
});

test("sleep, refusal, removal and sign-out discard retained rows immediately", () => {
  for (const machines of [[], ...(["asleep", "closed", "update"] as const).map(state =>
    [machine(STUDIO, "Studio", { state, follows: state === "update" ? "update" : "synced" })])]) {
    take(live);
    take({ ...live, machines: [looking], sessions: [] });
    take({ ...live, machines, sessions: [] });
    expect(shown().sessions).toEqual([]);
    expect(display.pending(STUDIO)).toBe(false);
  }
  take(live);
  take({ ...live, inAccount: false, relay: { state: "signed_out" }, machines: [], sessions: [] });
  expect(shown().machines).toEqual([]);
});

test("an unlock cannot be overwritten by the preceding lock's late list", async () => {
  const fake = fakePhone();
  const controller = new AbortController();
  const old = { ...live, machines: [looking], sessions: [] };
  vi.mocked(fake.phone.sessions).mockImplementationOnce(async () => {
    controller.abort();
    take(live);
    return old;
  });
  const stop = await followSessions(fake.phone, controller.signal);
  fake.setSessions(old);
  expect(following.list).toEqual(live);
  expect(display.pending(STUDIO)).toBe(false);
  stop();
});
