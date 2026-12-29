import { current, push, resetRoute, route } from "../../src/route.svelte";
import { beforeLock, capturePlace, forgetPlace, placeOf, restorePlace, savePlace } from "../../src/place.svelte";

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
  capturePlace();
  done();
  leave();
  capturePlace();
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
