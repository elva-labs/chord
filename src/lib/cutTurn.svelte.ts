/**
 * A turn an update of Chord cut short, and its going on by itself.
 *
 * A harness's process ends with the Chord that runs it, so a restart for an
 * update ends every turn under way there. Once the session is back on its
 * conversation it is sent one message of Chord's asking it to go on, as any
 * message is sent: in the mode the conversation last ran in, and past the
 * same gates. A conversation is sent it once its run is up, and a session
 * in a terminal is started with it as its prompt.
 *
 * Only a turn the agent was at work on goes on. One that waited on the user
 * comes back with what it asked, and one the user was stopping stays
 * stopped. Where the user, or a goal, has the agent at work again by the
 * time its run is up, nothing is sent. What started the session again says
 * which turns were cut by an update; see the reopen and reconnect stores.
 */

import { tick, untrack } from "svelte";
import { SvelteSet } from "svelte/reactivity";
import { linkOf, sendAsWorkbench, userWaiting } from "$lib/integrated.svelte";
import { heldHere } from "$lib/movedAway.svelte";
import { byKey, isLive, leftToStart, startedWith, statusMessage, wake, type Session } from "$lib/sessions.svelte";

/** What the agent is sent to go on. One line, as a terminal takes it. */
export const GO_ON =
  "Chord restarted for an update and cut your turn short; the user did not stop it. Go on with it from where it stopped. A command or an edit that was under way may be half done, so look before you repeat it.";

/** How the going on went: the agent took the turn up again, or why it did
    not, as a sentence. */
export type Going = { on: true } | { on: false; why: string };

/** The rows whose turn is to go on and has not been handed to the agent. */
const due = new SvelteSet<string>();

/** What stops watching each row that goes on, by its key. */
const watching = new Map<string, () => void>();

/** Whether a row's turn would go on by itself if an update cut it now: the
    agent is at work on it, asks nothing, and is not being stopped by the
    user. A turn still to go on after the last update is one too. */
export function turnGoesOn(session: Session): boolean {
  if (session.id === null || !isLive(session)) return false;
  if (due.has(session.key)) return true;
  if (!session.working || session.needs !== null) return false;
  if (session.kind !== "integrated") return true;
  const conversation = linkOf(session.key)?.conversation;
  if (conversation === undefined || conversation.interrupting || conversation.open.length > 0) return false;
  // A compaction the user asked for between turns is no turn.
  return conversation.current !== null || !conversation.compacting;
}

/** Whether the row's agent came to the end of its last turn itself. */
export function turnDone(session: Session): boolean {
  if (session.working) return false;
  if (session.kind !== "integrated") return session.turnEnd === "done";
  const turns = Object.values(linkOf(session.key)?.conversation.turns ?? {});
  return turns.at(-1)?.outcome === "done";
}

/**
 * Has a row go on with the turn an update cut, once. Call it as the row
 * starts again on its conversation. `told` hears how it went: once the
 * agent takes the turn up, or cannot, and again where the agent took it and
 * then refused it for want of a sign-in. It hears nothing where the user is
 * asked or writes first, as the turn is then theirs: a message of theirs
 * from `since` on that waits for the agent is one written first, where one
 * from before was cut with the turn.
 */
export function goOnWithTurn(key: string, told: (going: Going) => void, since = Date.now()) {
  watching.get(key)?.();
  due.add(key);
  const starting = byKey(key);
  if (starting?.kind === "terminal" && starting.status === "starting") {
    starting.prompt = GO_ON;
    starting.engaged = true;
  }
  let sent: string | null = null;
  let taken = false;
  let over = false;
  const finish = (going: Going | null) => {
    if (over) return;
    over = true;
    untrack(() => due.delete(key));
    if (watching.get(key) === finishSilently) watching.delete(key);
    // Torn down after the effect that finishes it has run.
    queueMicrotask(() => stop());
    if (going !== null) untrack(() => told(going));
  };
  const finishSilently = () => finish(null);
  watching.set(key, finishSilently);

  const look = () => {
    if (over) return;
    const session = byKey(key);
    if (session === null) return finish(null);
    if (session.status === "starting") return;
    if (session.status === "dormant")
      return finish({
        on: false,
        why: heldHere(session) === null ? "The session did not start." : "The session goes on on another machine.",
      });
    if (session.status !== "running") return finish(taken ? null : { on: false, why: statusMessage(session) });
    if (session.kind === "terminal") {
      if (startedWith(key)?.includes(GO_ON) !== true)
        return finish({ on: false, why: "The session had started before it was asked to." });
      // The turn is heard later.
      untrack(() => due.delete(key));
      if (session.working || session.needs !== null) finish({ on: true });
      return;
    }
    const conversation = linkOf(key)?.conversation;
    if (conversation === undefined) return;
    if (sent === null) {
      if (conversation.open.length > 0 || userWaiting(key, since)) return finish(null);
      if (conversation.working) return finish({ on: true });
      sent = untrack(() => sendAsWorkbench(key, GO_ON, () => {}));
      if (sent === null) return finish({ on: false, why: "The session took no message." });
    }
    const message = conversation.messages[sent];
    if (message === undefined) return;
    if (conversation.notLoggedIn) return finish({ on: false, why: "The agent is not signed in." });
    if (message.state === "failed" || message.state === "dropped")
      return finish({ on: false, why: message.error ?? "The agent did not take the message." });
    if (message.state !== "taken") return;
    if (!taken) {
      taken = true;
      untrack(() => {
        due.delete(key);
        told({ on: true });
      });
    }
    if (conversation.current === null) finish(null);
  };
  const stop = $effect.root(() => {
    $effect(look);
  });
}

/** Starts a terminal session that ended with its machine's restart again in
    its row, on the conversation it had, for its turn to go on. */
export async function goOnInTerminal(key: string, told: (going: Going) => void) {
  if (!leftToStart(key)) return;
  // The row lets go of the terminal of the run that ended first.
  await tick();
  wake(key);
  goOnWithTurn(key, told);
}

/** Test seam. */
export function resetCutTurns() {
  for (const stop of [...watching.values()]) stop();
  due.clear();
}
