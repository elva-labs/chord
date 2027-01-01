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
const looking = machine(STUDIO, "Studio", { state: "looking", follows: "away" });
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
  const lab = machine(LAB, "Lab", { state: "offline", follows: "away" });
  fake.setSessions({ ...live, machines: [lab, opening], sessions: [] });
  expect(following.list?.sessions).toEqual([]);
  expect(shown().sessions).toEqual(live.sessions);
  vi.advanceTimersByTime(1000);
  expect(shown().sessions).toEqual([]);
  expect(display.pending(STUDIO)).toBe(false);
  expect(display.pending(LAB)).toBe(true);
  fake.setSessions(live);
  vi.advanceTimersByTime(3000);
  fake.setSessions({ ...live, machines: [looking], sessions: [] });
  vi.advanceTimersByTime(11000);
  expect(shown().sessions).toEqual(live.sessions);
  stop();
});

test("sleep, refusal, removal and sign-out discard retained rows immediately", () => {
  for (const machines of [[], ...(["asleep", "closed", "update"] as const).map(state =>
    [machine(STUDIO, "Studio", { state, follows: state === "update" ? "update" : "away" })])]) {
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

test("the first broker attempt fails and the next succeeds without changing the display", () => {
  take(live);
  for (const state of ["connecting", "waiting", "connecting"] as const) {
    take({ ...live, relay: { state }, machines: [], sessions: [] });
    vi.advanceTimersByTime(1000);
    expect(shown()).toEqual(live);
  }
  take(live);
  vi.advanceTimersByTime(12000);
  expect(shown()).toEqual(live);
  expect(display.pending(STUDIO)).toBe(false);
});

test("brief connections do not keep flapping quiet forever", () => {
  take(live);
  const lost = { ...live, machines: [looking], sessions: [] };
  for (let i = 0; i < 3; i++) {
    take(lost);
    vi.advanceTimersByTime(2000);
    take(live);
    expect(shown()).toEqual(live);
    vi.advanceTimersByTime(2000);
  }
  take(lost);
  expect(shown().machines[0].state).toBe("looking");
  take(live);
  vi.advanceTimersByTime(3000);
  take(lost);
  expect(shown().machines[0].state).toBe("online");
});

test("returning restarts a pending interruption as well as an expired one", () => {
  take(live);
  const lost = { ...live, machines: [looking], sessions: [] };
  take(lost);
  for (const elapsed of [8000, 60000]) {
    vi.advanceTimersByTime(elapsed);
    display.resume();
    vi.advanceTimersByTime(11999);
    expect(shown().sessions).toEqual(live.sessions);
    vi.advanceTimersByTime(1);
    expect(shown().sessions).toEqual([]);
  }
});

test("only first discovery loads an empty list", () => {
  const empty = { ...live, sessions: [] };
  const lost = { ...empty, machines: [looking] };
  take(lost);
  expect(display.reaching(shown(), null)).toBe(true);
  take(empty);
  take({ ...lost, machines: [], relay: { state: "waiting" } });
  expect(display.reaching(shown(), null)).toBe(false);
  take(lost);
  expect(display.reaching(shown(), null)).toBe(false);
});

test("after a long absence only a machine held on leaving gets fresh grace", () => {
  take(live);
  const lost = { ...live, machines: [looking, live.machines[1]], sessions: [] };
  take(lost);
  display.leave(lost);
  take({ ...lost, machines: [looking, machine(LAB, "Lab", { state: "offline", follows: "away" })] });
  vi.advanceTimersByTime(180_001);
  display.resume();
  expect(display.pending(STUDIO)).toBe(false);
  expect(display.pending(LAB)).toBe(true);
});

test("an already reported offline machine stays offline even after a recent connection", () => {
  take(live);
  const offline = { ...live, machines: [machine(STUDIO, "Studio", { state: "offline", follows: "away" })], sessions: [] };
  take(offline);
  vi.advanceTimersByTime(12_000);
  display.leave(offline);
  display.resume();
  expect(shown()).toEqual(offline);
});

test("returning while the first list is pending hides the host timeout", () => {
  const opening = { ...live, machines: [machine(STUDIO, "Studio", { follows: "connecting" })], sessions: [] };
  take(opening);
  display.leave(opening);
  vi.advanceTimersByTime(200_000);
  display.resume();
  expect(display.pending(STUDIO)).toBe(true);
  vi.advanceTimersByTime(12_000);
  expect(display.pending(STUDIO)).toBe(false);
});

test("rediscovery just after return shares the remaining foreground grace", () => {
  const away = { ...live, machines: [looking], sessions: [] };
  take(away);
  display.leave(away);
  vi.advanceTimersByTime(200_000);
  display.resume();
  vi.advanceTimersByTime(2000);
  take({ ...away, machines: [machine(STUDIO, "Studio", { follows: "connecting" })] });
  expect(display.pending(STUDIO)).toBe(true);
  vi.advanceTimersByTime(10_000);
  expect(display.pending(STUDIO)).toBe(false);
});
