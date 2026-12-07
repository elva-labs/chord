/**
 * What the welcome and the Setup tab say about each check the core made.
 *
 * An agent is found when its program is on the PATH; one is enough to go
 * on. A missing agent is quiet while another is found, and asks to be
 * installed when none is. A found agent that is not signed in asks to be
 * run once. A found agent older than the oldest version Chord's
 * conversations need says so in the same place a sign-in is said. git
 * missing asks to be installed but never holds the app back.
 *
 * Only an agent known to be missing holds the app back. When the login
 * shell could not be read, or the checks could not be made, a program that
 * was not found may be there all the same: the window says so and lets the
 * user go on.
 */
import type { Setup, SetupCheck } from "$lib/core";
import { HARNESSES, harnessDescriptor, harnessLabel } from "$lib/harness.svelte";

export type Icon = "ok" | "need" | "none" | "busy";

export interface SetupRow {
  id: string;
  name: string;
  /** The program's name, shown beside an agent's name. */
  binary: string | null;
  icon: Icon;
  version: string | null;
  /** "Not found", or "Found" when the program gave no version. */
  status: string | null;
  /** What follows the version, and in which tone. */
  extra: { text: string; tone: "plain" | "warn" } | null;
  /** The command that sets it right, and the line above it. */
  command: string | null;
  say: string | null;
  /** The install guide, for a program that is missing. */
  guide: string | null;
  /** Whether the steps show without being asked for. */
  open: boolean;
}

/** Names in a sentence: "a", "a or b", "a, b or c". */
function either(names: string[]): string {
  return names.length < 2 ? names.join("") : `${names.slice(0, -1).join(", ")} or ${names[names.length - 1]}`;
}

/** Whether an agent was found, which is what Continue waits on. */
export function agentFound(setup: Setup): boolean {
  return setup.checks.some((check) => check.agent && check.path !== null);
}

/** The footer's demand when no agent is found after a good read. */
export function blocked(setup: Setup): string | null {
  if (agentFound(setup) || !setup.fromLoginShell) return null;
  const names = HARNESSES.map(harnessLabel);
  return `Install ${names.length === 0 ? "an agent" : either(names)}, then check again.`;
}

/** The line said when no agent was found but the read could not be trusted
    to tell, or null when it could. */
export function unsure(setup: Setup | null, error: string | null): string | null {
  if (setup !== null && agentFound(setup)) return null;
  if (error !== null) return "Chord could not check this machine, so an agent may be here all the same.";
  if (setup !== null && !setup.fromLoginShell) {
    return "Chord could not read your shell's setup, so an agent may be here all the same.";
  }
  return null;
}

export function row(check: SetupCheck, setup: Setup): SetupRow {
  const base = {
    id: check.id,
    name: check.name,
    binary: check.agent ? check.binary : null,
    version: check.version,
    status: null,
    extra: null,
    command: null,
    say: null,
    guide: null,
    open: false,
  };
  if (check.path === null) {
    const loud = !check.agent || !agentFound(setup);
    return {
      ...base,
      icon: loud ? "need" : "none",
      version: null,
      status: "Not found",
      command: check.install.command,
      say: check.agent ? null : "Worktrees, diffs and the changes view need it.",
      guide: check.install.link,
      open: loud,
    };
  }
  const status = check.version === null ? "Found" : null;
  if (check.signedIn === false) {
    const signIn = harnessDescriptor(check.id)?.signIn;
    const hint = signIn?.setupHint ?? "Run it once in a terminal and sign in.";
    return {
      ...base,
      icon: "need",
      status,
      extra: { text: "Not signed in", tone: "warn" },
      command: signIn?.setupCommand ?? check.binary,
      say: check.olderThan
        ? `${hint} Chord's conversations also need ${check.olderThan} or newer, so update ${base.name}.`
        : hint,
      open: true,
    };
  }
  if (check.olderThan) {
    return {
      ...base,
      icon: "ok",
      status,
      extra: { text: `Chord's conversations need ${check.olderThan} or newer`, tone: "warn" },
      say: `Update ${base.name}.`,
    };
  }
  return {
    ...base,
    icon: "ok",
    status,
    extra: check.signedIn ? { text: "Signed in", tone: "plain" } : null,
  };
}

/** The checks in their two groups: the agents, and source control. */
export function groups(setup: Setup): { agents: SetupRow[]; tools: SetupRow[] } {
  return {
    agents: setup.checks.filter((check) => check.agent).map((check) => row(check, setup)),
    tools: setup.checks.filter((check) => !check.agent).map((check) => row(check, setup)),
  };
}

/** The rows the welcome shows above the account's ask: what is missing or
    wants something done. An agent missing while another is found, and
    what is well, are left to the Setup tab. */
export function needsALook(setup: Setup): SetupRow[] {
  const { agents, tools } = groups(setup);
  return [...agents, ...tools].filter((row) => row.icon === "need" || row.extra?.tone === "warn");
}

/** The agents found and ready, in one line, or null when none is. */
export function readyWords(setup: Setup): string | null {
  const names = setup.checks
    .filter((check) => check.agent && check.path !== null)
    .map((check) => row(check, setup))
    .filter((ready) => ready.icon === "ok" && ready.extra?.tone !== "warn")
    .map((ready) => ready.name);
  if (names.length === 0) return null;
  const listed = names.length === 1 ? names[0] : `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
  return `${listed} ${names.length === 1 ? "is" : "are"} ready.`;
}
