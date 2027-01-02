import { demo } from "./demo/demo.svelte";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { ConductQuestion, IntegratedEventBody, RelayMachine, RelayStanding } from "./core";

/**
 * What only a phone does, beside the core it shares with the desktop.
 *
 * The app's Rust answers the calls that reach the account; Android's
 * activity and the iPhone's plugin answer what the page needs of the screen,
 * the system bars' insets and their appearance, through a small bridge each
 * puts on the window as `ChordSystem`. Neither ever hands the page a key or a
 * token.
 *
 * The app's lock is Rust's: until it is open, every call that answers with
 * data is refused, and the page shows the lock's own screens.
 */

/** The account service a build talks to. A debug build talks to a
    development stage, and names none when it was built without one. */
export interface Stage {
  issuer: string | null;
  production: boolean;
}

/** Where the app's lock stands: its stores opening, its stores that did not
    open, a phone with no screen lock, locked, or open. */
export type GateState = "starting" | "unavailable" | "no-screen-lock" | "locked" | "open";

export interface GateView {
  state: GateState;
  /** The app has just started locked, or the phone was just unlocked: the
      page asks for the prompt. */
  ask: boolean;
}

/** How an unlock ended. */
export type Unlocked = "opened" | "failed" | "cancelled" | "still-locked" | "unavailable" | "not-locked";

/** The event the app's Rust sends each change of the lock in. */
export const GATE_CHANGED = "chord-gate";

/** Where the system's bars and the display's cutout cover the page, in CSS
    pixels. The page is drawn under them, edge to edge. */
export interface Insets {
  top: number;
  right: number;
  bottom: number;
  left: number;
  /** Where the keyboard covers the bottom while it is up, the navigation
      bar under it included; 0 or absent while it is down. */
  keyboard?: number;
}

export const NO_INSETS: Insets = { top: 0, right: 0, bottom: 0, left: 0 };

/** What a session waits on from the person. */
export type Waits = "question" | "permission" | "unknown";

export type Follows = "held" | "connecting" | "update" | "away";

/** One of the account's machines that hold sessions. */
export interface FollowedMachine {
  phoneApprovals?: boolean;
  phonePresentations?: boolean;
  phoneCommands?: boolean;
  phoneStart?: boolean;
  phoneMakeProjects?: boolean;
  phoneOpenFolders?: boolean;
  projectJobs?: import("./projects.svelte").Job[];
  removed?: string[];
  notifications?: boolean|null;
  device: string;
  /** Its name in the account, none when its label does not open. */
  name: string | null;
  platform: string;
  state: RelayMachine["state"];
  /** When the account last saw it, in seconds. */
  lastSeen: number;
  follows: Follows;
}

export interface WaitingApproval {
  id: number;
  who: string;
  when: "plan" | "change";
  asks: number;
  rounds: number;
  allowed: number;
}

export interface ApprovalSummary {
  id: number;
  who: string;
  when: "plan" | "change";
  standing: import("./core").GateStanding;
}

export interface TeamRunSummary {
  team: string;
  /** A null role belongs to the lead. */
  planner: string | null;
  builder: string | null;
  hasPlan: boolean;
  hasChange: boolean;
  handedOver: PhoneApprovals["handedOver"];
  approvals: ApprovalSummary[];
  lead: string;
  agent: string | null;
  step: import("$lib/runSteps").Step | null;
  words: string | null;
  when: "plan" | "change";
  passed: number;
  of: number;
  round: number | null;
  waiting: WaitingApproval[];
  /** Read the open sheet again when this changes. Times are Unix seconds. */
  revision: string;
  at: number;
}

export interface PhoneApproval extends WaitingApproval {
  standing: import("./core").GateStanding;
  atLimit: boolean;
  allowedAt: number | null;
  verdict: { token: string; approved: boolean; at: number; findings: string; followUps: string } | null;
  folders: { name: string | null; standing: import("./core").GateStanding; asks: number; allowed: number; atLimit: boolean }[];
  kept: { reason: string; at: number } | null;
  waiver: { reason: string; at: number; by: { user: true; phone: boolean } | null } | null;
  /** Opaque. Return this with the id of this approval only. */
  seen: string;
}

