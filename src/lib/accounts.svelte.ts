import { windowStorage } from "$lib/windowStorage";
import type { AccountDirs, HarnessId, Settings } from "$lib/core";
import { HARNESSES, harnessDescriptor, harnessLabel } from "$lib/harness.svelte";
import { persist } from "$lib/persist";

/**
 * The agents' logins kept apart.
 *
 * An account is a name for a directory of its own for each harness, kept
 * by harness id, each holding that harness's login, its settings and its
 * past sessions. Every project runs under one account: the one
 * chosen for every project, unless the project has a word of its own; and
 * a session can be started under another. The agents' own directories are
 * an account without a name, which every setup has, so a setup with no
 * accounts named is what it always was.
 *
 * The core keeps the accounts for the machine with the rest of the
 * settings. The window holds its copy and sends each change; what the
 * core answers, or announces from another window, is taken as it comes.
 */

export const accounts = $state({
  /** The user's own accounts, by name, each its directories by harness
      id. */
  list: {} as Record<string, AccountDirs>,
  /** The account every project runs under; null is the agents' own. */
  everywhere: null as string | null,
  /** The projects with a word of their own: a name, or null for the
      agents' own, whatever the rest. */
  overrides: {} as Record<string, string | null>,
  /** The account last picked for a new session in each project, a name or
      null for the agents' own: the window's own memory, kept between runs
      on this machine. */
  picked: {} as Record<string, string | null>,
});

let originals = $state.raw<Settings["accounts"]["list"]>({});

// A pending card can reserve an id, but only the user's answer saves
// it. Replacing the account also replaces its directory object.
const pendingIds = new WeakMap<AccountDirs, string>();

export function startId(name: string): string | undefined {
  if (!Object.hasOwn(accounts.list, name)) return undefined;
  return originals[name]?.startId ?? pendingIds.get(accounts.list[name]);
}

export function startIdForCard(name: string): string | undefined {
  if (!Object.hasOwn(accounts.list, name)) return undefined;
  const id = startId(name) ?? crypto.randomUUID();
  pendingIds.set(accounts.list[name], id);
  return id;
}

/** Carry the id through an account edit while the core saves the answer. */
export function keepStartId(name: string, startId: string) {
  originals = { ...originals, [name]: { ...originals[name], directories: accounts.list[name], startId } };
}

const PICKED_KEY = "chord.pickedAccounts";

/** What the agents' own directories are called where a name is shown, and
    the name the start tool takes for them. No account of the user's can be
    called so, in any case: the settings refuse it. */
export const OWN_LABEL = "Default";

/** Whether a name is the one the agents' own directories go by. */
export function namesOwn(name: string): boolean {
  return name.trim().toLowerCase() === OWN_LABEL.toLowerCase();
}

/** How long a name may be, and how many accounts there may be; what the
    core holds the settings to. */
const LONGEST_NAME = 40;
const MOST_ACCOUNTS = 16;

/** The accounts' part of the settings. */
export function accountsSettings(): Settings["accounts"] {
  const list: Settings["accounts"]["list"] = {};
  for (const [name, dirs] of Object.entries(accounts.list)) {
    const original = { ...originals[name] }; delete original.own;
    list[name] = { ...original, ...storedDirs(dirs) };
  }
  return {
    list,
    everywhere: accounts.everywhere,
    overrides: { ...accounts.overrides },
  };
}

/** An account's directories as the core gives them, each harness's that
    is text; none when the account is not an account at all. Entries for a
    harness the window does not know are kept, so they go back as they
    came, under any key, `__proto__` among them. */
function dirsIn(value: unknown): AccountDirs | null {
  if (typeof value !== "object" || value === null) return null;
  const given: unknown = (value as Record<string, unknown>).directories;
  if (typeof given !== "object" || given === null) return null;
  const dirs = Object.fromEntries(Object.entries(given).filter(([, dir]) => typeof dir === "string" && dir.trim() !== "")) as AccountDirs;
  const own = (value as { own?: unknown }).own;
  if (Array.isArray(own)) for (const harness of own) if (typeof harness === "string" && !Object.hasOwn(dirs, harness)) Object.defineProperty(dirs, harness, { value: "", enumerable: true, configurable: true, writable: true });
  return dirs;
}

