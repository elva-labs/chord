/**
 * Picking a session on another machine and choosing Open on from its
 * card both open the machine's project and select the session in it.
 *
 * Only the host knows which conversation and run belong to the token.
 * The same host guards a resume against a simultaneous start.
 */
import { tick } from "svelte";
import { continuing } from "$lib/continuing.svelte";
import { core, type ElsewhereSession, type SessionHereRow } from "$lib/core";
import { closeElsewhereIfMoved, elsewhere, showElsewhere } from "$lib/elsewhere.svelte";
import { dropKept, followHeldRun, handleOf } from "$lib/integrated.svelte";
import { openOnOf } from "$lib/openable";
import { atStart, readRelay } from "$lib/relay.svelte";
import { hostOf } from "$lib/remotePath";
import { byKey, close, followTerminal, reopened, sessions, type Session } from "$lib/sessions.svelte";
import { waitForHeldRun } from "$lib/sessionsHeld.svelte";
import { goTo, isOpen, openProject, workspace } from "$lib/workspace.svelte";

export const openOn = $state({
  /** Why opening failed, by token. */
  failed: {} as Record<string, string>,
});

/** A pick waits for discovery. A run that needs the user's attention
    always takes precedence over opening the machine. */
export function actionFor(one: ElsewhereSession): "wait" | "open" | "card" {
  const phase = continuing.runs[one.token]?.phase;
  if (phase === "running" || phase === "unsure") return "card";
  const kind = openOnOf(one)?.kind;
  if (kind === "looking") return "wait";
  return kind === "open" ? "open" : "card";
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
    const path = await openProject(held.project, "background");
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
      : `Couldn't open ${name}: ${why}. Try again, or continue here.`;
    showElsewhere(token, "card");
    return null;
  }
}

/** Test seam. */
export function resetOpenOn() {
  openOn.failed = {};
}
