/**
 * Picking a session on another machine opens the machine's project and
 * selects the session in it.
 *
 * Only the host knows which conversation and run belong to the token.
 * The same host guards a resume against a simultaneous start.
 */
import { tick } from "svelte";
import { onItsWay } from "$lib/continuing.svelte";
import { core, type ElsewhereSession, type RelayMachine, type RelayStanding, type SessionHereRow } from "$lib/core";
import { closeElsewhereIfMoved, elsewhere, host, leaveHosted, showElsewhere } from "$lib/elsewhere.svelte";
import { dropKept, followHeldRun, handleOf } from "$lib/integrated.svelte";
import { apart, atStart, lastSeenLine, readRelay, relay } from "$lib/relay.svelte";
import { hostOf } from "$lib/remotePath";
import { byKey, close, followTerminal, reopened, sessions, type Session } from "$lib/sessions.svelte";
import { waitForHeldRun } from "$lib/sessionsHeld.svelte";
import { goTo, isOpen, openProject, workspace } from "$lib/workspace.svelte";

/** Whether the session can be opened on its machine:
    - `looking`: the relay is still finding out;
    - `open`: the machine may be opened and is there;
    - `off`: it may be opened but cannot be now, with why in `line`, and
      in one `word` where it sleeps or is offline;
    - `closed`: it does not let other machines open it, with how to change
      that in `tip`;
    - null while nothing is known of the machine. */
export type OpenOn =
  | { kind: "looking"; name: string }
  | { kind: "open"; name: string; device: string }
  | { kind: "off"; name: string; line: string; tip: string | null; word?: "Asleep" | "Offline" }
  | { kind: "closed"; name: string; line: string; tip: string };

export const openOn = $state({
  /** Why opening failed, by token. */
  failed: {} as Record<string, string>,
});

/** Whether to open `one` on its machine, from where the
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
  const off = (line: string, tip: string | null = null) => ({ kind: "off" as const, name, line, tip });
  switch (standing.state) {
    case "starting":
    case "connecting":
      return { kind: "looking", name };
    case "connected":
      break;
    case "off":
      return off(`${atStart(name)} cannot be opened from here for now.`, "Opening machines through your Chord account is off.");
    case "blocked":
      return off(`${atStart(name)} cannot be opened from here for now.`, "Opening machines through your Chord account is paused.");
    case "upgrade":
      return off(`Update Chord on this machine to open ${name}.`);
    default:
      return null;
  }
  // A device can still be waiting to identify its machine.
  const looking = (row: RelayMachine) => row.looking || row.state === "looking";
  if (machine ? looking(machine) : machines.some((row) => row.machine === null && looking(row)))
    return { kind: "looking", name };
  if (machine === null) return null;
  switch (machine.state) {
    case "online":
      return machine.choosable ? { kind: "open", name, device: machine.device } : null;
    case "closed":
      return {
        kind: "closed",
        name,
        line: `${atStart(name)} is not open to your other machines.`,
        tip: `To open it from here, turn it on there: Settings › Remote machines › Let your other machines open this one.`,
      };
    case "asleep":
      return { ...off(`${atStart(name)} is asleep.`, lastSeenLine(machine.lastSeen, now)), word: "Asleep" };
    case "offline":
      return { ...off(`${atStart(name)} is offline.`, lastSeenLine(machine.lastSeen, now)), word: "Offline" };
    case "update":
      return off(`${atStart(name)} needs a newer Chord.`);
    case "app_update":
      return off(`Update Chord on this machine to open ${name}.`);
  }
  return null;
}

/** Whether to open `one` on its machine now. */
export function openOnOf(one: ElsewhereSession, now = Date.now()): OpenOn | null {
  return openOnFor(one, relay.standing, relay.machines, now);
}

/** A pick waits for discovery. A session on its way here is shown with its
    line, and one whose machine is out of reach with why. */
export function actionFor(one: ElsewhereSession): "wait" | "open" | "still" {
  if (onItsWay(one.token)) return "still";
  const kind = openOnOf(one)?.kind;
  if (kind === "looking") return "wait";
  return kind === "open" ? "open" : "still";
}

/** The terminal view supplies the grid and attaches to the pty while the
    opening line stays in front. A missing pty must not wake a new run. */
async function terminalReady(row: Session, run: string): Promise<boolean> {
  if (row.status !== "running" && row.status !== "starting") {
    if (row.status !== "dormant") {
      // Unmount the view of a terminal that ended before attaching again.
      row.status = "dormant";
      await tick();
      if (byKey(row.key) !== row) return false;
    }
    followTerminal(row, run);
  }
  if (row.status === "starting") {
    await new Promise<void>((resolve) => {
      const stop = $effect.root(() => {
        $effect(() => {
          if (byKey(row.key)?.status === "starting") return;
          queueMicrotask(stop);
          resolve();
        });
      });
    });
  }
  return byKey(row.key)?.ptyId === run && row.status === "running";
}

/** A project opening here can also bring in a row through the host's
    list of runs. Both paths use the same row and the same snapshot. */
