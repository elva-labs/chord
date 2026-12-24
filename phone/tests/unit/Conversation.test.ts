import { cleanup, render, screen } from "@testing-library/svelte";
import { flushSync } from "svelte";
import ConversationPage from "../../src/pages/Conversation.svelte";
import { following, resetSessions, take } from "../../src/sessions.svelte";
import { closeTalk } from "../../src/talk.svelte";
import { clearOutboxes, outboxOf } from "../../src/outbox.svelte";
import { NOT_RUNNING } from "../../src/phone";
import { lock } from "../../src/gate.svelte";
import { machine, session, STUDIO, NOW } from "../lists";
import { fakePhone } from "./fakePhone";

beforeEach(() => { vi.stubGlobal("ResizeObserver", class { observe() {} unobserve() {} disconnect() {} }); });
afterEach(() => { cleanup(); vi.unstubAllGlobals(); closeTalk(); clearOutboxes(); resetSessions(); delete window.__CHORD_PHONE__; vi.useRealTimers(); });

const LOST = "11111111-1111-4111-8111-111111111111";

async function open(fake = fakePhone()) {
  vi.useFakeTimers();
  window.__CHORD_PHONE__ = fake.phone;
  fake.answerCall("integrated_history", () => ({ cut: false, items: [{ at: 1, event: { type: "message", message: "old", state: "sent", error: null, text: "Readable history", images: [] } }] }));
  fake.answerCall("integrated_snapshot", () => { throw { message: NOT_RUNNING }; });
  following.list = { inAccount: true, relay: { state: "connected" }, machines: [machine(STUDIO, "Studio")], sessions: [session("one", "First session")] };
  const view = render(ConversationPage, { props: { machine: STUDIO, token: "one" } });
  await vi.advanceTimersByTimeAsync(0);
  flushSync();
  expect(screen.getByTestId("composer-field")).toBeInTheDocument();
  return view;
}

function omit(away = false) {
  following.list = { ...following.list!, sessions: [], machines: [machine(STUDIO, "Studio", away ? { follows: "synced" } : {})] };
  flushSync();
}

test("a missing followed session expires after a grace, with history and composer available", async () => {
  await open();
  omit();
  expect(screen.queryByTestId("conversation-gone")).toBeNull();
  await vi.advanceTimersByTimeAsync(5000);
  expect(screen.getByTestId("conversation-gone")).toBeInTheDocument();
  expect(screen.getByText("Readable history")).toBeInTheDocument();
  expect(screen.getByTestId("composer-field")).toBeInTheDocument();
});

test("an away machine retains the session until it is followed again, then grants a grace", async () => {
  await open();
  omit(true);
  await vi.advanceTimersByTimeAsync(120_000);
  expect(screen.queryByTestId("conversation-gone")).toBeNull();
  omit();
  await vi.advanceTimersByTimeAsync(5000);
  expect(screen.getByTestId("conversation-gone")).toBeInTheDocument();
});

test("a returning row cancels expiry", async () => {
  await open();
  omit();
  await vi.advanceTimersByTimeAsync(4000);
  following.list = { ...following.list!, sessions: [session("one", "Returned")] };
  flushSync();
  await vi.advanceTimersByTimeAsync(5000);
  expect(screen.queryByTestId("conversation-gone")).toBeNull();
  expect(screen.getByTestId("conversation-title")).toHaveTextContent("Returned");
});

for (const props of [{ machine: STUDIO, token: "two" }, { machine: "another", token: "one" }]) {
  test(`remembered data is not used for ${JSON.stringify(props)}`, async () => {
    const view = await open();
    await view.rerender(props);
    expect(screen.getByTestId("conversation-gone")).toBeInTheDocument();
    expect(screen.queryByText("Readable history")).toBeNull();
    expect(screen.getByTestId("conversation-title")).not.toHaveTextContent("First session");
    expect(screen.queryByTestId("composer-field")).toBeNull();
  });
}

test("remounting the conversation page while its machine is offline keeps the thread", async () => {
  const view = await open();
  expect(screen.getByText("Readable history")).toBeInTheDocument();
  following.list = { ...following.list!, machines: [machine(STUDIO, "Studio", { follows: "synced" })] };
  flushSync();
  view.unmount();
  render(ConversationPage, { props: { machine: STUDIO, token: "one" } });
  flushSync();
  expect(screen.getByText("Readable history")).toBeInTheDocument();
});

