import { demo, enter, leave } from "./demo/demo.svelte";
import { lock } from "./gate.svelte";
import { forgetPlace } from "./place.svelte";
import { switchList } from "./sessions.svelte";
import { clearAppearance } from "./appearance.svelte";
import { closeTalk } from "./talk.svelte";
import { clearOutboxes } from "./outbox.svelte";
import { forgetSettings } from "./settings.svelte";
import { completed, setAccountGeneration } from "./phone";
import type { PairingEnded, PairingTrouble, PairingView, Phone, ScanEnd } from "./phone";
import { platformWords } from "./platform";
import { current, home, push, replace, back, whenHome } from "./route.svelte";

/**
 * Pairing the phone with a desktop, as the page shows it. The app's Rust
 * holds the pairing and tells the page where it stands; the page picks the
 * screen from that and from the back stack: Welcome, then Scan or the typed
 * code pushed over it, Check the digits once a code is joined, Finishing
 * while the account is told, and the sessions list once paired.
 *
 * The page never sees a code it did not type: what the camera reads goes
 * to the app's Rust alone.
 */
export const pairing = $state<{
  view: PairingView;
  /** A typed code is being looked up. */
  entering: boolean;
  /** The camera is open. */
  scanning: boolean;
  /** Why the last code did not go through, shown where the person goes
      on from. */
  said: string | null;
  /** Why the typed code opened in place of the camera. */
  why: string | null;
  /** The phone tries again what it was stuck on. */
  busy: boolean;
}>({ view: { state: "starting" }, entering: false, scanning: false, said: null, why: null, busy: false });

/** The words of a refusal from the app's Rust. */
function words(error: unknown, otherwise: string): string {
  const message = (error as { message?: unknown } | null)?.message;
  return typeof message === "string" && message.length > 0 ? message : otherwise;
}

/** The states whose screen is the root: what was pushed to get there goes
    as the pairing moves into one. */
const rootStates: ReadonlySet<PairingView["state"]> = new Set(["joined", "finishing", "confirm", "paired"]);

// Every switch invalidates outstanding device and sample pairing answers.
let generation = 0;

function told(view: PairingView, source: number) {
  if (source !== generation) return;
  const held = pairing.view.number;
  if (view.number !== undefined && held !== undefined && view.number < held) return;
  if (pairing.view.state === "paired" && (view.state !== "paired" || view.account !== pairing.view.account)) {
    forgetPlace();
    home();
    closeTalk();
    clearOutboxes();
    clearAppearance();
    forgetSettings();
  }
  setAccountGeneration(view.state === "paired" ? view.account ?? null : null);
  const moved = view.state !== pairing.view.state;
  pairing.view = view;
  if (moved && rootStates.has(view.state)) home();
}

export function startDemo() {
  if (demo() || pairing.scanning || pairing.entering) return;
  const state = lock.state;
  whenHome(() => {
    if (demo() || lock.state !== state) return;
    generation++;
    enter(state === "no-screen-lock");
    switchList(true);
    told({ state: "starting" }, generation);
    told({ state: "paired", login: null }, generation);
    window.scrollTo(0, 0);
    push({ screen: "sessions" });
  });
}

export function endDemo() {
  if (!demo()) return;
  generation++;
  home();
  window.scrollTo(0, 0);
  told({ state: "starting" }, generation);
  switchList(false);
  leave();
}

/** Follows the pairing until the returned function is called. */
export function followPairing(phone: Phone): () => void {
  const source = generation;
  let stopped = false;
  let heard = false;
  let stop = () => {};
  void (async () => {
    const unlisten = await phone.onPairing((view) => {
      heard = true;
      if (!stopped) told(view, source);
    });
    if (stopped) return unlisten();
    stop = unlisten;
    try {
      const view = await phone.pairing();
      // A change heard meanwhile is newer.
      if (!stopped && !heard) told(view, source);
    } catch {
      // Refused while the app locked; it is asked again when it opens.
    }
  })();
  return () => {
    stopped = true;
    stop();
  };
}