export interface PhoneApprovals {
  lead: string;
  team: string;
  planner: string | null;
  builder: string | null;
  members: { token: string; agent: string }[];
  reasonMost: number;
  plan: { version: number; text: string; at: number } | null;
  gates: PhoneApproval[];
  handedOver: { line: string; at: number } | null;
}

export type PhoneApprovalsAllowRound = { gate: number; seen: string };
export type PhoneApprovalsWaive = PhoneApprovalsAllowRound & { reason: string };
export type PhoneApprovalsAllowed = { allowed: true; told: boolean; message: string; text: string; lead: string };
export type PhoneApprovalsWaived = { waived: true };

/** One session of the list. */
export interface ListedSession {
  teamRun?: TeamRunSummary;
  conduct?: (ConductQuestion & { mark: string })[];
  /** The token of the session that started this one, when known. */
  starter?: string | null;
  token: string;
  /** The device of the machine it lives on. */
  machine: string;
  /** What it is grouped under: its folder there, or its project's record. */
  project: string;
  projectName: string;
  title: string | null;
  harness: string | null;
  /** In milliseconds, by its machine's clock. */
  started: number | null;
  lastTurn: number | null;
  /** A turn runs; null where that is not known. */
  running: boolean | null;
  /** A run is up for it. */
  live: boolean;
  run?: string | null;
  instance?: string | null;
  unread: boolean;
  /** The user moved it into Earlier on its machine. */
  earlier?: boolean;
  /** Whether its project stands under Inactive on its machine; null or
      absent where that does not say. */
  inactive?: boolean | null;
  terminal: boolean;
  waits: Waits | null;
  /** What it waits for, in one line; null where its machine does not say. */
  waitsFor: string | null;
  held: boolean;
}

/** The sessions list as the app's Rust makes it. */
export interface SessionsList {
  /** The phone follows an account. The relay's own standing may say it is
      signed out a while, as while its token is renewed. */
  inAccount: boolean;
  relay: RelayStanding;
  machines: FollowedMachine[];
  sessions: ListedSession[];
}

export function connected(list: SessionsList, machine: string) {
  return list.relay.state === "connected" && list.machines.some(row => row.device === machine && row.follows === "held");
}

/** The event the list comes in each time it changes. */
export const SESSIONS_CHANGED = "chord-sessions";

/** One of the followed session's events, with its run's id and, from a
    core that numbers them, its place among the session's events. */
export type FollowedEvent = IntegratedEventBody & { id: string; seq?: number };

export type FollowAnswer = number | { n: number; presentationEvents: boolean };

/** What the app tells of the conversation the page follows, numbered from
    one follow to the next: one of its events, or that it is to be read
    again, because what came while the connection was down was missed, or
    because the session went on another run or ended. */
export interface ConversationItem {
  n: number;
  /** The session it is of, and the machine that is on. */
  machine: string;
  token: string;
  event?: FollowedEvent;
  presentation?: import("./presentations").Presentation;
  again?: "missed" | "run" | "journal";
}

/** The event the conversation's items come in. */
export const CONVERSATION_CHANGED = "chord-conversation";

/** Only a mark with exactly this command in this main-agent block can open
    a sheet. Display command and folder verbatim. Refresh after a run. */
export interface PhoneCommandOffer {
  offer: string;
  block: string;
  index: number;
  command: string;
}

export interface PhoneCommandOffers {
  conversation: string;
  run: string | null;
  folder: string;
  offers: PhoneCommandOffer[];
}

/** Save a fresh UUID before sending. Only query that id after a lost reply. */
export type PhoneCommandRun = {
  id: string;
  offer: string;
  folder: string;
};

export interface PhoneCommandState {
  state: "queued" | "running" | "ended" | "notRun" | "unknown";
  /** For notRun, null means the request never arrived. */
  reason: "offer" | "session" | "folder" | "restart" | "spent" | "expired"
    | "withdrawn" | "cancelled" | "removed" | "account" | null;
}

