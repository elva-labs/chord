/**
 * The account's other machines, reached through the relay. The app says
 * where the relay stands for the account and which machines are there; the
 * machine picker lists them, and a project on one shows the machine's name
 * from the device list where its path says only `chord://<machine id>`.
 *
 * The list is read when the window starts and again each time the app says
 * it changed, or the core says it read the machines again for a machine
 * renamed, added or removed on the account. Nothing is listed while the
 * relay is not on for the account. The account's phones run no sessions,
 * so they are kept apart from the machines, for the name of one that is
 * attached here.
 */

import { core, type RelayMachine, type RelayStanding } from "$lib/core";
import { PLATFORM_NAMES, chordAccount, isPhone, loadMachines, seenWords } from "$lib/chordAccount.svelte";

import { retryProjects } from "$lib/workspace.svelte";

export const relay = $state({
  standing: { state: "starting" } as RelayStanding,
  machines: [] as RelayMachine[],
  phones: [] as RelayMachine[],
  /** Each machine id's name, kept across the list emptying, so a project
      on a machine keeps its name while the relay is away. */
  names: {} as Record<string, string>,
});

let following: Promise<void> | null = null;
let signedIn: boolean | null = null;
/** The core's count of listings for a machine registered, renamed or
    removed, as last heard. */
let machinesRead = 0;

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
        const read = overview.machinesRead ?? 0;
        if (read !== machinesRead) {
          machinesRead = read;
          void readRelay();
          if (chordAccount.machines !== null) void loadMachines();
        }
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
    relay.machines = read.machines.filter((machine) => !isPhone(machine.platform));
    relay.phones = read.machines.filter((machine) => isPhone(machine.platform));
    for (const machine of relay.machines) {
      if (machine.machine !== null && machine.state === "online") retryProjects(`chord://${machine.machine}`);
      if (machine.machine !== null && machine.name !== null) relay.names[machine.machine] = machine.name;
    }
  } catch {
    // A failed first read ends the wait for discovery. A later change
    // can still supply the list.
    if (relay.standing.state === "starting" || relay.standing.state === "connecting")
      relay.standing = { state: "unavailable" };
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

/** The name of the machine with this id, as the device list has it and
    as the window shows it: see `apart`. */
export function relayName(machine: string): string | null {
  const name = relay.names[machine];
  return name === undefined ? null : apart(name);
}

/** Whether another machine's name is the same as this machine's, so the
    two cannot be told apart by name. */
export function sameAsThis(name: string): boolean {
  const here = chordAccount.overview.machineName.trim().toLowerCase();
  return here !== "" && name.trim().toLowerCase() === here;
}

/** Another machine's name as the window shows it everywhere: one the same
    as this machine's reads "the other <name>". */
export function apart(name: string): string {
  return sameAsThis(name) ? `the other ${name}` : name;
}

/** `apart`, for the start of a sentence. */
export function apartAtStart(name: string): string {
  const shown = apart(name);
  return shown.charAt(0).toUpperCase() + shown.slice(1);
}

/** A machine as the window names it, for the start of a sentence: "the
    other <name>" and "another machine" take a capital, and a name keeps
    its own case. */
export function atStart(words: string): string {
  return /^(the other |another machine$)/.test(words) ? words.charAt(0).toUpperCase() + words.slice(1) : words;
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

/** Where the relay stands for the account `who` is signed in to, as a word
    and a line: in Settings, and in the picker when it lists no machine. */
export function standingWords(who: string | null): { word: string; line: string; tone: "bad" | null } {
  const detail = relay.standing.detail?.trim() ?? "";
  switch (relay.standing.state) {
    case "connected":
      return {
        word: "On",
        line: `${who === null ? "Signed in" : `Signed in as ${who}`}. Each machine signed in to it is listed here, with whether it lets others open it.`,
        tone: null,
      };
    case "signed_out":
      return {
        word: "Off",
        line: "Sign in to your Chord account here to open your other machines through it.",
        tone: null,
      };
    case "off":
      return { word: "Off", line: "Opening machines through the account is not on for your account yet.", tone: null };
    case "blocked":
      return {
        word: "Paused",
        line: "Opening machines through the account is paused for your account." + (detail === "" ? "" : ` ${detail}`),
        tone: "bad",
      };
    case "upgrade":
      return { word: "Update Chord", line: "This app is too old to open machines through your account.", tone: "bad" };
    case "unavailable":
    case "waiting":
      return {
        word: "Not reached",
        line: "Chord's relay can't be reached now; it is tried again." + (detail === "" ? "" : ` ${detail}`),
        tone: null,
      };
    default:
      return { word: "Connecting", line: "Reaching Chord's relay for your account.", tone: null };
  }
}

/** What the picker says of where a machine stands. */
export function stateWords(machine: RelayMachine, now: number): string {
  if (machine.looking || machine.state === "looking") return "Looking for this machine…";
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
  relay.phones = [];
  relay.names = {};
  following = null;
  signedIn = null;
  machinesRead = 0;
}
