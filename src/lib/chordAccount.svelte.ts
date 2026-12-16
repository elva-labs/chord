import { ACCOUNT_PAGES } from "$lib/accountPages";
import {
  core,
  type AccountAnswer,
  type AccountKeyRefused,
  type AccountLeftOut,
  type AccountPlanMachine,
  type AccountRequest,
  type AccountMachine,
  type AccountOverview,
  type AccountPhone,
  type AccountSignOut,
  type AccountKept,
  type AccountKeptCopy,
  type AccountOfferedPlugin,
  type AccountSyncPart,
  type AccountWaiting,
  type ProjectIdentity,
  type ProjectIdentityWhy,
  type ProjectInfo,
} from "$lib/core";
import { openChordAccount } from "$lib/settings.svelte";
import { addSource, plugins } from "$lib/plugins.svelte";
import { keptWords, waitingWords } from "$lib/accountChanges";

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
    unreadable: false,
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
    keyUnshown: false,
    joining: null,
    pairingBlockedUntil: null,
    requests: [],
    answers: [],
    phone: null,
    waiting: [],
    met: [],
    kept: [],
    offeredPlugins: [],
    projects: [],
    elsewhere: [],
    storage: null,
    switches: { look: true, agentsAndPreferences: true, sessions: true },
    signedOutEverywhere: null,
    pages: ACCOUNT_PAGES,
  };
}

export const chordAccount = $state({
  overview: signedOut(),
  /** The account's machines, once read; null before the first read. */
  machines: null as AccountMachine[] | null,
  /** The machines and phones removed without a signed statement, until
      that is put away. */
  removedUnsigned: [] as AccountMachine[],
  /** Why the machines could not be read or one could not be removed. */
  machinesError: null as string | null,
  /** Why the last sign-in, sign-out, switch or dismissal did not go
      through, worded, with where it is shown. */
  error: null as AccountError | null,
  /** Why the last answer to a change, or taking one back, did not go
      through, shown on the change's row. */
  rowError: null as { key: string; text: string } | null,
  /** Why the last change to a project's sync switch did not go through,
      shown beside that project's switch in the project menu with a retry. */
  projectSyncError: null as {
    key: string;
    identity: ProjectIdentity;
    name: string;
    wanted: boolean;
    text: string;
  } | null,
  /** Identity key of a project sync request currently in flight for the
      active UI attempt, or null. */
  projectSyncPendingKey: null as string | null,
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
  /** The kept things answered since the settings opened, which stay in
      the list until they close. */
  keptAnswered: [] as AnsweredKept[],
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
  /** The setting-up dialog is open. */
  setUp: false,
  /** The page of the setting-up dialog the user went to over the one the
      overview says: entering the account key, or starting again. */
  setUpAsk: null as SetUpAsk | null,
  /** A sign-in went through in this window and the setting-up dialog has
      not been offered for it yet. */
  setUpAfterSignIn: false,
  /** The request to join was declined on another machine. Kept past the
      sign-out that follows it, until the dialog is left. */
  declined: false,
  /** A call of the setting-up dialog is on its way. */
  setUpBusy: false,
  /** Why the last call of the setting-up dialog did not go through. */
  setUpError: null as string | null,
  /** Why the account key typed was not taken. */
  keyRefused: null as AccountKeyRefused | null,
  /** The account key, once the operating system's check passed, until it
      is hidden again. */
  shownKey: null as string | null,
  /** The key shown was put on the clipboard, which is cleared of it as
      the key hides. */
  keyCopied: false,
  /** A pairing started by itself as the page to approve this machine was
      first looked at since signing in; later looks offer one to start. */
  pairingLooked: false,
  /** Why showing or saving the account key did not go through. */
  keyError: null as string | null,
  /** Chord asking for the password the user signs in to the computer
      with, where the system cannot ask who is there itself. */
  keyAsk: null as KeyAsk | null,
  /** The machine asking to join whose answer is on its way. */
  answeringRequest: null as string | null,
  /** Why the last answer to a machine asking to join did not go through. */
  requestError: null as { pairing: string; text: string } | null,
  /** What was asked of the core for the phone being added, while it is on
      its way. */
  phoneBusy: null as "start" | "cancel" | "add" | "notMe" | null,
  /** Why the last of those did not go through. */
  phoneError: null as string | null,
  /** The call `phoneError` is of. A code that was not made is said by its
      button, and the rest by the phone. */
  phoneErrorOf: null as "start" | "cancel" | "add" | "notMe" | null,
  /** When the window first saw each answer given here in its state, in
      milliseconds, by pairing and state. An answer already joined when
      the window first saw it has no time. */
  answersSeen: {} as Record<string, number | null>,
  /** Making a new account key, from the ask to the key made. */
  newKey: null as NewKeyFlow | null,
});

/** A page of the setting-up dialog the user goes to by hand. */
export type SetUpAsk = "key" | "reset";

/** Making a new account key: the ask in its row, the machines it goes to,
    and the key once made. `changed` says the machines changed while the
    list was open, so it was read again. */
export interface NewKeyFlow {
  stage: "ask" | "plan" | "done";
  machines: AccountPlanMachine[];
  takeOut: string[];
  changed: boolean;
  busy: boolean;
  error: string | null;
}

/** A change from another machine the user answered: what it was, whether
    it is used here, whether the core laid it, and where it stood in the
    list. */
export interface AnsweredChange {
  item: AccountWaiting;
  used: boolean;
  applied: boolean;
  at: number;
}

/** A thing kept here, gone from the account, that the user answered:
    removed here or written back, and where it stood among the kept. */
export interface AnsweredKept {
  item: AccountKeptCopy;
  removed: boolean;
  at: number;
}

/** One row of the kept things: one that waits, or one answered since the
    settings opened. */
export interface KeptRow {
  key: string;
  item: AccountKeptCopy;
  answered: AnsweredKept | null;
}

/** What a call to the account was for, which says where its failure is
    shown and how it is worded. */
export type AccountErrorAt =
  | "signIn"
  | "signOut"
  | "switch"
  | "met"
  | "approve"
  | "decline"
  | "reopen"
  | "keptRemove"
  | "keptWriteBack"
  | "setUp"
  | "showKey"
  | "copyKey"
  | "saveKey"
  | "request"
  | "phoneStart"
  | "phoneAdd"
  | "phone"
  | "newKey"
  | "join"
  | "delete"
  | "export";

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

/** The kinds of record the Look switch carries. */
const LOOK_KINDS = new Set(["look", "theme", "style"]);
/** The kinds of record the Sessions switch carries. */
const SESSIONS_KINDS = new Set(["project", "session", "work", "note"]);

/** The largest style sheet that syncs, in KiB. */
export const MOST_STYLE_KIB = 96;

