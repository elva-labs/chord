import { windowStorage } from "$lib/windowStorage";
import { folderForAccount, resolveChoices } from "$lib/logins.svelte";
import type { SessionLogin } from "$lib/core";
import { HARNESSES, capsOf } from "$lib/harness.svelte";
import { core, type NamedProfile, type HarnessId } from "$lib/core";
import { dirFor } from "$lib/accounts.svelte";
import { hostOf } from "$lib/remote.svelte";

/**
 * Codex's profiles: the `<name>.config.toml` files in an account's Codex
 * home, any of which a new Codex session can run under, and the one last
 * picked in each project.
 *
 * The core reads the files on the project's machine. The window keeps the
 * list last heard for each account on each machine while it is open, and
 * reads it again as a new session is asked for, so a file added since is
 * offered. A new Codex session waits for its account's list to be heard
 * before it starts, and one on a core that lists none starts under none.
 *
 * The profile last picked for a new session in each project, or no profile,
 * is the window's own memory, kept between runs on this machine. A new
 * Codex session there starts under it unless another is picked, where the
 * account still has it.
 */

const profiles = $state<{
  byKey: Record<string, NamedProfile[]>;
  /** The last pick in each project: a name, or null for no profile. */
  picked: Record<string, string | null>;
}>({ byKey: {}, picked: {} });

/** The reads under way, by list, so a list asked for twice is read once. */
const reading = new Map<string, Promise<void>>();

const PICKED_KEY = "chord.pickedProfiles";

/** A name as the core lists profiles by: led by a letter, digit or `_`. */
const NAME = /^[A-Za-z0-9_][A-Za-z0-9_-]{0,63}$/;

/** Whether the text is a name a profile could go by. */
export function isProfileName(text: string): boolean {
  return NAME.test(text);
}

/** A list's key: the harness, the machine, empty for this one, and the account. */
function keyOf(project: string, account: string | null, agent: HarnessId = profileHarness(), login?: SessionLogin): string {
  return `${agent}\n${hostOf(project) ?? ""}\n${login?.folder ?? folderForAccount(hostOf(project), agent, account)}`;
}

/** The profiles the account has on the project's machine, by name, as
    last heard. None until heard. */
export function profilesOf(project: string, account: string | null, agent: HarnessId = profileHarness(), login?: SessionLogin): NamedProfile[] {
  return profiles.byKey[keyOf(project, account, agent, login)] ?? [];
}

/** Whether the account's list on the project's machine has been heard. */
export function profilesKnown(project: string, account: string | null, agent: HarnessId = profileHarness(), login?: SessionLogin): boolean {
  return profiles.byKey[keyOf(project, account, agent, login)] !== undefined;
}

/** The profile of that name the account has on the project's machine. */
export function profileOf(project: string, account: string | null, name: string, agent: HarnessId = profileHarness(), login?: SessionLogin): NamedProfile | null {
  return profilesOf(project, account, agent, login).find((profile) => profile.name === name) ?? null;
}

/** The most keys left out that are kept of one profile, and the longest. */
const MOST_LEFT_OUT = 64;
const LONGEST_LEFT_OUT = 130;

/** A profile as the core listed it, or null where it does not read as
    one. The keys left out are none where a core does not say. */
function readable(profile: unknown): NamedProfile | null {
  if (typeof profile !== "object" || profile === null) return null;
  const { name, model, effort, provider, leftOut } = profile as Record<string, unknown>;
  const text = (value: unknown): value is string | null => value === null || typeof value === "string";
  if (typeof name !== "string" || !NAME.test(name) || !text(model) || !text(effort) || !text(provider)) return null;
  const keys = Array.isArray(leftOut)
    ? leftOut
        .filter((key): key is string => typeof key === "string" && key !== "" && key.length <= LONGEST_LEFT_OUT)
        .slice(0, MOST_LEFT_OUT)
    : [];
  return { name, model, effort, provider, leftOut: keys };
}

/** Reads the profiles the account has on the project's machine. A list
    that cannot be read is none. */
