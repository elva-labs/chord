import { vi } from "vitest";
import {
  NO_INSETS,
  type ConversationItem,
  type ConversationMethod,
  type GateView,
  type Insets,
  type Phone,
  type SessionsList,
  type Stage,
  type Unlocked,
} from "../../src/phone";

/** What the fake machine answers a call of the followed conversation
    with; a thrown value is its refusal. */
export type Answer = (params: Record<string, unknown>) => unknown;

/** A phone whose insets and lock the test moves, whose bars it reads, and
    whose unlocks it answers. */
export function fakePhone(stage: Stage | Error = { issuer: "https://chord.elva.land/", production: true }) {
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
  const itemListeners = new Set<(item: ConversationItem) => void>();
  const callAnswers: Partial<Record<ConversationMethod, Answer>> = {};
  const calls: { method: ConversationMethod; params: Record<string, unknown> }[] = [];
  const phone: Phone = {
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
      return items.length;
    }),
    conversationUnfollow: vi.fn(async () => {
      followed = null;
    }),
    conversationSince: vi.fn(async (n: number) => (n < kept ? null : items.slice(n))),
    onConversation: vi.fn(async (listener: (item: ConversationItem) => void) => {
      itemListeners.add(listener);
      return () => void itemListeners.delete(listener);
    }),
    conversationCall: vi.fn(async (method: ConversationMethod, params: Record<string, unknown> = {}) => {
      calls.push({ method, params });
      const answer = callAnswers[method];
      if (answer === undefined) return null;
      return answer(params);
    }) as Phone["conversationCall"],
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
    /** The calls made of the followed conversation, in turn. */
    calls,
    /** Sets what the machine answers `method` with from now on. */
    answerCall(method: ConversationMethod, answer: Answer) {
      callAnswers[method] = answer;
    },
    /** Tells the page the next item of the followed conversation, or
        keeps it untold where `quiet`, as while the app is locked. */
    tellItem(item: Omit<ConversationItem, "n" | "token"> & { token?: string }, quiet = false) {
      const told: ConversationItem = { token: followed?.token ?? "", ...item, n: items.length + 1 };
      items.push(told);
      if (!quiet) for (const listener of itemListeners) listener(told);
      return told;
    },
    /** Forgets the items up to the last, as the app's ring does once it
        is full. */
    forgetItems() {
      kept = items.length;
    },
    move(next: Insets) {
      insets = next;
      for (const listener of heard) listener(next);
    },
  };
}