export const PART_NAMES: Record<AccountSyncPart, string> = {
  look: "Look",
  agentsAndPreferences: "Agents and preferences",
  sessions: "Sessions",
};

export const PROJECT_SYNC_TIP =
  "Sessions, notes, conversations and work in progress, encrypted. On for this project on every machine. Switching it off removes its sessions from the account.";

/** What switching a project off does to what it synced, under the
    projects' switches. */
export const PROJECT_OFF_LINE = "Switching a project off removes its sessions from the account.";

export interface ProjectSyncWhyCopy {
  line: string;
  tip: string;
}

/** Unambiguous map key for a structured project identity. */
export function projectIdentityKey(identity: ProjectIdentity): string {
  return JSON.stringify([identity.remote, identity.subpath ?? null]);
}

/** Human-readable display form for a structured project identity in Settings. */
export function projectIdentityDisplay(identity: ProjectIdentity): string {
  return identity.subpath !== undefined && identity.subpath !== null && identity.subpath !== ""
    ? `${identity.remote} · ${identity.subpath}`
    : identity.remote;
}

/** Whether two structured project identities refer to the same project. */
export function sameProjectIdentity(
  a: ProjectIdentity | null | undefined,
  b: ProjectIdentity | null | undefined,
): boolean {
  if (a === null || a === undefined || b === null || b === undefined) return false;
  return a.remote === b.remote && (a.subpath ?? null) === (b.subpath ?? null);
}

/** Why a project without a usable git remote cannot be switched on for sync. */
export function projectIdentityWhyCopy(why: ProjectIdentityWhy | null | undefined): ProjectSyncWhyCopy {
  switch (why) {
    case "multipleRemotes":
      return {
        line: "Name one remote origin to sync.",
        tip: "This project has several git remotes and none named origin, so your machines cannot tell which one to match.",
      };
    case "localRemote":
      return {
        line: "Point origin at a remote host to sync.",
        tip: "A remote on a folder of this machine cannot be matched on another machine.",
      };
    case "unsupportedRemotePath":
      return {
        line: "This remote path can't sync",
        tip: "Chord can't match this remote path safely across machines. A plain URL for the same repository will sync.",
      };
    case "unsupportedPath":
      return {
        line: "Rename this folder to sync.",
        tip: "This folder's path inside the repository cannot be matched across machines.",
      };
    default:
      return {
        line: "Add a git remote to sync.",
        tip: "A remote lets your machines match this project.",
      };
  }
}

/** Whether the project with `identity` is switched on for sync. */
export function isProjectSynced(overview: AccountOverview, identity: ProjectIdentity | null | undefined): boolean {
  if (identity === null || identity === undefined || identity.remote === "") return false;
  return overview.projects.some((project) => sameProjectIdentity(project.identity, identity) && project.sync);
}

/** One row in Settings -> "Projects that sync". */
export interface AccountProjectRow {
  key: string;
  name: string;
  identity: ProjectIdentity | null;
  display: string | null;
  identityWhy: ProjectIdentityWhy | null;
  sync: boolean;
  openHere: boolean;
}

/** Combines open projects on this machine with projects known to the account.
    Open projects stay in their order (deduplicated by identity), followed by
    account-only projects from other machines. */
