/**
 * The window's own record of the sessions each plugin that tells sessions
 * heard from, as the core told it at the time: a session that ran a
 * command the plugin hears, called one of its tools, or had one of its
 * actions run on its section. A tell goes only to a session in this record
 * and in the core's. Both are the user's data on disk, which a plugin
 * running as the user could write, so neither is enough alone.
 */

import { windowStorage } from "$lib/windowStorage";
import type { PluginHeardEvent } from "$lib/core";

const KEY = "chord.plugin-heard";

/** The most sessions kept for one plugin, as the core keeps them: the
    ones heard from last. */
export const HEARD_MOST = 300;

interface Heard {
  project: string;
  session: string;
  at: number;
}

/** By the plugin, its source and name, the sessions it heard from, the
    one heard from last at the end. */
let byPlugin: Record<string, Heard[]> | null = null;

const pluginKey = (source: string, plugin: string) => JSON.stringify([source, plugin]);

function valid(one: unknown): one is Heard {
  if (typeof one !== "object" || one === null) return false;
  const { project, session, at } = one as Record<string, unknown>;
  return typeof project === "string" && typeof session === "string" && typeof at === "number";
}

function kept(): Record<string, Heard[]> {
  if (byPlugin !== null) return byPlugin;
  byPlugin = {};
  try {
    const stored: unknown = JSON.parse(windowStorage.getItem(KEY) ?? "{}");
    if (typeof stored === "object" && stored !== null && !Array.isArray(stored))
      for (const [plugin, list] of Object.entries(stored))
        if (Array.isArray(list)) byPlugin[plugin] = list.filter(valid).slice(-HEARD_MOST);
  } catch {
    // Nothing kept, then: a plugin tells no one until it hears from them again.
  }
  return byPlugin;
}

function save() {
  try {
    windowStorage.setItem(KEY, JSON.stringify(kept()));
  } catch {
    // Non-fatal: it is known until the window closes.
  }
}

/** A plugin heard from a session just now. */
export function heardFrom(event: PluginHeardEvent) {
  if (event.session === "" || event.project === "") return;
  const all = kept();
  const key = pluginKey(event.source, event.plugin);
  const list = (all[key] ?? []).filter((one) => !(one.project === event.project && one.session === event.session));
  list.push({ project: event.project, session: event.session, at: Date.now() });
  all[key] = list.slice(-HEARD_MOST);
  save();
}

/** Whether the window heard a plugin hear from a session, in a project. */
export function didHear(source: string, plugin: string, project: string, session: string): boolean {
  return (kept()[pluginKey(source, plugin)] ?? []).some(
    (one) => one.project === project && one.session === session,
  );
}

/** A source removed: its plugins heard from no one. */
export function forgetHeardOf(source: string) {
  const all = kept();
  let changed = false;
  for (const key of Object.keys(all)) {
    const named: unknown = JSON.parse(key);
    if (Array.isArray(named) && named[0] === source) {
      delete all[key];
      changed = true;
    }
  }
  if (changed) save();
}

/** Test seam. */
export function resetPluginHeard() {
  byPlugin = null;
}
