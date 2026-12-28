import { LOCKED, words, type GateState, type GateView, type Phone, type Unlocked } from "./phone";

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

/** The lock asked for the prompt while one was still ending. */
let askedMeanwhile = false;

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
  if (!askedMeanwhile) return;
  askedMeanwhile = false;
  await unlock(phone);
}

/** How often the lock has opened, and who waits for it to move on from
    locked. */
let opens = 0;
let waiting: (() => void)[] = [];

/** Asks the app something, again each time the lock has opened for as
    long as the app refuses it because it is locked. Fails with the refusal
    once the lock can no longer simply open, as when the phone's screen
    lock was removed. */
export async function onceOpen<T>(ask: () => Promise<T>): Promise<T> {
  for (;;) {
    const at = opens;
    try {
      return await ask();
    } catch (error) {
      if (words(error) !== LOCKED) throw error;
      // The lock may have opened before the refusal came.
      if (opens !== at) continue;
      await new Promise<void>((resolve) => waiting.push(resolve));
      if (opens === at) throw error;
    }
  }
}

function told(phone: Phone, view: GateView) {
  lock.state = view.state;
  if (view.state === "open") opens += 1;
  if (view.state !== "locked") for (const go of waiting.splice(0)) go();
  if (view.state !== "locked") lock.said = null;
  if (!view.ask) return;
  if (lock.unlocking) askedMeanwhile = true;
  else void unlock(phone);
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
  if (said === "still-locked") return "The phone says it is still locked. Lock it, unlock it and try again.";
  if (said === "unavailable") return "The phone could not ask. Try again.";
  return null;
}
