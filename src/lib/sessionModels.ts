/**
 * The model each conversation last ran on where the window chose it, the
 * effort an integrated run of it ran at, and the agent's own settings it
 * was set to away from their defaults, by the conversation's id, so
 * that one taken up again on a row of its own, resumed whole or gone on
 * from its notes, after a restart too, runs on them again unless what
 * takes it up names another. A run on the agent's own default model keeps
 * no model, and one taken up again runs on the default again.
 *
 * A record is its harness's, and is never taken for a run on another. The
 * newest few hundred are kept.
 */

import type { AgentValues, HarnessId } from "$lib/core";

const KEY = "chord.models";
const MOST = 500;

export interface RanOn {
  model: string | null;
  effort: string | null;
  /** The agent's own settings, such as Codex's speed. */
  agentSettings: AgentValues;
}

interface Kept extends RanOn {
  agent: string;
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

function read(): Map<string, Kept> {
  if (kept !== null) return kept;
  kept = new Map();
  try {
    const raw = localStorage.getItem(KEY);
    const stored: unknown = raw === null ? null : JSON.parse(raw);
    if (Array.isArray(stored))
      for (const entry of stored) {
        if (!Array.isArray(entry) || typeof entry[0] !== "string" || typeof entry[1] !== "string") continue;
        if (!named(entry[2]) || !named(entry[3])) continue;
        kept.set(entry[0], { agent: entry[1], model: entry[2], effort: entry[3], agentSettings: valuesOf(entry[4]) });
      }
  } catch {
    // None is kept, then: a conversation taken up again runs on its
    // agent's defaults.
  }
  return kept;
}

function write(runs: Map<string, Kept>) {
  try {
    // The agent's own settings go last, so a version that reads four
    // fields reads the rest as before.
    localStorage.setItem(
      KEY,
      JSON.stringify(
        [...runs].map(([id, { agent, model, effort, agentSettings }]) =>
          Object.keys(agentSettings).length === 0
            ? [id, agent, model, effort]
            : [id, agent, model, effort, agentSettings],
        ),
      ),
    );
  } catch {
    // Non-fatal: the models do not outlast the window.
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
export function keepRun(id: string, agent: HarnessId, model: string | null, effort: string | null) {
  const was = read().get(id);
  keep(id, { agent, model, effort, agentSettings: was?.agent === agent ? was.agentSettings : {} });
}

/** The conversation runs on `agent` with its own settings set to
    `values`, those away from their defaults. */
export function keepRunSettings(id: string, agent: HarnessId, values: AgentValues) {
  const was = read().get(id);
  const same = was?.agent === agent;
  keep(id, { agent, model: same ? was.model : null, effort: same ? was.effort : null, agentSettings: values });
}

function keep(id: string, next: Kept) {
  const runs = read();
  const was = runs.get(id);
  if (
    was?.agent === next.agent &&
    was.model === next.model &&
    was.effort === next.effort &&
    sameValues(was.agentSettings, next.agentSettings)
  )
    return;
  // The newest last, so the oldest go first.
  runs.delete(id);
  if (next.model !== null || next.effort !== null || Object.keys(next.agentSettings).length > 0)
    runs.set(id, { ...next, agentSettings: { ...next.agentSettings } });
  while (runs.size > MOST) runs.delete(runs.keys().next().value!);
  write(runs);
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