/** Takes the core's word for the accounts, which is the machine's. A name
    the list does not hold is dropped from the choices. */
export function adoptAccounts(settings: Settings["accounts"] | undefined) {
  const list: Record<string, AccountDirs> = {};
  for (const [name, account] of Object.entries(settings?.list ?? {})) {
    const dirs = dirsIn(account);
    if (dirs === null) continue;
    // Keep pending cards attached through unrelated settings news and
    // the first id assigned by another window. A login edit detaches them.
    const previous = accounts.list[name];
    const id = originals[name]?.startId;
    list[name] = previous && (id === undefined || id === account.startId) &&
      Object.keys(previous).length === Object.keys(dirs).length &&
      Object.entries(dirs).every(([agent, dir]) => previous[agent] === dir)
      ? previous : dirs;
  }
  const everywhere =
    typeof settings?.everywhere === "string" && settings.everywhere in list
      ? settings.everywhere
      : null;
  const overrides: Record<string, string | null> = {};
  for (const [project, choice] of Object.entries(settings?.overrides ?? {})) {
    if (choice === null || (typeof choice === "string" && choice in list))
      overrides[project] = choice;
  }
  originals = { ...settings?.list };
  accounts.list = list;
  accounts.everywhere = everywhere;
  accounts.overrides = overrides;
}

/** The accounts' names, in the order they are offered. */
export function names(): string[] {
  return Object.keys(accounts.list).sort((a, b) => a.localeCompare(b));
}

/** Whether there is anything to choose between. */
export function hasAccounts(): boolean {
  return Object.keys(accounts.list).length > 0;
}

/** What an account is called where a name is shown. */
export function accountLabel(account: string | null): string {
  return account ?? OWN_LABEL;
}

/** The account a project runs under: its own word, else the one for
    every project. Null is the agents' own. */
export function accountOf(project: string): string | null {
  const own = accounts.overrides[project];
  const chosen = own === undefined ? accounts.everywhere : own;
  return chosen !== null && chosen in accounts.list ? chosen : null;
}

/** A project's own word: a name, null for the agents' own, or undefined
    when it follows the rest. */
export function overrideOf(project: string): string | null | undefined {
  const own = accounts.overrides[project];
  if (own === undefined) return undefined;
  if (own === null) return null;
  return own in accounts.list ? own : undefined;
}

/** The account a new session in a project starts under unless another is
    picked: the project's own word always, else the one last picked for a
    new session there, else the one for every project. */
export function accountToStart(project: string): string | null {
  const last = lastPicked(project);
  return last === undefined ? accountOf(project) : last;
}

/** The account last picked in a project where that is what a new session
    there starts under: the project names none of its own, and the pick is
    still an account. Undefined otherwise. */
export function lastPicked(project: string): string | null | undefined {
  if (overrideOf(project) !== undefined) return undefined;
  const last = accounts.picked[project];
  return last === null || (last !== undefined && last in accounts.list) ? last : undefined;
}

/** Remembers the account picked for a new session in a project. */
export function pickAccount(project: string, account: string | null) {
  if (account !== null && !(account in accounts.list)) return;
  if (accounts.picked[project] === account) return;
  accounts.picked[project] = account;
  try {
    windowStorage.setItem(PICKED_KEY, JSON.stringify(accounts.picked));
  } catch {
    // Non-fatal: the pick does not survive a restart.
  }
}

/** The picks kept from the last run. One that does not read is dropped. */
export function loadPicked() {
  try {
    const raw = windowStorage.getItem(PICKED_KEY);
    if (raw === null) return;
    const stored: unknown = JSON.parse(raw);
    if (typeof stored !== "object" || stored === null) return;
    const picked: Record<string, string | null> = {};
    for (const [project, account] of Object.entries(stored))
      if (account === null || typeof account === "string") picked[project] = account;
    accounts.picked = picked;
  } catch {
    // Nothing picked, then.
  }
}

