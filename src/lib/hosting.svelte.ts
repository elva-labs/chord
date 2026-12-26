/**
 * This desktop as a host for the account's other machines: whether they
 * may open it, whether it keeps the machine awake while one is attached,
 * and which are attached now. Settings › Your machines changes it, and
 * the status bar names the machines attached while any is.
 *
 * The state is read when the window starts and again each time the app
 * says it changed. A machine attached is named from the account's device
 * list, as the relay lists it, or as the Chord account tab read it.
 */

import { chordAccount, countMachines, isPhone } from "$lib/chordAccount.svelte";
import { core, type HostingState } from "$lib/core";
import { isMac, isWindows } from "$lib/platform";
import { platformWord, relay } from "$lib/relay.svelte";

export type Attached = HostingState["attached"][number];

export const hosting = $state({
  ready: false,
  owner: null as string | null,
  answered: false,
  open: false,
  keepAwake: false,
  heldAwake: false,
  attached: [] as Attached[],
  /** The switch is being changed, until the app answers. */
  changing: false,
  /** Why the last change the window asked for failed. */
  error: null as string | null,
});

let following: Promise<void> | null = null;

/** Reads the state now, and again each time the app says it changed. */
export function followHosting(): Promise<void> {
  following ??= (async () => {
    try {
      await core().onHostingChanged(() => void readHosting());
    } catch {
      // An app that cannot host has nothing attached.
    }
    await readHosting();
  })();
  return following;
}

let generation = 0;

export async function readHosting() {
  const request = ++generation;
  try {
    const read = await core().hostingState();
    if (request !== generation) return;
    if (hosting.owner !== (read.owner ?? null)) hosting.error = null;
    hosting.owner = read.owner ?? null;
    hosting.answered = !!read.answered;
    hosting.ready = true;
    hosting.open = read.open;
    hosting.keepAwake = read.keepAwake;
    hosting.heldAwake = read.heldAwake;
    hosting.attached = read.attached;
  } catch {
    // An app that cannot host has nothing attached.
  }
}

function failed(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/** Lets the account's other machines open this one, or closes it to
    them. A null answer declines the offer without changing access. */
export async function setOpen(open: boolean | null) {
  hosting.changing = true;
  hosting.error = null;
  try {
    await core().hostingSet(open, hosting.owner);
  } catch (error) {
    hosting.error = failed(error);
  } finally {
    hosting.changing = false;
  }
  await readHosting();
}

export async function setKeepAwake(on: boolean) {
  hosting.error = null;
  hosting.keepAwake = on;
  try {
    await core().hostingKeepAwake(on, hosting.owner);
  } catch (error) {
    hosting.error = failed(error);
  }
  await readHosting();
}

/** Closes what a machine attached has open here now. It may open this one
    again. */
export async function disconnect(device: string) {
  hosting.error = null;
  hosting.attached = hosting.attached.filter((one) => one.device !== device);
  try {
    await core().hostingDisconnect(device);
  } catch (error) {
    hosting.error = failed(error);
  }
  await readHosting();
}

/** The machine or phone the relay lists under this device id. */
function listed(device: string) {
  return [...relay.machines, ...relay.phones].find((machine) => machine.device === device) ?? null;
}

/** The platform of a machine or phone attached, from the account's device
    list. */
function platformOf(device: string): string | null {
  return listed(device)?.platform ?? chordAccount.machines?.find((machine) => machine.id === device)?.platform ?? null;
}

/** The name of a machine or phone attached, from the account's device
    list. */
export function attachedName(device: string): string {
  return (
    listed(device)?.name ??
    chordAccount.machines?.find((machine) => machine.id === device)?.label ??
    (isPhone(platformOf(device) ?? "") ? "A phone of your account" : "A machine of your account")
  );
}

/** What the line under a machine attached says of its platform. */
export function attachedPlatform(device: string): string | null {
  const platform = platformOf(device);
  return platform === null ? null : platformWord(platform);
}

/** What this machine is called where the words name its kind. */
export function thisKind(): string {
  if (isMac()) return "Mac";
  if (isWindows()) return "PC";
  return "computer";
}

/** A time of day, as the clock on the machine shows it. */
function clock(seconds: number): string {
  return new Date(seconds * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

/** The line under a machine attached: since when, its platform, and how
    many sessions it has open here. */
export function attachedLine(one: Attached, withPlatform = true): string {
  const platform = withPlatform ? attachedPlatform(one.device) : null;
  const sessions = one.sessions === 1 ? "1 session" : `${one.sessions} sessions`;
  return [one.since > 0 ? `Since ${clock(one.since)}` : null, platform, sessions]
    .filter((part) => part !== null)
    .join(" · ");
}

/** What the status bar says while machines are attached. */
export function attachedWords(): string | null {
  const count = hosting.attached.length;
  if (count === 0) return null;
  if (count === 1) return `${attachedName(hosting.attached[0].device)} is attached`;
  return `${countMachines(
    hosting.attached.map((one) => ({ platform: platformOf(one.device) ?? "unknown" })),
    " and ",
  )} attached`;
}

/** Test seam. */
export function resetHosting() {
  generation++;
  hosting.owner = null;
  hosting.answered = false;
  hosting.ready = false;
  hosting.open = false;
  hosting.keepAwake = false;
  hosting.heldAwake = false;
  hosting.attached = [];
  hosting.changing = false;
  hosting.error = null;
  following = null;
}
