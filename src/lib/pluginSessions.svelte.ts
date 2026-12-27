/**
 * What a plugin asks of sessions: to start one, to send a line to one it
 * started, and to tell one it heard from. The core lets a start or a send
 * through only in answer to something the user did in the plugin, once
 * and within its time, and a send only to a session of the plugin's own
 * start; a tell only from a plugin the user allowed to, to a session it
 * heard from, and no more often than its bound. The window starts nothing
 * the user has not said yes to on the conductor's card, and sends nothing
 * a session could take as a command or as an answer to what it asks.
 */

import { heldHere } from "$lib/movedAway.svelte";
import {
  core,
  type PluginSendEvent,
  type PluginSentOutcome,
  type PluginStartEvent,
  type PluginStateEvent,
  type PluginTellEvent,
  type PluginToldOutcome,
} from "$lib/core";
import { accountToStart, dirsOf } from "$lib/accounts.svelte";
import { agentByKey, agentByTitle, agentOn, loadInstalled, type Agent } from "$lib/agents.svelte";
import {
  askForPlugin,
  cameUp,
  idle,
  nameCut,
  oneLine,
  runsShell,
  slashLed,
  suggestForPlugin,
  treeStands,
  typeLine,
  withdrawPlugin,
  worktreeName,
} from "$lib/conductor.svelte";
import { say } from "$lib/flash.svelte";
import { agentNote, holdsAgentNote, holdsPluginLead, holdsUnansweredNote, pluginLead } from "$lib/instructions";
import { didHear } from "$lib/pluginHeard.svelte";
import { wentOnFrom } from "$lib/goingOn.svelte";
import { send as sendIntegrated, takesMessage } from "$lib/integrated.svelte";
import { choose, modelToStart } from "$lib/lastChosen.svelte";
import { startsIn } from "$lib/orchestratorFolder.svelte";
import { switches } from "$lib/switches.svelte";
import { pluginMark, pluginStarted, rowOfRequest } from "$lib/pluginStarts.svelte";
import { keepLastAgent, lastPick, startAs } from "$lib/sessionAgents.svelte";
import { kindFor } from "$lib/sessionKind.svelte";
import {
  byKey,
  create,
  defaultAgent,
  nameTaken,
  reopeningRow,
  sessions,
  wake,
  type Session,
} from "$lib/sessions.svelte";
import { readsAsYou } from "$lib/unseen";
import { goTo, workspace } from "$lib/workspace.svelte";

/** The most a start's prompt holds, in UTF-8 bytes, as the core caps it. */
export const PROMPT_MOST = 8 * 1024;
/** The most a sent line holds, in UTF-8 bytes, as the core caps it. */
export const TEXT_MOST = 4 * 1024;

/** The model pick that stands for the agent's own default. */
const OWN_DEFAULT = "default";

const bytes = (text: string) => new TextEncoder().encode(text).length;

/** Whether a session may be started in a project: it is open, and it is
    not the orchestrator folder. */
function startable(project: string): boolean {
  return startsIn(project) && workspace.open.some((open) => open.path === project);
}

/** Whether a line begins as an agent may read a command: with a slash,
    whatever the command, or with !, which a terminal runs in the shell. A
    line in either form is none of a plugin's to give, to any agent. */
const commandLed = (line: string) => slashLed(line) || runsShell(line);

/** Why the window starts nothing for a plugin's start without asking the
    user, or null where it asks. A prompt is words: one an agent could take
    as a command, or a terminal as a shell line, is none of a plugin's to
    give. */
export function startRefusal(asked: PluginStartEvent): string | null {
  if (!startable(asked.project)) return "its project is not open";
  const line = oneLine(asked.prompt);
  if (line === "") return "it has no prompt";
  if (bytes(asked.prompt) > PROMPT_MOST) return "its prompt is too long";
  if (slashLed(line) || slashLed(asked.prompt)) return "its prompt begins with a slash";
  if (runsShell(line) || runsShell(asked.prompt)) return "its prompt begins with !";
  if (holdsAgentNote(asked.prompt)) return "its prompt holds a line of Chord's agent note";
  if (holdsUnansweredNote(asked.prompt)) return "its prompt holds a line of Chord's note on the user's unanswered messages";
  return null;
}

/** Tells the core how a plugin's start came out, so it keeps the request
    only for a session that started. The plugin is told nothing of it. */
