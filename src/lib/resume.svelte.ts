/**
 * The sessions an agent already has in a project, offered to resume.
 *
 * Under a project sit the sessions this app ran; the rest, everything the
 * agents ran there from anywhere, can be many, so they are behind one row
 * that opens a dialog with a filter over them, every agent's together. Picking one starts it as a
 * live session, in the worktree it ran in when it had one, under the
 * account it ran under.
 */

import { treeMadeFor } from "$lib/conductor.svelte";
import type { HarnessId } from "$lib/core";
import { focusPane } from "$lib/layout.svelte";
import { lastSegment } from "$lib/paths";
import { touch } from "$lib/projects.svelte";
import {
  openPast,
  historyLabel,
  hasName,
  forProject,
  select,
  outsideFor,
  pastStarter,
  byToken,
  shownName,
  sessions,
  type HistoryEntry,
} from "$lib/sessions.svelte";

export const resume = $state({
  open: false,
  project: null as string | null,
  agent: null as HarnessId | null,
  query: "",
});

/** Opens the dialog over a project's earlier sessions: one agent's, or
    every agent's with no agent named. */
export function openResume(project: string, agent: HarnessId | null = null) {
  resume.project = project;
  resume.agent = agent;
  resume.query = "";
  resume.open = true;
}

export function closeResume() {
  resume.open = false;
}

/** The words of the query, each to be found in what a row holds. */
function queryWords(): string[] {
  return resume.query
    .toLowerCase()
    .split(/\s+/)
    .filter((word) => word !== "");
}

/** What the dialog lists: the project's outside sessions, the agent's or
    every agent's, newest first, narrowed to the ones holding every word of the query in
    their name, their id or the worktree they ran in. */
export function offered(): HistoryEntry[] {
  const project = resume.project;
  if (project === null) return [];
  const words = queryWords();
  const all = outsideFor(project, resume.agent, words.length > 0);
  if (words.length === 0) return all;
  return all.filter((entry) => {
    const child = pastStarter(project, entry.id) !== null;
    const text = [
      !child || hasName(entry) ? historyLabel(entry) : "",
      entry.title ?? "",
      entry.id,
      entry.cwd && !child ? lastSegment(entry.cwd) : "",
    ]
      .join(" ")
      .toLowerCase();
    return words.every((word) => text.includes(word));
  });
}

/** Prefer the starter's current name, then its saved name or conversation id. */
export function startedBy(entry: HistoryEntry): string | null {
  if (resume.project === null) return null;
  const owner = pastStarter(resume.project, entry.id);
  if (owner === null) return null;
  const row = byToken(owner);
  if (row) return shownName(row);
  const id = Object.keys(sessions.tokens).find(id => sessions.tokens[id].token === owner);
  return id ? sessions.names[id] ?? id : "another session";
}

/** Starts the session as a live one and closes. */
export function pickResume(entry: HistoryEntry) {
  if (resume.project === null) return;
  touch(resume.project);
  const held = forProject(resume.project).find(row => row.id === entry.id);
  if (held) select(held.key);
  else {
    const session = openPast(resume.project, entry);
    session.madeTree = treeMadeFor(entry.id, entry.cwd ?? null);
  }
  closeResume();
  focusPane("agent");
}

/** Test seam. */
export function resetResume() {
  resume.open = false;
  resume.project = null;
  resume.agent = null;
  resume.query = "";
}
