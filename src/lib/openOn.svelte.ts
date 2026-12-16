/**
 * Opening another machine's session live from its card. Where the
 * session's machine lets other machines open it and the relay reaches it,
 * its card offers Open on that machine: the machine's copy of the project
 * opens here as any project on another machine does, and the session is
 * selected in it, as a live row.
 *
 * The account says which machine a session is on, by its machine id; the
 * relay's list of machines says whether that machine may be opened and
 * whether it is there now. The folder the session runs in on that
 * machine is read from the machine's own session store once it is
 * connected, which keeps each session's token with the project it is
 * listed under.
 */
import { adoptFrom } from "$lib/clients.svelte";
import { core, type ElsewhereSession, type RelayMachine, type RelayStanding } from "$lib/core";
import { closeElsewhere, showElsewhere } from "$lib/elsewhere.svelte";
import { apart, atStart, lastSeenLine, readRelay, relay } from "$lib/relay.svelte";
import { hostOf } from "$lib/remotePath";
import { ensureSessionStore } from "$lib/sessionStore";
import { resumePast } from "$lib/palette.svelte";
import { loadHistory, select, sessions, type HistoryEntry, type Session } from "$lib/sessions.svelte";
import { openProject, workspace } from "$lib/workspace.svelte";

/** What the card offers of opening the session on its machine:
    - `open`: the machine may be opened and is there, so Open on is the
      card's first way on;
    - `off`: it may be opened but cannot be now, so Open on stays off
      beside Continue here, with why in `line`;
    - `closed`: it does not let other machines open it, so there is no
      Open on, only `line`;
    - null while nothing is known of the machine: no Open on and no line. */
export type OpenOn =
  | { kind: "open"; name: string; device: string }
  | { kind: "off"; name: string; line: string }
  | { kind: "closed"; name: string; line: string };

export const openOn = $state({
  /** The token whose machine is being opened. */
  opening: null as string | null,
  /** Why opening failed, by token. */
  failed: {} as Record<string, string>,
});

/** "last seen 14:02" as the tail of a sentence. */
function seenTail(seconds: number, now: number): string {
  const seen = lastSeenLine(seconds, now);
  return `, ${seen[0].toLowerCase()}${seen.slice(1)}`;
}

/** What the card offers of opening `one` on its machine, from where the
    relay stands for the account and the machines it lists. */
export function openOnFor(
  one: ElsewhereSession,
  standing: RelayStanding,
  machines: RelayMachine[],
  now: number,
): OpenOn | null {
  if (one.machineId === "") return null;
  const machine = machines.find((listed) => listed.machine === one.machineId) ?? null;
  const named = one.machine ?? machine?.name ?? null;
  const name = named === null ? "another machine" : apart(named);
  const off = (line: string): OpenOn => ({ kind: "off", name, line });
  switch (standing.state) {
    case "connected":
      break;
    case "off":
      return off(`Opening machines through your Chord account is off for now, so ${name} can't be opened from here.`);
    case "blocked":
      return off(`Opening machines through your Chord account is paused, so ${name} can't be opened from here.`);
    case "upgrade":
      return off(`This Chord is too old to open machines through your account. Update it to open ${name}.`);
    default:
      return null;
  }
  if (machine === null) return null;
  switch (machine.state) {
    case "online":
      return machine.choosable ? { kind: "open", name, device: machine.device } : null;
    case "closed":
      return {
        kind: "closed",
        name,
        line: `${atStart(name)} doesn't let other machines open it. To open it from here, turn it on there: Settings › Remote machines › Let your other machines open this one.`,
      };
    case "asleep":
      return off(`${atStart(name)} is asleep${seenTail(machine.lastSeen, now)}. Open on ${name} comes back when it wakes.`);
    case "offline":
      return off(
        `${atStart(name)} is offline${seenTail(machine.lastSeen, now)}. Once it is on and Chord runs there, Open on ${name} comes back.`,
      );
    case "update":
      return off(`${atStart(name)} needs Chord updated before it can be opened from here.`);
    case "app_update":
      return off(`This Chord is too old to open ${name}. Update it to open ${name}.`);
  }
  return null;
}

