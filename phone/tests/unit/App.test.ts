import { render } from "@testing-library/svelte";
import App from "../../src/App.svelte";
import type { SessionsList } from "../../src/phone";
import { resetSessions } from "../../src/sessions.svelte";
import { fakePhone } from "./fakePhone";

afterEach(() => {
  delete window.__CHORD_PHONE__;
  resetSessions();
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
});