export function readProfiles(project: string, account: string | null, agent: HarnessId = profileHarness(), login?: SessionLogin): Promise<void> {
  const initialKey = keyOf(project, account, agent, login);
  const under = reading.get(initialKey);
  if (under !== undefined) return under;
  let resolvedKey = initialKey;
  const read: Promise<void> = Promise.resolve().then(async (): Promise<void> => {
    if (!login) await resolveChoices(project, agent);
    resolvedKey = keyOf(project, account, agent, login);
    const shared = reading.get(resolvedKey);
    if (shared !== undefined && shared !== read) return shared;
    reading.set(resolvedKey, read);
    try {
      const listed: unknown = await core().harnessProfiles(agent, project, login ? login.directory ?? undefined : dirFor(account, agent));
      profiles.byKey[resolvedKey] = Array.isArray(listed) ? listed.map(readable).filter(profile => profile !== null) : [];
    } catch { profiles.byKey[resolvedKey] = []; }
  }).finally(() => {
    if (reading.get(initialKey) === read) reading.delete(initialKey);
    if (reading.get(resolvedKey) === read) reading.delete(resolvedKey);
  });
  reading.set(initialKey, read);
  return read;
}

/** The profile a new Codex session in the project starts under unless
    another is picked: the one picked there last, where the account has
    it. Null for none. */
export function profileToStart(project: string, account: string | null, agent: HarnessId = profileHarness()): string | null {
  const last = profiles.picked[pickedKey(project, agent)] ?? null;
  return last !== null && profileOf(project, account, last, agent) !== null ? last : null;
}

/** The profile a new Codex session in the project starts under, once the
    account's list has been heard. */
export async function profileToStartHeard(project: string, account: string | null, agent: HarnessId = profileHarness()): Promise<string | null> {
  if (!profilesKnown(project, account, agent)) await readProfiles(project, account, agent);
  return profileToStart(project, account, agent);
}

/** The host checks these picks against the launch account's current profiles. */
export function pickedProfiles(project: string): Record<string, string> {
  const picks: Record<string, string> = {};
  for (const agent of HARNESSES) {
    if (!capsOf(agent).hasProfiles) continue;
    const name = profiles.picked[pickedKey(project, agent)];
    if (name) picks[agent] = name;
  }
  return picks;
}

/** Whether a profile, or no profile, was picked in the project before. */
export function pickedBefore(project: string, agent: HarnessId = profileHarness()): boolean {
  return profiles.picked[pickedKey(project, agent)] !== undefined;
}

/** Remembers the profile picked for a new session in a project, null for
    no profile. */
export function pickProfile(project: string, profile: string | null, agent: HarnessId = profileHarness()) {
  if (profile !== null && !NAME.test(profile)) return;
  if (profiles.picked[pickedKey(project, agent)] === profile) return;
  profiles.picked[pickedKey(project, agent)] = profile;
  try {
    windowStorage.setItem(PICKED_KEY, JSON.stringify(profiles.picked));
  } catch {
    // Non-fatal: the pick does not survive a restart.
  }
}

/** The picks kept from the last run. One that does not read is dropped. */
export function loadPickedProfiles() {
  try {
    const raw = windowStorage.getItem(PICKED_KEY);
    if (raw === null) return;
    const stored: unknown = JSON.parse(raw);
    if (typeof stored !== "object" || stored === null) return;
    const picked: Record<string, string | null> = {};
    for (const [project, profile] of Object.entries(stored))
      if (profile === null || (typeof profile === "string" && NAME.test(profile))) picked[project] = profile;
    profiles.picked = picked;
  } catch {
    // Nothing picked, then.
  }
}

/** Test seam. */
export function resetProfiles() {
  reading.clear();
  profiles.byKey = {};
  profiles.picked = {};
}

/** The first harness offering named profiles, in menu order. */
function profileHarness(): string {
  return HARNESSES.find((id) => capsOf(id).hasProfiles) ?? "";
}

/** The first profile harness keeps the project's historical stored pick. */
function pickedKey(project: string, agent: HarnessId): string {
  return agent === profileHarness() ? project : `${agent}\n${project}`;
}
