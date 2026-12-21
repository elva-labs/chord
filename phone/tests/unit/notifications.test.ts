import { expect, it, vi } from "vitest";
import { notificationStore, toggle, outdated } from "../../src/notifications.svelte";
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
