/**
 * Each session the window holds reports its run, model, status, pending requests
 * and the choices another device needs to resume it.
 *
 * Read marks are shared. A session another device read is marked read
 * here, unless it had a turn after the one the mark names. A session of a
 * project on another machine read here is marked read there, the mark
 * naming its last turn as that machine last told it, by that machine's
 * clock; and one that machine says was read there is marked read here.
 */

import { gateId, type Card } from "$lib/desktopQuestions.svelte";
import { asksFor, cancelled, requested } from "$lib/secrets.svelte";
import { core, type RunState, type SessionHereRow, type SessionsHeldChanges } from "$lib/core";
import { runs, stepNow, workingOf } from "$lib/runs.svelte";
import { memberWords, stepOf, waitingOnYou } from "$lib/runSteps";
import { pendingBriefingFrom } from "$lib/goingOn.svelte";
import { inEarlier } from "$lib/earlier.svelte";
import { drawnIn, isActive } from "$lib/projects.svelte";
import { onScreen } from "$lib/workspace.svelte";
import { changedWait } from "$lib/presence.svelte";
import { sharedStarter } from "$lib/senders.svelte";
import { hostOf } from "$lib/remotePath";
import { holderOf } from "$lib/rowHolding";
import { elsewhere, rowOf } from "$lib/elsewhere.svelte";
import { effortNow, linkFor, followHeldRun, linkOf, modeNow, readsOnlyNext, runIdOf, waitsFor, waitsOn } from "$lib/integrated.svelte";
import { byKey, byToken, closeHere, checkRestoredWaiting, knownActive, lastActive, markRead, markUnread, rowOfToken, rowStarter, sessions, type Session } from "$lib/sessions.svelte";

/** The tokens of sessions of projects on other machines marked read here
    because their machine said so, which are not sent back to it. */
const heard = new Set<string>();

/** Each session of another machine as that machine last told it, by
    `theirKey`: when it last had a turn, by that machine's clock or null where it
    did not say, and whether it was unread there. */
const theirs = new Map<string, { lastTurn: number | null; unread: boolean }>();

function theirKey(host: string, token: string): string {
  return `${host} ${token}`;
}

/** Whether each project with a session drawn under it stands under
    Inactive. One not in use whose history is unread is left out, as the
    pane leaves it out. */
const inactive = $derived.by(() => {
  const current = onScreen();
  const found = new Map<string, boolean>();
  for (const path of new Set(sessions.all.map(drawnIn))) {
    const active = isActive(path, current, elsewhere.now);
    if (active || sessions.history[path] !== undefined) found.set(path, !active);
  }
  return found;
});

/** A member need not have an open conversation to share the lead's run. */
const memberRuns = $derived.by(() => {
  const members = new Map<string, RunState>();
  for (const [key, state] of Object.entries(runs.of)) {
    if (state == null || state.run.lead !== byKey(key)?.token) continue;
    for (const member of state.members ?? []) members.set(member.token, state);
  }
  return members;
});

/** What the core is told of a session this window holds. */
export function heldRowOf(session: Session): SessionHereRow {
  const row = rowOf(session);
  const team = memberRuns.get(session.token) ?? runs.of[session.key];
  const step = team && stepNow(team);
  const working = team && workingOf(team);
  const active = working && (working.lead || team?.members?.some(m => working.member(m.agent)));
  const briefingFrom = pendingBriefingFrom(session);
  const owner = rowStarter(session);
  const folder = linkOf(session.key)?.trustPlace;
  const approval = session.needsUser && team && waitingOnYou(team) !== null;
  return {
    ...row,
    ...(!hostOf(session.project) && asksFor(session.token).length ? {
      secretAsks: asksFor(session.token).map(({ request: { id, name, why } }) => ({ id, name, why })),
    } : {}),
    ...(session.status === "failed" ? {
      startError: session.error || "The session could not start.",
      trustGate: folder ? gateId(folder) : undefined,
      needsTrust: linkOf(session.key)?.untrusted === true,
      lastLine: session.error,
    } : {}),
    ...(team && working ? {
      teamStep: active || step === "done" ? step : null,
      teamWords: memberWords(team, step ?? stepOf(team, working), session.token, row.running),
    } : {}),
    ...(briefingFrom ? { briefingFrom } : {}),
    ...(session.status !== "failed" && (session.note || session.notice) ? { lastLine: session.note ?? session.notice } : {}),
    detached: session.detached,
    starter: owner === null ? null : sharedStarter(row.starter ?? owner),
    run: runIdOf(session),
    model: session.runsOn ?? session.model,
    mode: modeNow(session),
    unread: session.unread,
    ...(session.unread ? {} : { seenTurn: session.seenTurn }),
    ...(inEarlier(session, knownActive(session) ?? 0) ? { earlier: true } : {}),
    inactive: inactive.get(drawnIn(session)),
    terminal: session.kind !== "integrated",
    waits: session.status === "failed" ? (linkOf(session.key)?.untrusted ? "permission" : null) : approval ? null : waitsOn(session),
    waitsFor: session.status === "failed" ? session.error : approval ? null : waitsFor(session),
    effort: effortNow(session),
    profile: session.profile,
    readsOnly: readsOnlyNext(session),
  };
}