async function followHeld(path: string, held: SessionHereRow, run: string): Promise<Session> {
  const terminal = held.terminal;
  const existing = sessions.all.find((row) =>
    row.project === path && row.token === held.token && (terminal || row.kind === "integrated"),
  );
  const row = existing ?? reopened(
    path, held.conversation, held.harness, held.cwd, held.model, held.harnessAccount,
    terminal ? "terminal" : "integrated", null, true, held.token,
  );
  if (!existing) {
    row.title = held.title ?? row.title;
    row.profile = held.profile;
    row.unread = held.unread;
  }
  if (terminal) {
    if (!await terminalReady(row, run)) {
      if (!existing && row.ptyId === null) close(row.key, true);
      throw new Error("the terminal could not be opened");
    }
    return row;
  }
  const how = await followHeldRun(row, run, held.conversation, held.run !== null);
  if (how !== "up" || handleOf(row.key) !== run) {
    // A row made only for a failed attachment must never wake as a
    // separate run. Closing it must leave the host's run alone.
    if (!existing && handleOf(row.key) === null) {
      dropKept(row.key);
      close(row.key, true);
    }
    throw new Error(how === "gone" ? "the session ended while opening" : "the live conversation could not be read");
  }
  return row;
}

/** Opens the machine of the other machine's session `one` through the
    relay, opens its project there, and selects the session in it. Answers
    the row selected, or null with why in `openOn.failed`. */
export async function openOnMachine(one: ElsewhereSession): Promise<Session | null> {
  const offered = openOnOf(one);
  if (offered?.kind !== "open") return null;
  const token = one.token;
  const name = offered.name;
  showElsewhere(token, "opening");
  // Each pick has its own identity, even when the same row is picked again.
  const at = elsewhere.at;
  const current = () => {
    closeElsewhereIfMoved();
    return elsewhere.at === at;
  };
  delete openOn.failed[token];
  let path: string | null = null;
  try {
    const opened = await core().relayOpen(offered.device);
    if (!current()) return null;
    void readRelay();
    const { rows } = await core().sessionsHeld(opened.host);
    if (!current()) return null;
    let held = rows.find((row) => row.token === token);
    if (!held) throw new Error(`${atStart(name)} no longer lists this session`);
    if (hostOf(held.project) !== opened.host) throw new Error("the project is on another machine");
    if (held.terminal && held.run === null)
      throw new Error(`this terminal session needs to be started on ${name}`);
    // The project is opened for this session alone, whose row stays where
    // it is, unless the user has it open already.
    if (!isOpen(held.project)) host(held.project);
    path = await openProject(held.project, "background");
    if (!current()) return null;
    if (path === null) throw new Error(workspace.error ?? `${atStart(name)} couldn't open its project`);
    let run = held.run;
    if (run === null) {
      if (!held.conversation) throw new Error("the session has no conversation to resume");
      try {
        run = (await core().sessionsHeldResume(path, token)).id;
      } catch (error) {
        if (!current()) return null;
        if (!/runs already|being started again|session already running:/.test(String(error))) throw error;
        const started = await waitForHeldRun(opened.host, held.project, token);
        if (!started) throw new Error("the session is still starting");
        held = started;
        run = held.run;
      }
      if (!current()) return null;
    }
    if (!isOpen(path) || !run?.startsWith(`${opened.host}#`)) throw new Error("the session is no longer available");
    const row = await followHeld(path, held, run);
    if (!current()) return null;
    goTo(row.key);
    return row;
  } catch (error) {
    if (!current()) return null;
    const why = String(error).replace(/^Error: /, "");
    openOn.failed[token] = why.startsWith("no such method")
      ? `${atStart(name)} needs Chord updated before its sessions can be opened from here.`
      : `Couldn't open ${name}: ${why}.`;
    showElsewhere(token, "still");
    return null;
  } finally {
    // A pick given up leaves no project behind that no row leads to; one
    // that is opening now may be opening the same project.
    if (elsewhere.at?.mode !== "opening") leaveHosted(path);
  }
}

/** Picks up a session opened live on its machine again once a move of it
    here stopped, since the machine ended its run to let it go. */
export async function reattach(one: ElsewhereSession): Promise<void> {
  const row = sessions.all.find((session) => session.token === one.token && hostOf(session.project) !== null);
  const offered = openOnOf(one);
  if (row === undefined || offered?.kind !== "open") return;
  try {
    const opened = await core().relayOpen(offered.device);
    const held = (await core().sessionsHeld(opened.host)).rows.find((each) => each.token === one.token);
    if (held === undefined || (held.terminal && held.run === null)) return;
    const run = held.run ?? (await core().sessionsHeldResume(row.project, one.token)).id;
    if (byKey(row.key) === row && handleOf(row.key) !== run && row.ptyId !== run) await followHeld(row.project, held, run);
  } catch {
    // The row says that its session stopped, and offers to resume it.
  }
}

/** Test seam. */
export function resetOpenOn() {
  openOn.failed = {};
}
