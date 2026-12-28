/** Whether another machine can be opened from here, by what the relay says
    of it. It knows nothing of the sessions, whose modules import it. */
import { machineLists } from "$lib/machineLists.svelte";
import type { ElsewhereSession, RelayMachine, RelayStanding } from "$lib/core";
import { apart, atStart, lastSeenLine, relay } from "$lib/relay.svelte";

/** Whether the session can be opened on its machine:
    - `looking`: the relay is still finding out;
    - `open`: the machine may be opened and is there;
    - `off`: it may be opened but cannot be now, with why in `line`, and
      in one `word` where it sleeps or is offline;
    - `closed`: it does not let other machines open it, with how to change
      that in `tip`;
    - null while nothing is known of the machine. */
export type OpenOn =
  | { kind: "looking"; name: string }
  | { kind: "open"; name: string; device: string }
  | { kind: "off"; name: string; line: string; tip: string | null; word?: "Asleep" | "Offline" }
  | { kind: "closed"; name: string; line: string; tip: string };

/** Whether to open `one` on its machine, from where the
    relay stands for the account and the machines it lists. */
export function openOnFor(
  one: ElsewhereSession,
  standing: RelayStanding,
  machines: RelayMachine[],
  now: number,
): OpenOn | null {
  if (one.machineId === "") return null;
  // A move can name a device before the relay has learned its host id.
  const machine = machines.find(listed => listed.machine === one.machineId || listed.device === one.machineId) ?? null;
  const named = one.machine ?? machine?.name ?? null;
  const name = named === null ? "another machine" : apart(named);
  const off = (line: string, tip: string | null = null) => ({ kind: "off" as const, name, line, tip });
  switch (standing.state) {
    case "starting":
    case "connecting":
      return { kind: "looking", name };
    case "connected":
      break;
    case "off":
      return off(`${atStart(name)} cannot be opened from here for now.`, "Opening machines through your Chord account is off.");
    case "blocked":
      return off(`${atStart(name)} cannot be opened from here for now.`, "Opening machines through your Chord account is paused.");
    case "upgrade":
      return off(`Update Chord on this machine to open ${name}.`);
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
        line: `${atStart(name)} is not open to your other machines.`,
        tip: `To open it from here, turn it on there: Settings › Your machines › Use this machine from my others.`,
      };
    case "asleep":
      return { ...off(`${atStart(name)} is asleep.`, lastSeenLine(machine.lastSeen, now)), word: "Asleep" };
    case "offline":
      return { ...off(`${atStart(name)} is offline.`, lastSeenLine(machine.lastSeen, now)), word: "Offline" };
    case "update":
      return off(`${atStart(name)} needs a newer Chord.`);
    case "app_update":
      return off(`Update Chord on this machine to open ${name}.`);
  }
  return null;
}

/** Whether to open `one` on its machine now. */
export function openOnOf(one: ElsewhereSession, now = Date.now()): OpenOn | null {
  const machine = machineLists.machines.find(m => m.machine === one.machineId);
  if (machine?.state === "online" && !relay.machines.some(m => m.machine === one.machineId))
    return { kind: "open", device: machine.device, name: apart(machine.name ?? "another machine") };
  return openOnFor(one, relay.standing, relay.machines, now);
}
