import { current, push, resetRoute, route } from "../../src/route.svelte";
import { beforeLock, capturePlace, forgetPlace, lockPlace, placeOf, placeShown, restorePlace, savePlace } from "../../src/place.svelte";

afterEach(() => {
  forgetPlace();
  resetRoute();
});

it("captures the underlying thread and only the viewer that is still open", () => {
  const reads: string[] = [];
  const leave = beforeLock(() => reads.push("thread"));
  const close = beforeLock(() => reads.push("first"));
  close();
  const done = beforeLock(() => reads.push("second"));
  capturePlace(true);
  done();
  leave();
  capturePlace(true);
  expect(reads).toEqual(["thread", "second"]);
});

it("keeps the selected row on its route and only identifiers and geometry on disk", () => {
  push({ screen: "session", machine: "desk", token: "walk", first: { id: "one", text: "private message" } });
  const page = placeOf();
  page.media = true;
  page.select({ id: "guide", caption: "private caption", at: 123, files: [
    { name: "private.svg", index: 0, size: 12, kind: "image" },
    { name: "private.md", index: 1, size: 12, kind: "document" },
  ] });
  page.choose(1);
  page.point.y = 417;
  page.search = "private query";
  savePlace("phone");
  expect(JSON.stringify(localStorage)).not.toContain("private");
  expect(placeOf().row).toBe(page.row);
  resetRoute();
  restorePlace("other");
  expect(current().screen).toBe("sessions");
  restorePlace("phone");
  expect(current()).toEqual({ screen: "session", machine: "desk", token: "walk" });
  expect(placeOf().row).toBeUndefined();
  expect(placeOf().viewer).toBe("guide");
  expect(placeOf().index).toBe(1);
  expect(placeOf().point.y).toBe(417);
  placeOf().choose(0);
  expect(placeOf().point.y).toBe(0);
  placeOf().select();
  placeOf().media = false;
  savePlace("phone");
  resetRoute();
  restorePlace("phone");
  expect(current().screen).toBe("sessions");
});

it("restores notification settings above Settings and forgets them on removal", () => {
  push({ screen: "settings" });
  push({ screen: "notifications" });
  placeOf().top = 150;
  savePlace(null);
  resetRoute();
  restorePlace(null);
  expect(route.stack.map(entry => entry.screen)).toEqual(["sessions", "settings", "notifications"]);
  expect(placeOf().top).toBe(150);
  forgetPlace();
  resetRoute();
  restorePlace(null);
  expect(current().screen).toBe("sessions");
});

it("ignores unreadable storage and never revives a confirmation from disk", () => {
  localStorage.setItem("chord-phone-place-v1", "{");
  restorePlace(null);
  expect(current().screen).toBe("sessions");
  push({ screen: "session", machine: "desk", token: "walk" });
  placeOf().sheet = "confirm";
  savePlace(null);
  resetRoute();
  restorePlace(null);
  expect(placeOf().sheet).toBe("mode");
});

it("restores a file once more only after it has shown", () => {
  const key = "chord-phone-place-v1";
  const start = () => { resetRoute(); restorePlace("phone"); };
  const marked = () => JSON.parse(localStorage.getItem(key)!).opening;
  push({ screen: "session", machine: "desk", token: "walk" });
  placeOf().media = true;
  placeOf().viewer = "guide";
  savePlace("phone");
  expect(marked()).toBeUndefined();
  for (let i = 0; i < 3; i++) {
    start();
    expect(placeOf().viewer).toBe("guide");
    expect(marked()).toBe(true);
    placeOf().reached("opening");
    placeOf().reached("shown");
    expect(marked()).toBeUndefined();
  }
  start();
  placeOf().reached("waiting");
  expect(marked()).toBeUndefined();
  placeOf().reached("opening");
  expect(marked()).toBe(true);
  start();
  expect(current().screen).toBe("session");
  expect(placeOf().viewer).toBeUndefined();
  expect(placeOf().media).toBe(true);
});

it("brings New session back as far down as it was, and names no folder on disk", () => {
  push({ screen: "new" });
  placeOf().top = 640;
  placeOf().places = true;
  placeOf().trusting = "/home/me/private";
  savePlace("phone");
  expect(JSON.stringify(localStorage)).not.toContain("private");
  resetRoute();
  restorePlace("phone");
  expect(current().screen).toBe("new");
  expect(placeOf()).toMatchObject({ top: 640, places: true, trusting: undefined });
});

it("tells another file apart from another position", () => {
  push({ screen: "session", machine: "desk", token: "walk" });
  placeOf().viewer = "guide";
  const first = placeShown("phone");
  placeOf().point.y = 40;
  placeOf().point.scale = 2;
  placeOf().mediaTop = 9;
  expect(placeShown("phone")).toBe(first);
  placeOf().choose(1);
  const second = placeShown("phone");
  expect(second).not.toBe(first);
  placeOf().sheet = "compact";
  expect(placeShown("phone")).not.toBe(second);
});

it("does not hold a page ended while hidden or locked against the file", () => {
  const key = "chord-phone-place-v1";
  push({ screen: "session", machine: "desk", token: "walk" });
  placeOf().viewer = "guide";
  savePlace("phone");
  resetRoute();
  restorePlace("phone");
  const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
  savePlace("phone");
  expect(JSON.parse(localStorage.getItem(key)!).opening).toBeUndefined();
  hidden.mockRestore();
  lockPlace(true);
  savePlace("phone");
  lockPlace(false);
  expect(JSON.parse(localStorage.getItem(key)!).opening).toBeUndefined();
});

it("opens the team's run again at the view that was on top, and none it does not know", () => {
  push({ screen: "session", machine: "desk", token: "walk" });
  placeOf().run = ["run", "gate:4", "waive:4"];
  savePlace("phone");
  resetRoute();
  restorePlace("phone");
  expect(placeOf().run).toEqual(["run", "gate:4", "waive:4"]);
  placeOf().run = ["run", "elsewhere"];
  savePlace("phone");
  resetRoute();
  restorePlace("phone");
  expect(placeOf().run).toBeNull();
});
