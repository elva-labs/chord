import type { GateState, GateView, Phone, Unlocked } from "./phone";

/**
 * The app's lock as the page shows it. The page asks for the prompt itself
 * when the lock says to, at a fresh start and when the phone is unlocked,
 * and when the person at the phone taps Unlock.
 */
export const lock = $state<{ state: GateState; unlocking: boolean; said: Unlocked | null }>({
  state: "starting",
  unlocking: false,
  said: null,
});

/** Shows the prompt, unless one is already up. */
export async function unlock(phone: Phone): Promise<void> {
  if (lock.unlocking || lock.state !== "locked") return;
  lock.unlocking = true;
  lock.said = null;
  try {
    lock.said = await phone.unlock();
  } catch {
    lock.said = "unavailable";
  } finally {
    lock.unlocking = false;
  }
}

function told(phone: Phone, view: GateView) {
  lock.state = view.state;
  if (view.state !== "locked") lock.said = null;
  if (view.ask) void unlock(phone);
}

/** Follows the lock until the returned function is called. */
export function followGate(phone: Phone): () => void {
  let stopped = false;
  let heard = false;
  let stop = () => {};
  void (async () => {
    const unlisten = await phone.onGate((view) => {
      heard = true;
      if (!stopped) told(phone, view);
    });
    if (stopped) return unlisten();
    stop = unlisten;
    try {
      const view = await phone.gate();
      // A change heard meanwhile is newer, and asked already if it was to.
      if (!stopped && !heard) told(phone, { state: view.state, ask: view.state === "locked" });
    } catch {
      if (!stopped) lock.state = "unavailable";
    }
  })();
  return () => {
    stopped = true;
    stop();
  };
}

/** The words under the Unlock button after an unlock that did not open the
    app, or null when there is nothing to say. */
export function unlockWords(said: Unlocked | null): string | null {
  if (said === "failed") return "That was not recognised. Try again.";
  if (said === "unavailable") return "The phone could not ask. Try again.";
  return null;
}
