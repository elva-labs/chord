import { vi } from "vitest";
import { NO_INSETS, type GateView, type Insets, type Phone, type SessionsList, type Stage, type Unlocked } from "../../src/phone";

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
    move(next: Insets) {
      insets = next;
      for (const listener of heard) listener(next);
    },
  };
}
