/**
 * Keeps what plugins know of a session in step with the window: what its
 * row reads as, the id the session that started it goes by, and the id its
 * row went by right before. All are said as a session starts, and can
 * change while it runs: the user or the agent names it, or its starter or
 * the session itself takes another id, going on from its notes as a fresh
 * conversation, going back to before its first message, or resuming
 * whole the conversation it went on from. The window says what changed,
 * and the core tells the plugins.
 *
 * What is said counts only once the core there takes it. What does not land
 * is said again: once its machine is back, once the session runs anew, so
 * the core knows it, and with whatever changes next.
 */

import { untrack } from "svelte";
import { conductor } from "$lib/conductor.svelte";
import { core, type SessionNews } from "$lib/core";
import { takesOverFrom } from "$lib/goingOn.svelte";
import { handleOf } from "$lib/integrated.svelte";
import { reconnect } from "$lib/reconnect.svelte";
import { hostOf } from "$lib/remote.svelte";
import { byToken, isLive, originOf, rowName, sessions, type Session } from "$lib/sessions.svelte";

/** What is to be said of one session. `run` is the run it is said of, the
    core's id for it: a new one is told afresh. */
interface Told {
  project: string;
  run: string | null;
  news: SessionNews;
}

/** The id a row went by right before the one it goes by now, by its key. */
interface Moved {
  id: string;
  from: string;
}

/** What is said of each running session now, by its row's key. A row
    whose id changed while the window watched it continues from the id it
    had right before; any other from the one its run takes over from. */
function running(moves: ReadonlyMap<string, Moved>): Map<string, Told> {
  const now = new Map<string, Told>();
  for (const session of sessions.all) {
    if (session.status !== "running" || session.id === null) continue;
    const { starter } = originOf(session);
    const moved = moves.get(session.key);
    const continues = moved?.id === session.id ? moved.from : takesOverFrom(session.key, session.id);
    now.set(session.key, {
      project: session.project,
      run: session.ptyId ?? handleOf(session.key),
      news: {
        id: session.id,
        name: rowName(session),
        ...(starter === undefined ? {} : { starter }),
        ...(continues === null ? {} : { continues }),
      },
    });
  }
  return now;
}

/** Whether the session with this id runs, or is about to. */
function runs(id: string): boolean {
  return sessions.all.some((row) => row.id === id && isLive(row));
}

/** The `continues` of a session no row runs. */
function continuesOf(id: string): { continues?: string } {
  const from = takesOverFrom(null, id);
  return from === null ? {} : { continues: from };
}

/** What is said of the sessions `starter` started that are not running,
    each under the starter's id as it is now. */
function over(starter: Session): Told[] {
  const id = starter.id;
  if (id === null || byToken(starter.token)?.key !== starter.key) return [];
  return (conductor.started[starter.token] ?? [])
    .filter((entry) => !runs(entry.id))
    .map((entry) => ({
      project: entry.project,
      run: null,
      news: {
        id: entry.id,
        name: sessions.names[entry.id] ?? entry.name,
        starter: id,
        ...continuesOf(entry.id),
        ended: {
          cwd: entry.worktree ?? entry.project,
          ...(entry.worktree === null ? {} : { madeWorktree: true }),
        },
      },
    }));
}

/**
 * Says each running session's name, its starter and the id its row went by
 * before as any of them changes, and, when a session's own id changes, says
 * the sessions it started that have ended under the new one. Called once by
 * the page; the function it returns stops the watching.
 */
export function tellPluginsOfSessions(): () => void {
  /** What the core took last of each running session, by its row's key. */
  const landed = new Map<string, string>();
  /** What is on its way of each, by the same key. */
  const going = new Map<string, { words: string }>();
  /** The ended sessions still to be said, by id, until the core takes
      them. */
  const owed = new Map<string, Told & { asked: boolean }>();
  const ids = new Map<string, string>();
  /** The id each row went by before its last change of id, by its key. */
  const moves = new Map<string, Moved>();
  // One call at a time for a project, so a later name never lands before
  // an earlier one.
  const last = new Map<string, Promise<void>>();

  /** One session in a call, and what becomes of it. */
  interface Saying {
    told: Told;
    settle: (took: boolean) => void;
  }

  function sayRunning(key: string, told: Told): Saying | null {
    const words = JSON.stringify(told);
    if ((going.get(key)?.words ?? landed.get(key)) === words) return null;
    const asked = { words };
    going.set(key, asked);
    landed.delete(key);
    return {
      told,
      settle: (took) => {
        // Said since in other words, or no longer running.
        if (going.get(key) !== asked) return;
        going.delete(key);
        if (took) landed.set(key, words);
      },
    };
  }

  function sayOver(id: string, told: Told & { asked: boolean }): Saying | null {
    if (told.asked) return null;
    told.asked = true;
    return {
      told,
      settle: (took) => {
        told.asked = false;
        if (took && owed.get(id) === told) owed.delete(id);
      },
    };
  }

  function say(all: Saying[]) {
    const byProject = new Map<string, Saying[]>();
    for (const one of all) byProject.set(one.told.project, [...(byProject.get(one.told.project) ?? []), one]);
    for (const [project, saying] of byProject) {
      const said = (last.get(project) ?? Promise.resolve())
        .then(() => core().pluginSessionsTold(project, saying.map(({ told }) => told.news)))
        // A machine that cannot be reached takes nothing, nor does one
        // whose Chord does not know the call.
        .catch((): string[] => [])
        .then((taken) => {
          for (const { told, settle } of saying) settle(taken.includes(told.news.id));
        });
      last.set(project, said);
    }
  }

  return $effect.root(() => {
    $effect(() => {
      const away = new Set(Object.keys(reconnect.hosts));
      const reached = (told: Told) => {
        const host = hostOf(told.project);
        return host === null || !away.has(host);
      };
      const moved: Session[] = [];
      const keys = new Set<string>();
      for (const session of sessions.all) {
        keys.add(session.key);
        if (session.id === null) continue;
        const before = ids.get(session.key);
        if (before !== undefined && before !== session.id) {
          moved.push(session);
          moves.set(session.key, { id: session.id, from: before });
        }
        ids.set(session.key, session.id);
      }
      for (const key of [...ids.keys()]) if (!keys.has(key)) ids.delete(key);
      for (const key of [...moves.keys()]) if (!keys.has(key)) moves.delete(key);
      const now = running(moves);
      untrack(() => {
        for (const told of moved.flatMap(over)) owed.set(told.news.id, { ...told, asked: false });
        const due: (Saying | null)[] = [];
        for (const key of new Set([...landed.keys(), ...going.keys()]))
          if (!now.has(key)) {
            landed.delete(key);
            going.delete(key);
          }
        for (const [key, told] of now) {
          if (reached(told)) due.push(sayRunning(key, told));
          else {
            // The machine may come back with another core, which knows
            // only what it is told then.
            landed.delete(key);
            going.delete(key);
          }
        }
        for (const [id, told] of owed) {
          // One that runs again is said with the running ones.
          if (runs(id)) owed.delete(id);
          else if (reached(told)) due.push(sayOver(id, told));
          else if (told.asked) owed.set(id, { ...told, asked: false });
        }
        say(due.filter((saying) => saying !== null));
      });
    });
  });
}