/** Marks read each session another device read, as the core of the
    machine it runs on says, unless it had a turn after the one the mark
    names by that machine's clock, and each session of another machine
    that machine says was read there. Answers the way to stop. */
export async function followReadMarks(): Promise<() => void> {
  const stops: (() => void)[] = [];
  try {
    stops.push(
      await core().onSessionsHeldRead(({ token, turn, host }) => {
        const session = rowOfToken(token, (row) => hostOf(row.project) === (host ?? null));
        if (session === undefined) return;
        if (turn !== null && turn !== undefined && (lastTurnOf(session, host) ?? turn) > turn) return;
        readHere(session);
      }),
    );
    stops.push(await core().onSessionsHeldUnread(({ token, host }) => {
      const session = rowOfToken(token, (row) => hostOf(row.project) === (host ?? null));
      if (session) markUnread(session.key);
    }));
    stops.push(await core().onSessionsHeld(heardFrom));
    stops.push(
      await core().onRemoteState((news) => {
        if (news.state === "connected" && !news.resumed) {
          forget(news.host);
          for (const row of sessions.all) if (hostOf(row.project) === news.host) refreshQuestions(row);
        }
      }),
    );
    stops.push(await core().onChildStopped(request => {
      const row = byToken(request.token);
      if (!request.host && row && !hostOf(row.project) && row.project === request.project &&
          row.id === request.conversation && rowStarter(row) !== null && sharedStarter(rowStarter(row)!) === request.starter &&
          (!runIdOf(row) || runIdOf(row) === request.run)) closeHere(row.key);
    }));
  } catch {
    // A core that cannot tell leaves the marks unshared.
  }
  return () => stops.forEach((stop) => stop());
}

/** When a session last had a turn, by the clock of the machine it runs on:
    this one's, or as `host` last told it, null where it did not. */
function lastTurnOf(session: Session, host: string | undefined): number | null {
  if (host === undefined) return lastActive(session);
  return theirs.get(theirKey(host, session.token))?.lastTurn ?? null;
}

/** Drops what `host` told of its sessions, where what it said while this
    window was away was not all sent, so a turn it did not tell is never
    taken for the last. */
function forget(host: string) {
  for (const key of theirs.keys()) if (key.startsWith(theirKey(host, ""))) theirs.delete(key);
}

const starting = new Set<(row: SessionHereRow) => void>();

/** A host that refused a simultaneous start can still be waiting for
    its window to report the run. Read once for a report that beat the
    refusal, and listen for one that follows it. */
export function waitForHeldRun(host: string, project: string, token: string): Promise<SessionHereRow | null> {
  return new Promise((resolve) => {
    const finish = (row: SessionHereRow | null) => {
      clearTimeout(timer);
      starting.delete(accept);
      resolve(row);
    };
    const accept = (row: SessionHereRow) => {
      if (row.token === token && row.project === project && row.run && hostOf(row.run) === host)
        finish(row);
    };
    const timer = setTimeout(() => finish(null), 3000);
    starting.add(accept);
    void core().sessionsHeld(host).then(({ rows }) => rows.forEach(accept), () => finish(null));
  });
}

/** Observe replacements and withdrawals even before the project has a row. */
const observers = new Set<(changes: SessionsHeldChanges) => void>();
export function observeHeld(host: string, token: string) {
  let latest: SessionHereRow | null | undefined;
  const receive = (news: SessionsHeldChanges) => {
    if (news.host !== host) return;
    if (news.gone.includes(token)) latest = null;
    latest = news.rows.find(row => row.token === token) ?? latest;
  };
  observers.add(receive);
  return {
    read: (snapshot?: SessionHereRow) => latest === undefined ? snapshot : latest,
    stop: () => observers.delete(receive),
  };
}

const refreshing = new WeakMap<Session, object>();
/** An update that came while reading wins over the snapshot. */
export function refreshQuestions(row: Session) {
  const host = hostOf(row.project);
  if (!host || row.kind !== "integrated") return;
  const generation = {};
  refreshing.set(row, generation);
  const previous = row.questionRow;
  void core().sessionsHeld(host).then(({ rows }) => {
    if (refreshing.get(row) !== generation || byKey(row.key) !== row || row.questionRow !== previous) return;
    const held = rows.find(one => one.token === row.token && one.project === row.project);
    if (held) takeQuestions(row, held);
    else if (previous) heardFrom({ host, rows: [], gone: [row.token] });
  }).catch(() => {});
}