/** Whether the window knows the account a row names: no account, or one
    adopted from the settings. One it does not know, as when the settings
    could not be read, has a folder the window cannot say. */
export function known(account: string | null): boolean {
  return account === null || account in accounts.list;
}

/** Where a harness keeps its configuration under an account, or nothing
    for the harness's own directory, which a harness the core describes
    with no variable to move it always runs on. */
export function dirFor(
  account: string | null,
  agent: HarnessId,
): string | undefined {
  if (account === null || harnessDescriptor(agent)?.dirVar === "") return undefined;
  const dirs = accounts.list[account];
  if (dirs === undefined || !Object.hasOwn(dirs, agent)) return undefined;
  const dir = dirs[agent];
  return dir === undefined || dir.trim() === "" ? undefined : dir;
}

/** An account's directories by harness id; none for the harnesses' own. */
export function dirsFor(account: string | null): AccountDirs {
  return account === null ? {} : { ...(accounts.list[account] ?? {}) };
}

/** The harnesses an account names a directory for, in the order they are
    offered: each the core describes with a variable that moves its
    directory and a directory of its own under the home. */
export function accountHarnesses(): HarnessId[] {
  return HARNESSES.filter((harness) => {
    const described = harnessDescriptor(harness);
    return (described?.dirVar ?? "") !== "" && (described?.defaultDir ?? "") !== "";
  });
}

/** The harnesses no variable moves the directory of, so no account can hold
    a login for them: each runs on the user's own login under any account. */
export function ownLoginHarnesses(): HarnessId[] {
  return HARNESSES.filter((harness) => harnessDescriptor(harness)?.dirVar === "");
}

/** A harness's own directory under the home, as the user would write it. */
export function ownDir(harness: HarnessId): string {
  return `~/${harnessDescriptor(harness)?.defaultDir ?? ""}`;
}

/** Every account's directories, for what is written into each account's
    agent state. */
export function dirsOf(): AccountDirs[] {
  return names().map((name) => accounts.list[name]);
}

/** A name as a directory spells it: lower case, a dash for anything that
    is not a letter or a digit. */
export function slug(name: string): string {
  const slug = name
    .toLowerCase()
    .replace(/[^\p{L}\p{N}]+/gu, "-")
    .replace(/^-+|-+$/g, "");
  return slug === "" ? "account" : slug;
}

/** The directories a name suggests: beside each harness's own, under the
    home, named after the account. */
export function suggest(name: string): AccountDirs {
  const tail = slug(name);
  const dirs: AccountDirs = {};
  for (const harness of accountHarnesses()) dirs[harness] = harnessDescriptor(harness)?.dirVar === "HOME"
    ? `~/.${harness}-home-${tail}` : `${ownDir(harness)}-${tail}`;
  return dirs;
}

/** Why a name will not do, or null when it will. */
export function nameProblem(name: string, except?: string): string | null {
  const trimmed = name.trim();
  if (trimmed === "") return "An account needs a name.";
  if (trimmed.length > LONGEST_NAME)
    return `A name is ${LONGEST_NAME} characters at most.`;
  if (namesOwn(trimmed)) return `${OWN_LABEL} is the harnesses' own login, so no account can be called that.`;
  const taken = Object.keys(accounts.list).some(
    (known) => known !== except && known.toLowerCase() === trimmed.toLowerCase(),
  );
  if (taken) return `There is an account called ${trimmed} already.`;
  if (except === undefined && Object.keys(accounts.list).length >= MOST_ACCOUNTS)
    return `The settings hold ${MOST_ACCOUNTS} accounts at most.`;
  return null;
}

/** Adds an account, and says why not when it cannot. */
export function addAccount(name: string, dirs: AccountDirs): string | null {
  const problem = nameProblem(name);
  if (problem !== null) return problem;
  const tidied: AccountDirs = {};
  for (const [harness, dir] of Object.entries(dirs)) {
    if (dir !== undefined) tidied[harness as HarnessId] = dir.trim();
  }
  if (!Object.values(tidied).some(dir => dir?.trim()))
    return "Choose at least one login that is not Default’s.";
  accounts.list[name.trim()] = tidied;
  save();
  return null;
}