async function settled(asked: PluginStartEvent, started: boolean) {
  try {
    await core().pluginStartSettled(asked.project, asked.request, started);
  } catch {
    // A plugin that stopped meanwhile has nothing kept to drop.
  }
}

/**
 * A plugin asks to start a session. The conductor's card asks the user,
 * every time, with the harness and model it runs on, the last chosen to
 * begin with, and the agent it works as; on yes the session starts the
 * way a session's start does, out of sight, and is the plugin's from then
 * on. Nothing is said back to the plugin on no: it hears of a start by the
 * session's own lines.
 */
export async function pluginStartAsked(asked: PluginStartEvent): Promise<string | null> {
  let key: string | null = null;
  try {
    key = await startFor(asked);
    return key;
  } finally {
    await settled(asked, key !== null);
  }
}

/** A plugin turned off, removed or failed has no start of its own left to
    ask: its cards, shown or waiting, are a no. A plugin on another machine
    takes down only the cards for that machine's projects. */
export function takeDownCardsOf(plugin: PluginStateEvent) {
  if (plugin.state === "off" || plugin.state === "failed")
    withdrawPlugin(plugin.source, plugin.name, plugin.host ?? null);
}

/** The agent a plugin's card starts on: for a review, the one last picked
    for reviews, none included, while it is still there; else the one the
    plugin suggests, by its title, or none for a title no agent has. */
function roleToStart(asked: PluginStartEvent): Agent | null {
  if (!switches.agents) return null;
  if (asked.purpose === "review") {
    const last = lastPick("review");
    if (last === null) return null;
    const kept = agentByKey(last, asked.project);
    if (kept !== undefined) return kept;
  }
  return asked.agent === null ? null : (agentByTitle(asked.agent, asked.project) ?? null);
}

async function startFor(asked: PluginStartEvent): Promise<string | null> {
  if (startRefusal(asked) !== null) return null;
  const agent = defaultAgent(asked.project);
  const began = { agent, model: modelToStart(agent, accountToStart(asked.project)) ?? OWN_DEFAULT };
  // The card goes up at once, so a plugin turned off meanwhile takes it
  // down; the project's installed agents join its list once read, and the
  // agent it begins on is told again from them.
  const answer = askForPlugin(asked, began, roleToStart(asked));
  void loadInstalled(asked.project).then(() => suggestForPlugin(asked.request, roleToStart(asked)));
  const { choice, pick, chose } = await answer;
  if (choice === "no") return null;
  // The project may have closed while the card waited.
  if (!startable(asked.project)) return null;
  if (asked.purpose === "review" && switches.agents) keepLastAgent("review", pick.role);

  const terminal = kindFor(pick.agent) === "terminal";
  // A terminal is never told an agent's description, and is started as an
  // installed agent that runs as itself on its harness. Such an agent is
  // told to no session.
  const picked = agentByKey(pick.role, asked.project);
  const on = picked === undefined ? null : agentOn(picked, pick.agent);
  const role = on !== null && (!terminal || on.runsAs !== undefined) ? on : null;
  let startIn: string | null = null;
  if (asked.worktree) {
    try {
      startIn = await core().worktreeAdd(asked.project, worktreeName(asked.name ?? asked.prompt), dirsOf());
    } catch (error) {
      say(`The worktree could not be made: ${String(error)}`);
      return null;
    }
  }
  const account = accountToStart(asked.project);
  // The window stays on what the user was looking at: the row appears
  // under its project, and going to it is a click.
  const looking = sessions.active;
  const session = create(
    asked.project,
    null,
    pick.agent,
    startIn,
    terminal
      ? oneLine(asked.prompt)
      : `${role === null || role.runsAs !== undefined ? "" : `${agentNote(role.title, role.text, role.readsOnly)}\n\n`}${asked.prompt}`,
    pick.model === OWN_DEFAULT ? null : pick.model,
    account,
    null,
  );
  session.madeTree = startIn !== null;
  if (!terminal) session.pluginPrompt = asked.message;
  // The agent's effort is its own harness's, so it goes only with its model
  // or where it names none.
  if (role !== null)
    startAs(session.key, role, role.model === null || role.model.harness === pick.agent ? role.effort : null);
  sessions.active = looking;
  pluginStarted(session.key, {
    source: asked.source,
    plugin: asked.plugin,
    project: asked.project,
    request: asked.request,
  });
  // The name the plugin gave is the row's until the agent names it, cut as
  // a row's name is. One that reads as the user's, or that another live
  // session, the workbench or an agent has, is not taken.
  const candidate = asked.name === null ? null : nameCut(oneLine(asked.name));
  if (candidate !== null && candidate !== "" && !readsAsYou(candidate) && !nameTaken(candidate, session.key))
    session.title = candidate;
  // Only a model the user picked on the card is their last chosen.
  if (chose) choose(pick.agent, "model", pick.model);
  return session.key;
}

