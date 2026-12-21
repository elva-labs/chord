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
  store.change((c) => (c.machines = toggle(c.machines, ["a"])));
  await vi.waitFor(() => expect(store.state.data?.choices.machines).toEqual(["a"]));
  store.change((c) => (c.machines = toggle(c.machines, ["a"])));
  await vi.waitFor(() => expect(store.state.data?.choices.machines).toEqual([]));
  store.change((c) => (c.projects.a = toggle(c.projects.a, ["old", "new"])));
  await vi.waitFor(() => expect(store.state.data?.choices.projects).toEqual({ a: [], b: ["new"] }));
});
it("distinguishes an offline computer from an old host", () => {
  expect(outdated(machine("a", "studio", { follows: "synced" }))).toBe(false);
  expect(outdated(machine("a", "studio", { notifications: false }))).toBe(true);
});