/** Takes an account away. The projects that named it follow the rest
    again, and the rest run on the agents' own if it was theirs. */
export function removeAccount(name: string) {
  if (!(name in accounts.list)) return;
  delete accounts.list[name];
  delete originals[name];
  for (const [project, choice] of Object.entries(accounts.picked))
    if (choice === name) delete accounts.picked[project];
  try { windowStorage.setItem(PICKED_KEY, JSON.stringify(accounts.picked)); } catch { /* The core keeps the accounts. */ }
  if (accounts.everywhere === name) accounts.everywhere = null;
  for (const [project, choice] of Object.entries(accounts.overrides))
    if (choice === name) delete accounts.overrides[project];
  save();
}

/** The account for every project without a word of its own. */
export function setEverywhere(account: string | null) {
  if (account !== null && !(account in accounts.list)) return;
  accounts.everywhere = account;
  save();
}

/** A project's own word, or undefined to have it follow the rest again. */
export function setOverride(project: string, choice: string | null | undefined) {
  if (typeof choice === "string" && !(choice in accounts.list)) return;
  if (choice === undefined) delete accounts.overrides[project];
  else accounts.overrides[project] = choice;
  save();
}

function save() {
  persist({ accounts: accountsSettings() });
}

/** Test seam. */
export function reset() {
  originals = {};
  accounts.list = {};
  accounts.everywhere = null;
  accounts.overrides = {};
  accounts.picked = {};
}

/** Why an explicit account cannot offer a harness. A blank directory
    deliberately uses the harness's own login. */
export function missingHarness(account: string | null, agent: HarnessId): string | null {
  if (account === null || harnessDescriptor(agent)?.dirVar === "" ||
      Object.hasOwn(accounts.list[account] ?? {}, agent)) return null;
  const available = names().filter((name) => dirFor(name, agent) !== undefined);
  return `The account ${account} has no ${harnessLabel(agent)} directory. Choose ${[...available, OWN_LABEL].join(", or ")} for ${harnessLabel(agent)}.`;
}

/** Saves one complete account change after the core has kept it. */
export async function editAccount(previous: string, name: string, dirs: AccountDirs): Promise<string | null> {
  const problem = nameProblem(name, previous);
  if (problem !== null) return problem;
  if (!Object.values(dirs).some(dir => dir?.trim())) return "Choose at least one login that is not Default’s.";
  if (!(previous in accounts.list)) return "That account no longer exists.";
  const next = accountsSettings();
  const renamed = name.trim();
  const original = { ...next.list[previous] }; delete original.own;
  delete next.list[previous];
  next.list[renamed] = { ...original, ...storedDirs(dirs) };
  if (next.everywhere === previous) next.everywhere = renamed;
  for (const project of Object.keys(next.overrides)) if (next.overrides[project] === previous) next.overrides[project] = renamed;
  const error = await persist({ accounts: next }) ?? null;
  if (error !== null) return error;
  adoptAccounts(next);
  for (const project of Object.keys(accounts.picked)) if (accounts.picked[project] === previous) accounts.picked[project] = renamed;
  try { windowStorage.setItem(PICKED_KEY, JSON.stringify(accounts.picked)); } catch { /* Picks stay for this window. */ }
  return null;
}

/** The stored form has no empty paths; own distinguishes Default from no choice. */
export function storedDirs(dirs: AccountDirs): Settings["accounts"]["list"][string] {
  const entries = Object.entries(dirs).filter((entry): entry is [HarnessId, string] => typeof entry[1] === "string");
  const own = entries.filter(([, dir]) => dir.trim() === "").map(([harness]) => harness).sort();
  return { directories: Object.fromEntries(entries.filter(([, dir]) => dir.trim() !== "").map(([harness, dir]) => [harness, dir.trim()])), ...(own.length ? { own } : {}) };
}
