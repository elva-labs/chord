import { fireEvent, render, screen } from "@testing-library/svelte";
import Locked from "../../src/pages/Locked.svelte";
import NoScreenLock from "../../src/pages/NoScreenLock.svelte";
import Unavailable from "../../src/pages/Unavailable.svelte";
import { lock } from "../../src/gate.svelte";
import { fakePhone } from "./fakePhone";

let fake: ReturnType<typeof fakePhone>;

beforeEach(() => {
  fake = fakePhone();
  window.__CHORD_PHONE__ = fake.phone;
});

afterEach(() => {
  delete window.__CHORD_PHONE__;
  lock.state = "starting";
  lock.unlocking = false;
  lock.said = null;
});

describe("Locked", () => {
  it("unlocks from its button and says when the prompt did not take it", async () => {
    lock.state = "locked";
    fake.answer("failed");
    render(Locked);
    expect(screen.getByRole("heading", { name: "Chord is locked" })).toBeInTheDocument();
    expect(screen.queryByTestId("locked-said")).toBeNull();
    await fireEvent.click(screen.getByTestId("unlock"));
    expect(fake.phone.unlock).toHaveBeenCalledTimes(1);
    expect(await screen.findByTestId("locked-said")).toHaveTextContent("That was not recognised. Try again.");
  });

  it("cannot be tapped while the prompt is up", () => {
    lock.state = "locked";
    lock.unlocking = true;
    render(Locked);
    expect(screen.getByTestId("unlock")).toBeDisabled();
  });
});

describe("NoScreenLock", () => {
  it("opens the settings, and says when they did not open", async () => {
    render(NoScreenLock);
    expect(screen.getByRole("heading", { name: "Set a screen lock first" })).toBeInTheDocument();
    await fireEvent.click(screen.getByTestId("open-lock-settings"));
    expect(fake.phone.openLockSettings).toHaveBeenCalledTimes(1);
    expect(screen.queryByTestId("no-screen-lock-said")).toBeNull();

    vi.mocked(fake.phone.openLockSettings).mockRejectedValueOnce(new Error("no"));
    await fireEvent.click(screen.getByTestId("open-lock-settings"));
    expect(await screen.findByTestId("no-screen-lock-said")).toBeInTheDocument();
  });
});

describe("Unavailable", () => {
  it("says the storage did not open and offers nothing to tap", () => {
    render(Unavailable);
    expect(screen.getByRole("heading", { name: "Chord cannot open secure storage" })).toBeInTheDocument();
    expect(screen.queryByRole("button")).toBeNull();
  });
});