export function accountProjectRows(
  open: ProjectInfo[],
  overview: AccountOverview,
): AccountProjectRow[] {
  const byKey = new Map(overview.projects.map((project) => [projectIdentityKey(project.identity), project]));
  const seen = new Set<string>();
  const rows: AccountProjectRow[] = [];
  for (const project of open) {
    const identity = project.identity ?? null;
    if (identity !== null) {
      const idKey = projectIdentityKey(identity);
      if (seen.has(idKey)) continue;
      seen.add(idKey);
      const synced = byKey.get(idKey);
      rows.push({
        key: `id:${idKey}`,
        name: project.name,
        identity,
        display: synced?.display ?? projectIdentityDisplay(identity),
        identityWhy: null,
        sync: synced?.sync ?? false,
        openHere: true,
      });
    } else {
      rows.push({
        key: `path:${project.path}`,
        name: project.name,
        identity: null,
        display: null,
        identityWhy: project.identityWhy ?? "noRemote",
        sync: false,
        openHere: true,
      });
    }
  }
  for (const project of overview.projects) {
    const idKey = projectIdentityKey(project.identity);
    if (seen.has(idKey)) continue;
    rows.push({
      key: `id:${idKey}`,
      name: project.name,
      identity: project.identity,
      display: project.display ?? projectIdentityDisplay(project.identity),
      identityWhy: null,
      sync: project.sync,
      openHere: false,
    });
  }
  return rows;
}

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
  keptRemove: "It could not be removed here.",
  keptWriteBack: "It could not be written back.",
  setUp: "It did not go through.",
  showKey: "The key could not be shown.",
  copyKey: "The key could not be copied.",
  saveKey: "The key could not be saved.",
  request: "The answer did not go through.",
  phoneStart: "No code was made.",
  phoneAdd: "The phone was not added.",
  phone: "It did not go through.",
  newKey: "No new key was made.",
  join: "This machine could not finish joining your account.",
  delete: "The account was not deleted.",
  export: "The export did not finish.",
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
  if (held.loaded && !held.signedIn && overview.signedIn) {
    chordAccount.joinAfterSignIn = true;
    chordAccount.setUpAfterSignIn = true;
  }
  if (overview.joining?.status === "declined") chordAccount.declined = true;
  chordAccount.overview = overview;
  seeAnswers(overview, Date.now());
  seePhone(held.phone ?? null, overview.phone ?? null);
  const accountContext = overview.signedIn ? (overview.login ?? "") : null;
  if (accountContext !== projectSyncContext) {
    projectSyncContext = accountContext;
    clearProjectSyncError();
  }
  if (!overview.signedIn) {
    chordAccount.machines = null;
    chordAccount.removedUnsigned = [];
    chordAccount.pairingLooked = false;
    chordAccount.signOutAsked = false;
    chordAccount.joinAfterSignIn = false;
    chordAccount.setUpAfterSignIn = false;
    chordAccount.newKey = null;
    hideKey();
    if (!chordAccount.declined) closeSetUp();
    return true;
  }
  if (chordAccount.setUpAfterSignIn) {
    // The setting-up dialog opens by itself once after a sign-in that
    // ends without the keys, or with a key made here to save.
    if (overview.keys === "notHere" || overview.keyUnshown) {
      chordAccount.setUpAfterSignIn = false;
      openSetUp();
    } else if (overview.keys === "held") {
      chordAccount.setUpAfterSignIn = false;
    }
  }
  if (chordAccount.setUp && held.keys !== "held" && overview.keys === "held" && !overview.keyUnshown) {
    // Joined: the dialog closes, and the joining choice opens by itself
    // if syncing comes to wait on it.
    closeSetUp();
    chordAccount.joinAfterSignIn = true;
  }
  if (chordAccount.joinAfterSignIn) {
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

/** Removes a machine or a phone from the account, and after it each of
    `phones`. One that fails stops there, with those before it removed.
    Each whose removal goes unsigned is named as it is removed, whatever
    comes of the ones after it. */
export async function removeMachine(id: string, phones: string[] = []) {
  const listed = chordAccount.machines ?? [];
  try {
    for (const each of [id, ...phones]) {
      const answer = await core().accountMachineRemove(each);
      chordAccount.machines = answer.machines;
      const others = chordAccount.removedUnsigned.filter((one) => one.id !== each);
      const unsigned = answer.signed ? [] : listed.filter((one) => one.id === each);
      chordAccount.removedUnsigned = [...others, ...unsigned];
    }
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

/** Monotonic token for project sync UI attempts. Bumping it on dismissal or
    on a newer attempt invalidates error feedback from any earlier in-flight
    request while still allowing completed writes to update the overview. */
let projectSyncGeneration = 0;

/** The account the project sync feedback belongs to: the login while signed
    in, null while signed out. A change of it drops all feedback and pending
    state, since they describe another account's attempts. */
let projectSyncContext: string | null = null;

export function clearProjectSyncError() {
  projectSyncGeneration += 1;
  if (
    chordAccount.projectSyncError !== null &&
    chordAccount.error?.at === "switch" &&
    chordAccount.error.text === chordAccount.projectSyncError.text
  ) {
    chordAccount.error = null;
  }
  chordAccount.projectSyncError = null;
  chordAccount.projectSyncPendingKey = null;
}

function projectSyncFailedWords(error: unknown): string {
  const raw = message(error).trim().replace(/\.$/, "");
  const why = raw === "" ? "Try again." : `${raw[0].toUpperCase()}${raw.slice(1)}.`;
  return `${FAILED.switch} ${why}`;
}

export async function setProjectSync(identity: ProjectIdentity, name: string, on: boolean): Promise<boolean> {
  const generation = ++projectSyncGeneration;
  const key = projectIdentityKey(identity);
  chordAccount.error = null;
  chordAccount.projectSyncError = null;
  chordAccount.projectSyncPendingKey = key;
  try {
    // Always adopt an authoritative overview from a write that completed, even
    // if the menu was dismissed or another UI attempt started meanwhile.
    adoptOverview(await core().accountProjectSync(identity, name, on));
    if (generation === projectSyncGeneration) {
      chordAccount.projectSyncPendingKey = null;
      chordAccount.projectSyncError = null;
    }
    return true;
  } catch (error) {
    if (generation !== projectSyncGeneration) {
      return false;
    }
    chordAccount.projectSyncPendingKey = null;
    const text = projectSyncFailedWords(error);
    chordAccount.error = { at: "switch", text };
    chordAccount.projectSyncError = {
      key,
      identity,
      name,
      wanted: on,
      text,
    };
    return false;
  }
}

/** Opens where a newer Chord is fetched. */
export function updateChord() {
  void core()
    .openUrl(UPDATE_URL)
    .catch(() => {});
}

/** How many changes from other machines wait for the user's yes, with
    the things kept here that are gone from the account. */
export function waitingCount(overview: AccountOverview): number {
  return overview.waiting.length + overview.kept.length;
}

/** The parts of what syncs whose records a newer Chord saved, which this
    one reads and does not change. */
export function newerParts(overview: AccountOverview): AccountSyncPart[] {
  const parts: AccountSyncPart[] = [];
  const kinds = overview.newerKinds;
  if (kinds.some((kind) => LOOK_KINDS.has(kind))) parts.push("look");
  if (kinds.some((kind) => !LOOK_KINDS.has(kind) && !SESSIONS_KINDS.has(kind))) parts.push("agentsAndPreferences");
  if (kinds.some((kind) => SESSIONS_KINDS.has(kind))) parts.push("sessions");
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

function capital(words: string): string {
  return words === "" ? words : `${words[0].toUpperCase()}${words.slice(1)}`;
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
  android: "Android",
  ios: "iOS",
  unknown: null,
};

/** Whether devices of `platform` are phones, which are listed and counted
    apart from machines and run no sessions. */
export function isPhone(platform: string): boolean {
  return platform === "android" || platform === "ios";
}

/** The account's machines and its phones, in words: "4 machines, 1 phone",
    the phones left out when there are none. */
export function countMachines(devices: { platform: string }[], joint = ", "): string {
  const phones = devices.filter((one) => isPhone(one.platform)).length;
  const machines = devices.length - phones;
  const words = machines === 1 ? "1 machine" : `${machines} machines`;
  return phones === 0 ? words : `${words}${joint}${phones === 1 ? "1 phone" : `${phones} phones`}`;
}

/** The phones to offer removing with `machine`: those it added, and those
    added by no device of the account, since a machine that signed in again
    has another id than it added them under. */
export function phonesToRemoveWith(machine: AccountMachine, devices: AccountMachine[]): AccountMachine[] {
  if (isPhone(machine.platform)) return [];
  const ids = new Set(devices.map((one) => one.id));
  return devices.filter((one) => {
    const by = one.addedBy ?? null;
    return isPhone(one.platform) && (by === null || by === machine.id || !ids.has(by));
  });
}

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
  | "signedOutEverywhere"
  | "removed"
  | "update"
  | "request"
  | "phone"
  | "newKeys"
  | "notSetUp"
  | "settingUp"
  | "saveKey"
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
export type AccountAction =
  | "signInAgain"
  | "cancel"
  | "review"
  | "update"
  | "choose"
  | "setUp"
  | "saveKey"
  | "signOut"
  | null;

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

/** Why a machine signed in syncs nothing yet, and what it can do. */
const NOT_HERE_BODY =
  "Your account syncs on another machine, and it is not set up on this one yet. Approve it from a machine that is signed in, or enter your account key.";
const GONE_BODY =
  "Your account was started again on another machine, so it is not set up on this one. Setting it up again from here comes in a later version of Chord, and you can sign out meanwhile.";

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
  if (overview.requests.length > 0)
    return {
      ...base,
      state: "request",
      tone: "accent",
      words: "A machine asks to join",
      line: "A machine asks to join your account",
      icon: "info",
    };
  if (overview.phone?.status === "request")
    return {
      ...base,
      state: "phone",
      tone: "accent",
      words: "A phone asks to join",
      line: "A phone asks to join your account",
      icon: "info",
      body: "Compare the digits it shows with the ones in the settings, and add it there.",
      action: "review",
    };
  if (overview.signedOutEverywhere !== null)
    return {
      ...base,
      state: "signedOutEverywhere",
      tone: "warn",
      words: "Sign in again",
      line: "Signed out everywhere",
      icon: "warn",
      body:
        overview.signedOutEverywhere === "thisMachine"
          ? "Every machine on your account is signed out, this one too. Nothing was removed from any of them. Sign in again to go on syncing here."
          : "Your account was signed out everywhere from another machine. Nothing was removed from this one. Sign in again to go on syncing here.",
      action: "signInAgain",
    };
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
  if (overview.keys === "gone")
    return {
      ...base,
      state: "notSetUp",
      tone: "quiet",
      words: "Not set up",
      line: "Not set up on this machine",
      icon: "info",
      body: GONE_BODY,
      action: "signOut",
    };
  if (overview.keys === "notHere" || (reason === "keysNotHeld" && overview.keys !== "none"))
    return {
      ...base,
      state: "notSetUp",
      tone: "quiet",
      words: "Not set up",
      line: "Not set up on this machine",
      icon: "info",
      body: NOT_HERE_BODY,
      action: "setUp",
    };
  if (overview.keys === "none" && overview.keysError === null)
    return { ...base, state: "settingUp", tone: "none", words: null, line: "Setting up this machine", icon: "turning" };
  if (overview.keyUnshown)
    return {
      ...base,
      state: "saveKey",
      tone: "warn",
      words: "Save your key",
      line: "Your account key is not saved yet",
      icon: "warn",
      body: "It was made on this machine and nobody else has it. Save it somewhere safe, such as a password manager.",
      action: "saveKey",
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
      words: countLabel(overview, count),
      line:
        overview.kept.length > 0
          ? count === 1
            ? "1 thing waits for your answer"
            : `${count} things wait for your answer`
          : count === 1
            ? "1 change waits for your approval"
            : `${count} changes wait for your approval`,
      icon: "info",
      body: [overview.waiting.length > 0 ? waitingWords(overview.waiting) : null, overview.kept.length > 0 ? keptWords(overview.kept) : null].filter(Boolean).join(" "),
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
  return count === 0 || told.state === "approve" ? null : countLabel(overview, count);
}

/** The count of what waits, in a word or two: changes to approve, or
    things to answer when copies are kept. */
function countLabel(overview: AccountOverview, count: number): string {
  return overview.kept.length > 0 ? `${count} to answer` : `${count} to approve`;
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

/** The things kept here, in the core's order, with those answered since
    the settings opened back where they stood. */
export function keptRows(kept: AccountKeptCopy[], answered: AnsweredKept[]): KeptRow[] {
  const keys = new Set(kept.map(changeKey));
  const rows: KeptRow[] = kept.map((item) => ({ key: `kept:${changeKey(item)}`, item, answered: null }));
  for (const done of [...answered].sort((a, b) => a.at - b.at)) {
    if (keys.has(changeKey(done.item))) continue;
    const row = { key: `kept:${changeKey(done.item)}`, item: done.item, answered: done };
    rows.splice(Math.min(done.at, rows.length), 0, row);
  }
  return rows;
}

/** Removes a thing kept here from this machine too, or writes it back to
    the account. Answers whether it went through. */
export async function answerKept(item: AccountKeptCopy, remove: boolean): Promise<boolean> {
  const key = `kept:${changeKey(item)}`;
  const at = keptRows(chordAccount.overview.kept, chordAccount.keptAnswered).findIndex((row) => row.key === key);
  chordAccount.rowError = null;
  chordAccount.answering = key;
  try {
    adoptOverview(
      await (remove ? core().accountKeptRemove(item.kind, item.id) : core().accountKeptWriteBack(item.kind, item.id)),
    );
    chordAccount.keptAnswered = [
      ...chordAccount.keptAnswered.filter((done) => changeKey(done.item) !== changeKey(item)),
      { item, removed: remove, at: Math.max(0, at) },
    ];
    return true;
  } catch (error) {
    chordAccount.rowError = { key, text: failedWords(remove ? "keptRemove" : "keptWriteBack", error) };
    return false;
  } finally {
    chordAccount.answering = null;
  }
}

/** The settings closed: the answered changes leave the list. */
export function forgetAnswered() {
  chordAccount.answered = [];
  chordAccount.keptAnswered = [];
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
  const others = (chordAccount.machines ?? []).filter((machine) => !machine.current && !isPhone(machine.platform));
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

// ---- Setting this machine up ----

/** How long the account key stays shown before it hides itself. */
export const KEY_HIDES_MS = 60_000;

/** The account key as shown before the operating system's check: its
    prefix, and a dot for each of its characters. */
export const MASKED_KEY = `CHORD-${Array.from({ length: 7 }, () => "····").join("-")}`;

let keyTimer: ReturnType<typeof setTimeout> | null = null;

/** What the password asked for is for, and where it is asked: in the
    setting-up dialog (`first`) or on the Chord account page, under the
    key or, for `add`, under the phone that asks. `busy`
    while the system checks it, `wrong` once it was not the user's,
    `said` what the system said while it checked, and `alert` what it
    said as an error, which stands for the wrong-password line. */
export type KeyAsk = {
  action: "show" | "copy" | "save" | "add";
  first: boolean;
  busy: boolean;
  wrong: boolean;
  said: string | null;
  alert: string | null;
};

/** What the core fails with when Chord must ask for the password itself,
    and when the password given was not the user's. */
const NEEDS_PASSWORD = "needs-password";
const WRONG_PASSWORD = "wrong-password";

/** Hands the password typed, or null for a cancel, to the call waiting. */
let keyAnswer: ((password: string | null) => void) | null = null;

/** Runs `call`, and where the core needs the password asks for it until
    one passes or the user cancels, which answers `cancelled`. The core
    needing it again, as when the ask was left open too long, asks again;
    any other failure, such as the system refusing after three wrong
    passwords, closes the ask and throws. */
async function withPassword<T>(
  action: KeyAsk["action"],
  first: boolean,
  call: (password?: string) => Promise<T>,
  cancelled: T,
): Promise<T> {
  try {
    return await call();
  } catch (error) {
    if (message(error) !== NEEDS_PASSWORD) throw error;
  }
  let wrong = false;
  let said: string | null = null;
  let alert: string | null = null;
  for (;;) {
    keyAnswer?.(null);
    chordAccount.keyAsk = { action, first, busy: false, wrong, said, alert };
    const password = await new Promise<string | null>((answer) => (keyAnswer = answer));
    if (password === null) return cancelled;
    said = null;
    alert = null;
    const stop = await core().onAccountKeySaid((told) => {
      if (told.error) alert = told.words;
      else said = told.words;
      if (chordAccount.keyAsk !== null) chordAccount.keyAsk = { ...chordAccount.keyAsk, said, alert };
    });
    try {
      const result = await call(password);
      closeKeyAsk();
      return result;
    } catch (error) {
      const why = message(error);
      if (why !== WRONG_PASSWORD && why !== NEEDS_PASSWORD) {
        closeKeyAsk();
        throw error;
      }
      wrong = why === WRONG_PASSWORD;
    } finally {
      stop();
    }
  }
}

function closeKeyAsk() {
  keyAnswer = null;
  chordAccount.keyAsk = null;
}

/** The password typed for the ask open, checked by the system. */
export function answerKeyAsk(password: string) {
  if (chordAccount.keyAsk === null || chordAccount.keyAsk.busy) return;
  chordAccount.keyAsk = { ...chordAccount.keyAsk, busy: true, wrong: false, said: null, alert: null };
  keyAnswer?.(password);
}

/** Closes the ask open; what asked does not go through. */
export function cancelKeyAsk() {
  const answer = keyAnswer;
  closeKeyAsk();
  answer?.(null);
}

/** The pages of the setting-up dialog. */
export type SetUpPage =
  | "saveKey"
  | "approve"
  | "mismatch"
  | "expired"
  | "failed"
  | "blocked"
  | "enterKey"
  | "reset"
  | "declined";

/** The page of the setting-up dialog the overview and the user's asks
    call for, or none when nothing is left to set up. `now` is in
    milliseconds. A key made here waits to be saved before anything else;
    a pairing declined elsewhere is said even once signed out. */
export function setUpPage(
  overview: AccountOverview,
  ask: SetUpAsk | null,
  declined: boolean,
  now: number,
): SetUpPage | null {
  if (declined || overview.joining?.status === "declined") return "declined";
  if (!overview.signedIn) return null;
  if (overview.keyUnshown) return "saveKey";
  if (overview.keys !== "notHere") return null;
  if (ask === "reset") return "reset";
  if (ask === "key") return "enterKey";
  if (overview.joining?.status === "mismatch") return "mismatch";
  if (overview.joining?.status === "expired") return "expired";
  if (overview.joining?.status === "failed") return "failed";
  if (overview.joining === null && pairingBlocked(overview, now)) return "blocked";
  return "approve";
}

/** Whether too many pairings started here did not join, so only the key
    is offered for now. */
export function pairingBlocked(overview: AccountOverview, now: number): boolean {
  return overview.pairingBlockedUntil !== null && overview.pairingBlockedUntil * 1000 > now;
}

/** Whether the setting-up dialog is up: opened, with a page to show. */
export function setUpShown(overview: AccountOverview, now: number): boolean {
  return chordAccount.setUp && setUpPage(overview, chordAccount.setUpAsk, chordAccount.declined, now) !== null;
}

/** A pairing code as it is read out: two groups of three digits. */
export function codeWords(code: string): string {
  const digits = codeDigits(code);
  return digits.length > 3 ? `${digits.slice(0, 3)} ${digits.slice(3)}` : digits;
}

/** The digits of a code as typed, at most six. */
export function codeDigits(text: string): string {
  return text.replace(/\D/g, "").slice(0, 6);
}

/** When pairing works again, from seconds since the epoch. */
export function blockedWords(until: number): string {
  const time = clock(until * 1000).replace(/\s/g, "\u00a0");
  return `For now this machine can join with your account key only. Approving from another machine works again after ${time}.`;
}

/** The line under a machine asking to join: platform, Chord version and
    when it asked. */
export function requestLine(request: AccountRequest, now: number): string {
  const platform = PLATFORM_NAMES[request.platform as AccountMachine["platform"]] ?? null;
  return [platform, request.version === "" ? null : `Chord ${request.version}`, `Asked ${agoWords(request.created * 1000, now)}`]
    .filter((part) => part !== null)
    .join(" · ");
}

/** Why a typed key was not taken, in words. */
export function refusedWords(why: AccountKeyRefused): string {
  switch (why) {
    case "shape":
    case "checksum":
      return "This is not a whole account key: a character is wrong or missing. Nothing was sent. Check it, or paste it again.";
    case "wrongKey":
      return "This key does not open your account. If you saved more than one, try another.";
    case "reset":
      return "Your account was started again on another machine, so this machine cannot take its keys yet.";
    case "pending":
      return "This machine is still setting up your account's keys. Try again in a moment.";
  }
}

/** What the window does with an answer once read. */
export type AnswerButton = "close" | "openGitHub" | "later" | "makeNewKey";

export interface AnswerSaid {
  icon: "turning" | "check" | "warn" | "info";
  title: string;
  sub: string;
  body: string | null;
  buttons: AnswerButton[];
}

/** Where GitHub's own sign-ins are seen and ended. */
export const GITHUB_SECURITY_URL = "https://github.com/settings/security";

/** Keeps when each answer given here was first seen in its state, and
    forgets the answers no longer told. A joined answer is timed only when
    the window saw it in another state first, since one already joined
    when first seen may have joined long before. */
function seeAnswers(overview: AccountOverview, now: number) {
  const held = chordAccount.answersSeen;
  const known = new Set(Object.keys(held).map((key) => key.slice(0, key.lastIndexOf(":"))));
  const seen: Record<string, number | null> = {};
  for (const answer of overview.answers ?? []) {
    const key = `${answer.pairing}:${answer.state}`;
    if (key in held) seen[key] = held[key];
    else seen[key] = answer.state === "joined" && !known.has(answer.pairing) ? null : now;
  }
  chordAccount.answersSeen = seen;
}

/** How an answer given here to a machine asking to join stands, in words.
    `now` is in milliseconds. */
export function answerSaid(answer: AccountAnswer, now: number = Date.now()): AnswerSaid {
  switch (answer.state) {
    case "waiting":
      return {
        icon: "turning",
        title: "Letting the machine in",
        sub: "Waiting for it to finish joining",
        body: null,
        buttons: [],
      };
    case "joined": {
      const seen = chordAccount.answersSeen[`${answer.pairing}:joined`];
      return {
        icon: "check",
        title: `${answer.label ?? "The machine"} has joined your account`,
        sub: seen == null ? "Approved on this machine" : capital(agoWords(seen, now)),
        body: null,
        buttons: ["close"],
      };
    }
    case "unverified":
      return {
        icon: "warn",
        title: "The machine could not be checked",
        sub: "Its certificate does not verify",
        body: "Your account says it joined, but Chord could not check that it is the machine you approved. If you do not know it, remove it under Your machines and make a new key.",
        buttons: ["close"],
      };
    case "mismatch":
      return {
        icon: "info",
        title: "The code did not match",
        sub: "The machine was not let in",
        body: "Nothing was shared. If it is yours, it can try again and will show a new code.",
        buttons: ["close"],
      };
    case "declined":
      return {
        icon: "warn",
        title: "The machine was turned away",
        sub: "Another of your machines turned it away",
        body: "It was approved here first, so it may have your account key. Make a new key to keep it out, and change your GitHub password.",
        buttons: ["later", "makeNewKey"],
      };
    case "expired":
      return {
        icon: "warn",
        title: "The request ran out",
        sub: "The machine did not finish joining",
        body: "It was approved here, so it may have your account key if it took the code in time. If it is yours, it can ask again. If not, make a new key to keep it out, and change your GitHub password.",
        buttons: ["later", "makeNewKey"],
      };
    case "notMe":
      return answer.suggestNewKey
        ? {
            icon: "warn",
            title: "Someone else signed in to your GitHub account",
            sub: "That machine was turned away",
            body: "Another of your machines had already answered it, so it may have your account key. Any connection it had to your machines through Chord's relay closed at once. Make a new key to keep it out, and change your GitHub password.",
            buttons: ["later", "makeNewKey"],
          }
        : {
            icon: "warn",
            title: "Someone else signed in to your GitHub account",
            sub: "That machine was turned away",
            body: "It cannot open anything you sync, nor any of your machines. Change your GitHub password and sign out its other sessions, so it cannot sign in again.",
            buttons: ["close", "openGitHub"],
          };
  }
}

/** When a machine was added to the account, from the time in its
    certificate in seconds since the epoch: the date, with the year when it
    is not this one. */
export function addedWords(seconds: number, now: number): string {
  const date = new Date(seconds * 1000);
  const sameYear = date.getFullYear() === new Date(now).getFullYear();
  const shown: Intl.DateTimeFormatOptions = sameYear
    ? { day: "numeric", month: "long" }
    : { day: "numeric", month: "long", year: "numeric" };
  return `Added ${date.toLocaleDateString([], shown)}`;
}

/** Why a machine gets no new key, in words. */
export function leftOutWords(why: AccountLeftOut): string {
  switch (why) {
    case "certificate":
      return "Its certificate does not verify";
    case "removed":
      return "Removed from your account";
    case "removedUnverified":
      return "Removed from your account. This machine can't verify the removal.";
    case "byUser":
      return "Taken out, so it is removed";
  }
}

/** The machines a new key goes to: those not left out nor taken out,
    this machine first. */
export function newKeyGoesTo(flow: NewKeyFlow): AccountPlanMachine[] {
  return flow.machines
    .filter((machine) => machine.leftOut === null && !flow.takeOut.includes(machine.id))
    .sort((a, b) => Number(b.current) - Number(a.current));
}

/** The machines a new key leaves out, with why: left out by the plan, or
    taken out by the user. */
export function newKeyLeavesOut(flow: NewKeyFlow): { machine: AccountPlanMachine; why: AccountLeftOut }[] {
  return flow.machines.flatMap((machine) =>
    machine.leftOut !== null
      ? [{ machine, why: machine.leftOut }]
      : flow.takeOut.includes(machine.id)
        ? [{ machine, why: "byUser" as const }]
        : [],
  );
}

/** Opens the setting-up dialog at the page the overview calls for. */
export function openSetUp() {
  chordAccount.setUpAsk = null;
  chordAccount.setUpError = null;
  chordAccount.keyRefused = null;
  chordAccount.setUp = true;
}

export function closeSetUp() {
  if (chordAccount.keyAsk?.first) cancelKeyAsk();
  chordAccount.setUp = false;
  chordAccount.setUpAsk = null;
  chordAccount.setUpError = null;
  chordAccount.keyRefused = null;
  chordAccount.declined = false;
}

/** Goes to a page of the setting-up dialog by hand, or back to the one
    the overview calls for. */
export function askSetUp(ask: SetUpAsk | null) {
  chordAccount.setUpError = null;
  chordAccount.keyRefused = null;
  chordAccount.setUpAsk = ask;
}

/** Runs a call of the setting-up dialog: one at a time, its failure said
    in the dialog. Answers whether it went through. */
async function setUpCall(call: () => Promise<void>): Promise<boolean> {
  if (chordAccount.setUpBusy) return false;
  chordAccount.setUpBusy = true;
  chordAccount.setUpError = null;
  try {
    await call();
    return true;
  } catch (error) {
    chordAccount.setUpError = failedWords("setUp", error);
    return false;
  } finally {
    chordAccount.setUpBusy = false;
  }
}

/** Shows the account key once the operating system's check passed; it
    hides itself again after a minute. A check the user cancelled leaves
    it hidden. With `first`, only the key made here is shown, and only
    until it is kept. */
export async function showKey(first = false): Promise<boolean> {
  chordAccount.keyError = null;
  try {
    const key = await withPassword(
      "show",
      first,
      (password) => (first ? core().accountKeyFirstShow(password) : core().accountKeyShow(password)),
      null,
    );
    if (key === null) return false;
    chordAccount.shownKey = key;
    if (keyTimer !== null) clearTimeout(keyTimer);
    keyTimer = setTimeout(hideKey, KEY_HIDES_MS);
    return true;
  } catch (error) {
    chordAccount.keyError = failedWords("showKey", error);
    return false;
  }
}

/** Hides the account key, and takes it off the clipboard if it was
    copied and is still there. */
export function hideKey() {
  if (chordAccount.keyAsk !== null) cancelKeyAsk();
  if (keyTimer !== null) clearTimeout(keyTimer);
  keyTimer = null;
  chordAccount.shownKey = null;
  if (chordAccount.keyCopied) endCopy();
}

/** Takes the copied key off the clipboard if it is still there. */
function endCopy() {
  chordAccount.keyCopied = false;
  void core()
    .accountKeyCopyEnd()
    .catch(() => {});
}

/** Puts the account key on the clipboard, while it is shown. With
    `first`, a password it needs is asked in the setting-up dialog. */
export async function copyKey(first = false) {
  if (chordAccount.shownKey === null) return;
  // A key copied before stays marked, so hiding still clears it.
  const copiedBefore = chordAccount.keyCopied;
  chordAccount.keyError = null;
  try {
    const copied = await withPassword(
      "copy",
      first,
      async (password) => {
        chordAccount.keyCopied = true;
        try {
          return await core().accountKeyCopy(password);
        } catch (error) {
          if (!copiedBefore) chordAccount.keyCopied = false;
          throw error;
        }
      },
      false,
    );
    if (!copied) {
      if (!copiedBefore) chordAccount.keyCopied = false;
      return;
    }
    // Hidden while it was being copied: the clipboard is cleared now.
    if (chordAccount.shownKey === null) endCopy();
  } catch (error) {
    if (!copiedBefore) chordAccount.keyCopied = false;
    chordAccount.keyError = failedWords("copyKey", error);
  }
}

/** Saves the account key to a file the user picks. With `first`, only
    the key made here is saved, and only until it is kept. Answers
    whether it was saved. */
export async function saveKey(first = false): Promise<boolean> {
  chordAccount.keyError = null;
  try {
    return await withPassword("save", first, (password) => core().accountKeySave(first, password), false);
  } catch (error) {
    chordAccount.keyError = failedWords("saveKey", error);
    return false;
  }
}

/** "I have saved it": the key made here is kept, and hides. */
export async function keyKept() {
  const done = await setUpCall(async () => {
    adoptOverview(await core().accountKeyKept());
  });
  if (!done) {
    if (!chordAccount.setUp) chordAccount.keyError = chordAccount.setUpError;
    return;
  }
  hideKey();
  if (chordAccount.setUp) closeSetUp();
  if (chordAccount.newKey?.stage === "done") chordAccount.newKey = null;
}

/** Starts a pairing to join with, in place of any started before. */
export async function startPairing() {
  chordAccount.pairingLooked = true;
  await setUpCall(async () => {
    adoptOverview(await core().accountPairStart());
  });
}

/** The page to approve this machine is looked at with no pairing under
    way: the first look since signing in starts one by itself, since a
    pairing left unfinished counts against the tries. Answers whether one
    was started. */
export async function lookAtApprove(): Promise<boolean> {
  if (chordAccount.pairingLooked || chordAccount.setUpBusy) return false;
  await startPairing();
  return true;
}

/** Ends the pairing started here, or forgets how it ended. */
export async function cancelPairing() {
  try {
    adoptOverview(await core().accountPairCancel());
  } catch {
    // Nothing to end: the pairing runs out by itself.
  }
}

/** Cancel: the pairing started here ends and the dialog closes. Setting
    up stays open from the account card and the mark. */
export async function leaveSetUp() {
  const joining = chordAccount.overview.joining !== null;
  closeSetUp();
  if (joining) await cancelPairing();
}

/** Joins the account with the key typed. A key refused says why and
    changes nothing. */
export async function joinWithKey(key: string) {
  chordAccount.keyRefused = null;
  await setUpCall(async () => {
    // Read first: the overview told as the machine joins says no pairing.
    const joining = chordAccount.overview.joining !== null;
    const answer = await core().accountJoinKey(key);
    if (answer.result === "refused") {
      chordAccount.keyRefused = answer.why;
      return;
    }
    adoptOverview(answer.overview);
    closeSetUp();
    chordAccount.joinAfterSignIn = true;
    if (joining) await cancelPairing();
  });
}

/** "Start again": the account starts again from this machine, whose new
    key is then shown to save. */
export async function startAgain() {
  const done = await setUpCall(async () => {
    adoptOverview(await core().accountReset());
  });
  if (done) chordAccount.setUpAsk = null;
}

/** After a decline, Not now: the dialog closes. */
export async function declinedNotNow() {
  closeSetUp();
  await cancelPairing();
}

/** After a decline, Try again: signed out, the sign-in starts again and
    the dialog comes back after it; still signed in, a new pairing. */
export async function declinedTryAgain() {
  chordAccount.declined = false;
  await cancelPairing();
  if (!chordAccount.overview.signedIn) {
    closeSetUp();
    await signIn();
  }
}

/** Approves a machine asking to join with the code it shows. */
export async function approveRequest(pairing: string, code: string) {
  await requestCall(pairing, async () => {
    adoptOverview(await core().accountRequestApprove(pairing, codeDigits(code)));
  });
}

/** Not me: turns a machine asking to join away. */
export async function notMe(pairing: string) {
  await requestCall(pairing, async () => {
    adoptOverview(await core().accountRequestNotMe(pairing));
  });
}

/** Forgets an answer once read. */
export async function dismissAnswer(pairing: string) {
  await requestCall(pairing, async () => {
    adoptOverview(await core().accountAnswerDismiss(pairing));
  });
}

async function requestCall(pairing: string, call: () => Promise<void>) {
  chordAccount.requestError = null;
  chordAccount.answeringRequest = pairing;
  try {
    await call();
  } catch (error) {
    chordAccount.requestError = { pairing, text: failedWords("request", error) };
  } finally {
    chordAccount.answeringRequest = null;
  }
}

// ---- Adding a phone ----

/** Takes up what changed of the phone being added: one that no longer asks
    closes the password asked for it, and one added is in the list. */
function seePhone(before: AccountPhone | null, phone: AccountPhone | null) {
  if (phone?.status !== "request" && chordAccount.keyAsk?.action === "add" && !chordAccount.keyAsk.busy) cancelKeyAsk();
  if (phone?.status !== before?.status || phone?.pairing !== before?.pairing) chordAccount.phoneError = null;
  if (phone?.status === "added" && before?.status !== "added") void loadMachines();
}

async function phoneCall(
  busy: NonNullable<typeof chordAccount.phoneBusy>,
  at: AccountErrorAt,
  call: () => Promise<AccountOverview | null>,
) {
  if (chordAccount.phoneBusy !== null) return;
  chordAccount.phoneBusy = busy;
  chordAccount.phoneError = null;
  try {
    const overview = await call();
    if (overview !== null) adoptOverview(overview);
  } catch (error) {
    chordAccount.phoneError = failedWords(at, error);
    chordAccount.phoneErrorOf = busy;
  } finally {
    chordAccount.phoneBusy = null;
  }
}

/** Shows a code for a phone to join with. */
export async function startPhone() {
  await phoneCall("start", "phoneStart", () => core().accountPhoneStart());
}

/** Hides the code, or puts away how adding a phone ended. */
export async function hidePhone() {
  const phone = chordAccount.overview.phone ?? null;
  if (phone === null) return;
  await phoneCall("cancel", "phone", () => core().accountPhoneCancel(phone.pairing));
}

/** Adds the phone that asks, once the operating system's check passed. */
export async function addPhone() {
  const phone = chordAccount.overview.phone ?? null;
  if (phone === null) return;
  await phoneCall("add", "phoneAdd", () =>
    withPassword<AccountOverview | null>("add", false, (password) => core().accountPhoneAdd(phone.pairing, password), null),
  );
}

/** Not me: turns the phone away. */
export async function phoneNotMe() {
  const phone = chordAccount.overview.phone ?? null;
  if (phone === null) return;
  await phoneCall("notMe", "phone", () => core().accountPhoneNotMe(phone.pairing));
}

/** "Make a new key" after a phone that may hold the key: how it ended is
    put away and the list of machines the new key goes to opens. */
export async function newKeyAfterPhone() {
  await hidePhone();
  await planNewKey();
}

/** The time a code has left, `4:32`. `now` is in milliseconds. */
export function leftWords(expires: number, now: number): string {
  const left = Math.max(0, Math.ceil(expires - now / 1000));
  return `${Math.floor(left / 60)}:${String(left % 60).padStart(2, "0")}`;
}

/** The line under a phone that asks: its name, platform and when its key
    came. */
export function phoneLine(phone: AccountPhone, now: number): string {
  return [
    phone.name,
    PLATFORM_NAMES[phone.platform as AccountMachine["platform"]] ?? null,
    phone.asked === null ? null : `sent its key ${agoWords(phone.asked * 1000, now)}`,
  ]
    .filter((part) => part !== null && part !== "")
    .join(" · ");
}

export type PhoneButton = "close" | "later" | "makeNewKey" | "notMe";

export interface PhoneSaid {
  icon: "turning" | "check" | "warn" | "info";
  title: string;
  body: string;
  buttons: PhoneButton[];
}

/** How adding a phone goes after Add or ended, in words; none while the
    code or the request is shown, and for what its own row says. */
export function phoneSaid(phone: AccountPhone): PhoneSaid | null {
  const name = phone.name === null || phone.name === "" ? "The phone" : phone.name;
  const ended: PhoneButton[] = phone.suggestNewKey ? ["later", "makeNewKey"] : ["close"];
  switch (phone.status) {
    case "adding":
      return {
        icon: "turning",
        title: `Adding ${name === "The phone" ? "the phone" : name}`,
        body: "Waiting for it to finish. Keep Chord open on the phone.",
        buttons: ["notMe"],
      };
    case "added":
      return {
        icon: "check",
        title: `${name} is in your account`,
        body: "It is listed with your machines, where you can remove it.",
        buttons: ["close"],
      };
    case "gone":
      return {
        icon: "info",
        title: `${name} was not added`,
        body: "Its request ended before it was added here. Nothing was shared with it. Show a new code to try again.",
        buttons: ended,
      };
    case "unfinished":
      return {
        icon: "warn",
        title: `${name} did not finish joining`,
        body: "It was added here, so it may have your account key. If it is yours, add it again with a new code. If not, make a new key to keep it out.",
        buttons: ended,
      };
    case "notMe":
      return phone.suggestNewKey
        ? {
            icon: "warn",
            title: "The phone was turned away",
            body: "It had been added here first, so it may have your account key. Make a new key to keep it out.",
            buttons: ended,
          }
        : {
            icon: "info",
            title: "The phone was turned away",
            body: "Nothing was shared with it, and its code works no more.",
            buttons: ended,
          };
    case "failed": {
      const why = phone.error?.trim().replace(/\.$/, "") ?? "";
      return {
        icon: "warn",
        title: `${name} was not added`,
        body: [
          why === "" ? "Something went wrong." : `${capital(why)}.`,
          phone.suggestNewKey ? "It may have your account key. If it is not yours, make a new key to keep it out." : null,
        ]
          .filter((part) => part !== null)
          .join(" "),
        buttons: ended,
      };
    }
    default:
      return null;
  }
}

/** Opens the ask before making a new key after something was removed
    without a signed statement, and puts the line on that away. */
export function newKeyAfterRemoval() {
  chordAccount.removedUnsigned = [];
  askNewKey();
}

/** Opens the ask before making a new key, in its row. */
export function askNewKey() {
  chordAccount.newKey = { stage: "ask", machines: [], takeOut: [], changed: false, busy: false, error: null };
}

export function cancelNewKey() {
  chordAccount.newKey = null;
  hideKey();
}

/** Reads the machines a new key would go to, and shows the list. */
export async function planNewKey() {
  const flow = chordAccount.newKey ?? { stage: "ask", machines: [], takeOut: [], changed: false, busy: false, error: null };
  chordAccount.newKey = { ...flow, busy: true, error: null };
  try {
    const machines = await core().accountNewKeyPlan();
    chordAccount.newKey = { stage: "plan", machines, takeOut: [], changed: false, busy: false, error: null };
  } catch (error) {
    chordAccount.newKey = { ...flow, busy: false, error: failedWords("newKey", error) };
  }
}

/** Takes a machine out of the new key's list, or puts it back. */
export function takeOut(id: string, out: boolean) {
  const flow = chordAccount.newKey;
  if (flow === null) return;
  const rest = flow.takeOut.filter((taken) => taken !== id);
  chordAccount.newKey = { ...flow, takeOut: out ? [...rest, id] : rest };
}

/** Makes the new key for the machines in the list. Made, the key is
    shown once the operating system's check passed; when the machines
    changed meanwhile, the list is shown again as it now stands. */
export async function makeNewKey() {
  const flow = chordAccount.newKey;
  if (flow === null || flow.busy) return;
  chordAccount.newKey = { ...flow, busy: true, error: null };
  try {
    const answer = await core().accountNewKeyMake(flow.takeOut);
    if (answer.result === "changed") {
      const ids = new Set(answer.machines.map((machine) => machine.id));
      chordAccount.newKey = {
        stage: "plan",
        machines: answer.machines,
        takeOut: flow.takeOut.filter((id) => ids.has(id)),
        changed: true,
        busy: false,
        error: null,
      };
      return;
    }
    adoptOverview(answer.overview);
    chordAccount.newKey = { ...flow, stage: "done", busy: false, error: null };
    await showKey();
  } catch (error) {
    chordAccount.newKey = { ...flow, busy: false, error: failedWords("newKey", error) };
  }
}

/** "Make a new key" after Not me: the answer is put away and the list of
    machines the new key goes to opens on the Chord account page. */
export async function newKeyAfterNotMe(pairing: string) {
  await dismissAnswer(pairing);
  openChordAccount();
  await planNewKey();
}

/** Opens where GitHub's own sign-ins are seen and ended. */
export function openGitHubSecurity() {
  void core()
    .openUrl(GITHUB_SECURITY_URL)
    .catch(() => {});
}

/** Test seam. */
export function reset() {
  chordAccount.overview = signedOut();
  chordAccount.machines = null;
  chordAccount.removedUnsigned = [];
  chordAccount.machinesError = null;
  chordAccount.error = null;
  chordAccount.rowError = null;
  chordAccount.projectSyncError = null;
  chordAccount.projectSyncPendingKey = null;
  projectSyncGeneration = 0;
  projectSyncContext = null;
  chordAccount.joinAfterSignIn = false;
  chordAccount.keyNotKept = false;
  chordAccount.signOutAsked = false;
  chordAccount.signingOut = false;
  chordAccount.answered = [];
  chordAccount.keptAnswered = [];
  chordAccount.offered = [];
  chordAccount.answering = null;
  chordAccount.joining = false;
  chordAccount.choosing = false;
  chordAccount.joinError = null;
  chordAccount.installing = null;
  chordAccount.installError = null;
  chordAccount.setUp = false;
  chordAccount.setUpAsk = null;
  chordAccount.setUpAfterSignIn = false;
  chordAccount.declined = false;
  chordAccount.setUpBusy = false;
  chordAccount.setUpError = null;
  chordAccount.keyRefused = null;
  hideKey();
  chordAccount.pairingLooked = false;
  chordAccount.answersSeen = {};
  chordAccount.keyError = null;
  chordAccount.answeringRequest = null;
  chordAccount.requestError = null;
  chordAccount.phoneBusy = null;
  chordAccount.phoneError = null;
  chordAccount.phoneErrorOf = null;
  chordAccount.newKey = null;
}
