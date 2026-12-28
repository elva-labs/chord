import { followGate, lock, unlock, unlockWords } from "../../src/gate.svelte";
import { fakePhone } from "./fakePhone";

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

afterEach(() => {
  lock.state = "starting";
  lock.unlocking = false;
  lock.said = null;
});

describe("followGate", () => {
  it("asks for the prompt when the app is found locked at a fresh start", async () => {
    const fake = fakePhone();
    fake.setGate({ state: "locked", ask: false });
    const stop = followGate(fake.phone);
    await vi.waitFor(() => expect(fake.phone.unlock).toHaveBeenCalledTimes(1));
    expect(lock.state).toBe("locked");
    stop();
  });

  it("listens before it asks where the lock stands, and stops listening", async () => {
    const fake = fakePhone();
    fake.setGate({ state: "starting", ask: false });
    const stop = followGate(fake.phone);
    await vi.waitFor(() => expect(fake.phone.gate).toHaveBeenCalled());
    expect(fake.gateListeners()).toBe(1);
    fake.tell({ state: "no-screen-lock", ask: false });
    expect(lock.state).toBe("no-screen-lock");
    stop();
    expect(fake.gateListeners()).toBe(0);
    expect(fake.phone.unlock).not.toHaveBeenCalled();
  });

  it("asks once when a change arrives before the first answer", async () => {
    const fake = fakePhone();
    fake.setGate({ state: "locked", ask: false });
    fake.answer("cancelled");
    let release = () => {};
    vi.mocked(fake.phone.gate).mockImplementationOnce(
      () => new Promise((resolve) => (release = () => resolve({ state: "locked", ask: false }))),
    );
    const stop = followGate(fake.phone);
    await vi.waitFor(() => expect(fake.phone.gate).toHaveBeenCalled());
    fake.tell({ state: "locked", ask: true });
    await settle();
    release();
    await settle();
    expect(fake.phone.unlock).toHaveBeenCalledTimes(1);
    stop();
  });

  it("asks again when the phone is unlocked, and not when it locks", async () => {
    const fake = fakePhone();
    fake.setGate({ state: "open", ask: false });
    const stop = followGate(fake.phone);
    await vi.waitFor(() => expect(lock.state).toBe("open"));
    fake.tell({ state: "locked", ask: false });
    await settle();
    expect(fake.phone.unlock).not.toHaveBeenCalled();
    fake.tell({ state: "locked", ask: true });
    await vi.waitFor(() => expect(fake.phone.unlock).toHaveBeenCalledTimes(1));
    stop();
  });

  it("asks once more when the phone was unlocked while a prompt was ending", async () => {
    const fake = fakePhone();
    fake.setGate({ state: "locked", ask: false });
    let end = () => {};
    vi.mocked(fake.phone.unlock).mockImplementationOnce(
      () => new Promise((resolve) => (end = () => resolve("cancelled"))),
    );
    const stop = followGate(fake.phone);
    await vi.waitFor(() => expect(fake.phone.unlock).toHaveBeenCalledTimes(1));
    fake.answer("cancelled");
    fake.tell({ state: "locked", ask: true });
    await settle();
    expect(fake.phone.unlock).toHaveBeenCalledTimes(1);
    end();
    await settle();
    expect(fake.phone.unlock).toHaveBeenCalledTimes(2);
    expect(lock.unlocking).toBe(false);
    stop();
  });

  it("shows the storage as unavailable when the app cannot say where the lock stands", async () => {
    const fake = fakePhone();
    fake.setGate(new Error("gone"));
    const stop = followGate(fake.phone);
    await vi.waitFor(() => expect(lock.state).toBe("unavailable"));
    stop();
  });
});

describe("unlock", () => {
  it("keeps one prompt up at a time and says how it ended", async () => {
    const fake = fakePhone();
    lock.state = "locked";
    fake.answer("failed");
    await Promise.all([unlock(fake.phone), unlock(fake.phone)]);
    expect(fake.phone.unlock).toHaveBeenCalledTimes(1);
    expect(lock.said).toBe("failed");
    expect(lock.unlocking).toBe(false);
  });

  it("asks nothing unless the app is locked", async () => {
    const fake = fakePhone();
    lock.state = "no-screen-lock";
    await unlock(fake.phone);
    expect(fake.phone.unlock).not.toHaveBeenCalled();
  });

  it("takes a call that fails as a prompt that could not be shown", async () => {
    const fake = fakePhone();
    lock.state = "locked";
    fake.answer(new Error("gone"));
    await unlock(fake.phone);
    expect(lock.said).toBe("unavailable");
  });

  it("forgets what it said once the lock moves on", async () => {
    const fake = fakePhone();
    fake.setGate({ state: "locked", ask: false });
    fake.answer("failed");
    const stop = followGate(fake.phone);
    await vi.waitFor(() => expect(lock.said).toBe("failed"));
    fake.tell({ state: "open", ask: false });
    expect(lock.said).toBeNull();
    stop();
  });
});

describe("unlockWords", () => {
  it("says something only for a failure the person can act on", () => {
    expect(unlockWords("failed")).toBe("That was not recognised. Try again.");
    expect(unlockWords("unavailable")).toBe("The phone could not ask. Try again.");
    expect(unlockWords("still-locked")).toBe("The phone says it is still locked. Lock it, unlock it and try again.");
    expect(unlockWords("cancelled")).toBeNull();
    expect(unlockWords("opened")).toBeNull();
    expect(unlockWords(null)).toBeNull();
  });
});