/** Project and start calls address the machine with an empty token.
    What the page may ask of a session, with what is the page's own to
    give; the app fills in the run and where its history is kept. The
    session it follows takes every method, one it followed before only a
    message, the start it needs and reads that check its delivery. Any
    other is refused. */
export type ConversationMethod =
  | "phone_approvals"
  | "phone_approvals_allow_round"
  | "phone_approvals_waive"
  | "phone_project"
  | "phone_projects"
  | "phone_start"
  | "phone_command_offers"
  | "phone_command_run"
  | "phone_command_state"
  | "integrated_stop_command"
  | "integrated_snapshot"
  | "integrated_history"
  | "phone_presentation_follow"
  | "phone_presentations"
  | "phone_presented_file"
  | "history_images"
  | "integrated_send"
  | "integrated_send_now"
  | "integrated_withdraw"
  | "integrated_taken"
  | "integrated_compact"
  | "integrated_configure"
  | "integrated_answer"
  | "integrated_reply"
  | "integrated_interrupt"
  | "conversation_shown"
  | "sessions_held_read"
  | "sessions_held_resume";

/** What the app answers a call with while it is locked. */
export const LOCKED = "Chord is locked.";

/** What it answers when the session runs no process. */
export const NOT_RUNNING = "The session is not running.";

/** What it answers when the session is neither listed nor was opened. */
export const NOT_OPEN = "That conversation is not open.";

/** What it answers when its session's machine is not open. */
export const AWAY = "The machine is not reachable.";

/** What it answers an answer or a stop that names a run the session
    left. */
export const ANOTHER_RUN = "The session has started again since.";

/** Whether what was asked may have been done although the call failed: it
    was sent, and its answer never came. */
export function unsure(error: unknown): boolean {
  return error !== null && typeof error === "object" && (error as { unsure?: unknown }).unsure === true;
}

/** Whether the call was answered with a refusal, so that nothing was done. */
export function refused(error: unknown): boolean {
  if (error !== null && typeof error === "object" && "refused" in error && error.refused === true) return true;
  return words(error) === NOT_RUNNING;
}

/** Whether a call failed because the machine is out of reach, so that
    nothing was sent. */
export function outOfReach(error: unknown): boolean {
  if (error !== null && typeof error === "object" && "refused" in error && error.refused === true) return false;
  const why = words(error);
  return why === AWAY || why.startsWith("not connected") || why.startsWith("The command answered after Chord locked.");
}

/** What it answers when the session has said nothing yet, and so has no
    history. */
export const NO_CONVERSATION = "The session has no conversation to read.";

/** An effect finished, but its private answer was suppressed by a lock. */
export function completed(error: unknown): boolean {
  return error !== null && typeof error === "object" && "completed" in error && error.completed === true;
}

/** The words of an error the app answered with. */
export function words(error: unknown): string {
  if (typeof error === "string") return error;
  if (error !== null && typeof error === "object" && "message" in error) {
    const message = (error as { message: unknown }).message;
    if (typeof message === "string") return message;
  }
  return "Something went wrong. Try again.";
}
/** Why a pairing ended, or why the phone left its account. */
export type PairingEnded =
  | "key-changed"
  | "cancel-offline"
  | "reset-required"
  | "account-restarted"
  | "signed-out"
  | "sign-out-offline"
  | "removed"
  | "cancelled"
  | "expired"
  | "refused"
  | "device-limit"
  | "too-old"
  | "broken"
  | "unfinished"
  | "failed";

/** Why the phone is stuck: part of what it kept of its account could not
    be deleted, what it keeps could not be read just now, its record is
    damaged, or a later Chord wrote it. */
export type PairingTrouble = "unwiped" | "unreadable" | "damaged" | "newer";

/** Where the pairing with a desktop stands. No code, key or token is in
    it: only what the page draws. `number` counts the changes, so a view
    that arrives after a newer one is known as older. */
