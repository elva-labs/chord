import { withLoginCore } from "../fakeLogins";
import { beforeEach, expect, it, vi } from "vitest";
import { accounts, adoptAccounts, reset as resetAccounts } from "$lib/accounts.svelte";
import { captureLogin, loginForChoice, loginLabel, loginUnread, readLoginStore, resetLogins, resolveChoices, savedLogin, sessionDir } from "$lib/logins.svelte";
import { heardLimits, limitsOf, resetLimits } from "$lib/limits.svelte";
import type { HarnessId, SessionLogin, SessionLoginRequest } from "$lib/core";

const held = vi.hoisted(() => new Map<string, SessionLogin>());
const stores = vi.hoisted(() => ({ logins: {} as Record<string, SessionLogin> }));
vi.mock("$lib/core", () => ({ core: () => withLoginCore({
  sessionStoreGet: async () => ({ unreadable: false, data: { sessionLogins: stores.logins } }),
  sessionLogin: async (_project: string, request: SessionLoginRequest) => {
    const directory = request.directory ?? null;
    if (!request.id && !request.token && held.has("resolved")) return held.get("resolved")!;
    const login = { harness: request.harness, directory, folder: directory ?? "/scratch/default", defaultFolder: "/scratch/default", account: request.account ?? null };
    const key = request.id ?? request.token;
    if (!key) return login;
    if (!held.has(key)) held.set(key, login);
    return held.get(key)!;
  },
}) }));

beforeEach(() => { held.clear(); resetLogins(); resetAccounts(); resetLimits(); });

it("reads a conversation elsewhere from the folder that machine keeps for it", async () => {
  // Work is an account of the other machine alone.
  stores.logins = {
    "claude-code:there": { harness: "claude-code", directory: "/home/lab/.claude-work", folder: "/home/lab/.claude-work", defaultFolder: "/home/lab/.claude", account: "Work" },
  };
  const row = { project: "chord://lab/scratch/project", agent: "claude-code" as HarnessId, account: "Work", id: "there" };
  expect(sessionDir(row)).toBeUndefined();
  expect(loginUnread(row)).toBe(true);
  await readLoginStore(row.project);
  expect(loginUnread(row)).toBe(false);
  expect(sessionDir(row)).toBe("/home/lab/.claude-work");
  expect(loginUnread({ ...row, project: "/scratch/project" })).toBe(false);
});

it("retains the first login when the account is edited or removed", async () => {
  adoptAccounts({ list: { Work: { directories: { codex: "/scratch/first" } } }, everywhere: null, overrides: {} });
  const row = { project: "/scratch/project", agent: "codex" as HarnessId, account: "Work", id: "conversation" };
  await captureLogin(row);
  accounts.list.Work.codex = "/scratch/second";
  expect(sessionDir(row)).toBe("/scratch/first");
  await resolveChoices(row.project, row.agent);
  expect(loginLabel(row)).toBe("/scratch/first");
  delete accounts.list.Work;
  expect(savedLogin(row)?.account).toBe("Work");
  expect(sessionDir(row)).toBe("/scratch/first");
});

it("names Default first and holds one allowance for shared directory values", async () => {
  adoptAccounts({ list: { Work: { directories: { "claude-code": "/scratch/claude" }, own: ["codex"] }, Personal: { directories: { "claude-code": "/scratch/claude" }, own: ["codex"] } }, everywhere: null, overrides: {} });
  await resolveChoices("/scratch/project", "codex");
  const row = { project: "/scratch/project", agent: "codex" as HarnessId, account: "Work", id: "conversation" };
  await captureLogin(row);
  expect(loginLabel(row)).toBe("Default");
  heardLimits(null, "Work", { type: "limits", agent: "codex", plan: null, windows: [], takenAt: 1, readAt: 1 });
  expect(limitsOf(null, "codex", "Personal")).toEqual(limitsOf(null, "codex", "Work"));
  expect(limitsOf(null, "codex", null)).not.toBeNull();
});

it("compares inherited profiles and approvals by login after an account edit", async () => {
  adoptAccounts({ list: { Work: { directories: { codex: "/scratch/shared" } }, Personal: { directories: { codex: "/scratch/shared" } } }, everywhere: null, overrides: {} });
  const row = { project: "/scratch/project", agent: "codex" as HarnessId, account: "Work", id: "parent" };
  await captureLogin(row);
  accounts.list.Work.codex = "/scratch/new";
  await resolveChoices(row.project, "codex");
  const { sharesLogin } = await import("$lib/logins.svelte");
  expect(sharesLogin(row, row.project, "codex", "Personal")).toBe(true);
  expect(sharesLogin(row, row.project, "codex", "Work")).toBe(false);
  expect(sharesLogin(row, "chord://other/scratch/project", "codex", "Personal")).toBe(false);
});

it("keeps Default as no launch override after its account changes", async () => {
  adoptAccounts({ list: { Work: { directories: { "claude-code": "/scratch/claude" }, own: ["codex"] } }, everywhere: null, overrides: {} });
  const row = { project: "/scratch/project", agent: "codex" as HarnessId, account: "Work", id: "default" };
  await captureLogin(row);
  accounts.list.Work.codex = "/scratch/new";
  expect(sessionDir(row)).toBeUndefined();
  await captureLogin(row, true);
  expect(sessionDir(row)).toBeUndefined();
});

it("uses the new harness directory when a chat changes harness under the same token", async () => {
  adoptAccounts({ list: { Work: { directories: { codex: "/scratch/b", "claude-code": "/scratch/a" } } }, everywhere: null, overrides: {} });
  const row = { project: "/scratch/project", agent: "claude-code", account: "Work", token: "chat" };
  await captureLogin(row);
  expect(sessionDir(row)).toBe("/scratch/a");
  row.agent = "codex";
  expect(savedLogin(row)).toBeUndefined();
  expect(sessionDir(row)).toBe("/scratch/b");
});

it("refreshes the resolved folder when the same directory points elsewhere", async () => {
  const project = "/scratch/project";
  await resolveChoices(project, "codex", true);
  const original = loginForChoice(project, "codex", null)!;
  held.set("resolved", { ...original, folder: "/scratch/new" });
  await resolveChoices(project, "codex", true);
  expect(loginForChoice(project, "codex", null)?.folder).toBe("/scratch/new");
});