/** Why the typed code opened in place of the camera. */
export function whyTyped(end: ScanEnd["ended"]): string | null {
  if (end === "refused") return "Chord was not allowed to use the camera, so type the code instead.";
  if (end === "no-camera") return "This phone has no camera, so type the code instead.";
  if (end === "no-services") {
    return "The camera's code reader needs Google's services, which this phone does not have, so type the code instead.";
  }
  return null;
}

/** What Welcome says of the last pairing, or of the account the phone
    left. */
export function endedWords(ended: PairingEnded | null, paused = false): string | null {
  switch (ended) {
    case "reset-required":
    case "account-restarted":
      return "This phone can't be added with what it still keeps. Reset it, then add it again.";
    case "cancel-offline":
      return "Pairing was cancelled. Remove the new entry for this phone on a computer.";
    case "key-changed": return "Your account got a new key. Add this phone again.";
    case "signed-out": return "You signed out on this phone. Add it again from a desktop to come back.";
    case "sign-out-offline": return "This phone was wiped. Chord could not tell your account. On a desktop, open Settings › Your machines and remove this phone from your devices.";
    case "removed":
      return "This phone was removed from your account, and everything it kept is gone. You can add it again from a desktop.";
    case "cancelled":
      if (paused) return "Pairing was cancelled. This phone kept its account.";
      return "The pairing was cancelled on the desktop. Nothing was kept.";
    case "expired":
      return "The pairing ran out of time. Add a phone again on your desktop for a new code.";
    case "refused":
      return "Your account did not take this phone. Try again with a new code.";
    case "device-limit":
      return "Your account has as many devices as it may. Remove one on a desktop first.";
    case "too-old":
      return "Your account needs a newer Chord on this phone.";
    case "broken":
      return "A message of the pairing did not check out, so nothing was kept. Try again with a new code.";
    case "unfinished":
      return "The pairing did not finish. Try again with a new code.";
    case "failed":
      return "This phone could not keep its pairing. Try again with a new code.";
    default:
      return null;
  }
}

/** What the stuck screen says of `trouble`. */
export function stuckWords(trouble: PairingTrouble): { title: string; body: string } {
  switch (trouble) {
    case "unwiped":
      return {
        title: "Not everything was deleted",
        body: "This phone left your account, but Chord could not delete all it kept of it. Try again; Chord also tries at its next start.",
      };
    case "unreadable":
      return {
        title: "Chord could not read this phone's keys",
        body: platformWords().keysUnread,
      };
    case "damaged":
      return {
        title: "This phone's pairing is damaged",
        body: "What Chord keeps of your account on this phone cannot be read. Try again, or reset the phone and add it again from a desktop.",
      };
    case "newer":
      return {
        title: "A newer Chord paired this phone",
        body: "What Chord keeps on this phone was written by a later version. Update Chord, then try again.",
      };
  }
}

export const removeOldPhone = "Then remove the old entry for this phone on a computer.";

/** What resetting a damaged record does, said before it is done. */
export const resetWords =
  `Resetting deletes everything this phone keeps of your account, its keys included. Your machines and their sessions are not touched. Add the phone again from a desktop afterwards. ${removeOldPhone}`;

/** Deletes a damaged record and everything the phone keeps with it. */
export async function resetPhone(phone: Phone): Promise<void> {
  if (pairing.busy) return;
  pairing.busy = true;
  pairing.said = null;
  const source = generation;
  try {
    told(await phone.pairReset(), source);
  } catch (error) {
    if (source === generation && !completed(error)) pairing.said = words(error, "That did not work. Try again.");
  } finally {
    pairing.busy = false;
  }
}

