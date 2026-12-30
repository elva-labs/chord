/**
 * The other computers on a machine.
 *
 * Several Chord apps, each on a computer of its own, may be connected to
 * one machine at once, all of them the same user. Each may act on any
 * session there; the machine orders what they do and tells every window.
 * This window shows what another computer did by its name, "from studio",
 * and nothing where it was done here.
 *
 * A session or terminal another computer started on the machine shows
 * here as an ordinary row, unread until opened, under its project where
 * this window has that project open. Projects made by a phone open in the background.
 * The row is kept on record like the window's own, so the next start
 * takes it up again. A run another computer started again, as a setting
 * that needs a restart does, is followed by the row that holds its token.
 */

import { SvelteSet } from "svelte/reactivity";
import { core, type About, type By, type ClientsNews, type RunningEntry } from "$lib/core";
import { clients, heardSized, here, resetSizes } from "$lib/computers.svelte";
import { followElsewhere, handleOf, reattach } from "$lib/integrated.svelte";
import { touch } from "$lib/projects.svelte";
import { hostOf } from "$lib/remote.svelte";
import { isDetached, reopened, sessions, takeUpTerminal, takingUpPty, type Session } from "$lib/sessions.svelte";
import { takeUp as takeUpShell, takingUpShell, terminals } from "$lib/terminals.svelte";
import { isOpen, openProject, workspace } from "$lib/workspace.svelte";

export { clients, elsewhere, othersNamed, othersOn, sizedElsewhere } from "$lib/computers.svelte";

/** Takes in which computers are connected to a machine. */
export function heardClients(news: ClientsNews) {
  clients.byHost[news.host] = news.clients;
}

/** A computer's start of a session or a terminal: one this window has no
    row for, in a project it has open, becomes a row taken up from the
    machine; one whose token a row holds is that row's run started again,
    which the row follows. What this window started, and what says nothing
    of itself, is left alone, and so is a start a machine told of a
    project on another machine than itself. Says what it did. */
export function adopt(entry: RunningEntry): "adopted" | "relinked" | null {
  const about = entry.about;
  if (about === null || here(entry.startedBy)) return null;
  const project = about.project;
  if (!machineReady(project === undefined ? null : hostOf(project))) return null;
  if (project === undefined || !isOpen(project)) return null;
  const runOn = hostOf(entry.id);
  if (runOn !== null && runOn !== hostOf(project)) return null;
  if (entry.kind === "integrated") return adoptSession(entry.id, project, about, entry.sessionId ?? null);
  if (about.kind === "shell") return adoptShell(entry.id, project, about);
  if (about.kind === "terminal") return adoptTerminal(entry.id, project, about, entry.sessionId ?? null);
  return null;
}

/** The row a run belongs to. Two rows can have one token, the session's own
    and one opened by hand, so a run that names its conversation is the row's
    that has it. A conversation no row has is one the session's own went on
    to. Only a run that names none goes by its token alone, to the session's
    own row first, as the core has it. */
function holderOf(handle: string, project: string, token: string, id: string | null): Session | undefined {
  const rows = sessions.all.filter((session) => session.token === token && session.project === project);
  const own = rows.find((session) => !isDetached(session));
  return rows.find((session) => handleOf(session.key) === handle)
    ?? (id === null ? undefined : rows.find((session) => session.id === id))
    ?? own
    ?? (id === null || rows[0]?.id === null ? rows[0] : undefined);
}

function adoptSession(
  handle: string,
  project: string,
  about: About,
  conversation: string | null,
): "adopted" | "relinked" | null {
  if (about.agent === undefined || about.token === undefined) return null;
  const id = conversation ?? about.id ?? null;
  const holding = holderOf(handle, project, about.token, id);
  if (holding !== undefined) {
    const was = handleOf(holding.key);
    if (was === handle) return null;
    if (was === null && holding.status !== "running") {
      void reattach(holding.key, handle, true, { following: true });
      return "adopted";
    }
    // Started again elsewhere: the row follows the new run, laid again.
    void followElsewhere(holding.key, handle);
    return "relinked";
  }
  // A phone start has a fresh token even before the agent names the conversation.
  if (id === null ? !about.phoneStart : sessions.all.some((session) => session.id === id)) return null;
  const row = reopened(
    project,
    id,
    about.agent,
    about.startIn ?? null,
    about.model ?? null,
    about.account ?? null,
    "integrated",
    null,
    true,
    about.token,
  );
  row.unread = true;
  void reattach(row.key, handle, true, { following: true });
  return "adopted";
}

