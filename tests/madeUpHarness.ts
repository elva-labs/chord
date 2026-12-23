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
  forks: false,
  forksAtMessage: false,
  forkCommand: null,
  restartsOnGoingBack: false,
  goesOnAfterLimit: false,
  goesOnFromNotes: false,
  hasProfiles: false,
  listsModels: false,
  defaultModelOnly: false,
  knowsSubagents: false,
  subagentThreads: false,
  titleFromTerminal: false,
  commands: false,
  compactsWhenAsked: false,
  reviews: false,
  compactsAtFigure: false,
  offersStepTools: false,
  messageClosesQuestions: false,
  turnModels: false,
  sendNow: "interrupts",
  turnUsage: false,
  forgetsInstructions: false,
  keepsSubagentTools: false,
  drawsTurnBullets: false,
  terminalEffort: false,
  quitPresses: 0,
  asksBeforeStart: false,
  coldAfterMinutes: null,
  startedColdAfterMinutes: null,
  carries: false,
  goals: null,
  goalBudget: false,
};

/** A harness the window has never heard of, as a core might describe it:
    no modes, and the capabilities given over none. */
export function madeUp(
  id: string,
  caps: Partial<HarnessCaps> = {},
  more: Partial<HarnessDescriptor> = {},
): HarnessDescriptor {
  return {
    id,
    product: `${id} CLI`,
    name: id,
    binary: id,
    dirVar: `${id.toUpperCase()}_HOME`,
    defaultDir: `.${id}`,
    setup: { command: null, link: "https://example.test/install", oldest: null },
    signIn: {
      terminal: id,
      browser: [],
      status: [],
      oneAtATime: false,
      hint: "{product} is not signed in on this account.",
      noPlan: "This account has no plan limits to show. A login with an API key or a cloud provider has none.",
      page: "a sign-in page",
      setupCommand: id,
      setupHint: "Run it once in a terminal and sign in.",
    },
    caps: { ...NO_CAPS, ...caps },
    models: [],
    efforts: [],
    modelListComplete: false,
    modelPrefix: "",
    profiles: { noun: "", file: "", base: "" },
    agentAlias: false,
    goalCheck: "",
    goalMetChecked: false,
    readsOnly: { by: "edits" },
    modes: [],
    ...more,
  };
}

/** Describes a made-up harness to the window, and gives its id. A harness
    once described stays so for the rest of the file's tests. */
export function describeMadeUp(
  id: string,
  caps: Partial<HarnessCaps> = {},
  more: Partial<HarnessDescriptor> = {},
): HarnessId {
  describeHarnesses([madeUp(id, caps, more)]);
  return id;
}