export type PairingView = PairingState & { number?: number; account?: number | null };

type PairingState =
  | { state: "starting" }
  /** This build talks to no account service. */
  | { state: "no-service" }
  /** In no account; `ended` says why the last pairing ended. */
  | { state: "unpaired"; ended: PairingEnded | null; paused?: boolean }
  /** Joined: the six digits and the desktop's name once the desktop has
      replied, the name the phone joined with, and whether the account
      could not be reached at the last try. */
  | { state: "joined"; digits: string | null; desktop: string | null; phone: string; trouble: boolean }
  /** A typed pairing waits for the person to check the computer. */
  | { state: "confirm" }
  /** Added on the desktop; the account is being told. */
  | { state: "finishing"; trouble: boolean }
  /** Cancelled while the desktop's answer may be kept: the phone signs
      out of the account and wipes what it kept. */
  | { state: "cancelling" }
  | { state: "paired"; login: string | null }
  /** What the phone keeps could not be read or wiped; it waits for the
      person to try again. */
  | { state: "stuck"; trouble: PairingTrouble };

/** The event each change of the pairing comes in. */
export const PAIRING_CHANGED = "chord-pairing";

/** How a scan ended. What the camera read never reaches the page. */
export type ScanEnd =
  | { ended: "joined"; view: PairingView }
  | { ended: "cancelled" }
  /** The camera was not allowed. */
  | { ended: "refused" }
  | { ended: "no-camera" }
  /** The phone has no Google services, which the scanner needs. */
  | { ended: "no-services" };

/** The one-time hints as the account has them. */
export interface AccountHints {
  /** The switch, null where nobody chose. */
  on: boolean | null;
  /** The hints that were shown, or whose feature was used, on any device. */
  shown: string[];
}
export interface HintsChange {
  on?: boolean;
  shown?: string;
}

export interface AccountAppearance {
  look: Record<string, unknown> | null;
  themes: { name: string; fields: Record<string, unknown> }[];
}

export interface AccountSettings {
  notifications?: import("./notifications.svelte").Preferences|null;
  name: string | null;
  login: string | null;
  picture: string | null;
  devices: { id: string; name: string | null; current: boolean; added: number; lastSeen: number; addedBy: string | null; platform: string }[];
}

/** How a message stands in the account's mailbox, or why the account did
    not say: an image of the message can't be read on the phone, so no agent
    gets it, the computer was removed, before the account had the message or
    maybe after, the message cannot be left there, the account was not reached, or
    it cannot take it now. */
export type MailState = "waiting" | "taken" | "taken-back" | "refused" | "expired" | "computer-gone" | "computer-gone-unsure" | "unreadable" | "unfit" | "offline" | "busy";
export interface MailStand {
  state: MailState;
  /** When the account drops one that waits, in milliseconds by the phone's
      clock. */
  expires?: number;
  sessionGone: boolean;
  /** The computer refused it since its session moved, to the machine `to`
      where it said which. */
  moved?: { to: string | null };
  /** The computer refused it since it could not read it. */
  unreadable?: boolean;
  /** It was an answer, and the request it was for was over. */
  requestOver?: boolean;
}

/** Whether a message may be sent on to a computer: the account holds
    messages for it, holds none for it, does not have it, or can't tell
    now. */
export type MailOnward = "collects" | "collects-none" | "gone" | "later";

/** An answer for a request as it was put: `asked` is the request's mark. */
export type MailAnswer = { request: string; run: string; instance: string; asked: string } &
  ({ choice: import("./core").PermissionChoice; message?: string } | { answers: string[][] | null });

/** What the page asks of the mailbox. Sealing answers what the computer
    knows the message by, or null where it cannot be left; `was` is the
    refused message the words were in before, and `answer` what an answer says,
    which has no text. A deposit and a take-back
    answer a state, also while the app is locked. `said` answers the state
    the account last gave of each message as it was left there or taken back,
    also while the app was closed, and asks the account nothing. `sent`
    answers how many images of a message the account has while it is being
    left there, as `{ sent, of }`, and else null. `sealed`
    answers which of the messages the phone's disk has any trace of, or null
    where it can't be read. `seen` says that the user reads in its
    conversation that a message was not sent. */
