/**
 * The phone's one-time hint, and the switch it shares with the computers.
 * Which hints were shown and the switch are the account's, joined on every
 * device. The phone also keeps by itself that its hint was shown and the
 * day, across a lock, a failed write and signing out, and tells the
 * account what it lacks as it is read.
 */

import { SvelteSet } from "svelte/reactivity";
import { countConversations, firstConversationsOver } from "$lib/firstConversations";
import { dayOf, mayShow, type HintId } from "$lib/hintRules";
import { keepHintDay, keepShownHere, lastHintDay, shownHere } from "$lib/hintStorage";
import { canNotify } from "./notifications.svelte";
import { accountPhone, type AccountHints, type FollowedMachine, type HintsChange, type Phone, type SessionsList } from "./phone";
import { offers } from "./platform";
import { accountCopy } from "./settings.svelte";

const HINT: HintId = "phoneNotifications";

const shown = new SvelteSet<string>();
export const hints = $state({
  /** The account's record was read, so what was shown elsewhere is known. */
  known: false,
  /** Null where nobody chose. */
  chosen: null as boolean | null,
});
let source: Phone | null = null;
/** Counts what was asked and changed, so a late answer is dropped. */
let latest = 0;
/** Whether the account was given what it lacked since the unlock. */
let given = false;

export const hintsOn = (): boolean => hints.chosen !== false;

function adopt(value: AccountHints | null) {
  hints.known = value !== null;
  hints.chosen = value?.on ?? null;
  shown.clear();
  for (const id of [...(value?.shown ?? []), ...shownHere()]) shown.add(id);
}

async function ask(change?: HintsChange) {
  const phone = source;
  const request = ++latest;
  if (!phone?.hints) return;
  const value = await phone.hints(change);
  if (phone !== source || request !== latest) return;
  adopt(value);
  if (given || value === null) return;
  given = true;
  if (!value.shown.includes(HINT) && shownHere().includes(HINT)) await ask({ shown: HINT });
}

/** Reads on unlock and after the account's records change. */
export function followHints(of: Phone): () => void {
  const phone = accountPhone(of);
  const read = () => void ask().catch(() => {});
  let stopped = false;
  let stop = () => {};
  source = phone;
  given = false;
  void phone.onAppearance(read).then((unlisten) => {
    if (stopped) return unlisten();
    stop = unlisten;
    read();
  });
  return () => {
    stopped = true;
    stop();
    source = null;
    latest++;
    adopt(null);
  };
}

export function setHintsOn(on: boolean) {
  if (!hints.known) return;
  hints.chosen = on;
  // One that was not kept shows as it stands.
  void ask({ on }).catch(() => ask().catch(() => {}));
}

/** The Notifications page was opened, or notifications are on, so the hint
    has nothing to say on any device. */
export function notificationsKnown() {
  keepShownHere([HINT]);
  if (!hints.known || shown.has(HINT)) return;
  shown.add(HINT);
  void ask({ shown: HINT }).catch(() => {});
}

/** The hint counts as shown, and this phone shows no other today. */
export function hintShown() {
  keepHintDay(dayOf(Date.now()));
  notificationsKnown();
}

/** Begins the count of the first conversations, once the list can tell
    whether there are sessions: a computer not heard may have some. */
export function countSessions(list: SessionsList | null) {
  if (!list?.inAccount) return;
  if (list.sessions.length > 0) countConversations(true);
  else if (list.relay.state === "connected" && list.machines.every((machine) => machine.follows === "held")) countConversations(false);
}

/** Whether the hint may come with a message sent to a session of `machine`. */
export function hintMayCome(machine: FollowedMachine | undefined): boolean {
  return (
    hints.known &&
    offers().notifications &&
    canNotify(accountCopy.data?.notifications, machine) &&
    mayShow(HINT, { on: hintsOn(), shown, day: lastHintDay(), firstOver: firstConversationsOver() }, Date.now())
  );
}

const seen = new Set<string>();

/** Whether the conversation of a session started here opens for the first
    time, by its first message. It opens again after a lock, and on the way
    back from another page. */
export function firstSeen(message: string): boolean {
  if (seen.has(message)) return false;
  seen.add(message);
  return true;
}
