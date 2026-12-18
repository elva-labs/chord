import { beforeEach, expect, it, vi } from "vitest";
import { accounts, adoptAccounts, reset as resetAccounts } from "$lib/accounts.svelte";
import { captureLogin, loginLabel, resetLogins, resolveChoices, savedLogin, sessionDir } from "$lib/logins.svelte";
import { heardLimits, limitsOf, resetLimits } from "$lib/limits.svelte";
import type { HarnessId, SessionLogin, SessionLoginRequest } from "$lib/core";

const held = vi.hoisted(() => new Map<string, SessionLogin>());
vi.mock("$lib/core", () => ({ core: () => ({
  sessionLogin: async (_project: string, request: SessionLoginRequest) => {
    const directory = request.directory || "/scratch/default";
    const login = { harness: request.harness, directory, folder: directory, defaultFolder: "/scratch/default", account: request.account ?? null };
    const key = request.id ?? request.token;
    if (!key) return login;
    if (!held.has(key)) held.set(key, login);
    return held.get(key)!;
  },
}) }));

beforeEach(() => { held.clear(); resetLogins(); resetAccounts(); resetLimits(); });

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
  adoptAccounts({ list: { Work: { directories: { codex: "" } }, Personal: { directories: { codex: "" } } }, everywhere: null, overrides: {} });
  await resolveChoices("/scratch/project", "codex");
  const row = { project: "/scratch/project", agent: "codex" as HarnessId, account: "Work", id: "conversation" };
  await captureLogin(row);
  expect(loginLabel(row)).toBe("Default");
  heardLimits(null, "Work", { type: "limits", agent: "codex", plan: null, windows: [], takenAt: 1, readAt: 1 });
  expect(limitsOf(null, "codex", "Personal")).toEqual(limitsOf(null, "codex", "Work"));
  expect(limitsOf(null, "codex", null)).not.toBeNull();
});