export type MailAsk =
  | { ask: "leaves"; machine: string; images?: boolean }
  | { ask: "seal"; machine: string; token: string; message: string; text: string; written: number; at: string; after: string | null; was?: string; answer?: MailAnswer; images?: readonly import("./core").IntegratedImage[] }
  | { ask: "onward"; machine: string; images: boolean; missing: boolean; hops: number }
  | { ask: "deposit" | "takeBack" | "sent"; message: string }
  | { ask: "stands" | "said" | "sealed" | "forget" | "seen"; messages: string[] }
  | { ask: "orphans"; messages: string[]; gone: string[] };

/** A message sealed on this phone that the saved words do not hold. */
export interface MailOrphan { machine: string; token: string; message: string; text: string; from: string; written: number; was?: string | null; answer?: MailAnswer | null; images?: import("./core").IntegratedImage[]; missingImages?: boolean }

export interface DrawTiming {
  drawn: number;
  cache?: number;
  follow?: number;
  snapshot?: number;
  history?: number;
}

export interface Phone {
  historyState?(read: import("./historyParts").HistoryRead, start: import("./historyParts").StartState): Promise<void>;
  conversationDrawn?(timing: DrawTiming): Promise<void>;
  /** Absent where messages are only sent directly. */
  mail?(ask: MailAsk): Promise<unknown>;
  notifications?(save?:import("./notifications.svelte").Choices):Promise<import("./notifications.svelte").Preferences|null>;
  destination?(event:string):Promise<import("./notifications.svelte").Resolution>;
  presentedCache?(machine: string, token: string, id: string, preview: boolean, copy?: import("./presentations").Copy): Promise<import("./presentations").Copy | null>;
  pictureCache?(machine: string, token: string, id: string, full: boolean, image?: import("./core").IntegratedImage): Promise<import("./core").IntegratedImage | null>;
  historyCache?(machine: string, token: string, history?: import("./historyParts").ReadHistory): Promise<import("./historyParts").ReadHistory | null>;
  /** Sealed outgoing words, scoped to the current account. */
  outgoing?(words?: string): Promise<string | null>;
  forAccount?(): Phone;
  signOut(): Promise<void>;
  settings(): Promise<AccountSettings>;
  /** What `settings` last answered for this account, read on the phone. */
  keptSettings?(): Promise<AccountSettings | null>;
  appearance(): Promise<AccountAppearance>;
  /** The account's one-time hints, once `change` is kept. Null until the
      account's record of them has been read. */
  hints?(change?: HintsChange): Promise<AccountHints | null>;
  onAppearance(heard: () => void): Promise<() => void>;
  rename(name: string): Promise<void>;
  gate(): Promise<GateView>;
  /** Calls `heard` with each change of the lock, until the function it
      resolves to is called. It resolves once it is listening. */
  onForeground?(heard: () => void): Promise<() => void>;
  onGate(heard: (view: GateView) => void): Promise<() => void>;
  /** Shows the prompt for a fingerprint, face or the phone's code, and
      opens the app when it is passed. */
  unlock(): Promise<Unlocked>;
  /** Opens the system's settings where a screen lock is set. */
  openLockSettings(): Promise<void>;
  stage(): Promise<Stage>;
  /** The sessions list as it stands. */
  sessions(): Promise<SessionsList>;
  /** Calls `heard` with the list each time it changes, until the returned
      function is called. */
  onSessions(heard: (list: SessionsList) => void): Promise<() => void>;
  /** Tries every machine of the account again now. */
  tryNow(): Promise<void>;
  /** Follows the conversation of `token` on `machine`, and no other.
      Returns the last item number and whether journal events are active.
      Older bridges return just the number. */
  conversationFollow(machine: string, token: string): Promise<FollowAnswer>;
  /** Follows the conversation of `token` on `machine` no more; another
      followed since stays. */
  conversationUnfollow(machine: string, token: string): Promise<void>;
  /** The items after `n`, or null where they are no longer kept and the
      conversation is to be read again. */
  conversationSince(n: number): Promise<ConversationItem[] | null>;
  /** Calls `heard` with each item while the app is open, until the
      function it resolves to is called. */
  onConversation(heard: (item: ConversationItem) => void): Promise<() => void>;
  /** Asks `machine` `method` of its session `token`. */
  sessionAction(machine: string, token: string, method: "integrated_interrupt" | "sessions_held_read" | "sessions_held_unread", params: Record<string, unknown>): Promise<unknown>;
  conversationCall<T = unknown>(
    machine: string,
    token: string,
    method: ConversationMethod,
    params?: Record<string, unknown>,
  ): Promise<T>;
  /** Where the pairing stands. */
  pairing(): Promise<PairingView>;
  /** Calls `heard` with each change of the pairing, until the returned
      function is called. */
  onPairing(heard: (view: PairingView) => void): Promise<() => void>;
  /** Looks up and joins a typed code. A code that does not go through
      rejects with the words saying why. */
  pairCode(code: string): Promise<PairingView>;
  /** Opens the camera behind the page, and looks up and joins the code it
      reads. */
  pairScan(): Promise<ScanEnd>;
  /** Puts the camera away; the scan then ends as cancelled. */
  pairScanCancel(): Promise<void>;
  /** Answers the pending question about a typed pairing. */
  pairConfirm(number: number, added: boolean): Promise<PairingView>;
  /** Ends the pairing under way. */
  pairCancel(): Promise<PairingView>;
  /** Tries again what the phone is stuck on. */
  pairRetry(): Promise<PairingView>;
  /** Deletes a damaged record and everything the phone keeps with it. */
  pairReset(): Promise<PairingView>;
  /** The insets as the system reports them now. */
  insets(): Insets;
  /** Calls `heard` each time the insets change, until the returned
      function is called. */
  onInsets(heard: (insets: Insets) => void): () => void;
  /** Draws the bars' icons light over a dark page, or dark over a light
      one. */
  systemBars(dark: boolean): void;
}

