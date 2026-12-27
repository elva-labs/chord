import { afterEach, expect, it, vi } from "vitest";
import type { Core, ReviewerRoute, ReviewerStatus } from "$lib/core";
import { accountChange, hostedAccounts, checkOutage, restoreOutage, current, modelPin, reviewerOutages, Reviewers } from "$lib/reviewers.svelte";

const route: ReviewerRoute = {
  route: "service:lab", name: "Lab", account: null, models: ["small"], binding: "version",
  local: false, localModels: [], unavailable: null, failure: null, recommended: [],
  grant: { route: "service:lab", account: null, identity: "login" }, order: 0, limited: [],
};
const status: ReviewerStatus = {
  supported: true, pending: false, hosted: [], inactive: [], routes: [route], choice: { kind: "pinned", pin: modelPin(route, "manual") },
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
  const other = { route: "build", account: "Work", identity: "other" };
  const hosted = [other, route.grant!];
  const rows = hostedAccounts({ ...status, hosted, inactive: [other] });
  expect(rows[0]).toMatchObject({ label: "build · Work", order: 0 });
  expect(rows[0].reason).toContain("On, but not in use.");
  expect(accountChange(hosted, rows[1], -1)).toEqual({ hosted_before: hosted, hosted: [route.grant, other] });
  expect(accountChange(hosted, rows[1], "toggle")).toEqual({ hosted_before: hosted, hosted: [other] });
});

it("keeps an inactive login in both lists when another is enabled", () => {
  const saved = { route: "missing", account: null, identity: "previous" };
  const hosted = [saved];
  const rows = hostedAccounts({ ...status, hosted, inactive: hosted, routes: [{ ...route, order: null }] });
  expect(accountChange(hosted, rows[1], "toggle")).toEqual({
    hosted_before: [saved], hosted: [saved, route.grant],
  });
});

afterEach(() => { reviewerOutages.clear(); delete window.__CHORD_CORE__; });

it("reads the remote again even when key cleanup fails after a write", async () => {
  const remote = "chord://build-box/";
  const reviewerServices = vi.fn(async () => []);
  const reviewerStatus = vi.fn(async () => status);
  window.__CHORD_CORE__ = { reviewerStatus, reviewerServices } as unknown as Core;
  const page = new Reviewers(remote);
  await page.refresh(async () => { throw new Error("Delete the item by hand."); }, "service");
  expect(page.serviceError).toBe("Delete the item by hand.");
  expect(reviewerServices).toHaveBeenCalledWith(remote);
  expect(reviewerStatus).toHaveBeenCalledWith(remote);
});

it("a late outage read cannot relabel a machine after choosing Ask me", async () => {
  let answer!: (result: ReviewerStatus) => void;
  const previous = new Promise<ReviewerStatus>(resolve => answer = resolve);
  const reviewerStatus = vi.fn().mockReturnValueOnce(previous).mockResolvedValue({ ...status, choice: { kind: "rules" } });
  window.__CHORD_CORE__ = { reviewerStatus, reviewerServices: async () => [] } as unknown as Core;
  const old = checkOutage("/project");
  const page = new Reviewers("");
  await page.refresh();
  answer({ ...status, choice: { kind: "automatic" }, outage: modelPin(route, "small") });
  await old;
  expect(reviewerOutages.has(null)).toBe(false);
});

it("Automatic without recommendations has one explanation and no outage label", async () => {
  const automatic = { ...status, choice: { kind: "automatic" as const } };
  window.__CHORD_CORE__ = { reviewerStatus: async () => automatic, reviewerServices: async () => [] } as unknown as Core;
  await new Reviewers("").refresh();
  expect(current(automatic).detail).toBe("Chord asks you. No model is used.");
  expect(reviewerOutages.has(null)).toBe(false);
});

it("keeps an unknown result unknown until a retry has actually read the settings", async () => {
  let resume!: () => void;
  const wait = new Promise<void>(resolve => resume = resolve);
  const reviewerStatus = vi.fn().mockResolvedValueOnce(status).mockRejectedValueOnce("connection lost")
    .mockImplementationOnce(async () => { await wait; return status; });
  window.__CHORD_CORE__ = { reviewerStatus, reviewerServices: async () => [] } as unknown as Core;
  const page = new Reviewers("chord://build-box/");
  await page.refresh();
  await page.refresh(async () => {});
  expect(page.readError).toContain("Can't reach");
  const retry = page.refresh();
  expect(page.readError).toBeTruthy();
  resume();
  await retry;
  expect(page.readError).toBe("");
});

