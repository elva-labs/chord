/**
 * The model each conversation last ran on where the window chose it, the
 * effort an integrated run of it ran at, and the agent's own settings
 * chosen for it, by the conversation's id, so
 * that one taken up again on a row of its own, resumed whole or gone on
 * from its notes, after a restart too, runs on them again unless what
 * takes it up names another. A record is its harness's and stays available
 * however many other conversations run.
 */

import { windowStorage } from "$lib/windowStorage";
import { createSubscriber } from "svelte/reactivity";
import type { AgentValues, HarnessId } from "$lib/core";

const KEY = "chord.models";
let changed: (() => void) | undefined;
const track = createSubscriber((update) => {
  changed = update;
  return () => { changed = undefined; };
});

export interface RanOn {
  model: string | null;
  effort: string | null;
  /** The agent's own settings, such as Codex's speed. */
  agentSettings: AgentValues;
}

interface Kept extends RanOn {
  agent: string;
  choseDefault?: boolean;
  project?: string;
}

let kept: Map<string, Kept> | null = null;

const named = (value: unknown): value is string | null => value === null || (typeof value === "string" && value !== "");

/** The agent's own settings a record holds, those that read. */
function valuesOf(value: unknown): AgentValues {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return {};
  return Object.fromEntries(
    Object.entries(value).filter(
      (entry): entry is [string, string] => typeof entry[1] === "string" && /^[\w.-]{1,64}$/.test(entry[1]),
    ),
  );
}

/** Merge by conversation. A downgrade may have kept only the latest choices. */
export function restoreModels(records: unknown, preferWindow = false) {
  if (!Array.isArray(records)) return;
  const windowRuns = read();
  kept = null;
  const coreRuns = read(records);
  kept = new Map(preferWindow ? [...coreRuns, ...windowRuns] : [...windowRuns, ...coreRuns]);
  write();
}

export function recordedHarness(id: string, project: string): HarnessId | undefined {
  const run = read().get(id);
  return run?.project === project ? run.agent : undefined;
}

export function choseDefault(id: string, agent: HarnessId) {
  const run = read().get(id);
  return run?.agent === agent && run.choseDefault === true;
}

/** The harness the conversation last ran on, where that is kept. */
export function harnessRanOn(id: string): string | null {
  return read().get(id)?.agent ?? null;
}

export function pruneModels(gone: (id: string, project: string | undefined) => boolean) {
  const runs = read();
  const before = runs.size;
  for (const [id, run] of runs) if (gone(id, run.project)) runs.delete(id);
  if (runs.size !== before) write();
}

function read(records?: unknown[]): Map<string, Kept> {
  if (kept !== null) return kept;
  kept = new Map();
  try {
    const stored: unknown = records ?? JSON.parse(windowStorage.getItem(KEY) ?? "null");
    if (Array.isArray(stored))
      for (const entry of stored) {
        if (!Array.isArray(entry) || typeof entry[0] !== "string" || typeof entry[1] !== "string") continue;
        if (!named(entry[2]) || !named(entry[3])) continue;
        kept.set(entry[0], { agent: entry[1], model: entry[2], effort: entry[3], agentSettings: valuesOf(entry[4]),
          choseDefault: entry[2] === null && entry[5] === true,
          project: typeof entry[6] === "string" ? entry[6] : undefined });
      }
  } catch {
    // A missing model can still be recovered from the transcript.
  }
  return kept;
}

/** The first four fields also read in versions without agent settings. */
export function modelRecords() {
  track();
  return recordsOfRuns();
}

function recordsOfRuns() {
  return [...read()].map(([id, { agent, model, effort, agentSettings, choseDefault, project }]) =>
    project || choseDefault ? [id, agent, model, effort, agentSettings, !!choseDefault, project ?? null] :
    Object.keys(agentSettings).length === 0
      ? [id, agent, model, effort]
      : [id, agent, model, effort, agentSettings],
  );
}

function write() {
  changed?.();
  try {
    windowStorage.setItem(KEY, JSON.stringify(recordsOfRuns()));
  } catch {
    // The local core still keeps the record.
  }
}

/** What the conversation last ran on on `agent`, where the window kept it. */
export function ranOn(id: string, agent: HarnessId): RanOn | null {
  const run = read().get(id);
  return run === undefined || run.agent !== agent
    ? null
    : { model: run.model, effort: run.effort, agentSettings: run.agentSettings };
}

/** The conversation runs on `agent`, on `model` at `effort`, null for the
    agent's own. */
export function keepRun(id: string, agent: HarnessId, model: string | null, effort: string | null, project?: string, explicit = true) {
  const was = read().get(id);
  keep(id, { agent, model, effort, project: project ?? was?.project, choseDefault: explicit && model === null, agentSettings: was?.agent === agent ? was.agentSettings : {} });
}

/** The conversation runs on `agent` with `values` chosen for the agent's
    own settings. */
export function keepRunSettings(id: string, agent: HarnessId, values: AgentValues) {
  const was = read().get(id);
  const same = was?.agent === agent;
  keep(id, { agent, project: was?.project, choseDefault: same && was.choseDefault, model: same ? was.model : null, effort: same ? was.effort : null, agentSettings: values });
}

function keep(id: string, next: Kept) {
  const runs = read();
  const was = runs.get(id);
  if (
    was?.agent === next.agent &&
    was.model === next.model &&
    !!was.choseDefault === !!next.choseDefault && was.project === next.project &&
    was.effort === next.effort &&
    sameValues(was.agentSettings, next.agentSettings)
  )
    return;
  // Keep the newest last for versions that bound their window mirror.
  runs.delete(id);
  if (next.choseDefault || next.model !== null || next.effort !== null || Object.keys(next.agentSettings).length > 0)
    runs.set(id, { ...next, agentSettings: { ...next.agentSettings } });
  write();
}

function sameValues(a: AgentValues, b: AgentValues): boolean {
  const keys = Object.keys(a);
  return keys.length === Object.keys(b).length && keys.every((key) => a[key] === b[key]);
}

/** Test seam: reads the record again on next use, as a window starting
    does. */
export function resetModels() {
  kept = null;
}