/** Whether a row is the session a send names: it runs under that id, or
    under the id of a conversation that went on from it. */
function namedBy(row: Session, session: string): boolean {
  return row.id !== null && (row.id === session || wentOnFrom(session) === row.id);
}

/** The row of the session a send names: only a row this window bound to
    the send's own start when the user said yes to it, or restored with
    that binding after a reload, and only while that row runs under the id
    the send names. The core's record of which ids are a plugin's is not
    enough on its own: a row with no plugin start of its own, or another
    start's, is never sent to. Both records are the user's data on disk,
    which a plugin running as the user could write. */
function rowFor(event: PluginSendEvent): Session | null {
  const key = rowOfRequest(event.source, event.plugin, event.started);
  const row = key === null ? null : byKey(key);
  if (row === null || row.project !== event.project || !namedBy(row, event.session)) return null;
  return row;
}

/** A session that will not come back: it ended, failed or crashed. A row
    left from the last quit, or put to rest, comes back on a line. */
const OVER = new Set(["exited", "crashed", "failed"]);

/**
 * A plugin sends a line to a session the core knows as its start's. The
 * line goes as the plugin's, shown as its words, and the session comes on
 * screen; a session at rest is resumed with it. Nothing goes that could be
 * a command: no line that begins with a slash or with !, to any agent. A
 * terminal is typed a line only while it is idle, at rest after a turn
 * with nothing asked and nothing of the user's half written, and the line
 * stops short of its Enter if that ends meanwhile: a line typed into a
 * menu could answer it. The plugin hears what came of it.
 */
export async function pluginSendAsked(event: PluginSendEvent): Promise<PluginSentOutcome> {
  const outcome = await deliver(event);
  try {
    await core().pluginSent(event.project, event.request, outcome);
  } catch {
    // A plugin that stopped meanwhile hears nothing.
  }
  return outcome;
}

async function deliver(event: PluginSendEvent): Promise<PluginSentOutcome> {
  const line = oneLine(event.text);
  if (line === "" || bytes(event.text) > TEXT_MOST) return "refused";
  if (commandLed(line) || commandLed(event.text)) return "refused";
  if (holdsAgentNote(event.text) || holdsUnansweredNote(event.text)) return "refused";
  const row = rowFor(event);
  if (row === null) return "gone";
  const from = pluginMark(event.source, event.plugin);
  const integrated = row.kind === "integrated";
  const typed = integrated ? event.text : line;
  if (OVER.has(row.status)) return "gone";
  if (reopeningRow(row.key)) return "refused";
  // It went on on another machine and runs no turn here: it takes nothing.
  if (heldHere(row) !== null) return "refused";

  if (row.status === "dormant") {
    if (row.id === null) return "gone";
    if (row.startIn !== null && !(await treeStands(row.project, row.startIn))) return "gone";
    const now = byKey(row.key);
    if (now === null || now.status !== "dormant") return "refused";
    now.prompt = typed;
    if (integrated) now.pluginPrompt = event.message;
    now.engaged = true;
    wake(now.key);
    goTo(now.key);
    return "delivered";
  }

  if (row.status === "starting" && (await cameUp(row.key)) !== null) return "refused";
  const up = byKey(row.key);
  if (up === null || up.status !== "running") return "refused";
  if (integrated) {
    if (!takesMessage(up.key)) return "refused";
    if (sendIntegrated(up.key, typed, [], from, [], undefined, event.message) === null) return "refused";
    up.turnEnd = null;
    goTo(up.key);
    return "delivered";
  }
  if (up.ptyId === null || !idle(up)) return "refused";
  const held = () => {
    const now = byKey(up.key);
    return now === null || !idle(now);
  };
  try {
    await typeLine(up.key, up.ptyId, typed, held);
  } catch {
    return "refused";
  }
  goTo(up.key);
  return "delivered";
}