test("a message the computer can't tell of says so, and not that the computer stopped", async () => {
  const fake = fakePhone();
  fake.answerCall("integrated_taken", () => ({ states: { [LOST]: "unknown" } }));
  const message = { id: LOST, text: "Open a PR", images: [], state: "held", error: null, alike: 0, doubtful: true, asked: false, at: NOW, run: "old", instance: "boot-1" };
  outboxOf(STUDIO, "one").restore(fake.phone, { machine: STUDIO, token: "one", text: "", images: [], missingImages: false, unsent: [message], doubts: [] } as never);
  await open(fake);
  await vi.advanceTimersByTimeAsync(3000);
  flushSync();
  expect(screen.getByTestId("message-failure")).toHaveTextContent(/^Studio can’t tell whether \S.* read it\./);
});

test("a machine omitted from one list leaves the displayed thread in place", async () => {
  await open();
  following.list = { ...following.list!, machines: [] };
  flushSync();
  expect(screen.getByText("Readable history")).toBeInTheDocument();
  following.list = { ...following.list!, machines: [machine(STUDIO, "Studio")] };
  flushSync();
  expect(screen.getByText("Readable history")).toBeInTheDocument();
});

test("an away conversation hides catching up until its machine returns", async () => {
  const view = await open();
  const { shownTalk } = await import("../../src/talk.svelte");
  shownTalk(STUDIO, "one")!.catchingUp = true;
  flushSync();
  await vi.advanceTimersByTimeAsync(11999);
  expect(screen.queryByTestId("conversation-catching-up")).toBeNull();
  await vi.advanceTimersByTimeAsync(1);
  expect(screen.getByTestId("conversation-catching-up")).toBeInTheDocument();
  take({ ...following.list!, machines: [machine(STUDIO, "Studio", { state: "looking", follows: "synced" })] });
  flushSync();
  expect(screen.queryByTestId("conversation-catching-up")).toBeNull();
  expect(screen.queryByTestId("conversation-stalled")).toBeNull();
  await vi.advanceTimersByTimeAsync(12000);
  expect(screen.getByTestId("conversation-stalled")).toBeInTheDocument();
  expect(screen.queryByTestId("conversation-catching-up")).toBeNull();
  view.unmount();
});

describe("notification reports", () => {
  beforeEach(() => { lock.state = "open"; });
  afterEach(() => { lock.state = "starting"; });

  async function front() {
    const fake = fakePhone();
    await open(fake);
    const shown = () => fake.calls.filter(call => call.method === "conversation_shown");
    expect(shown().at(-1)?.params).toMatchObject({ open: true, finished: true });
    return { fake, shown };
  }

  test("rereading history leaves the old turn visible without acknowledging a newer one", async () => {
    const { fake, shown } = await front();
    let finish!: () => void;
    fake.answerCall("integrated_history", () => new Promise(resolve => {
      finish = () => resolve({ cut: false, items: [] });
    }));
    const before = shown().length;
    fake.tellItem({ again: "missed" });
    await vi.advanceTimersByTimeAsync(0);
    following.list = { ...following.list!, sessions: [session("one", "First", { lastTurn: NOW, unread: true })] };
    await vi.advanceTimersByTimeAsync(10_000);
    expect(screen.getByText("Readable history")).toBeInTheDocument();
    expect(shown().length).toBeGreaterThan(before);
    for (const call of shown().slice(before)) expect(call.params.finished).not.toBe(true);
    finish();
    await vi.advanceTimersByTimeAsync(0);
    expect(shown().at(-1)?.params.finished).toBe(true);
  });

  test("a retained page closes its report when its host is unreachable", async () => {
    const { shown } = await front();
    following.list = {
      ...following.list!,
      machines: [machine(STUDIO, "Studio", { state: "offline", follows: "synced" })],
      sessions: [session("one", "First", { held: false })],
    };
    flushSync();
    expect(shown().at(-1)?.params).toEqual({ open: false, front: true });
    await vi.advanceTimersByTimeAsync(20_000);
    expect(shown().at(-1)?.params).toEqual({ open: false, front: true });
  });

  test("a child permission stays off the starter page and its report", async () => {
    const { shown } = await front();
    following.list = { ...following.list!, sessions: [
      session("one", "First"),
      session("child", "Child", { starter: "one", waits: "permission", running: true }),
    ] };
    await vi.advanceTimersByTimeAsync(10_000);
    expect(screen.queryByTestId("conversation-ask")).toBeNull();
    expect(shown().at(-1)).toMatchObject({ token: "one", params: { open: true, request: null } });
  });
});
