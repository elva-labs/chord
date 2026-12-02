import {
  core,
  type AccountMachine,
  type AccountOverview,
  type AccountSignOut,
  type AccountKept,
  type AccountOfferedPlugin,
  type AccountSyncPart,
  type AccountWaiting,
} from "$lib/core";
import { openChordAccount } from "$lib/settings.svelte";
import { addSource, plugins } from "$lib/plugins.svelte";
import { waitingWords } from "$lib/accountChanges";

/**
 * The Chord account on this machine, as the core tells it.
 *
 * The core holds the account, its sign-in and its sync, and tells the
 * window a new overview whenever any of it changes. The window keeps the
 * last overview, makes the account's calls and takes each answer as the
 * newest word. What the status bar's mark and the Settings page say of
 * the account is read from the overview here, so the two say it in the
 * same words.
 */

/** Whether a build shows the Chord account at all: the dev server's, and
    a build made with `VITE_CHORD_ACCOUNT=1`. Every way into the account
    (the status bar's mark, the Settings tab, signing in) is behind it. */
export function accountWanted(env: { DEV?: boolean; VITE_CHORD_ACCOUNT?: string }): boolean {
  return env.DEV === true || env.VITE_CHORD_ACCOUNT === "1";
}

export const ACCOUNT_SHOWN = accountWanted(import.meta.env);

/** The overview the window holds until the core answers: nothing known
    yet, older than any the core tells. */
function signedOut(): AccountOverview {
  return {
    seq: -1,
    loaded: false,
    noKeychain: false,
    signedIn: false,
    signingIn: false,
    login: null,
    name: null,
    picture: null,
    machineName: "this machine",
    keys: "unknown",
    keysError: null,
    signInRanOut: false,
    sync: { state: "off" },
    lastSynced: null,
    newerKinds: [],
    styleTooLarge: false,
    newKeysWanted: null,
    waiting: [],
    met: [],
    offeredPlugins: [],
    switches: { look: true, agentsAndPreferences: true },
  };
}

export const chordAccount = $state({
  overview: signedOut(),
  /** The account's machines, once read; null before the first read. */
  machines: null as AccountMachine[] | null,
  /** Why the machines could not be read or one could not be removed. */
  machinesError: null as string | null,
  /** Why the last sign-in, sign-out, switch or dismissal did not go
      through, worded, with where it is shown. */
  error: null as AccountError | null,
  /** Why the last answer to a change, or taking one back, did not go
      through, shown on the change's row. */
  rowError: null as { key: string; text: string } | null,
  /** A sign-in went through in this window and the joining dialog has not
      been offered for it yet. */
  joinAfterSignIn: false,
  /** The last sign-out was refused: the account key exists only here. */
  keyNotKept: false,
  /** The question before signing out is open on the Settings page. */
  signOutAsked: false,
  /** A sign-out is on its way. */
  signingOut: false,
  /** The changes answered since the settings opened, which stay in the
      list until they close. */
  answered: [] as AnsweredChange[],
  /** The digests of the changes the offer over the session has told of,
      so it tells of each once. */
  offered: [] as string[],
  /** An answer to a change is on its way. */
  answering: null as string | null,
  /** The joining dialog is open, for the choice syncing waits on. */
  joining: false,
  /** The joining choice is on its way. */
  choosing: false,
  /** Why the joining choice did not go through. */
  joinError: null as string | null,
  /** The plugin from another machine being installed. */
  installing: null as string | null,
  /** Why the last plugin from another machine could not be installed. */
  installError: null as string | null,
});

/** A change from another machine the user answered: what it was, whether
    it is used here, whether the core laid it, and where it stood in the
    list. */
export interface AnsweredChange {
  item: AccountWaiting;
  used: boolean;
  applied: boolean;
  at: number;
}

/** What a call to the account was for, which says where its failure is
    shown and how it is worded. */
export type AccountErrorAt = "signIn" | "signOut" | "switch" | "met" | "approve" | "decline" | "reopen";

export interface AccountError {
  at: AccountErrorAt;
  text: string;
}