/** How long a line held for a busy terminal waits for it to be idle. */
export const HELD_MOST = 60 * 60_000;

/** The row of the session a tell names: one in the project it was heard
    in that runs under that id, or under the id of a conversation that went
    on from it, and only while the window's own record says the plugin
    heard from that session there. The core's record is not enough on its
    own, as for a send. */
function heardRow(event: PluginTellEvent): Session | null {
  if (!didHear(event.source, event.plugin, event.project, event.session)) return null;
  return sessions.all.find((row) => row.project === event.project && namedBy(row, event.session)) ?? null;
}

/** The most lines a plugin tells one row in `TELL_SPAN`, and the least time
    between two: the core's bound, counted here by the row, so a session
    named by two ids has one budget. */
export const TELL_MOST = 12;
export const TELL_SPAN = 60 * 60_000;
export const TELL_GAP = 10_000;

/** The most sessions put away a plugin resumes with its lines in
    `TELL_SPAN`, across every session it heard from. */
export const RESUMES_MOST = 3;

/** When each plugin last told each row a line, by the plugin and the row's
    key, and when it last resumed a session, by the plugin. */
const toldAt = new Map<string, number[]>();
const resumedAt = new Map<string, number[]>();

/** The times in `list` within `TELL_SPAN` of now. */
function recent(list: number[] | undefined, now: number): number[] {
  return (list ?? []).filter((at) => now - at < TELL_SPAN);
}

/** Whether a plugin may tell a row a line now, by `TELL_MOST` and
    `TELL_GAP`, and if it may, counts it. */
function mayTell(plugin: string, row: string, now: number): boolean {
  const key = `${plugin}\n${row}`;
  const times = recent(toldAt.get(key), now);
  const last = times.at(-1);
  if (times.length >= TELL_MOST || (last !== undefined && now - last < TELL_GAP)) {
    toldAt.set(key, times);
    return false;
  }
  times.push(now);
  toldAt.set(key, times);
  return true;
}

/** Whether a plugin may resume one more session put away now, by
    `RESUMES_MOST`, and if it may, counts it. */
function mayResume(plugin: string, now: number): boolean {
  const times = recent(resumedAt.get(plugin), now);
  if (times.length >= RESUMES_MOST) {
    resumedAt.set(plugin, times);
    return false;
  }
  times.push(now);
  resumedAt.set(plugin, times);
  return true;
}

/** Test seam. */
export function resetPluginTells() {
  toldAt.clear();
  resetResumes();
}

/** Test seam: the resumes counted, alone. */
export function resetResumes() {
  resumedAt.clear();
}

/** The line each plugin holds for each busy terminal, by the row's key and
    the plugin: the newest only. A newer one, or the end of the wait, says
    what came of it. */
const holding = new Map<string, { request: string; later: (outcome: PluginToldOutcome) => void }>();

/** Settles once the row is idle, gone or over, or once `most` has passed.
    The test runs whenever anything it read changes. */
function whenIdle(key: string, most: number): Promise<"idle" | "over" | "late"> {
  return new Promise((resolve) => {
    let done = false;
    let stop: (() => void) | null = null;
    const timer = setTimeout(() => settle("late"), most);
    function settle(how: "idle" | "over" | "late") {
      if (done) return;
      done = true;
      clearTimeout(timer);
      // Torn down after the effect that is settling has finished running.
      void Promise.resolve().then(() => stop?.());
      resolve(how);
    }
    stop = $effect.root(() => {
      $effect(() => {
        const row = byKey(key);
        if (row === null || OVER.has(row.status)) settle("over");
        else if (idle(row)) settle("idle");
      });
    });
  });
}

/** Types a plugin's line into a terminal while it is idle, else holds
    it, in place of any the plugin held for it, and types it once the
    terminal is idle. Typed at once is `delivered`; held is `held`, and
    what came of it is told with `later`: `delivered` once typed, `dropped`
    once replaced, or once the session ended or `HELD_MOST` passed first. */
