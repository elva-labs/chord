import { afterEach, expect, it, vi } from "vitest";
import type { Core, ReviewerRoute, ReviewerStatus } from "$lib/core";
import { current, modelPin, reorder, Reviewers } from "$lib/reviewers.svelte";

const route: ReviewerRoute = {
  route: "service:lab", name: "Lab", account: null, models: ["small"], binding: "version",
  local: false, localModels: [], unavailable: null, failure: null, recommended: [],
  grant: { route: "service:lab", account: null, identity: "login" }, order: 0, limited: [],
};
const status: ReviewerStatus = {
  supported: true, routes: [route], choice: { kind: "pinned", pin: modelPin(route, "manual") },
  automatic: { pin: null, reason: "No model is recommended yet." }, outage: null,
};

it("keeps an unlisted pin and requires a fresh choice after an address change", () => {
  expect(current(status)).toMatchObject({ active: true, name: "Lab · manual", local: false });
  expect(current({ ...status, routes: [{ ...route, binding: "new" }] })).toMatchObject({ active: false, changed: true });
  expect(current({ ...status, routes: [] }).detail).toContain("no longer available");
  expect(current({ ...status, choice: { kind: "rules" } }).detail).not.toContain("Lab");
});

it.each([["signedOut", "enter its key"], ["limited", "limit"], ["offline", "Reconnect"], ["timedOut", "try again"]])(
  "shows a paused %s reviewer and a remedy", (failure, remedy) => {
    const view = current({ ...status, pause: { failure, reason: "No answer." } });
    expect(view.active).toBe(false);
    expect(view.detail).toContain(remedy);
    expect(view.detail).toContain("Paused. No answer.");
  },
);

it("orders the exact enabled login identities and leaves other accounts off", () => {
  const other = { ...route, order: 1, grant: { ...route.grant!, identity: "other" } };
  const routes = [other, { ...route, order: null }, route];
  expect(reorder(routes, other, -1)).toEqual([other.grant, route.grant]);
  expect(reorder(routes, route, "toggle")).toEqual([other.grant]);
});

afterEach(() => { delete window.__CHORD_CORE__; });

it("reads the remote again even when key cleanup fails after a write", async () => {
  const remote = "chord://build-box/";
  const reviewerServices = vi.fn(async () => []);
  const reviewerStatus = vi.fn(async () => status);
  window.__CHORD_CORE__ = { reviewerStatus, reviewerServices } as unknown as Core;
  const page = new Reviewers(remote);
  await page.refresh(async () => { throw new Error("Delete the item by hand."); }, true);
  expect(page.serviceError).toBe("Delete the item by hand.");
  expect(reviewerServices).toHaveBeenCalledWith(remote);
  expect(reviewerStatus).toHaveBeenCalledWith(remote);
});
