import { beforeEach, expect, it, vi } from "vitest";
import type { SessionLoginRequest } from "$lib/core";
import { withLoginCore } from "../fakeLogins";
import { adoptAccounts, reset as resetAccounts } from "$lib/accounts.svelte";
import { captureLogin, captureMachineLogins, resetLogins, savedLogin, sessionDir } from "$lib/logins.svelte";
import { loadHistories, reset as resetSessions, sessions } from "$lib/sessions.svelte";

const fake = vi.hoisted(() => ({ offline: false, unreadable: false }));
vi.mock("$lib/core", () => ({ core: () => withLoginCore({
  sessionLogin: async (project: string, request: SessionLoginRequest) => {
    if (!project.startsWith("chord://")) return { harness: request.harness, directory: request.directory ?? null, folder: request.directory ?? "", defaultFolder: "", account: request.account ?? null };
    if (fake.offline) return new Promise<never>(() => {});
    throw new Error("unknown method session_login");
  },
  sessionLoginsCapture: async () => {
    if (fake.offline) return new Promise<never>(() => {});
    throw new Error("unknown method session_logins_capture");
  },
  sessionStoreGet: async (project: string) => {
    if (project.startsWith("chord://")) {
      if (fake.offline) return new Promise<never>(() => {});
      throw new Error("older machine");
    }
    return { stored: false, unreadable: fake.unreadable, data: { mine: {}, names: {}, ownNames: [], placeholderNames: [], tokens: {} } };
  },
  transcriptsMany: async (projects: string[]) => projects.map(() => [{ id: "past", title: "Past", modified: 1, size: 1, cwd: null }]),
}) }));

const project = "chord://old/srv/project";
beforeEach(() => {
  fake.offline = false;
  fake.unreadable = false;
  resetSessions();
  resetAccounts();
  resetLogins();
  adoptAccounts({ list: { Work: { directories: { codex: "~/chosen" } } }, everywhere: null, overrides: {} });
});

it("starts on an older machine with its account directory and no saved login", async () => {
  const row = { project, agent: "codex" as const, account: "Work", token: "run" };
  await expect(captureLogin(row)).resolves.toMatchObject({ directory: "~/chosen" });
  expect(savedLogin(row)).toBeUndefined();
  expect(sessionDir(row)).toBe("~/chosen");
});

it("allows account changes when an older or unresponsive machine cannot capture", async () => {
  await expect(captureMachineLogins(project, {})).resolves.toBeUndefined();
  vi.useFakeTimers();
  try {
    fake.offline = true;
    const pending = captureMachineLogins(project, {});
    await vi.advanceTimersByTimeAsync(2000);
    await expect(pending).resolves.toBeUndefined();
  } finally { vi.useRealTimers(); }
});

it("keeps local history available while another machine never answers", async () => {
  vi.useFakeTimers();
  try {
    fake.offline = true;
    const pending = loadHistories(["/local/project", project]);
    await vi.advanceTimersByTimeAsync(0);
    expect(sessions.history["/local/project"]).toHaveLength(1);
    await vi.advanceTimersByTimeAsync(4000);
    await pending;
    expect(sessions.history[project]).toHaveLength(1);
  } finally { vi.useRealTimers(); }
});

it("reads history when the local session store is unreadable", async () => {
  fake.unreadable = true;
  await loadHistories(["/local/project"]);
  expect(sessions.history["/local/project"]).toHaveLength(1);
});
