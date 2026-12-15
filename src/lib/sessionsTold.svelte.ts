/**
 * Keeps what plugins know of a session in step with the window: what its
 * row reads as, and the id the session that started it goes by. Both are
 * said as a session starts, and either can change while it runs: the user
 * or the agent names it, or its starter goes on from its notes as a fresh
 * conversation, under a new id. The window says what changed, and the core
 * tells the plugins.
 */

import { untrack } from "svelte";
import { conductor } from "$lib/conductor.svelte";
import { core, type SessionNews } from "$lib/core";
import { byToken, isLive, originOf, rowName, sessions, type Session } from "$lib/sessions.svelte";

/** What is said of each running session now, by its row's key. */
function running(): Map<string, { project: string; news: SessionNews }> {
  const now = new Map<string, { project: string; news: SessionNews }>();
  for (const session of sessions.all) {
    if (session.status !== "running" || session.id === null) continue;
    const name = rowName(session);
    const { starter } = originOf(session);
    if (name === null && starter === undefined) continue;
    now.set(session.key, {
      project: session.project,
      news: {
        id: session.id,
        ...(name === null ? {} : { name }),
        ...(starter === undefined ? {} : { starter }),
      },
    });
  }
  return now;
}

/** What is said of the sessions `starter` started that are not running,
    each under the starter's id as it is now. */
function over(starter: Session): { project: string; news: SessionNews }[] {
  const id = starter.id;
  if (id === null || byToken(starter.token)?.key !== starter.key) return [];
  return (conductor.started[starter.token] ?? [])
    .filter((entry) => !sessions.all.some((row) => row.id === entry.id && isLive(row)))
    .map((entry) => {
      const name = sessions.names[entry.id] ?? entry.name;
      return {
        project: entry.project,
        news: {
          id: entry.id,
          ...(name === null ? {} : { name }),
          starter: id,
          ended: {
            cwd: entry.worktree ?? entry.project,
            ...(entry.worktree === null ? {} : { madeWorktree: true }),
          },
        },
      };
    });
}

/**
 * Says each running session's name and starter as either changes, and,
 * when a session's own id changes, says the sessions it started that have
 * ended under the new one. Called once by the page; the function it
 * returns stops the watching.
 */
export function tellPluginsOfSessions(): () => void {
  const said = new Map<string, string>();
  const ids = new Map<string, string>();
  // One call at a time, so a later name never lands before an earlier one.
  let last: Promise<void> = Promise.resolve();

  function say(all: { project: string; news: SessionNews }[]) {
    const byProject = new Map<string, SessionNews[]>();
    for (const { project, news } of all) byProject.set(project, [...(byProject.get(project) ?? []), news]);
    for (const [project, news] of byProject)
      // A machine that cannot be reached, or whose Chord does not know the
      // call, has plugins that go on with what they heard at the start.
      last = last.then(() => core().pluginSessionsTold(project, news)).catch(() => {});
  }

  return $effect.root(() => {
    $effect(() => {
      const now = running();
      const changed: { project: string; news: SessionNews }[] = [];
      for (const key of [...said.keys()]) if (!now.has(key)) said.delete(key);
      for (const [key, told] of now) {
        const words = JSON.stringify(told);
        if (said.get(key) === words) continue;
        said.set(key, words);
        changed.push(told);
      }
      const moved: Session[] = [];
      const keys = new Set<string>();
      for (const session of sessions.all) {
        keys.add(session.key);
        if (session.id === null) continue;
        const before = ids.get(session.key);
        if (before !== undefined && before !== session.id) moved.push(session);
        ids.set(session.key, session.id);
      }
      for (const key of [...ids.keys()]) if (!keys.has(key)) ids.delete(key);
      untrack(() => say([...changed, ...moved.flatMap(over)]));
    });
  });
}
