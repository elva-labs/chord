import { vi } from "vitest";
import {
  NO_INSETS,
  type ConversationItem,
  type ConversationMethod,
  type GateView,
  type Insets,
  type Phone,
  type PairingView,
  type ScanEnd,
  type SessionsList,
  type Stage,
  type Unlocked,
} from "../../src/phone";

/** What the fake machine answers a call of a conversation
    with, by the session it is of; a thrown value is its refusal. */
export type Answer = (params: Record<string, unknown>, of: { machine: string; token: string }) => unknown;

/** A phone whose insets and lock the test moves, whose bars it reads, and
    whose unlocks it answers. */
export function fakePhone(stage: Stage | Error = { issuer: "https://chord.elva.land/", production: true }) {
  let presentationEvents = false;
  let insets: Insets = NO_INSETS;
  const heard = new Set<(insets: Insets) => void>();
  const bars: boolean[] = [];
  const gateHeard = new Set<(view: GateView) => void>();
  let view: GateView | Error = { state: "locked", ask: false };
  const answers: (Unlocked | Error)[] = [];
  const sessionListeners = new Set<(list: SessionsList) => void>();
  let sessions: SessionsList = { inAccount: false, relay: { state: "signed_out" }, machines: [], sessions: [] };
  const items: ConversationItem[] = [];
  let kept = 0;
  let followed: { machine: string; token: string } | null = null;
  const opened = new Set<string>();
  const itemListeners = new Set<(item: ConversationItem) => void>();
  const callAnswers: Partial<Record<ConversationMethod, Answer>> = {};
  const calls: { machine: string; token: string; method: ConversationMethod; params: Record<string, unknown> }[] = [];
  let pairingView: PairingView = { state: "unpaired", ended: null };
  const pairingListeners = new Set<(view: PairingView) => void>();
  /** How the next scan ends; one the test ends itself while unset. */
  let scanEnd: ScanEnd | Error | null = null;
  let endScan: ((end: ScanEnd) => void) | null = null;
  /** What the next typed code is answered with. */
  let codeAnswer: PairingView | Error = { state: "joined", digits: null, desktop: null, phone: "Pixel 9", trouble: false };
  const phone: Phone = {
    onAppearance: async () => () => {},
    async appearance() { return { look: null, themes: [] }; },
    async settings() { return { name: "Sample Person", login: "sample", picture: null, devices: [] }; },
    async rename() {},
    signOut: vi.fn(async () => {}),
    sessionAction: vi.fn(async () => null),
    gate: vi.fn(async () => {
      if (view instanceof Error) throw view;
      return view;
    }),
    onGate: vi.fn(async (listener: (view: GateView) => void) => {
      gateHeard.add(listener);
      return () => gateHeard.delete(listener);
    }),
    unlock: vi.fn(async () => {
      const answer = answers.shift() ?? "cancelled";
      if (answer instanceof Error) throw answer;
      return answer;
    }),
    openLockSettings: vi.fn(async () => {}),
    sessions: vi.fn(async () => sessions),
    onSessions: vi.fn(async (listener: (list: SessionsList) => void) => {
      sessionListeners.add(listener);
      return () => void sessionListeners.delete(listener);
    }),
    tryNow: vi.fn(async () => {}),
    conversationFollow: vi.fn(async (machine: string, token: string) => {
      followed = { machine, token };
      opened.add(JSON.stringify([machine, token]));
      return presentationEvents ? { n: items.length, presentationEvents } : items.length;
    }),
    conversationUnfollow: vi.fn(async (machine: string, token: string) => {
      if (followed?.machine === machine && followed.token === token) followed = null;
    }),
    conversationSince: vi.fn(async (n: number) => (n < kept ? null : items.slice(n))),
    onConversation: vi.fn(async (listener: (item: ConversationItem) => void) => {
      itemListeners.add(listener);
      return () => void itemListeners.delete(listener);
    }),
    conversationCall: vi.fn(
      async (machine: string, token: string, method: ConversationMethod, params: Record<string, unknown> = {}) => {
        calls.push({ machine, token, method, params });
        const listed = sessions.inAccount && sessions.sessions.some((row) => row.machine === machine && row.token === token);
        const delivery = ["integrated_send", "sessions_held_resume", "integrated_snapshot", "integrated_history", "integrated_taken"].includes(method)
          && (listed || opened.has(JSON.stringify([machine, token])));
        if (method !== "phone_command_state" && method !== "phone_project" && method !== "phone_projects" && method !== "phone_start" && !delivery && (followed?.machine !== machine || followed.token !== token))
          throw { message: "That conversation is not open." };
        const answer = callAnswers[method];
        if (answer === undefined) return method === "phone_presentation_follow" ? [] : null;
        return answer(params, { machine, token });
      },
    ) as Phone["conversationCall"],
    pairing: vi.fn(async () => pairingView),
    onPairing: vi.fn(async (listener: (view: PairingView) => void) => {
      pairingListeners.add(listener);
      return () => void pairingListeners.delete(listener);
    }),
    pairCode: vi.fn(async () => {
      if (codeAnswer instanceof Error) throw { message: codeAnswer.message };
      pairingView = codeAnswer;
      return codeAnswer;
    }),
    pairScan: vi.fn(async () => {
      if (scanEnd instanceof Error) throw { message: scanEnd.message };
      if (scanEnd !== null) return scanEnd;
      return new Promise<ScanEnd>((resolve) => (endScan = resolve));
    }),
    pairScanCancel: vi.fn(async () => {
      endScan?.({ ended: "cancelled" });
      endScan = null;
    }),
    pairConfirm: vi.fn(async (_number: number, added: boolean) => {
      pairingView = added ? { state: "paired", login: null } : { state: "unpaired", ended: null };
      return pairingView;
    }),
    pairCancel: vi.fn(async () => {
      pairingView = { state: "unpaired", ended: null };
      return pairingView;
    }),
    pairRetry: vi.fn(async () => {
      pairingView = { state: "unpaired", ended: "removed" };
      return pairingView;
    }),
    pairReset: vi.fn(async () => {
      pairingView = { state: "unpaired", ended: null };
      return pairingView;
    }),
    stage: vi.fn(async () => {
      if (stage instanceof Error) throw stage;
      return stage;
    }),
    insets: () => insets,
    onInsets(listener) {
      heard.add(listener);
      return () => heard.delete(listener);
    },
    systemBars: (dark) => void bars.push(dark),
  };
  return {
    phone,
    bars,
    listeners: () => heard.size,
    gateListeners: () => gateHeard.size,
    /** What `gate()` answers from now on. */
    setGate(next: GateView | Error) {
      view = next;
    },
    /** Tells the page the lock moved. */
    tell(next: GateView) {
      view = next;
      for (const listener of gateHeard) listener(next);
    },
    /** The next unlock's answer. */
    answer(next: Unlocked | Error) {
      answers.push(next);
    },
    sessionListeners: () => sessionListeners.size,
    /** Gives the page a new sessions list. */
    setSessions(next: SessionsList) {
      sessions = next;
      for (const listener of sessionListeners) listener(next);
    },
    /** The conversation followed, or null. */
    followed: () => followed,
    /** The calls made of conversations, in turn. */
    calls,
    /** Sets what the machine answers `method` with from now on. */
    answerCall(method: ConversationMethod, answer: Answer) {
      callAnswers[method] = answer;
    },
    /** Tells the page the next item of the followed conversation, or
        keeps it untold where `quiet`, as while the app is locked. */
    enablePresentationEvents() { presentationEvents = true; },
    tellItem(item: Omit<ConversationItem, "n" | "machine" | "token"> & { machine?: string; token?: string }, quiet = false) {
      const told: ConversationItem = { machine: followed?.machine ?? "", token: followed?.token ?? "", ...item, n: items.length + 1 };
      items.push(told);
      if (!quiet) for (const listener of itemListeners) listener(told);
      return told;
    },
    /** Forgets the items up to the last, as the app's ring does once it
        is full. */
    forgetItems() {
      kept = items.length;
    },
    pairingListeners: () => pairingListeners.size,
    /** Tells the page the pairing moved. */
    setPairing(next: PairingView) {
      pairingView = next;
      for (const listener of pairingListeners) listener(next);
    },
    /** How each scan ends from now on; null leaves it open until the test
        or a cancel ends it. */
    scanEnds(next: ScanEnd | Error | null) {
      scanEnd = next;
    },
    /** Ends the open scan. */
    endScan(end: ScanEnd) {
      endScan?.(end);
      endScan = null;
    },
    /** What the next typed code is answered with. */
    answerCode(next: PairingView | Error) {
      codeAnswer = next;
    },
    move(next: Insets) {
      insets = next;
      for (const listener of heard) listener(next);
    },
  };
}