/** What the card offers of opening `one` on its machine now. */
export function openOnOf(one: ElsewhereSession, now = Date.now()): OpenOn | null {
  return openOnFor(one, relay.standing, relay.machines, now);
}

/** The project on `host` its session store lists the session `token`
    under, with every conversation the store keeps for that token: one
    session holds several after a /clear or a resume. From what the window
    holds of that store. */
export function folderOn(host: string, token: string): { project: string; conversations: string[] } | null {
  let project: string | null = null;
  const conversations: string[] = [];
  for (const [conversation, kept] of Object.entries(sessions.tokens)) {
    if (kept.token !== token || hostOf(kept.project) !== host) continue;
    project ??= kept.project;
    if (kept.project === project) conversations.push(conversation);
  }
  return project === null ? null : { project, conversations };
}

/** Resumes the newest of `ids` the history of the project at `path`
    lists, as picking it under Earlier does. */
async function resumeThere(path: string, ids: string[]): Promise<Session | null> {
  await loadHistory(path);
  const newest = (sessions.history[path] ?? [])
    .filter((entry) => ids.includes(entry.id))
    .reduce<HistoryEntry | null>((best, entry) => (best === null || entry.modified > best.modified ? entry : best), null);
  return newest === null ? null : resumePast(path, newest);
}

/** Whether `host` runs one of `ids` as a session no other computer
    started, which its own window does: such a run is listed with nothing
    said of its start. */
async function ownWindowRuns(host: string, ids: string[]): Promise<boolean> {
  const running = await core()
    .remoteRunning(host)
    .catch(() => []);
  return running.some(
    (entry) => entry.kind === "integrated" && entry.about === null && entry.sessionId != null && ids.includes(entry.sessionId),
  );
}

/** The row of the session `token` under the project at `path`, if the
    window draws one. */
function rowOf(token: string, path: string): Session | null {
  return sessions.all.find((session) => session.token === token && session.project === path) ?? null;
}

/** Opens the machine of the other machine's session `one` through the
    relay, opens its project there, and selects the session in it. Answers
    the row selected, or null with why in `openOn.failed`. */
export async function openOnMachine(one: ElsewhereSession): Promise<Session | null> {
  const offered = openOnOf(one);
  if (offered === null || offered.kind !== "open" || openOn.opening !== null) return null;
  const token = one.token;
  const name = offered.name;
  openOn.opening = token;
  delete openOn.failed[token];
  try {
    const opened = await core().relayOpen(offered.device);
    void readRelay();
    await ensureSessionStore(`${opened.host}/`);
    const folder = folderOn(opened.host, token);
    if (folder === null) throw new Error(`${atStart(name)} doesn't list this session in any of its projects`);
    const path = await openProject(folder.project);
    if (path === null) throw new Error(workspace.error ?? `${atStart(name)} couldn't open its project`);
    await adoptFrom(opened.host);
    // A session another computer runs there is its row by now. One that
    // machine's own window holds open is not taken up, so as not to run it
    // twice; any other is taken up from the machine's history.
    let row = rowOf(token, path);
    let why = `${atStart(name)}'s project is open here, but this session is not among its sessions.`;
    if (row === null) {
      if (await ownWindowRuns(opened.host, folder.conversations)) {
        why = `${atStart(name)}'s project is open here, but this session is open in ${name}'s own window, which can't be joined from here. Close it there and open it again, or continue here.`;
      } else {
        row = await resumeThere(path, folder.conversations);
      }
    }
    if (row === null) {
      // The project stays open; the card comes back to say so.
      openOn.failed[token] = why;
      showElsewhere(token);
      return null;
    }
    select(row.key);
    closeElsewhere();
    return row;
  } catch (error) {
    const why = String(error).replace(/^Error: /, "");
    openOn.failed[token] = `Couldn't open ${name}: ${why}. Try again, or continue here.`;
    return null;
  } finally {
    openOn.opening = null;
  }
}

/** Test seam. */
export function resetOpenOn() {
  openOn.opening = null;
  openOn.failed = {};
}
