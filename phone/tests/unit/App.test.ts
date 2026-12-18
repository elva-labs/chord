import { render } from "@testing-library/svelte";
import App from "../../src/App.svelte";
import { lock } from "../../src/gate.svelte";
import type { SessionsList } from "../../src/phone";
import { resetSessions } from "../../src/sessions.svelte";
import { fakePhone } from "./fakePhone";

afterEach(() => {
  delete window.__CHORD_PHONE__;
  resetSessions();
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
});