/** The bridge the app puts on the window: Android's activity, or on an
    iPhone a script of the app's own, which says so and has nothing of the
    notifications. */
interface ChordSystem {
  pageScripts?: boolean;
  proxyReady?: boolean;
  system?: "iphone";
  noticeState?():string;
  retryNotices?(): void;
  allowNotices?():void;
  directView?(view: string): void;
  directDenied?(): boolean;
  allowDirect?(): void;
  noticeSettings?(channel:string):void;
  pendingNotice?():string|null;
  consumedNotice?(id:string):void;
  insets(): string;
  bars(dark: boolean): void;
}

/** The event the bridge sends when the insets change. */
export const INSETS_CHANGED = "chord-insets";

export function readInsets(raw: unknown): Insets {
  if (typeof raw !== "string") return NO_INSETS;
  try {
    const parsed = JSON.parse(raw) as Partial<Record<keyof Insets, unknown>>;
    const side = (value: unknown) => (typeof value === "number" && Number.isFinite(value) && value > 0 ? value : 0);
    return {
      top: side(parsed.top),
      right: side(parsed.right),
      bottom: side(parsed.bottom),
      left: side(parsed.left),
      keyboard: side(parsed.keyboard),
    };
  } catch {
    return NO_INSETS;
  }
}

function bridge(): ChordSystem | undefined {
  return window.ChordSystem;
}

/** What the page needs of the screen, by the bridge. */
type PhoneScreen = Pick<Phone, "insets" | "onInsets" | "systemBars">;
const bridgeScreen: PhoneScreen = {
  insets: () => readInsets(bridge()?.insets()),
  onInsets(heard) {
    const listener = () => heard(bridgeScreen.insets());
    window.addEventListener(INSETS_CHANGED, listener);
    return () => window.removeEventListener(INSETS_CHANGED, listener);
  },
  systemBars(dark) {
    bridge()?.bars(dark);
  },
};

