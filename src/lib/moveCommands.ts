import { isChat } from "$lib/chats.svelte";
import { startedFor } from "$lib/conductor.svelte";
import { unspoken } from "$lib/integrated.svelte";
import { ACCOUNT_SHOWN, chordAccount } from "$lib/chordAccount.svelte";
import { moving, thereOf } from "$lib/continuing.svelte";
import { canMoveHere, elsewhere } from "$lib/elsewhere.svelte";
import { machineLists } from "$lib/machineLists.svelte";
import { movedAwayOf, movingHere } from "$lib/movedAway.svelte";
import { relay } from "$lib/relay.svelte";
import { hostOf } from "$lib/remotePath";
import { activeSession, type Session } from "$lib/sessions.svelte";

/** Whether a session can be sent to another machine: one of this machine
    that nothing started, with a conversation to go on with. */
export function sendable(session: Session): boolean {
  return (
    hostOf(session.project) === null &&
    session.id !== null &&
    !unspoken(session) &&
    !isChat(session) &&
    startedFor(session.key) === null &&
    !moving(session.token) &&
    !movingHere(session.token) &&
    movedAwayOf(session.token) === null &&
    relay.machines.length > 0 &&
    ACCOUNT_SHOWN && chordAccount.overview.signedIn && chordAccount.overview.keys === "held"
  );
}

export function moveCommand() {
  const row = activeSession();
  if (elsewhere.open === null && row && sendable(row)) return { command: "moveTo" as const, row };
  const token = elsewhere.open ?? row?.token;
  const one = token && thereOf(token);
  if (!one || moving(one.token) || !canMoveHere(one)) return null;
  const machine = machineLists.machines.find(m => m.machine === one.machineId);
  if (machine?.rows.find(r => r.token === one.token)?.starter) return null;
  return { command: "moveHere" as const, token: one.token };
}