async function typeOrHold(
  key: string,
  event: PluginTellEvent,
  line: string,
  later: (outcome: PluginToldOutcome) => void,
): Promise<PluginToldOutcome> {
  const slot = `${key}\n${event.source}/${event.plugin}`;
  holding.get(slot)?.later("dropped");
  const mine = { request: event.request, later };
  holding.set(slot, mine);
  const current = () => holding.get(slot) === mine;
  const typed = async (): Promise<boolean> => {
    const row = byKey(key);
    if (row === null || row.ptyId === null || !idle(row)) return false;
    try {
      await typeLine(key, row.ptyId, line, () => {
        const now = byKey(key);
        return !current() || now === null || !idle(now);
      });
      return true;
    } catch {
      return false;
    }
  };
  if (await typed()) {
    if (current()) holding.delete(slot);
    return "delivered";
  }
  if (!current()) return "dropped";
  const until = Date.now() + HELD_MOST;
  void (async () => {
    for (;;) {
      const how = await whenIdle(key, Math.max(0, until - Date.now()));
      if (!current()) return;
      if (how !== "idle") break;
      if (await typed()) {
        if (current()) holding.delete(slot);
        later("delivered");
        return;
      }
      // It stopped being idle first: the line waits on.
      if (!current()) return;
    }
    holding.delete(slot);
    later("dropped");
  })();
  return "held";
}

/**
 * A plugin tells a session it heard from a line, unasked. The line goes
 * as the plugin's, behind a lead that tells the agent so, and the window
 * stays where it is: nothing comes on screen. A session at rest is sent it
 * as a turn and one at work has it queued, as a message of the user's
 * would be; one put away is resumed with it. A terminal is typed it while
 * idle, and while busy the window holds the newest line from the plugin
 * and types it once idle. Nothing goes that could be a command. The plugin
 * hears what came of it, and of a held line twice.
 */
export async function pluginTellAsked(event: PluginTellEvent): Promise<PluginToldOutcome> {
  const later = (outcome: PluginToldOutcome) => void told(event, outcome);
  const outcome = await tell(event, later);
  await told(event, outcome);
  return outcome;
}

async function told(event: PluginTellEvent, outcome: PluginToldOutcome) {
  try {
    await core().pluginTold(event.project, event.request, outcome);
  } catch {
    // A plugin that stopped meanwhile hears nothing.
  }
}

async function tell(event: PluginTellEvent, later: (outcome: PluginToldOutcome) => void): Promise<PluginToldOutcome> {
  const line = oneLine(event.text);
  if (line === "" || bytes(event.text) > TEXT_MOST) return "refused";
  if (commandLed(line) || commandLed(event.text)) return "refused";
  if (holdsAgentNote(event.text) || holdsUnansweredNote(event.text)) return "refused";
  if (holdsPluginLead(event.text)) return "refused";
  const row = heardRow(event);
  if (row === null || OVER.has(row.status)) return "gone";
  if (reopeningRow(row.key) || heldHere(row) !== null) return "away";
  const plugin = JSON.stringify([event.source, event.plugin]);
  if (!mayTell(plugin, row.key, Date.now())) return "refused";
  const lead = pluginLead(event.plugin);

  if (row.status === "dormant") {
    if (row.id === null) return "gone";
    if (row.startIn !== null && !(await treeStands(row.project, row.startIn))) return "gone";
    const now = byKey(row.key);
    if (now === null || now.status !== "dormant") return "away";
    // A plugin wakes only a few sessions an hour, however many it heard
    // from: each is an agent's process and a turn on the user's account.
    if (!mayResume(plugin, Date.now())) return "away";
    // A terminal is resumed with the line as what it goes on with, as a
    // send's is; a conversation is resumed and then sent it, so the thread
    // shows it as the plugin's.
    if (now.kind !== "integrated") {
      now.prompt = `${lead}${line}`;
      now.engaged = true;
      wake(now.key);
      return "delivered";
    }
    wake(now.key);
  }
  const now = byKey(row.key);
  if (now === null) return "gone";
  if (now.status === "starting" && (await cameUp(now.key)) !== null) return "away";
  const up = byKey(row.key);
  if (up === null || up.status !== "running") return "away";
  if (up.kind === "integrated") {
    if (!takesMessage(up.key)) return "away";
    if (sendIntegrated(up.key, `${lead}${event.text}`, [], pluginMark(event.source, event.plugin), [], undefined, event.message) === null)
      return "refused";
    up.turnEnd = null;
    return "delivered";
  }
  if (up.ptyId === null) return "away";
  return typeOrHold(up.key, event, `${lead}${line}`, later);
}