/** The Rust account generation last accepted by the pairing store. */
let accountGeneration: number | null = null;
export function setAccountGeneration(generation: number | null) { accountGeneration = generation; }

/** Captures the account of pending work, including work delayed by a lock. */
export function accountPhone(phone: Phone): Phone { return phone.forAccount?.() ?? phone; }

function scopedPhone(account: number | null): Phone {
  const ask = <T>(command: string, args: Record<string, unknown>) => {
    if (account === null || account !== accountGeneration)
      return Promise.reject({ message: "The account changed. Open the conversation again." });
    return invoke<T>(command, { ...args, account });
  };
  return {
    ...tauriPhone,
    historyState: (read, start) => ask<void>("history_state", { read, start }),
    conversationDrawn: (timing) => ask<void>("conversation_drawn", { timing }),
    presentedCache: (machine, token, id, preview, image) => ask("history_cache", { machine, token, history: null, picture: { id, full: true, presented: true, preview, image } }),
    pictureCache: (machine, token, id, full, image) => ask("history_cache", { machine, token, history: null, picture: { id, full, image } }),
    historyCache: (machine, token, history) => ask("history_cache", { machine, token, history: history ?? null }),
    outgoing: (words) => ask<string | null>("outgoing", { words: words ?? null }),
    mail: (about) => ask("mail", { ask: about }),
    forAccount: () => scopedPhone(account),
    onAppearance: (heard) => listen<number>("chord-appearance", (event) => {
      if (event.payload === account && account === accountGeneration) heard();
    }),
    appearance: () => ask<AccountAppearance>("account_appearance", {}),
    hints: (change) => ask<AccountHints | null>("account_hints", { change: change ?? null }),
    notifications: (save) => ask("phone_notifications",{save:save??null,event:null}),
    destination: (event) => ask("phone_notifications",{event,save:null}),
    settings: () => ask<AccountSettings>("account_settings", {}),
    keptSettings: () => ask<AccountSettings | null>("account_settings_kept", {}),
    rename: (name) => ask<void>("account_rename", { name }),
    signOut: () => ask<void>("account_sign_out", {}),
    conversationFollow: (machine, token) => ask<FollowAnswer>("conversation_follow", { machine, token }),
    conversationUnfollow: (machine, token) => ask<void>("conversation_unfollow", { machine, token }),
    conversationSince: (n) => ask<ConversationItem[] | null>("conversation_since", { n }),
    sessionAction: (machine, token, method, params) => ask("session_action", { machine, token, method, params }),
    conversationCall: (machine, token, method, params = {}) => ask("conversation_call", { machine, token, method, params }),
  };
}