/** One row of the list of changes waiting for a yes: one that waits, or
    one answered since the settings opened. */
export interface WaitingRow {
  key: string;
  item: AccountWaiting;
  answered: AnsweredChange | null;
}

/** Where a newer Chord is fetched from. */
export const UPDATE_URL = "https://github.com/elva-labs/chord/releases/latest";

/** The kinds of record the Look switch carries; every other kind is the
    Agents and preferences switch's. */
const LOOK_KINDS = new Set(["look", "theme", "style"]);

/** The largest style sheet that syncs, in KiB. */
export const MOST_STYLE_KIB = 96;

export const PART_NAMES: Record<AccountSyncPart, string> = {
  look: "Look",
  agentsAndPreferences: "Agents and preferences",
};

function message(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

const FAILED: Record<AccountErrorAt, string> = {
  signIn: "Signing in did not go through.",
  signOut: "Signing out did not go through.",
  switch: "The switch did not change.",
  met: "It could not be put away.",
  approve: "The change could not be used here.",
  decline: "The change could not be answered.",
  reopen: "The answer could not be taken back.",
};

/** The words of a failure that look like the network. */
const OFFLINE = /offline|network|connect|resolve|dns|timed? ?out|unreachable|unavailable/i;

/** A failed call in words: what did not happen, then why, plainly where
    the reason is known and as the core said it otherwise. */
export function failedWords(at: AccountErrorAt, error: unknown): string {
  const raw = message(error).trim().replace(/\.$/, "");
  const why = OFFLINE.test(raw)
    ? "Chord could not reach your account. Try again once you are online."
    : raw === ""
      ? "Try again."
      : `${raw[0].toUpperCase()}${raw.slice(1)}.`;
  return `${FAILED[at]} ${why}`;
}

function failed(at: AccountErrorAt, error: unknown) {
  chordAccount.error = { at, text: failedWords(at, error) };
}

/** Takes the core's word on the account when it is newer than the one
    held: an event and a call's answer can reach the window in either
    order. Answers whether it was taken. */
export function adoptOverview(overview: AccountOverview): boolean {
  const held = chordAccount.overview;
  if (overview.seq <= held.seq) return false;
  if (held.loaded && !held.signedIn && overview.signedIn) chordAccount.joinAfterSignIn = true;
  chordAccount.overview = overview;
  if (!overview.signedIn) {
    chordAccount.machines = null;
    chordAccount.signOutAsked = false;
    chordAccount.joinAfterSignIn = false;
  } else if (chordAccount.joinAfterSignIn) {
    // The joining dialog opens by itself once after a sign-in, when the
    // sync settles on waiting for the choice.
    const state = overview.sync.state;
    if (state === "choosing") openJoining();
    if (state !== "off" && state !== "starting") chordAccount.joinAfterSignIn = false;
  }
  return true;
}

/** Follows the account for as long as the window is open; a build that
    does not show the account does not follow it. */
export async function followChordAccount(): Promise<() => void> {
  if (!ACCOUNT_SHOWN) return () => {};
  chordAccount.offered = loadOffered();
  let stop = () => {};
  try {
    stop = await core().onAccountChanged(adoptOverview);
    adoptOverview(await core().accountOverview());
  } catch {
    // No core to hold an account: the window stays signed out.
  }
  return stop;
}

/** Signs in through the browser. The overview tells the window it is
    signing in, and the answer is the overview once it is done. A sign-in
    under way is not started again. */
export async function signIn() {
  if (chordAccount.overview.signingIn) return;
  chordAccount.error = null;
  try {
    adoptOverview(await core().accountSignIn());
  } catch (error) {
    failed("signIn", error);
  }
}

export async function cancelSignIn() {
  try {
    await core().accountSignInCancel();
  } catch (error) {
    failed("signIn", error);
  }
}

/** Opens the question before signing out, on the Settings page. */
export function askSignOut() {
  chordAccount.keyNotKept = false;
  chordAccount.signOutAsked = true;
  openChordAccount();
}

/** Signs out of the account on this machine. A sign-out the core refuses
    because the account key exists only here changes nothing. */
export async function signOut(): Promise<AccountSignOut | null> {
  chordAccount.error = null;
  chordAccount.signingOut = true;
  try {
    const answer = await core().accountSignOut();
    chordAccount.signOutAsked = false;
    chordAccount.keyNotKept = answer.outcome === "keyNotKept";
    if (answer.outcome === "signedOut") adoptOverview(await core().accountOverview());
    return answer;
  } catch (error) {
    failed("signOut", error);
    return null;
  } finally {
    chordAccount.signingOut = false;
  }
}

export async function loadMachines() {
  try {
    chordAccount.machines = await core().accountMachines();
    chordAccount.machinesError = null;
  } catch (error) {
    chordAccount.machinesError = message(error);
  }
}

export async function removeMachine(id: string) {
  try {
    chordAccount.machines = await core().accountMachineRemove(id);
    chordAccount.machinesError = null;
  } catch (error) {
    chordAccount.machinesError = message(error);
  }
}

export async function setPart(part: AccountSyncPart, on: boolean) {
  chordAccount.error = null;
  try {
    adoptOverview(await core().accountSwitch(part, on));
  } catch (error) {
    failed("switch", error);
  }
}

/** Opens where a newer Chord is fetched. */
export function updateChord() {
  void core()
    .openUrl(UPDATE_URL)
    .catch(() => {});
}

/** How many changes from other machines wait for the user's yes. */
export function waitingCount(overview: AccountOverview): number {
  return overview.waiting.length;
}

/** The parts of what syncs whose records a newer Chord saved, which this
    one reads and does not change. */
export function newerParts(overview: AccountOverview): AccountSyncPart[] {
  const parts: AccountSyncPart[] = [];
  const kinds = overview.newerKinds;
  if (kinds.some((kind) => LOOK_KINDS.has(kind))) parts.push("look");
  if (kinds.some((kind) => !LOOK_KINDS.has(kind))) parts.push("agentsAndPreferences");
  return parts;
}

/** The letters drawn for an account with no picture: the first of each
    of up to two parts of the login. */
export function initials(login: string | null): string {
  const parts = (login ?? "").split(/[-_.\s]+/).filter((part) => part !== "");
  return parts
    .slice(0, 2)
    .map((part) => part[0].toUpperCase())
    .join("");
}

/** How long ago a time in milliseconds was, as a line says it. */
export function agoWords(ms: number, now: number): string {
  const minutes = Math.floor(Math.max(0, now - ms) / 60_000);
  if (minutes < 1) return "just now";
  if (minutes < 60) return `${minutes} min ago`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return hours === 1 ? "an hour ago" : `${hours} hours ago`;
  const days = Math.floor(hours / 24);
  return days === 1 ? "a day ago" : `${days} days ago`;
}

/** A time of day, as the clock on the machine shows it. */
function clock(ms: number): string {
  return new Date(ms).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

/** When a machine was last seen, from seconds since the epoch: a count of
    days within the week, the date after. */
export function seenWords(seconds: number, now: number): string {
  const ms = seconds * 1000;
  const minutes = Math.floor(Math.max(0, now - ms) / 60_000);
  if (minutes < 5) return "Active now";
  const days = Math.floor(minutes / 1440);
  if (days < 7) return `Last seen ${agoWords(ms, now)}`;
  const date = new Date(ms);
  const sameYear = date.getFullYear() === new Date(now).getFullYear();
  const shown: Intl.DateTimeFormatOptions = sameYear
    ? { day: "numeric", month: "long" }
    : { day: "numeric", month: "long", year: "numeric" };
  return `Last seen ${date.toLocaleDateString([], shown)}`;
}

export const PLATFORM_NAMES: Record<AccountMachine["platform"], string | null> = {
  macos: "macOS",
  linux: "Linux",
  windows: "Windows",
  unknown: null,
};

/** A machine's line under its name: platform, Chord version, last seen. */
export function machineLine(machine: AccountMachine, now: number): string {
  return [
    PLATFORM_NAMES[machine.platform],
    machine.version === "" ? null : `Chord ${machine.version}`,
    machine.current ? "Active now" : seenWords(machine.lastSeen, now),
  ]
    .filter((part) => part !== null)
    .join(" · ");
}

/** Where the account stands, as the mark and the pages tell it. */
export type AccountState =
  | "loading"
  | "noKeychain"
  | "signedOut"
  | "signingIn"
  | "signInAgain"
  | "removed"
  | "update"
  | "newKeys"
  | "notSetUp"
  | "choosing"
  | "approve"
  | "offline"
  | "trouble"
  | "syncing"
  | "upToDate"
  | "notSyncing";

/** The tone of what the mark says: amber for something to do, the accent
    for something waiting, quiet for sync not happening, and none while
    all is well. Nothing is red. */
export type AccountTone = "none" | "quiet" | "warn" | "accent";

/** The line's mark in the popover and on the card. */
export type AccountIcon = "check" | "turning" | "offline" | "warn" | "info" | "none";

/** What can be done about the state, from the popover and the card. */
export type AccountAction = "signInAgain" | "cancel" | "review" | "update" | "choose" | "signOut" | null;

export interface AccountSaid {
  state: AccountState;
  tone: AccountTone;
  /** The words beside the mark, or none while all is well. */
  words: string | null;
  /** The state in a line, and what goes at its end. */
  line: string;
  meta: string | null;
  icon: AccountIcon;
  /** More about it, where a line is not enough. */
  body: string | null;
  action: AccountAction;
}

const KEYS_BODY: Record<"notHere" | "none" | "gone", string> = {
  notHere: "Your account syncs on another machine, and it is not set up on this one yet.",
  none: "Syncing is not set up on this machine yet.",
  gone: "Your account was reset on another machine, so it is not set up on this one yet.",
};

/** What a machine without the keys can do now, after why it has none. */
const NOT_SET_UP_YET =
  "Setting it up comes in a later version of Chord. Nothing here is sent until then, and you can sign out meanwhile.";

/** Where the account stands and what the mark, the popover and the card
    say of it, the most pressing first. */
export function said(overview: AccountOverview, now: number): AccountSaid {
  const base = { meta: null, body: null, action: null } as const;
  if (!overview.loaded)
    return { ...base, state: "loading", tone: "none", words: null, line: "Reading the account", icon: "none" };
  if (overview.noKeychain)
    return {
      ...base,
      state: "noKeychain",
      tone: "quiet",
      words: null,
      line: "This machine has no keychain Chord can use",
      icon: "info",
      body: "Chord keeps your sign-in in the system's keychain, so the account cannot be used on this machine.",
    };
  if (overview.signingIn && overview.signedIn)
    return {
      ...base,
      state: "signingIn",
      tone: "none",
      words: null,
      line: "Signing in",
      icon: "turning",
      body: "Finish signing in with GitHub in your browser.",
      action: "cancel",
    };
  if (!overview.signedIn) {
    if (overview.signingIn)
      return {
        ...base,
        state: "signingIn",
        tone: "none",
        words: null,
        line: "Signing in",
        icon: "turning",
        body: "Finish signing in with GitHub in your browser.",
      };
    return { ...base, state: "signedOut", tone: "none", words: null, line: "Not signed in", icon: "none" };
  }
  const sync = overview.sync;
  const reason = (sync.state === "waiting" || sync.state === "stopped" ? sync.reason : null) ?? overview.keysError;
  const last = overview.lastSynced;
  if (overview.signInRanOut || reason === "signInRanOut")
    return {
      ...base,
      state: "signInAgain",
      tone: "warn",
      words: "Sign in again",
      line: "Syncing is paused here",
      icon: "warn",
      body: "Your sign-in on this machine has run out. Sign in again to go on syncing. Nothing is lost, and what you change meanwhile is sent afterwards.",
      action: "signInAgain",
    };
  if (reason === "removed")
    return {
      ...base,
      state: "removed",
      tone: "warn",
      words: "Removed",
      line: "This machine was removed",
      icon: "warn",
      body: "It was removed from your account on another machine and gets nothing more from it. Sign out and sign in again to sync here.",
    };
  const newer = newerParts(overview);
  if (reason === "upgrade" || newer.length > 0) {
    const paused =
      reason === "upgrade"
        ? "Syncing is paused here"
        : `${newer.map((part) => PART_NAMES[part]).join(" and ")} ${newer.length === 1 && newer[0] === "look" ? "is" : "are"} paused`;
    return {
      ...base,
      state: "update",
      tone: "warn",
      words: "Update to sync",
      line: paused,
      icon: "warn",
      body:
        reason === "upgrade"
          ? "Your account needs a newer Chord than this one. Update Chord to go on syncing. Nothing is lost."
          : "They were saved by a newer Chord than this one, so they can be read here but not changed. Everything else syncs as usual.",
      action: "update",
    };
  }
  if (overview.newKeysWanted !== null || reason === "newKeys")
    return {
      ...base,
      state: "newKeys",
      tone: "warn",
      words: "Not syncing",
      line: "Syncing is paused here",
      icon: "warn",
      body: "Your account has a new key, made on another machine, and this machine does not have it yet. Nothing is lost.",
    };
  if (overview.keys === "notHere" || overview.keys === "none" || overview.keys === "gone" || reason === "keysNotHeld")
    return {
      ...base,
      state: "notSetUp",
      tone: "quiet",
      words: "Not set up",
      line: "Not set up on this machine",
      icon: "info",
      body: `${KEYS_BODY[overview.keys === "notHere" || overview.keys === "gone" ? overview.keys : "none"]} ${NOT_SET_UP_YET}`,
      action: "signOut",
    };
  if (sync.state === "choosing")
    return {
      ...base,
      state: "choosing",
      tone: "warn",
      words: "Choose to sync",
      line: "Syncing waits for your choice",
      icon: "warn",
      body: "This machine and your account both have settings. Syncing starts once you choose which to keep.",
      action: "choose",
    };
  const count = waitingCount(overview);
  if (count > 0)
    return {
      ...base,
      state: "approve",
      tone: "accent",
      words: `${count} to approve`,
      line: count === 1 ? "1 change waits for your approval" : `${count} changes wait for your approval`,
      icon: "info",
      body: waitingWords(overview.waiting),
      action: "review",
    };
  if (reason === "offline")
    return {
      ...base,
      state: "offline",
      tone: "quiet",
      words: "Offline",
      line: "Offline",
      meta: last === null ? null : `Last synced ${clock(last)}`,
      icon: "offline",
      body:
        sync.state === "off"
          ? "Chord could not reach your account to start syncing here. It tries again when you are back online."
          : "Changes are kept on this machine and sent when you are back online.",
    };
  if (overview.keysError !== null && sync.state === "off")
    return {
      ...base,
      state: "trouble",
      tone: "quiet",
      words: "Not syncing",
      line: "Syncing will try again",
      icon: "warn",
      body: "Starting to sync on this machine did not go through. Chord tries again by itself, and nothing is lost.",
    };
  if (sync.state === "waiting" || sync.state === "stopped")
    return {
      ...base,
      state: "trouble",
      tone: "quiet",
      words: "Not syncing",
      line: sync.state === "waiting" ? "Syncing will try again" : "Syncing stopped",
      meta: sync.state === "waiting" ? `At ${clock(sync.until)}` : null,
      icon: "warn",
      body: sync.error === null || sync.error === "" ? null : sync.error,
    };
  if (sync.state === "starting" || (sync.state === "running" && last === null))
    return { ...base, state: "syncing", tone: "none", words: null, line: "Syncing", icon: "turning" };
  if (sync.state === "running")
    return {
      ...base,
      state: "upToDate",
      tone: "none",
      words: null,
      line: "Up to date",
      meta: `Synced ${agoWords(last ?? now, now)}`,
      icon: "check",
    };
  return { ...base, state: "notSyncing", tone: "none", words: null, line: "Not syncing", icon: "none" };
}

/** The card's state in one line: "Up to date, synced 2 min ago". */
export function cardLine(told: AccountSaid): string {
  if (told.state === "upToDate" && told.meta !== null) return `Up to date, ${told.meta[0].toLowerCase()}${told.meta.slice(1)}`;
  if (told.state === "offline" && told.meta !== null) return `Offline, ${told.meta[0].toLowerCase()}${told.meta.slice(1)}`;
  return told.line;
}

/** The count of changes waiting, beside the mark's words while another
    state outranks it; none while the state is the count itself. */
export function countWords(overview: AccountOverview, told: AccountSaid): string | null {
  const count = overview.signedIn ? waitingCount(overview) : 0;
  return count === 0 || told.state === "approve" ? null : `${count} to approve`;
}

/** The key of a change in the list: its kind and its record. */
export function changeKey(item: { kind: string; id: string }): string {
  return `${item.kind}:${item.id}`;
}

/** The list of changes waiting for a yes: those that wait, in the core's
    order, with those answered since the settings opened back where they
    stood. A change answered and waiting again is shown as waiting. */
export function waitingRows(waiting: AccountWaiting[], answered: AnsweredChange[]): WaitingRow[] {
  const keys = new Set(waiting.map(changeKey));
  const rows: WaitingRow[] = waiting.map((item) => ({ key: changeKey(item), item, answered: null }));
  for (const done of [...answered].sort((a, b) => a.at - b.at)) {
    const key = changeKey(done.item);
    if (keys.has(key)) continue;
    rows.splice(Math.min(done.at, rows.length), 0, { key, item: done.item, answered: done });
  }
  return rows;
}

/** Uses a change from another machine here, or keeps this machine's. The
    core answers the overview, without the change once answered, also when
    the change no longer waited; a yes says whether it was laid. Answers
    whether it went through. */
export async function answerChange(item: AccountWaiting, used: boolean): Promise<boolean> {
  const key = changeKey(item);
  const at = waitingRows(chordAccount.overview.waiting, chordAccount.answered).findIndex((row) => row.key === key);
  chordAccount.rowError = null;
  chordAccount.answering = key;
  try {
    let applied = true;
    if (used) {
      const answer = await core().accountApprove(item.kind, item.id, item.digest);
      applied = answer.applied;
      adoptOverview(answer.overview);
    } else {
      adoptOverview(await core().accountDecline(item.kind, item.id, item.digest));
    }
    chordAccount.answered = [
      ...chordAccount.answered.filter((done) => changeKey(done.item) !== key),
      { item, used, applied, at: Math.max(0, at) },
    ];
    return true;
  } catch (error) {
    chordAccount.rowError = { key, text: failedWords(used ? "approve" : "decline", error) };
    return false;
  } finally {
    chordAccount.answering = null;
  }
}

/** Takes back the answer to a change: it waits for a yes again, where it
    stood in the list. */
export async function reopenChange(done: AnsweredChange): Promise<boolean> {
  const item = done.item;
  const key = changeKey(item);
  chordAccount.rowError = null;
  chordAccount.answering = key;
  try {
    adoptOverview(await core().accountReopen(item.kind, item.id, item.digest));
    chordAccount.answered = chordAccount.answered.filter((answered) => changeKey(answered.item) !== key);
    return true;
  } catch (error) {
    chordAccount.rowError = { key, text: failedWords("reopen", error) };
    return false;
  } finally {
    chordAccount.answering = null;
  }
}

/** The settings closed: the answered changes leave the list. */
export function forgetAnswered() {
  chordAccount.answered = [];
}

const OFFERED_KEY = "chord.account.offered";

function loadOffered(): string[] {
  try {
    const raw = localStorage.getItem(OFFERED_KEY);
    const parsed: unknown = raw === null ? [] : JSON.parse(raw);
    return Array.isArray(parsed) ? parsed.filter((digest): digest is string => typeof digest === "string") : [];
  } catch {
    return [];
  }
}

/** The changes the offer over the session has not told of yet. Each is
    told of once; after that the count on the mark and the Chord account
    tab stays until the list is empty. */
export function unoffered(overview: AccountOverview): AccountWaiting[] {
  if (!overview.signedIn) return [];
  return overview.waiting.filter((item) => !chordAccount.offered.includes(item.digest));
}

/** The offer was answered: every change it told of is told. Only the
    digests that still wait are kept. */
export function offerTold() {
  const waiting = chordAccount.overview.waiting.map((item) => item.digest);
  chordAccount.offered = waiting;
  try {
    localStorage.setItem(OFFERED_KEY, JSON.stringify(waiting));
  } catch {
    // Non-fatal: the offer comes back after a restart.
  }
}

/** Opens the joining dialog, for the choice syncing waits on. */
export function openJoining() {
  chordAccount.joinError = null;
  chordAccount.joining = true;
}

export function closeJoining() {
  chordAccount.joining = false;
}

/** Whether the joining dialog is up: opened, and syncing still waits for
    the choice. */
export function joiningShown(overview: AccountOverview): boolean {
  return chordAccount.joining && overview.signedIn && overview.sync.state === "choosing";
}

/** The pages of the joining dialog that apply: which settings go on, when
    any single kind differs, and the names both sides hold, when any do. */
export function joiningPages(overview: AccountOverview): ("settings" | "names")[] {
  if (overview.sync.state !== "choosing") return [];
  const pages: ("settings" | "names")[] = [];
  if (overview.sync.kinds.length > 0) pages.push("settings");
  if (overview.sync.clashes.length > 0) pages.push("names");
  return pages;
}

/** Answers the joining choice: `side` for the settings, and what to keep
    of each name both sides hold. The dialog closes once it went through. */
export async function chooseJoining(side: "account" | "thisMachine", kept: AccountKept[]) {
  chordAccount.joinError = null;
  chordAccount.choosing = true;
  try {
    adoptOverview(await core().accountChoose(side, kept));
    chordAccount.joining = false;
  } catch (error) {
    chordAccount.joinError = message(error);
  } finally {
    chordAccount.choosing = false;
  }
}

/** This machine's name, as the core names it in the account. */
export function thisMachineName(): string {
  return chordAccount.overview.machineName;
}

/** Where the account's settings are in use: the one other machine by its
    name, or the other machines. */
export function otherMachinesName(): string {
  const others = (chordAccount.machines ?? []).filter((machine) => !machine.current);
  return others.length === 1 && others[0].label !== null ? others[0].label : "your other machines";
}

/** Forgets a name made on two machines apart once the user read that it
    was merged. */
export async function dismissMet(kind: string, id: string) {
  chordAccount.error = null;
  try {
    adoptOverview(await core().accountMetDismiss(kind, id));
  } catch (error) {
    failed("met", error);
  }
}

/** Installs a plugin on another machine from where the account says it
    comes. The core offers it no more once it is here. */
export async function installOffered(plugin: AccountOfferedPlugin) {
  if (plugin.location === null) return;
  chordAccount.installError = null;
  chordAccount.installing = plugin.id;
  try {
    if (!(await addSource(plugin.location, plugin.reference))) chordAccount.installError = plugins.error;
  } finally {
    chordAccount.installing = null;
  }
}

/** The offer's "Look at them": the list, on the Chord account page. */
export function lookAtWaiting() {
  offerTold();
  openChordAccount();
}

/** Test seam. */
export function reset() {
  chordAccount.overview = signedOut();
  chordAccount.machines = null;
  chordAccount.machinesError = null;
  chordAccount.error = null;
  chordAccount.rowError = null;
  chordAccount.joinAfterSignIn = false;
  chordAccount.keyNotKept = false;
  chordAccount.signOutAsked = false;
  chordAccount.signingOut = false;
  chordAccount.answered = [];
  chordAccount.offered = [];
  chordAccount.answering = null;
  chordAccount.joining = false;
  chordAccount.choosing = false;
  chordAccount.joinError = null;
  chordAccount.installing = null;
  chordAccount.installError = null;
}