/** The same cards arrive with the opening snapshot and later changes. */
export function takeQuestions(session: Session, held: SessionHereRow) {
  refreshing.delete(session);
  const gate = held.desktopQuestions?.find(q => q.kind === "folder" && q.session === held.token)?.card as Card | undefined;
  const previous = session.questionRow;
  session.questionRow = held;
  if (session.fromMachineList) session.fromMachineList = held;
  if (held.needsTrust && !held.run) {
    const link = linkFor(session.key);
    link.untrusted = !!gate && "folder" in gate;
    if (gate && "folder" in gate) link.trustPlace = gate.folder;
    session.status = "failed";
    session.error = held.startError ?? "The folder is not trusted yet.";
  } else if (previous?.needsTrust) {
    linkFor(session.key).untrusted = false;
    session.error = held.startError ?? null;
  }
  for (const ask of held.secretAsks ?? [])
    requested({ ...ask, session: held.token, cwd: held.project });
  for (const ask of previous?.secretAsks ?? [])
    if (!held.secretAsks?.some(one => one.id === ask.id)) cancelled(ask.id);
}

/** Takes what another machine says of the sessions it holds: when each
    last had a turn, and which were read there since they were unread. A
    machine that keeps no unread, such as one with no window, never marks
    one read this way. */
function heardFrom({ rows, gone, host }: SessionsHeldChanges) {
  for (const receive of observers) receive({ rows, gone, host });
  if (host !== undefined) {
    for (const token of gone) {
      theirs.delete(theirKey(host, token));
      const row = rowOfToken(token, s => hostOf(s.project) === host);
      if (row) {
        refreshing.delete(row);
        for (const ask of row.questionRow?.secretAsks ?? []) cancelled(ask.id);
        if (row.questionRow?.needsTrust) closeHere(row.key);
        else {
          row.questionRow = undefined;
          row.fromMachineList = undefined;
        }
      }
    }
  }
  for (const row of rows) {
    if (host && hostOf(row.project) === host) for (const accept of starting) accept(row);
    changedWait(host ?? null, row.token);
    const key = host === undefined ? null : theirKey(host, row.token);
    const was = key === null ? undefined : theirs.get(key);
    if (key !== null) theirs.set(key, { lastTurn: row.lastTurn, unread: row.unread });
    const session = holderOf({ ...row, from: row.briefingFrom, byHand: row.detached });
    if (host && session && session.project === row.project && hostOf(row.project) === host && row.token === session.token)
      takeQuestions(session, row);
    if (host && !row.terminal && row.run && hostOf(row.run) === host &&
        session?.kind === "integrated" && session.project === row.project && !linkOf(session.key)?.busy) {
      void followHeldRun(session, row.run, row.conversation, true, { agent: row.harness, account: row.harnessAccount });
    }
    if (row.unread || row.waits != null) continue;
    if (!session?.unread || waitsOn(session) !== null) continue;

    // A stored row defaults to read. A transition on the host proves a
    // read even without a seen turn. Compare only the host's own clock.
    if (row.seenTurn != null && row.seenTurn < (row.lastTurn ?? 0)) continue;
    if (was?.unread) readHere(session);
    else if (row.seenTurn != null)
      checkRestoredWaiting(session, row.seenTurn, false, false, readHere);
  }
}

/** Marks a session read here as another device said, not sending the mark
    back to the machine it runs on. */
function readHere(session: Session) {
  if (session.unread && hostOf(session.project) !== null) heard.add(session.token);
  markRead(session.key);
}

/** Sends the machine a session runs on the read mark when a session of a
    project on another machine is read here, naming its last turn as that
    machine last told it, or none where it told none: it tells each turn
    that ends while this window listens, so one it did not tell ended
    before. A mark that machine sent is not sent back. Answers the way to
    stop. */
export function shareReadMarks(): () => void {
  const unread = new Set<string>();
  return $effect.root(() => {
    $effect(() => {
      for (const session of sessions.all) {
        const host = hostOf(session.project);
        if (host === null) continue;
        if (session.unread) {
          unread.add(session.key);
          continue;
        }
        if (!unread.delete(session.key) || heard.delete(session.token)) continue;
        core()
          .sessionsHeldRead(session.project, session.token, theirs.get(theirKey(host, session.token))?.lastTurn ?? null)
          .catch(() => {});
      }
    });
  });
}
