import { setup } from "$lib/setup.svelte";
import { hostOf } from "$lib/remotePath";
import { SvelteMap } from "svelte/reactivity";
import { core, type HarnessId, type DetectReport, type HarnessCaps, type HarnessDescriptor } from "$lib/core";

/**
 * Which harnesses there are to run at all, as the core describes them.
 *
 * One question per harness, asked once, about the machine rather than about any
 * session. What individual sessions are doing lives in `sessions.svelte.ts`.
 */

/** Every harness the core describes, in the order they are offered. Filled
    before the window draws anything. The app and a remote daemon run the same
    version, so this list is the remote core's too. */
export const HARNESSES: HarnessId[] = $state([]);

const described = new SvelteMap<string, HarnessDescriptor>();

const remoteCatalogs = new SvelteMap<string, { list: HarnessDescriptor[]; installed: HarnessId[] }>();

/** The installed harnesses on the machine that owns a project. */
export function installedAt(path: string | null): HarnessId[] {
  const host = path === null ? null : hostOf(path);
  const there = host === null ? undefined : remoteCatalogs.get(host)?.installed;
  // Where the machine's checks found none, what runs here is offered, and
  // the start says when it is not there.
  return there === undefined || there.length === 0 ? installed() : there;
}

/** Why the core could not describe its harnesses, or null. */
export const harnessLoad = $state({ error: null as string | null });

/** Takes the harnesses a core describes: ones already known keep their
    place and their description, new ones join at the end. */
export function describeHarnesses(list: HarnessDescriptor[]) {
  for (const harness of list) {
    if (described.has(harness.id)) continue;
    described.set(harness.id, harness);
    HARNESSES.push(harness.id);
  }
}

/** Replaces this machine's descriptions after the core reconciles its files. */
export function replaceHarnesses(list: HarnessDescriptor[]) {
  if (!Array.isArray(list)) throw new Error("The core did not return a harness list");
  described.clear();
  HARNESSES.splice(0, HARNESSES.length);
  describeHarnesses(list);
  const known = new Set(HARNESSES);
  if (setup.found) setup.found = { ...setup.found, checks: setup.found.checks.filter(check => !check.agent || known.has(check.id)) };
  harnesses.installed = harnesses.installed.filter((id) => known.has(id));
  harnesses.asked = harnesses.asked.filter((id) => known.has(id));
  harnesses.integrable = harnesses.integrable.filter((id) => known.has(id));
  for (const id of Object.keys(harnesses.paths)) if (!known.has(id)) delete harnesses.paths[id];
}

/** Reads only the remote registry, with a bounded wait and no setup probes. */
export async function loadRemoteHarnesses(path: string): Promise<void> {
  const host = hostOf(path);
  if (host === null) return;
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    const list = await Promise.race([core().harnesses(path), new Promise<never>((_, reject) => {
      timer = setTimeout(() => reject(new Error("The remote machine did not answer with its harnesses. Try again.")), 5000);
    })]);
    // What was found missing there stays so: this read looks for no
    // program. One not looked for yet counts until it has been.
    const before = remoteCatalogs.get(host);
    const looked = new Set(before?.list.map(h => h.id));
    const ids = list.map(h => h.id);
    remoteCatalogs.set(host, { list, installed: ids.filter(id => !looked.has(id) || before?.installed.includes(id)) });
  } finally { clearTimeout(timer); }
}

export function offeredAt(path: string): HarnessId[] {
  const host = hostOf(path);
  return host === null ? installed() : remoteCatalogs.get(host)?.installed ?? [];
}