it("a late scan cannot restore a permission withdrawn while it was running", async () => {
  const grant = route.grant!;
  const before = { ...status, choice: { kind: "automatic" as const }, hosted: [grant] };
  const pending = { ...before, pending: true, routes: [], inactive: [grant] };
  let resume!: () => void;
  const wait = new Promise<void>(resolve => resume = resolve);
  const reviewerStatus = vi.fn().mockResolvedValueOnce(before).mockResolvedValueOnce(pending)
    .mockImplementationOnce(async () => { await wait; return before; })
    .mockResolvedValueOnce({ ...pending, hosted: [], inactive: [] });
  window.__CHORD_CORE__ = { reviewerStatus, reviewerServices: async () => [] } as unknown as Core;
  const page = new Reviewers("");
  await page.refresh();
  await page.refresh(async () => {}, "existing");
  const scan = page.refresh(undefined, "poll");
  await page.refresh(async () => {}, "existing");
  expect(reviewerStatus).toHaveBeenLastCalledWith("", { cached: true });
  resume();
  await scan;
  expect(page.status?.hosted).toEqual([]);
  expect(page.rows[0]).toMatchObject({ label: "Lab", order: null });
});

it("a limit on one model leaves other models on the login in use", () => {
  const account = { ...route, models: ["small", "large"], limited: ["small"] };
  const page = { ...status, hosted: [route.grant!], routes: [account] };
  expect(hostedAccounts(page)[0].reason).not.toContain("not in use");
  expect(hostedAccounts({ ...page, routes: [{ ...account, limited: account.models }] })[0].reason)
    .toContain("On, but not in use.");
});

const outage = { ...status, choice: { kind: "automatic" as const }, outage: modelPin(route, "small") };

it("a pending restore is retried and simultaneous checks share one read", async () => {
  const reviewerStatus = vi.fn().mockResolvedValueOnce({ ...outage, pending: true }).mockResolvedValue(outage);
  window.__CHORD_CORE__ = { reviewerStatus } as unknown as Core;
  await restoreOutage("/one");
  await Promise.all([restoreOutage("/two"), restoreOutage("/three")]);
  expect(reviewerStatus).toHaveBeenCalledTimes(2);
  expect(reviewerOutages.get(null)).toEqual(outage.outage);
  await Promise.all([checkOutage("/one"), checkOutage("/two")]);
  expect(reviewerStatus).toHaveBeenCalledTimes(3);
});

it("a cached check cannot discard the outage in a full read", async () => {
  let resume!: () => void;
  const wait = new Promise<void>(resolve => resume = resolve);
  const reviewerStatus = vi.fn().mockImplementationOnce(async () => { await wait; return outage; })
    .mockResolvedValue({ ...status, pending: true });
  window.__CHORD_CORE__ = { reviewerStatus, reviewerServices: async () => [] } as unknown as Core;
  const full = new Reviewers("").refresh();
  const cached = checkOutage("/other");
  resume();
  await Promise.all([full, cached]);
  expect(reviewerOutages.get(null)).toEqual(outage.outage);
  expect(reviewerStatus).toHaveBeenCalledTimes(1);
});

it("disconnecting forgets the settled outage read for that machine", async () => {
  const { heardState } = await import("$lib/reconnect.svelte");
  const reviewerStatus = vi.fn().mockResolvedValueOnce(outage).mockResolvedValue(status);
  window.__CHORD_CORE__ = { reviewerStatus } as unknown as Core;
  const host = "chord://build-box";
  await restoreOutage(host + "/one");
  heardState({ host, state: "disconnected" });
  await restoreOutage(host + "/two");
  expect(reviewerStatus).toHaveBeenCalledTimes(2);
  expect(reviewerOutages.has(host)).toBe(false);
});

it("a disappearing login cannot move the next switch under the pointer", async () => {
  const personal = { ...route, account: "Personal" };
  const reviewerStatus = vi.fn().mockResolvedValueOnce({ ...status, routes: [route, personal] })
    .mockResolvedValueOnce({ ...status, routes: [personal] });
  window.__CHORD_CORE__ = { reviewerStatus, reviewerServices: async () => [] } as unknown as Core;
  const page = new Reviewers("");
  await page.refresh();
  await page.refresh();
  expect(page.rows[1]?.account).toBe("Personal");
  expect(page.rows[0].grant).toBeNull();
});

