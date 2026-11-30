/**
 * The model each conversation last ran on where the window chose it, and
 * the effort an integrated run of it ran at, by the conversation's id, so
 * that one taken up again on a row of its own, resumed whole or gone on
 * from its notes, after a restart too, runs on them again unless what
 * takes it up names another. A run on the agent's own default model keeps
 * no model, and one taken up again runs on the default again.
 *
 * A record is its harness's, and is never taken for a run on another. The
 * newest few hundred are kept.
 */

import type { HarnessId } from "$lib/core";

const KEY = "chord.models";
const MOST = 500;

export interface RanOn {
  model: string | null;
  effort: string | null;
}

interface Kept extends RanOn {
  agent: string;
}

let kept: Map<string, Kept> | null = null;

const named = (value: unknown): value is string | null => value === null || (typeof value === "string" && value !== "");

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
        kept.set(entry[0], { agent: entry[1], model: entry[2], effort: entry[3] });
      }
  } catch {
    // None is kept, then: a conversation taken up again runs on its
    // agent's defaults.
  }
  return kept;
}

function write(runs: Map<string, Kept>) {
  try {
    localStorage.setItem(KEY, JSON.stringify([...runs].map(([id, { agent, model, effort }]) => [id, agent, model, effort])));
  } catch {
    // Non-fatal: the models do not outlast the window.
  }
}

/** What the conversation last ran on on `agent`, where the window kept it. */
export function ranOn(id: string, agent: HarnessId): RanOn | null {
  const run = read().get(id);
  return run === undefined || run.agent !== agent ? null : { model: run.model, effort: run.effort };
}

/** The conversation runs on `agent`, on `model` at `effort`, null for the
    agent's own. */
export function keepRun(id: string, agent: HarnessId, model: string | null, effort: string | null) {
  const runs = read();
  const was = runs.get(id);
  if (was?.agent === agent && was.model === model && was.effort === effort) return;
  // The newest last, so the oldest go first.
  runs.delete(id);
  if (model !== null || effort !== null) runs.set(id, { agent, model, effort });
  while (runs.size > MOST) runs.delete(runs.keys().next().value!);
  write(runs);
}

/** Test seam: reads the record again on next use, as a window starting
    does. */
export function resetModels() {
  kept = null;
}