/** Refreshes the list and detection after a manifest or its switch changes. */
export async function refreshHarnesses(path?: string): Promise<void> {
  const hasCore = typeof window !== "undefined" && Boolean(window.__CHORD_CORE__ || window.__TAURI_INTERNALS__);
  if (!hasCore) return;
  const host = path === undefined ? null : hostOf(path);
  if (host !== null) {
    try {
      const list = await core().harnesses(path);
      const setup = await core().setupChecks(false, path);
      const found = new Set(setup.checks.filter(check => check.agent && check.path !== null).map(check => check.id));
      remoteCatalogs.set(host, { list, installed: list.filter(h => found.has(h.id)).map(h => h.id) });
    } catch (error) {
      console.error("could not refresh the remote harnesses", error);
    }
    return;
  }
  const previous = new Map(HARNESSES.map(id => [id, JSON.stringify(harnessDescriptor(id))]));
  await loadHarnesses();
  if (harnessLoad.error !== null) return;
  await Promise.all(HARNESSES.filter(id => previous.get(id) !== JSON.stringify(harnessDescriptor(id))).map(async (id) => {
    try { applyDetect(await core().detect(id), hasCore); }
    catch (error) { detectFailed(String(error)); }
  }));
}

let localRead = 0;

/** Learns the harnesses this machine's core describes. Asks twice; a core
    that still cannot say is logged and recorded in `harnessLoad`, which the
    window shows. */
export async function loadHarnesses(): Promise<void> {
  const generation = ++localRead;
  for (let attempt = 1; attempt <= 2; attempt++) {
    try {
      const list = await core().harnesses();
      if (generation !== localRead) return;
      replaceHarnesses(list);
      harnessLoad.error = null;
      return;
    } catch (error) {
      if (generation !== localRead) return;
      if (attempt === 2) {
        console.error("could not learn which harnesses the core describes", error);
        harnessLoad.error = `Could not learn which agents there are to run: ${String(error)}`;
      }
    }
  }
}

/** Whether `id` names a harness a core described. */
export function isHarness(id: unknown): id is HarnessId {
  return typeof id === "string" && harnessDescriptor(id) !== undefined;
}

/** Whether a harness id read from stored state may be kept: it names a
    harness the core described, or no harness is known at all, when every
    record is kept as it is rather than judged against an empty list. */
export function isStoredHarness(id: unknown): id is HarnessId {
  return typeof id === "string" && (HARNESSES.length === 0 || harnessDescriptor(id) !== undefined);
}

/** Permission catalogues belong to the machine that runs the session. */
export function harnessAt(path: string, id: HarnessId) {
  const host = hostOf(path);
  return host === null ? described.get(id) : remoteCatalogs.get(host)?.list.find(h => h.id === id);
}

/** Whether this computer's own core describes the harness, rather than only
    another machine. */
export function describedHere(id: HarnessId): boolean {
  return described.has(id);
}

export function harnessDescriptor(id: HarnessId): HarnessDescriptor | undefined {
  return described.get(id) ?? [...remoteCatalogs.values()].flatMap(catalog => catalog.list).find(h => h.id === id);
}

/** What the window says of a harness, in one place: what it is called as a
    product and as the one speaking in a conversation, how the user signs
    in to it in a terminal, and the variable that names its account's
    directory. All of it is the core's description. */
export interface HarnessProfile {
  product: string;
  name: string;
  signIn: string;
  configVar: string;
  /** Whether it signs in through the browser with a command of its own,
      which Chord can run when asked. */
  login: boolean;
}

export function harnessProfile(id: HarnessId): HarnessProfile {
  const harness = harnessDescriptor(id);
  return {
    product: harness?.product ?? id,
    name: harness?.name ?? id,
    signIn: harness?.signIn.terminal ?? id,
    configVar: harness?.dirVar ?? "",
    login: (harness?.signIn.browser ?? []).length > 0,
  };
}

/** What the window takes a harness the core has not described to do: the
    safe side of each capability. It is driven by nothing it would need to
    know of the harness, offers nothing it might not have, claims no title
    as the user's own, and knows no mode of its terminal, so a start from
    it is asked about. Its terminal is hung up on unpressed, and it is never
    taken for cold. */
