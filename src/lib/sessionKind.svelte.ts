/**
 * How an agent's sessions run: in a terminal, the agent's own interface in
 * a pty, or integrated, the agent driven in messages with the conversation
 * drawn by the window.
 *
 * It is a setting per agent, kept with the others for the machine: in Chord
 * on a new install, and a terminal where nothing says otherwise. Only an
 * agent the core says it can drive in messages runs integrated; the rest
 * always run in a terminal.
 */

import { HARNESSES, harnesses } from "$lib/harness.svelte";
import type { HarnessId, Settings } from "$lib/core";
import { persist } from "$lib/persist";

export type SessionKind = "terminal" | "integrated";

export const sessionKinds = $state({
  /** The harnesses whose sessions run integrated. */
  integrated: [] as HarnessId[],
  /** The core's word has been taken: until then the setting is not known,
      and every agent reads as a terminal. */
  known: false,
});

/** Whether the core said it can drive the agent in messages. */
export function canIntegrate(id: HarnessId): boolean {
  return harnesses.integrable.includes(id);
}

/** How a new session of the agent runs unless it is started the other way. */
export function kindFor(id: HarnessId): SessionKind {
  return canIntegrate(id) && sessionKinds.integrated.includes(id) ? "integrated" : "terminal";
}

/** The other way to run a session of the agent, or null when it runs only
    one way. */
export function otherKind(id: HarnessId): SessionKind | null {
  if (!canIntegrate(id)) return null;
  return kindFor(id) === "integrated" ? "terminal" : "integrated";
}

const told: ((id: HarnessId, kind: SessionKind) => void)[] = [];

/** `handler` is told each time the setting of an agent is switched, here or
    in the file, and to what. The first word of the core is no switch. */
export function onKindSwitched(handler: (id: HarnessId, kind: SessionKind) => void) {
  told.push(handler);
}

/** Takes the harnesses that run integrated, and tells of each switched. */
function become(integrated: HarnessId[], switched: boolean) {
  const before = sessionKinds.integrated;
  sessionKinds.integrated = integrated;
  if (!switched) return;
  for (const id of HARNESSES)
    if (before.includes(id) !== integrated.includes(id))
      for (const handler of told) handler(id, integrated.includes(id) ? "integrated" : "terminal");
}

/** This part of the settings. */
export function sessionKindSettings(): Pick<Settings, "integrated"> {
  return { integrated: [...sessionKinds.integrated] };
}

/** Takes the core's word for the machine. Anything that is not an agent
    is left out; one the core cannot drive in messages is kept, and runs in
    a terminal until it can. */
export function adoptSessionKinds(integrated: unknown) {
  const named = Array.isArray(integrated) ? integrated : [];
  become(HARNESSES.filter((id) => named.includes(id)), sessionKinds.known);
  sessionKinds.known = true;
}

/** Sets how the agent's sessions run: the next one started, and the open
    ones that follow the setting, which move as `followSetting` says. */
export function setKind(id: HarnessId, kind: SessionKind) {
  if (!canIntegrate(id) || kindFor(id) === kind) return;
  const others = sessionKinds.integrated.filter((known) => known !== id);
  become(kind === "integrated" ? HARNESSES.filter((known) => known === id || others.includes(known)) : others, true);
  persist({ integrated: [...sessionKinds.integrated] });
}

/** Test seam. */
export function resetSessionKinds() {
  sessionKinds.integrated = [];
  sessionKinds.known = false;
}
