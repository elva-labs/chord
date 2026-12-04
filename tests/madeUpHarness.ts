import type { HarnessCaps, HarnessDescriptor, HarnessId } from "$lib/core";
import { describeHarnesses } from "$lib/harness.svelte";

/** What a harness that can do none of what a capability names says of
    itself. */
export const NO_CAPS: HarnessCaps = {
  resumable: false,
  titles: false,
  acp: false,
  integrated: false,
  mintsOwnId: false,
  turnSource: "hooks",
  heard: false,
  reportsMode: false,
  goesBack: false,
  filesBack: false,
  restartsOnGoingBack: false,
  goesOnAfterLimit: false,
  goesOnFromNotes: false,
  hasProfiles: false,
  listsModels: false,
  defaultModelOnly: false,
  knowsSubagents: false,
  titleFromTerminal: false,
  commands: false,
  compactsWhenAsked: false,
  compactsAtFigure: false,
  messageClosesQuestions: false,
  turnModels: false,
  sendNow: "interrupts",
  turnUsage: false,
  forgetsInstructions: false,
  drawsTurnBullets: false,
  terminalEffort: false,
  quitPresses: 0,
  asksBeforeStart: false,
  coldAfterMinutes: null,
  startedColdAfterMinutes: null,
};

/** A harness the window has never heard of, as a core might describe it:
    no modes, and the capabilities given over none. The window's own type
    knows two harnesses; the id is cast as a third would be. */
export function madeUp(id: string, caps: Partial<HarnessCaps> = {}): HarnessDescriptor {
  return {
    id: id as HarnessId,
    product: `${id} CLI`,
    name: id,
    binary: id,
    dirVar: `${id.toUpperCase()}_HOME`,
    defaultDir: `.${id}`,
    signIn: id,
    login: [],
    loginStatus: [],
    caps: { ...NO_CAPS, ...caps },
    modes: [],
  };
}

/** Describes a made-up harness to the window, and gives its id. A harness
    once described stays so for the rest of the file's tests. */
export function describeMadeUp(id: string, caps: Partial<HarnessCaps> = {}): HarnessId {
  describeHarnesses([madeUp(id, caps)]);
  return id as HarnessId;
}