const UNDESCRIBED: HarnessCaps = {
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

/** What a harness can do, as the core describes it, which is what the
    window decides a session's behaviour by. */
export function capsOf(id: string): HarnessCaps {
  return harnessDescriptor(id)?.caps ?? UNDESCRIBED;
}

/** Whether a terminal session of `id` has no id until its first prompt:
    the harness mints its own, and only its hooks tell it, which fire first
    with that prompt. Such a session never prompted has no conversation to
    resume. */
export function idComesWithPrompt(id: string): boolean {
  const caps = capsOf(id);
  return caps.mintsOwnId && caps.turnSource === "hooks";
}

/** The harnesses whose turns Chord can hear, in the order they are
    offered: the ones another session starts and a workflow names. */
export function heardHarnesses(): HarnessId[] {
  return HARNESSES.filter((id) => capsOf(id).heard);
}

/** Why a session of `id`, whose turns Chord cannot hear, is not started by
    another session nor named by a workflow, as the core says it. */
export function unheardReason(id: HarnessId): string {
  const heard = heardHarnesses().map(harnessLabel);
  const last = heard.pop();
  const choose =
    last === undefined ? "" : ` Choose ${heard.length === 0 ? last : `${heard.join(", ")} or ${last}`}.`;
  return `Chord cannot hear when a turn of ${harnessLabel(id)} ends and gives it none of its tools, so no session can start it or wait on it, and a workflow cannot name it.${choose}`;
}

/** A harness's name as a product, such as Claude Code. */
export function harnessLabel(id: HarnessId): string {
  return harnessDescriptor(id)?.product ?? id;
}

/** A harness's short name, such as Claude, beside a model. */
export function harnessName(id: HarnessId): string {
  return harnessDescriptor(id)?.name ?? id;
}

/** What one of a harness's profiles is called, such as Codex profile:
    "profile" for a harness that does not say. */
export function profileNoun(id: HarnessId): string {
  return harnessDescriptor(id)?.profiles.noun || "profile";
}

/** The file a harness keeps its profile `name` in, or the name alone for
    a harness that does not say. */
export function profileFile(id: HarnessId, name: string): string {
  const file = harnessDescriptor(id)?.profiles.file ?? "";
  return file === "" ? name : file.replaceAll("{name}", name);
}

/** The file a session of a harness with no profile runs on, or empty for
    a harness that does not say. */
export function profileBase(id: HarnessId): string {
  return harnessDescriptor(id)?.profiles.base ?? "";
}

/** The short form for a tag beside a row. */
export function harnessTag(id: HarnessId): string {
  return harnessName(id).toLowerCase();
}

export type Availability =
  | "unknown" // not every harness has been looked for yet
  | "detached" // no core behind the window
  | "missing" // no binary is on PATH
  | "ready";

export const harnesses = $state({
  availability: "unknown" as Availability,
  /** The harnesses whose binary was found, in `HARNESSES` order. */
  installed: [] as HarnessId[],
  /** The harnesses that have been looked for, found or not. */
  asked: [] as HarnessId[],
  /** Where each binary was found. */
  paths: {} as Partial<Record<HarnessId, string>>,
  /** The harnesses the core can drive in messages, as it said when asked. */
  integrable: [] as HarnessId[],
  /** False when the login shell could not be read, which changes what a
      missing binary means. */
  fromLoginShell: false,
  error: null as string | null,
});

export function applyDetect(report: DetectReport, hasCore: boolean) {
  const id = report.id as HarnessId;
  if (!harnesses.asked.includes(id)) harnesses.asked.push(id);
  harnesses.fromLoginShell = harnesses.fromLoginShell || report.fromLoginShell;
  harnesses.error = null;
  const integrable = report.caps?.integrated === true;
  if (integrable !== harnesses.integrable.includes(id))
    harnesses.integrable = integrable
      ? HARNESSES.filter((known) => known === id || harnesses.integrable.includes(known))
      : harnesses.integrable.filter((known) => known !== id);
  if (report.path !== null) {
    return foundHarness(id, report.path, hasCore);
  } else {
    delete harnesses.paths[id];
    harnesses.installed = harnesses.installed.filter((known) => known !== id);
  }
  settle(hasCore);
}

/** Setup knows the executable path but does not check integration capabilities. */
export function foundHarness(id: HarnessId, path: string, hasCore = true) {
  if (!HARNESSES.includes(id)) return;
  harnesses.paths[id] = path;
  if (!harnesses.installed.includes(id))
    harnesses.installed = HARNESSES.filter(known => known === id || harnesses.installed.includes(known));
  settle(hasCore);
}

function settle(hasCore: boolean) {
  if (!hasCore) harnesses.availability = "detached";
  else if (harnesses.installed.length > 0) harnesses.availability = "ready";
  else if (HARNESSES.every((id) => harnesses.asked.includes(id))) harnesses.availability = "missing";
  else harnesses.availability = "unknown";
}

export function detectFailed(error: string) {
  harnesses.error = error;
  if (harnesses.installed.length === 0) harnesses.availability = "missing";
}

export function isReady(): boolean {
  return harnesses.availability === "ready";
}

export function isInstalled(id: HarnessId): boolean {
  return harnesses.installed.includes(id);
}

/** The harnesses that can be started, in the order they are offered. */
export function installed(): HarnessId[] {
  return harnesses.installed;
}

/** The harnesses the settings list: the installed ones, or where none is
    found, those Chord also runs integrated, so a harness that runs only in
    a terminal shows only where it is installed. Every one described where
    none runs integrated. */
export function listedInSettings(): HarnessId[] {
  if (harnesses.installed.length > 0) return harnesses.installed;
  const integrated = HARNESSES.filter((id) => capsOf(id).integrated);
  return integrated.length > 0 ? integrated : HARNESSES;
}

/** Names in a sentence: "a", "a or b", "a, b or c". */
function either(names: string[]): string {
  return names.length < 2 ? names.join("") : `${names.slice(0, -1).join(", ")} or ${names[names.length - 1]}`;
}

/** The programs looked for, named as a list. */
function programs(list = either): string {
  return list(HARNESSES.map((id) => harnessDescriptor(id)?.binary ?? id));
}

/** Names in a sentence: "a", "a and b", "a, b and c". */
function both(names: string[]): string {
  return names.length < 2 ? names.join("") : `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
}

/** What is said while the harnesses are looked for. */
export function lookingFor(): string {
  return `Looking for ${either(HARNESSES.map((id) => harnessProfile(id).product))}…`;
}

/** Where the harnesses were looked for, under a heading that says one is
    needed. */
export function whereLooked(): string {
  if (harnesses.error !== null) return harnesses.error;
  return harnesses.fromLoginShell
    ? `Chord looked for ${programs(both)} on the PATH that your login shell sets up, and found none.`
    : `Chord looked for ${programs(both)} and found none, but your login shell could not be read, so the PATH searched may be incomplete.`;
}

/** Why no harness can be started, or null when one can. */
export function unavailableReason(): string | null {
  if (HARNESSES.length === 0) return harnessLoad.error ?? "No agents are described by Chord's core.";
  switch (harnesses.availability) {
    case "unknown":
      return lookingFor();
    case "detached":
      return "Not connected to Chord's core.";
    case "missing":
      return (
        harnesses.error ??
        (harnesses.fromLoginShell
          ? `None of ${programs()} was found on your PATH. Install ${either(HARNESSES.map((id) => harnessProfile(id).product))}, or check that it is on the PATH your login shell sets up.`
          : `None of ${programs()} was found, and your login shell could not be read, so the PATH searched may be incomplete.`)
      );
    case "ready":
      return null;
  }
}

/** Test seam: no harness is described, as before the core answers. */
export function forgetHarnesses() {
  remoteCatalogs.clear();
  HARNESSES.splice(0);
  described.clear();
  harnessLoad.error = null;
}

/** Test seam. */
export function resetHarnesses() {
  harnesses.availability = "unknown";
  harnesses.installed = [];
  harnesses.asked = [];
  harnesses.paths = {};
  harnesses.integrable = [];
  harnesses.fromLoginShell = false;
  harnesses.error = null;
}