it("a pending re-entry keeps the outage and lets the next attach check again", async () => {
  const reviewerStatus = vi.fn().mockResolvedValueOnce(outage)
    .mockResolvedValueOnce({ ...status, pending: true }).mockResolvedValue(status);
  window.__CHORD_CORE__ = { reviewerStatus } as unknown as Core;
  await restoreOutage("/one");
  await restoreOutage("/one", true);
  expect(reviewerOutages.get(null)).toEqual(outage.outage);
  await restoreOutage("/two");
  expect(reviewerOutages.has(null)).toBe(false);
});

it("restores only display data per machine, even across a new core connection", async () => {
  const project = "chord://preview/";
  const client = { reviewerStatus: async () => status, reviewerServices: async () => [] };
  window.__CHORD_CORE__ = client as unknown as Core;
  await new Reviewers(project).refresh();
  const memory = new Reviewers(project);
  expect(memory.preview?.pin?.model).toBe("manual");
  expect(new Reviewers("chord://elsewhere/").preview).toBeUndefined();
  window.__CHORD_CORE__ = { ...client } as unknown as Core;
  const disk = new Reviewers(project);
  expect(disk.preview).toEqual(memory.preview);
  expect(JSON.stringify(disk.preview)).not.toMatch(/identity|login|version|binding|grant/);
  expect(disk.status).toBeNull();
  expect(disk.rows).toEqual([]);
});

it("refuses confirmation across a replaced login or a newly enabled hosted account", async () => {
  const fresh = { ...status, hosted: [route.grant!], routes: [{ ...route, grant: { ...route.grant!, identity: "replacement" } }] };
  window.__CHORD_CORE__ = { reviewerStatus: async () => fresh } as unknown as Core;
  const page = new Reviewers("");
  await expect(page.verify(status, status.choice)).rejects.toThrow("changed");
  await expect(page.verify(status, { kind: "automatic" })).rejects.toThrow("changed");
});

it("names the recipient and quota without repeating the selected model", () => {
  const account = { ...route, route: "codex", name: "Codex", account: "Work" };
  const page = { ...status, routes: [account], choice: { kind: "pinned" as const, pin: modelPin(account, "small") } };
  expect(current(page).detail).toBe("Codex · Work sees the command, its paths and your latest message, and its quota is used.");
  expect(current({ ...page, routes: [{ ...account, failure: "signedOut" }] }).detail)
    .toBe("Codex · Work is signed out, so Chord asks you.");
  expect(current({ ...page, routes: [{ ...account, localModels: ["small"] }] }).detail)
    .toContain("locally");
});

it("prefers another window’s preview and rejects duplicate route keys", async () => {
  const project = "chord://shared-preview/";
  const key = "chord.reviewers.v1:chord://shared-preview";
  window.__CHORD_CORE__ = { reviewerStatus: async () => status, reviewerServices: async () => [] } as unknown as Core;
  try {
    await new Reviewers(project).refresh();
    const saved = new Reviewers(project).preview!;
    localStorage.setItem(key, JSON.stringify({ ...saved, kind: "rules", pin: null }));
    expect(new Reviewers(project).preview?.kind).toBe("rules");
    localStorage.setItem(key, JSON.stringify({ ...saved, routes: [...saved.routes, ...saved.routes] }));
    expect(new Reviewers(project).preview?.routes).toHaveLength(1);
    window.__CHORD_CORE__ = {} as Core;
    expect(new Reviewers(project).preview).toBeUndefined();
  } finally {
    localStorage.removeItem(key);
  }
});

it("settles Ask me with the cached catalogue after a successful write", async () => {
  const reviewerStatus = vi.fn().mockResolvedValue({ ...status, choice: { kind: "rules" } });
  window.__CHORD_CORE__ = { reviewerStatus } as unknown as Core;
  const page = new Reviewers("");
  await page.refresh(async () => {}, "rules");
  expect(reviewerStatus).toHaveBeenCalledWith("", { cached: true });
  expect(page.status?.choice.kind).toBe("rules");
  expect(page.saving).toBe(false);
});
