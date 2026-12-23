/** Whether another machine can be opened from here, by what the relay says
    of it. It knows nothing of the sessions, whose modules import it. */
import type { ElsewhereSession, RelayMachine, RelayStanding } from "$lib/core";
import { apart, atStart, lastSeenLine, relay } from "$lib/relay.svelte";

/** What the card offers of opening the session on its machine:
    - `looking`: the relay is still finding out whether it can open;
    - `open`: the machine may be opened and is there, so Open on is the
      card's first way on;
    - `off`: it may be opened but cannot be now, so Open on stays off
      beside Continue here, with why in `line`;
    - `closed`: it does not let other machines open it, so there is no
      Open on, only `line`;
    - null while nothing is known of the machine: no Open on and no line. */
export type OpenOn =
  | { kind: "looking"; name: string }
  | { kind: "open"; name: string; device: string }
  | { kind: "off"; name: string; line: string }
  | { kind: "closed"; name: string; line: string };

/** "last seen 14:02" as the tail of a sentence. */
function seenTail(seconds: number, now: number): string {
  const seen = lastSeenLine(seconds, now);
  return `, ${seen[0].toLowerCase()}${seen.slice(1)}`;
}

/** What the card offers of opening `one` on its machine, from where the
    relay stands for the account and the machines it lists. */
export function openOnFor(
  one: ElsewhereSession,
  standing: RelayStanding,
  machines: RelayMachine[],
  now: number,
): OpenOn | null {
  if (one.machineId === "") return null;
  const machine = machines.find((listed) => listed.machine === one.machineId) ?? null;
  const named = one.machine ?? machine?.name ?? null;
  const name = named === null ? "another machine" : apart(named);
  const off = (line: string): OpenOn => ({ kind: "off", name, line });
  switch (standing.state) {
    case "starting":
    case "connecting":
      return { kind: "looking", name };
    case "connected":
      break;
    case "off":
      return off(`Opening machines through your Chord account is off for now, so ${name} can't be opened from here.`);
    case "blocked":
      return off(`Opening machines through your Chord account is paused, so ${name} can't be opened from here.`);
    case "upgrade":
      return off(`This Chord is too old to open machines through your account. Update it to open ${name}.`);
    default:
      return null;
  }
  // A device can still be waiting to identify its machine.
  const looking = (row: RelayMachine) => row.looking || row.state === "looking";
  if (machine ? looking(machine) : machines.some((row) => row.machine === null && looking(row)))
    return { kind: "looking", name };
  if (machine === null) return null;
  switch (machine.state) {
    case "online":
      return machine.choosable ? { kind: "open", name, device: machine.device } : null;
    case "closed":
      return {
        kind: "closed",
        name,
        line: `${atStart(name)} doesn't let other machines open it. To open it from here, turn it on there: Settings › Remote machines › Let your other machines open this one.`,
      };
    case "asleep":
      return off(`${atStart(name)} is asleep${seenTail(machine.lastSeen, now)}. Open on ${name} comes back when it wakes.`);
    case "offline":
      return off(
        `${atStart(name)} is offline${seenTail(machine.lastSeen, now)}. Once it is on and Chord runs there, Open on ${name} comes back.`,
      );
    case "update":
      return off(`${atStart(name)} needs Chord updated before it can be opened from here.`);
    case "app_update":
      return off(`This Chord is too old to open ${name}. Update it to open ${name}.`);
  }
  return null;
}

/** What the card offers of opening `one` on its machine now. */
export function openOnOf(one: ElsewhereSession, now = Date.now()): OpenOn | null {
  return openOnFor(one, relay.standing, relay.machines, now);
}