function adoptTerminal(
  ptyId: string,
  project: string,
  about: About,
  conversation: string | null,
): "adopted" | null {
  if (about.agent === undefined) return null;
  const shown = sessions.all.some((session) => session.ptyId === ptyId || takingUpPty(session.key) === ptyId);
  if (shown) return null;
  const id = conversation ?? about.id ?? null;
  if (id !== null && sessions.all.some((session) => session.id === id)) return null;
  const row = reopened(
    project,
    id,
    about.agent,
    about.startIn ?? null,
    about.model ?? null,
    about.account ?? null,
    "terminal",
    null,
    true,
    about.token ?? null,
  );
  row.following = hostOf(project) !== null;
  row.unread = true;
  takeUpTerminal(row.key, ptyId);
  return "adopted";
}

function adoptShell(ptyId: string, project: string, about: About): "adopted" | null {
  const shown = terminals.all.some((shell) => shell.ptyId === ptyId || takingUpShell(shell.key) === ptyId);
  if (shown) return null;
  const owner =
    about.owner === null || about.owner === undefined
      ? null
      : (sessions.all.find((session) => session.id === about.owner) ?? null);
  takeUpShell({ project, session: owner?.key ?? null }, ptyId);
  return "adopted";
}

/** Whether the window knows itself and has brought back its local rows.
    Each remote machine is gated separately while its own rows return. */
let following = false;
let machineReady = (_host: string | null) => true;

/** Asks a machine what runs there and takes up what another computer
    started in the projects open here. */
export async function adoptFrom(host: string | null) {
  if (!following || !machineReady(host)) return;
  const running = await core()
    .remoteRunning(host)
    .catch(() => []);
  for (const entry of running) adopt(entry);
}

/** Follows the other computers for as long as the window is open: who is
    connected, whose window each terminal is sized for, what they start,
    and each machine a project here is on as
    it is reached or opened. `ready` settles once local rows are back.
    Each machine waits for its own project arrivals and rows; projects
    found offline hold nothing else up. */
export async function followClients(
  ready: Promise<unknown>,
  arrivals: () => ReadonlyMap<string, Promise<void>> = () => new Map(),
): Promise<() => void> {
  clients.me = await core()
    .remoteClient()
    .catch(() => null);
  await ready.catch(() => {});
  const pending = new SvelteSet(arrivals().keys());
  machineReady = (host) => ![...pending].some(
    (path) => hostOf(path) === host && !workspace.offline.includes(path),
  );
  for (const [path, arrived] of arrivals()) {
    const settled = () => { pending.delete(path); };
    void arrived.then(settled, settled);
  }
  const offs = await Promise.all([
    core().onPhoneProject(async (path) => {
      if (isOpen(path)) return;
      const opened = await openProject(path, "background");
      if (opened !== null) touch(opened);
    }),
    core().onClients(heardClients),
    core().onPtySized(heardSized),
    core().onStarted((entry) => {
      if (following) adopt(entry);
    }),
  ]);
  following = true;
  // Each machine a project open here is on, once, and again as another
  // of its projects opens.
  const asked = new Set<string>();
  const stop = $effect.root(() => {
    $effect(() => {
      for (const project of workspace.open) {
        const host = hostOf(project.path);
        if (asked.has(project.path) ||
            !isOpen(project.path) || !machineReady(host)) continue;
        asked.add(project.path);
        void adoptFrom(host);
      }
    });
  });
  return () => {
    following = false;
    for (const off of offs) off();
    stop();
  };
}

/** Test seam: `follow` makes the window follow the other computers
    without listening. */
export function resetClients(me: By | null = null, follow = false) {
  clients.me = me;
  clients.byHost = {};
  resetSizes();
  following = follow;
  machineReady = () => true;
}
