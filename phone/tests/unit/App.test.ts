import { push, resetRoute } from "../../src/route.svelte";
import { closeTalk } from "../../src/talk.svelte";
import { STUDIO, machine, session } from "../lists";
import { render } from "@testing-library/svelte";
import App from "../../src/App.svelte";
import { lock } from "../../src/gate.svelte";
import { clearOutboxes, outboxOf } from "../../src/outbox.svelte";
import type { SessionsList } from "../../src/phone";
import { resetSessions } from "../../src/sessions.svelte";
import { fakePhone } from "./fakePhone";

afterEach(() => {
  closeTalk();
  resetRoute();
  vi.unstubAllGlobals();
  delete window.__CHORD_PHONE__;
  resetSessions();
  clearOutboxes();
  lock.state = "starting";
});

describe("App", () => {
  it("stops following the sessions when it goes before following started", async () => {
    const fake = fakePhone();
    fake.setGate({ state: "open", ask: false });
    let listening: ((value: void) => void) | undefined;
    const onSessions = fake.phone.onSessions;
    fake.phone.onSessions = async (heard: (list: SessionsList) => void) => {
      await new Promise((resolve) => (listening = resolve));
      return onSessions(heard);
    };
    window.__CHORD_PHONE__ = fake.phone;
    const app = render(App);
    await vi.waitFor(() => expect(listening).toBeDefined());
    app.unmount();
    listening?.();
    await vi.waitFor(() => expect(fake.phone.sessions).toHaveBeenCalled());
    await Promise.resolve();
    expect(fake.sessionListeners()).toBe(0);
  });

  it("shows the starting page, not Welcome, until the app first gives the list", async () => {
    const fake = fakePhone();
    fake.setGate({ state: "open", ask: false });
    let answer: ((list: SessionsList) => void) | undefined;
    fake.phone.sessions = () => new Promise((resolve) => (answer = resolve));
    window.__CHORD_PHONE__ = fake.phone;
    const app = render(App);
    await vi.waitFor(() => expect(answer).toBeDefined());
    expect(app.queryByTestId("starting")).not.toBeNull();
    expect(app.queryByTestId("welcome")).toBeNull();

    answer?.({ inAccount: false, relay: { state: "signed_out" }, machines: [], sessions: [] });
    await vi.waitFor(() => expect(app.queryByTestId("welcome")).not.toBeNull());
    expect(app.queryByTestId("starting")).toBeNull();
  });

  it("shows Welcome when the app cannot give the list", async () => {
    const fake = fakePhone();
    fake.setGate({ state: "open", ask: false });
    fake.phone.sessions = async () => {
      throw new Error("no list");
    };
    window.__CHORD_PHONE__ = fake.phone;
    const app = render(App);
    await vi.waitFor(() => expect(app.queryByTestId("welcome")).not.toBeNull());
  });

  it("follows the sessions only while the app is open, and asks anew each time it opens", async () => {
    const fake = fakePhone();
    window.__CHORD_PHONE__ = fake.phone;
    render(App);
    await vi.waitFor(() => expect(lock.state).toBe("locked"));
    expect(fake.phone.onSessions).not.toHaveBeenCalled();
    expect(fake.phone.sessions).not.toHaveBeenCalled();

    fake.tell({ state: "open", ask: false });
    await vi.waitFor(() => expect(fake.phone.sessions).toHaveBeenCalledTimes(1));
    expect(fake.sessionListeners()).toBe(1);

    fake.tell({ state: "locked", ask: false });
    await vi.waitFor(() => expect(fake.sessionListeners()).toBe(0));

    fake.tell({ state: "open", ask: false });
    await vi.waitFor(() => expect(fake.phone.sessions).toHaveBeenCalledTimes(2));
    expect(fake.sessionListeners()).toBe(1);
  });

  it("keeps what was written through a lock, and clears it without a screen lock or an account", async () => {
    const fake = fakePhone();
    const list = (inAccount: boolean): SessionsList => ({
      inAccount,
      relay: { state: "connected" },
      machines: [],
      sessions: [],
    });
    fake.setSessions(list(true));
    window.__CHORD_PHONE__ = fake.phone;
    const app = render(App);
    await vi.waitFor(() => expect(lock.state).toBe("locked"));
    const open = async () => {
      fake.tell({ state: "open", ask: false });
      await vi.waitFor(() => expect(app.queryByTestId("sessions")).not.toBeNull());
    };
    const written = () => outboxOf("studio", "tok-1").text;

    await open();
    outboxOf("studio", "tok-1").text = "Half a thought";
    fake.tell({ state: "locked", ask: false });
    await vi.waitFor(() => expect(app.queryByTestId("sessions")).toBeNull());
    await open();
    expect(written()).toBe("Half a thought");

    fake.tell({ state: "no-screen-lock", ask: false });
    await vi.waitFor(() => expect(written()).toBe(""));

    await open();
    outboxOf("studio", "tok-1").text = "Another";
    fake.setSessions(list(false));
    await vi.waitFor(() => expect(written()).toBe(""));
  });
});

it("changing directly between conversations follows the session now on screen", async () => {
  vi.stubGlobal("ResizeObserver", class {
    observe() {}
    unobserve() {}
    disconnect() {}
  });
  const fake = fakePhone();
  fake.setGate({ state: "open", ask: false });
  fake.setSessions({ inAccount: true, relay: { state: "connected" }, machines: [machine(STUDIO, "studio")], sessions: [session("one", "First"), session("two", "Second")] });
  fake.answerCall("integrated_snapshot", (_, of) => ({ run: `run-${of.token}`, state: "idle", turn: false, settings: { model: null, mode: null, effort: null }, efforts: [], ready: null, requests: [], messages: [], limits: null }));
  fake.answerCall("integrated_history", () => ({ items: [], cut: false }));
  window.__CHORD_PHONE__ = fake.phone;
  const app = render(App);
  await vi.waitFor(() => expect(app.queryByTestId("sessions")).not.toBeNull());
  push({ screen: "session", machine: STUDIO, token: "one" });
  await vi.waitFor(() => expect(fake.phone.conversationFollow).toHaveBeenLastCalledWith(STUDIO, "one"));
  push({ screen: "session", machine: STUDIO, token: "two" });
  await vi.waitFor(() => expect(fake.phone.conversationFollow).toHaveBeenLastCalledWith(STUDIO, "two"));
  expect(app.getByTestId("conversation-title").textContent).toBe("Second");
});
