import { expect, it, vi } from "vitest";
import { followNotices, messageOf, notificationStore, toggle, outdated } from "../../src/notifications.svelte";
import { clearOutboxes, outboxOf } from "../../src/outbox.svelte";
import { current, resetRoute } from "../../src/route.svelte";
import { fakePhone } from "./fakePhone";
import { machine } from "../lists";

it("keeps alias mutes local to a host and restores them after a machine mute", async () => {
  const { phone } = fakePhone();
  phone.notifications = async (save) => ({
    choices: save ?? { on: true, machines: [], projects: { a: ["old"], b: ["new"] } },
    projects: [],
  });
  const store = notificationStore(phone);
  await store.load();
  await store.change((c) => (c.machines = toggle(c.machines, ["a"])));
  await vi.waitFor(() => expect(store.state.data?.choices.machines).toEqual(["a"]));
  await store.change((c) => (c.machines = toggle(c.machines, ["a"])));
  await vi.waitFor(() => expect(store.state.data?.choices.machines).toEqual([]));
  await store.change((c) => (c.projects.a = toggle(c.projects.a, ["old", "new"])));
  await vi.waitFor(() => expect(store.state.data?.choices.projects).toEqual({ a: [], b: ["new"] }));
});
it("distinguishes an offline computer from an old host", () => {
  expect(outdated(machine("a", "studio", { follows: "synced" }))).toBe(false);
  expect(outdated(machine("a", "studio", { notifications: false }))).toBe(true);
});

it("shows a mute before the local save returns", async () => {
  const { phone } = fakePhone();
  const data = { choices: { on: true, machines: [], projects: {} }, projects: [] };
  let finish!: (value: typeof data) => void;
  const pending = new Promise<typeof data>(resolve => finish = resolve);
  phone.notifications = async (save) => save ? pending : data;
  const store = notificationStore(phone);
  await store.load();
  store.change(c => c.permission = false);
  expect(store.state.data?.choices.permission).toBe(false);
  finish(data);
  await vi.waitFor(() => expect(store.state.busy).toBe(false));
});

it("reads the message a notice is of from its id", () => {
  expect(messageOf("EREREREREREREREREREREQ")).toBe("11111111-1111-1111-1111-111111111111");
  expect(messageOf("-_-_-_-_-_-_-_-_-_-_-w")).toBe("fbffbffb-ffbf-fbff-bffb-ffbffbffbffb");
  expect(messageOf("opaque")).toBeNull();
});

it.each([true, false])("opens a tapped notice at its message, or asks what it is of: %s", async (here) => {
  const { phone } = fakePhone();
  const asked = vi.fn(async () => "expired" as const);
  phone.destination = asked;
  const consumed = vi.fn();
  window.ChordSystem = { pendingNotice: () => "EREREREREREREREREREREQ", consumedNotice: consumed } as unknown as typeof window.ChordSystem;
  const id = "11111111-1111-1111-1111-111111111111";
  if (here) void outboxOf("desk", "t").send(phone, id, "Open a PR", [], 0);
  const stop = followNotices(phone);
  try {
    await vi.waitFor(() => expect(consumed).toHaveBeenCalledOnce());
    if (here) await vi.waitFor(() => expect(current()).toEqual({ screen: "session", machine: "desk", token: "t", unsent: id }));
    else expect(current()).toEqual({ screen: "sessions" });
    expect(asked).toHaveBeenCalledTimes(here ? 0 : 1);
  } finally {
    stop();
    clearOutboxes();
    resetRoute();
    delete window.ChordSystem;
  }
});