const tauriPhone: Phone = {
  historyCache: (machine, token, history) => scopedPhone(accountGeneration).historyCache!(machine, token, history),
  outgoing: (words) => scopedPhone(accountGeneration).outgoing!(words),
  mail: (about) => scopedPhone(accountGeneration).mail!(about),
  forAccount: () => scopedPhone(accountGeneration),
  onAppearance: (heard) => scopedPhone(accountGeneration).onAppearance(heard),
  appearance: () => scopedPhone(accountGeneration).appearance(),
  hints: (change) => scopedPhone(accountGeneration).hints!(change),
  settings: () => scopedPhone(accountGeneration).settings(),
  keptSettings: () => scopedPhone(accountGeneration).keptSettings!(),
  rename: (name) => scopedPhone(accountGeneration).rename(name),
  signOut: () => scopedPhone(accountGeneration).signOut(),
  gate: () => invoke<GateView>("gate"),
  onForeground: (heard) => listen("chord-foreground", heard),
  onGate: (heard) => listen<GateView>(GATE_CHANGED, (event) => heard(event.payload)),
  unlock: () => invoke<Unlocked>("unlock"),
  openLockSettings: () => invoke<void>("open_lock_settings"),
  stage: () => invoke<Stage>("stage"),
  sessions: () => invoke<SessionsList>("sessions"),
  onSessions: (heard) => listen<SessionsList>(SESSIONS_CHANGED, (event) => heard(event.payload)),
  tryNow: () => invoke("sessions_try_now"),
  conversationFollow: (machine, token) => invoke<FollowAnswer>("conversation_follow", { machine, token }),
  conversationUnfollow: (machine, token) => invoke("conversation_unfollow", { machine, token }),
  conversationSince: (n) => invoke<ConversationItem[] | null>("conversation_since", { n }),
  onConversation: (heard) => listen<ConversationItem>(CONVERSATION_CHANGED, (event) => heard(event.payload)),
  sessionAction: (machine, token, method, params) => invoke("session_action", { machine, token, method, params }),
  conversationCall: (machine, token, method, params = {}) => invoke("conversation_call", { machine, token, method, params }),
  pairing: () => invoke<PairingView>("pairing"),
  onPairing: (heard) => listen<PairingView>(PAIRING_CHANGED, (event) => heard(event.payload)),
  pairCode: (code) => invoke<PairingView>("pair_code", { code }),
  pairScan: () => invoke<ScanEnd>("pair_scan"),
  pairScanCancel: () => invoke<void>("pair_scan_cancel"),
  pairConfirm: (number, added) => invoke<PairingView>("pair_confirm", { number, added }),
  pairCancel: () => invoke<PairingView>("pair_cancel"),
  pairRetry: () => invoke<PairingView>("pair_retry"),
  pairReset: () => invoke<PairingView>("pair_reset"),
  ...bridgeScreen,
};

/** A page outside the app: open, with no bars and no account service. */
const detachedPhone: Phone = {
  onAppearance: async () => () => {},
  async appearance() { return { look: null, themes: [] }; },
  async settings() { throw new Error("No account."); },
  async rename() {},
  async signOut() {},
  async gate() {
    return { state: "open", ask: false };
  },
  onGate: async () => () => {},
  async unlock() {
    return "not-locked";
  },
  async openLockSettings() {},
  async stage() {
    return { issuer: null, production: false };
  },
  async sessions() {
    return { inAccount: false, relay: { state: "signed_out" }, machines: [], sessions: [] };
  },
  onSessions: async () => () => {},
  async tryNow() {},
  async conversationFollow() {
    return 0;
  },
  async conversationUnfollow() {},
  async conversationSince() {
    return [];
  },
  onConversation: async () => () => {},
  async sessionAction() { throw { message: AWAY }; },
  async conversationCall() {
    throw { message: "The machine is not reachable." };
  },
  async pairing() {
    return { state: "no-service" };
  },
  onPairing: async () => () => {},
  async pairCode() {
    throw { message: "This build of Chord talks to no account." };
  },
  async pairScan() {
    return { ended: "no-camera" };
  },
  async pairScanCancel() {},
  async pairConfirm() { return { state: "no-service" }; },
  async pairCancel() {
    return { state: "no-service" };
  },
  async pairRetry() {
    return { state: "no-service" };
  },
  async pairReset() {
    return { state: "no-service" };
  },
  insets: () => NO_INSETS,
  onInsets: () => () => {},
  systemBars() {},
};

declare global {
  interface Window {
    __CHORD_PAGE_READY__?: boolean;
    ChordSystem?: ChordSystem;
    /** Set by the browser tests before the app loads. One that leaves the
        screen out has it from the bridge, as the app does. */
    __CHORD_PHONE__?: Omit<Phone, keyof PhoneScreen> & Partial<PhoneScreen>;
  }
}

export function phone(): Phone {
  return demo() ?? devicePhone();
}

/** The lock and the system bars belong to the device even during a demo. */
export function devicePhone(): Phone {
  if (typeof window === "undefined") return detachedPhone;
  const fake = window.__CHORD_PHONE__;
  if (fake) return "insets" in fake ? (fake as Phone) : Object.assign(fake, bridgeScreen);
  if (window.__TAURI_INTERNALS__) return tauriPhone;
  return detachedPhone;
}
