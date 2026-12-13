/**
 * The account's other machines, reached through the relay. The app says
 * where the relay stands for the account and which machines are there; the
 * machine picker lists them, and a project on one shows the machine's name
 * from the device list where its path says only `chord://<machine id>`.
 *
 * The list is read when the window starts and again each time the app says
 * it changed. Nothing is listed while the relay is not on for the account.
 */

import { core, type RelayMachine, type RelayStanding } from "$lib/core";
import { PLATFORM_NAMES, seenWords } from "$lib/chordAccount.svelte";

export const relay = $state({
  standing: { state: "starting" } as RelayStanding,
  machines: [] as RelayMachine[],
  /** Each machine id's name, kept across the list emptying, so a project
      on a machine keeps its name while the relay is away. */
  names: {} as Record<string, string>,
});

let following: Promise<void> | null = null;
let signedIn: boolean | null = null;

/** Reads the list now, and again each time the app says it changed. A
    sign-in to the account looks again, so its machines are listed without
    waiting for the next look. */
export function followRelay(): Promise<void> {
  following ??= (async () => {
    try {
      await core().onRelayChanged(() => void readRelay());
      await core().onAccountChanged((overview) => {
        const was = signedIn;
        signedIn = overview.signedIn;
        if (was === false && overview.signedIn) void lookAgain();
      });
    } catch {
      // An app without the relay lists nothing, as when it is off.
    }
    await readRelay();
  })();
  return following;
}

/** Reads where the relay stands and the machines there. */
export async function readRelay() {
  try {
    const read = await core().relayMachines();
    relay.standing = read.relay;
    relay.machines = read.machines;
    for (const machine of read.machines) {
      if (machine.machine !== null && machine.name !== null) relay.names[machine.machine] = machine.name;
    }
  } catch {
    // An app without the relay lists nothing, as when it is off.
  }
}

/** Asks the app to read the account again and ask who is there, as when
    the picker opens. What comes of it arrives as a change. */
export async function lookAgain() {
  try {
    await core().relayLook();
  } catch {
    // Nothing to look with is the same as nothing there.
  }
}

/** The name of the machine with this id, as the device list has it. */
export function relayName(machine: string): string | null {
  return relay.names[machine] ?? null;
}

/** The listed machine with this machine id, where the relay lists it. */
export function relayMachine(machine: string): RelayMachine | null {
  return relay.machines.find((listed) => listed.machine === machine) ?? null;
}

/** When a machine was last seen, as a line under what is wrong with it:
    the time of day where that was today, else how long ago. */
export function lastSeenLine(seconds: number, now: number): string {
  const seen = new Date(seconds * 1000);
  if (seen.toDateString() === new Date(now).toDateString())
    return `Last seen ${seen.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}`;
  return seenWords(seconds, now);
}

/** What the picker says of a machine's platform: `Mac` for macOS, as the
    machine's own row would. */
export function platformWord(platform: string): string | null {
  if (platform === "macos") return "Mac";
  return PLATFORM_NAMES[platform as keyof typeof PLATFORM_NAMES] ?? null;
}

/** What the picker says of where a machine stands. */
export function stateWords(machine: RelayMachine, now: number): string {
  switch (machine.state) {
    case "online":
      return "Online";
    case "update":
      return "Needs an update";
    case "app_update":
      return "Needs this app updated";
    case "asleep":
    case "offline": {
      const word = machine.state === "asleep" ? "Asleep" : "Offline";
      const seen = seenWords(machine.lastSeen, now);
      return seen === "Active now" ? word : `${word}, ${seen[0].toLowerCase()}${seen.slice(1)}`;
    }
    default:
      return "Doesn't let others open it";
  }
}

/** Test seam. */
export function resetRelay() {
  relay.standing = { state: "starting" };
  relay.machines = [];
  relay.names = {};
  following = null;
  signedIn = null;
}