/** Tries again what the phone is stuck on. */
export async function retryPairing(phone: Phone): Promise<void> {
  if (pairing.busy) return;
  pairing.busy = true;
  pairing.said = null;
  const source = generation;
  try {
    told(await phone.pairRetry(), source);
  } catch (error) {
    if (source === generation && !completed(error)) pairing.said = words(error, "That did not work. Try again.");
  } finally {
    pairing.busy = false;
  }
}

/**
 * A code as the person types it, as the account reads it: uppercase, with
 * I and L read as 1 and O as 0, and anything outside Crockford's base 32
 * dropped, up to its eight characters.
 */
export function typedCode(text: string): string {
  let code = "";
  for (const typed of text.toUpperCase()) {
    const ch = typed === "I" || typed === "L" ? "1" : typed === "O" ? "0" : typed;
    if (/^[0-9A-HJKMNP-TV-Z]$/.test(ch)) code += ch;
    if (code.length === 8) break;
  }
  return code;
}

/** Opens the code typed in, from Welcome. */
export function typeCode() {
  pairing.said = null;
  pairing.why = null;
  push({ screen: "code" });
}

/** Opens the camera over Welcome, and goes on as the scan ends: to Check
    the digits, back to Welcome, or to the typed code with why. */
export async function scanCode(phone: Phone): Promise<void> {
  if (pairing.scanning) return;
  pairing.said = null;
  pairing.why = null;
  pairing.scanning = true;
  push({ screen: "scan" });
  const source = generation;
  let end: ScanEnd;
  try {
    end = await phone.pairScan();
  } catch (error) {
    if (source === generation && !completed(error)) pairing.said = words(error, "The code did not go through. Try again.");
    end = { ended: "cancelled" };
  } finally {
    pairing.scanning = false;
  }
  if (source !== generation) return;
  const scanning = current().screen === "scan";
  if (end.ended === "joined") {
    told(end.view, source);
    return;
  }
  const why = whyTyped(end.ended);
  if (why !== null) {
    pairing.why = why;
    if (scanning) replace({ screen: "code" });
    else push({ screen: "code" });
    return;
  }
  if (scanning) back();
}

/** Puts the camera away as the person leaves Scan. The app's Rust keeps
    putting it away until the scan ends, and each leave asks again. */
export function leaveScan(phone: Phone) {
  if (!pairing.scanning) return;
  void phone.pairScanCancel().catch(() => {});
}

/** Looks up and joins a typed code. */
export async function enterCode(phone: Phone, code: string): Promise<void> {
  if (pairing.entering) return;
  pairing.entering = true;
  pairing.said = null;
  const source = generation;
  try {
    told(await phone.pairCode(code), source);
  } catch (error) {
    if (source === generation && !completed(error)) pairing.said = words(error, "The code did not go through. Try again.");
  } finally {
    pairing.entering = false;
  }
}

export async function confirmPairing(phone: Phone, added: boolean): Promise<void> {
  const view = pairing.view;
  if (pairing.busy || view.state !== "confirm" || view.number === undefined) return;
  const source = generation;
  pairing.busy = true;
  pairing.said = null;
  try {
    told(await phone.pairConfirm(view.number, added), source);
  } catch (error) {
    if (source === generation && !completed(error)) pairing.said = words(error, "Could not save your answer. Try again.");
  } finally {
    pairing.busy = false;
  }
}

/** Ends the pairing under way. A cancel is final: an answer the desktop
    sent meanwhile is undone. */
export async function cancelPairing(phone: Phone): Promise<void> {
  const source = generation;
  try {
    told(await phone.pairCancel(), source);
  } catch (error) {
    if (source === generation && !completed(error)) pairing.said = words(error, "The cancellation could not be saved. Try again.");
  }
}

/** Test seam. */
export function resetPairing() {
  pairing.view = { state: "starting" };
  pairing.entering = false;
  pairing.scanning = false;
  pairing.said = null;
  pairing.why = null;
  pairing.busy = false;
}
