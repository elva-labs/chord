import { cleanup, render, screen } from "@testing-library/svelte";
import { flushSync } from "svelte";
import ConversationPage from "../../src/pages/Conversation.svelte";
import { following, resetSessions, take } from "../../src/sessions.svelte";
import { closeTalk } from "../../src/talk.svelte";
import { clearOutboxes } from "../../src/outbox.svelte";
import { NOT_RUNNING } from "../../src/phone";
import { machine, session, STUDIO } from "../lists";
import { fakePhone } from "./fakePhone";

beforeEach(() => { vi.stubGlobal("ResizeObserver", class { observe() {} unobserve() {} disconnect() {} }); });
afterEach(() => { cleanup(); vi.unstubAllGlobals(); closeTalk(); clearOutboxes(); resetSessions(); delete window.__CHORD_PHONE__; vi.useRealTimers(); });

async function open() {
  vi.useFakeTimers();
  const fake = fakePhone();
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
