import { windowStorage } from "$lib/windowStorage";
import { conversationBegan } from "$lib/firstConversations";
import { hintSettled } from "$lib/hints.svelte";
import { sessionDir, savedLogin, loginUnread, readLoginStore } from "$lib/logins.svelte";
import { reviewTakeovers } from "$lib/reviewTakeovers.svelte";
import { heldHere } from "$lib/movedAway.svelte";
import { allWhole, apart } from "$lib/historyImages";
import { earlierIdChanged } from "$lib/earlier.svelte";
import { usedOnScreen } from "$lib/seen.svelte";
import { dropDraft, keepDraft, keptDraft } from "$lib/askDrafts";
import type { QuestionDraft } from "$lib/requestAsk";
import { lineBack, lineDelivered, takeLine } from "$lib/continuedLines";
import { cancelTransfer, deferStop, emptyDraft, startingThere, transfers } from "$lib/draftTransfer.svelte";
import { moveDrafts, onDrafts, onResumeRun, rowHere, stayHere } from "$lib/continuing.svelte";
import { movedAwayOf } from "$lib/movedAway.svelte";
import { wentOnThere } from "$lib/sending.svelte";
import { tick } from "svelte";
import { SvelteMap } from "svelte/reactivity";
import { withoutArrowControls } from "$lib/strayKeys";
import { dirFor, dirsFor } from "$lib/accounts.svelte";
import {
  agentNoteSaysReadsOnly,
  carriedBy,
  carries,
  filesBackNote,
  ownImages,
  readsOnlyLine,
  type CommandsGoBy,
  spoken,
  typedWords,
  unansweredNote,
} from "$lib/instructions";
import {
  forgetReadsOnlyRow,
  goesByAgent,
  readsOnlyByHand,
  readsOnlyIdentified,
  tellReadsOnly,
  turnedByHand,
} from "$lib/readsOnly.svelte";
import {
  agentAhead,
  agentAheadBack,
  agentWaits,
  agentIdentified,
  agentOfRow,
  agentReadsOnly,
  agentStartsAt,
  ownStartsAt,
  forgetAgentRow,
  keepLastAgent,
  pickAgent,
  runsAsOn,
  startAtEffort,
  type AgentPurpose,
} from "$lib/sessionAgents.svelte";
import { agentOn, type Agent } from "$lib/agents.svelte";
import { unsent, type Sent } from "$lib/mention";
import { mentionedIn, mentionsOf } from "$lib/mentioned.svelte";
import { reservedName, shown } from "$lib/unseen";
import { failureOf } from "$lib/turnFailure";
import { userRequest } from "$lib/userRequest";
import { leftOut, leftOutOf, senderFor, senderOf, sentAt, sentBy, sentFrom, starterOf, typedAs, typedOf, WORKBENCH } from "$lib/senders.svelte";
import { pluginMarkFor } from "$lib/pluginStarts.svelte";
import { choseDefault, keepRunSettings, ranOn } from "$lib/sessionModels";
import { keepMode, modeOf, mostOf } from "$lib/sessionModes";
import { asksUserInSandbox, modeName as nameOfMode, nextNarrower, policyKept } from "$lib/modeFit";
import { limitsGoOn } from "$lib/sessionLimits";
import { chosenFor, heardOffers, modelToStart } from "$lib/lastChosen.svelte";
import { autoResume, limitEnded, runOver, setHands, settle as settleAutoResume, turnMoved } from "$lib/autoResume.svelte";
import { modelLabel } from "$lib/models";
import { capsOf, harnessAt, harnessDescriptor, harnessLabel } from "$lib/harness.svelte";
import { heardCatalog } from "$lib/modelCatalog.svelte";
import { goesAsCommand, readsAsCommand } from "$lib/slash";
import { aroundSnapshot, seqOf } from "$lib/snapshotPlace";
import { offeredModel, thoughtAnswers, waitLine } from "$lib/thread";
import { heardLimits } from "$lib/limits.svelte";
import { checkOutage, restoreOutage, reviewerOutages } from "./reviewers.svelte";
import { hostOf, pathOn } from "$lib/remote.svelte";
import { here, theOtherOn } from "$lib/computers.svelte";
import {
  core,
  isUntrusted,
  type ForkFrom,
  type GoingOn,
  type SessionFork,
  type IntegratedEvent,
  type IntegratedEventBody,
  type IntegratedImage,
  type IntegratedQuestion,
  type TurnQuestion,
  type IntegratedState,
  type Joining,
  type LedNone,
  type PermissionChoice,
  type ReviewTarget,
  type SignInOutcome,
} from "$lib/core";
import { restoreAttachedDraft } from "$lib/openOn.svelte";
import { Conversation, waitsForTurn, type Command, type Message, type Part, type Ready, type Request, type Task } from "$lib/conversation.svelte";
import { earlierAtStart, earlierOfFork, layEarlier, runFrom } from "$lib/earlier";
import {
  keepTeamLine,
  noneTakenUp,
  putBack,
  rereadHeld,
  spokeTo,
  startedFromHere,
  startsFromHere,
  takenUpOf,
  teamLinesOf,
  tookUpHere,
  keepOwedTeamLine,
  owesNoTeamLine,
  owesTeamLine,
} from "$lib/teamSwitch.svelte";
import { readRun } from "$lib/runs.svelte";
import { logUsage } from "$lib/usageLog";
import {
  coreBriefing,
  briefingBack,
  briefingFor,
  briefingGone,
  briefingKept,
  forgetWent,
  takesOverFrom,
  goOnAtFigure,
  identified,
  judgeAtFigure,
  LARGE,
  lostAt,
  neverAnswered,
  rejoinedRun,
  replacedBy,
  spoke,
  takeUp,
  wentOn,
  wentOnAtFigure,
  type Lost,
  wholeOf,
} from "$lib/goingOn.svelte";
import { clock as timeOfDay } from "$lib/thread";
import { fixMessage, REVIEW_DONE } from "$lib/review";
import {
  nameTaken,
  adopt,
  beganTurn,
  byKey,
  knownActive,
  touched,
  carriedFor,
  failed,
  followsAgain,
  followTerminal,
  keepRanOn,
  keepToken,
  renewToken,
  loadHistory,
  knownName,
  keepName,
  nameLine,
  namedForNow,
  renamed,
  titled,
  newTurnLine,
  turnQuestion,
  hostQuestion,
  lineComing,
  userWrote,
  leaveRun,
  movingBySetting,
  noted,
  onIntegratedClose,
  onIntegratedStopFirst,
  onResumed,
  onStartedNew,
  isStopping,
  rowStarter,
  runGone,
  resumable,
  onIntegratedHalt,
  onSaid,
  onStartingAgain,
  putUnder,
  rang,
  rejoined,
  rememberWorkflow,
  reopeningRow,
  runEnded,
  runUp,
  onCurrent,
  onMovedForward,
  startUnsettled,
  firstStartProblem,
  toldAtStart,
  toldFor,
  compactsAt,
  goesOnAt,
  aboutOf,
  originOf,
  rowName,
  starterTokenOf,
  prepareWholeResume,
  NAME_LENGTH,
  type Carried,
  type Session,
  type Told,
  onWaitingCheck,
  unsentTo,
} from "$lib/sessions.svelte";
import { orchestratorPrompt, startsOnly } from "$lib/workflowInstructions";
import { workflowNamed } from "$lib/workflows.svelte";
import { sayError } from "$lib/flash.svelte";
import { trustPlace, trustStatus, type TrustPlace } from "$lib/trust";
import { launchWithTrust, LiveRun } from "$lib/delegatedStart";
import type { AgentSetting, AgentValues, HarnessId } from "$lib/core";
import { onAgentsSwitched, switches } from "$lib/switches.svelte";
import { figureChanged, heardRanWith, type RanWith } from "$lib/compactAt.svelte";

/**
 * The integrated sessions behind their rows.
 *
 * An integrated session is a row like any other in the sessions store; this
 * is what runs behind it in place of a pty. Starting one asks the core to
 * start the agent, and every event the core sends for it goes to the row's
 * conversation and to the row itself: its state, working, asking or idle,
 * comes from those events alone, and its id is the conversation's id as the
 * agent said it when ready, so the agent's own tools find the row.
 *
 * The core names a session by an id of its own, which its first events can
 * carry before the start that hands it back has answered. Those events are
 * kept until the id is known and played then. A window that comes to a
 * session late, after a reload, keeps the events it hears while it asks for
 * the session's snapshot, plays them, and lays the snapshot over them. The
 * account's limits go to the store that keeps them by account.
 */

/** A file going with a message that is not an image: it goes as its path,
    for the agent to read. */
export interface Attached {
  /** As the agent is told of it: from where it works when inside that,
      else in full. */
  path: string;
  name: string;
  size: number | null;
  dir: boolean;
  /** The folder it is in, when that is outside the project. */
  from: string | null;
}

/** Where a sign-in the user asked for stands: none running, one waiting
    on the browser under the id the core knows it by, or one that failed,
    with why. */
export type SignInState =
  | { phase: "out" }
  | { phase: "waiting"; id: string }
  | { phase: "failed"; reason: string };

/** What runs behind one row. */
export class Link {
  /** Absent on a core that leaves briefing to its window. */
  briefing?: { message: string | null; returned?: string };
  /** Plain messages submitted while the machine was opening. */
  opening = $state<{ handle: string; messages: string[]; busy: boolean } | null>(null);
  sendOnArrival = $state(false);
  settlingChoice: Promise<void> | null = null;
  /** The settings of a draft arriving from another machine, until its first start. */
  fromMachine: Carried | null = null;
  reportingMachineChoice = false;
  /** The core's id for the session, while it runs. */
  handle = $state<string | null>(null);
  /** Made anew when the session is read again from its machine. */
  conversation = $state() as Conversation;
  /** The start was refused because the folder is not trusted yet. */
  untrusted = $state(false);
  /** The paths shown for the failed start, kept until the answer. */
  trustPlace = $state<TrustPlace>();
  /** A start, a trust or an attach is on its way. */
  busy = $state(false);
  /** The sign-in the not-signed-in card runs. */
  signIn = $state<SignInState>({ phase: "out" });
  /** What the user is writing, kept while another session is on screen. */
  #draft = $state("");
  /** Text put back from history or generated by a tool has no reliable
      boundaries after editing. Only a fresh draft can speak for the user. */
  mixedDraft = false;
  get draft() { return this.#draft; }
  set draft(text: string) {
    this.#draft = text;
    if (!text) this.mixedDraft = false;
    if (text.trim() === "") this.teamWaiting = null;
  }
  /** The team the session takes up as the message being written is sent,
      by its name. It belongs to the message: with the field empty there is
      none. */
  teamWaiting = $state<string | null>(null);
  /** The images going with it. */
  images = $state<IntegratedImage[]>([]);
  /** The paths of the files mentioned in it, as picked from the menu. */
  mentions = $state<string[]>([]);
  /** The files that are not images going with it, by path. */
  files = $state<Attached[]>([]);
  /** Why the model could not be changed, until it next is. */
  configureError = $state<string | null>(null);
  /** Why the conversation could not be compacted, until it next is. */
  compactError = $state<string | null>(null);
  /** Why a review could not be started, until one next is asked for. */
  reviewError = $state<string | null>(null);
  /** The waiting messages were asked to go now, and the core has not
      answered yet. */
  sendingNow = $state(false);
  /** The messages sent now that are still on their way into a turn: each
      until the agent takes it, drops it, or says it waits again. */
  sentNow = $state<string[]>([]);
  /** What is being sent goes now with the messages that wait, once the
      agent says it waits too. */
  nowOnQueue = false;
  /** The messages this window asked to take back, kept whole until the
      agent lets go of each, when they go back to the composer. */
  takingBack = new Map<string, Message>();
  /** Sends whose acceptance or refusal is still on the way. */
  pendingSends = new Map<string, Promise<void>>();
  /** The commands this window asked to take back, kept until the core
      lets go of each, when its line goes back to the composer. */
  commandsBack = new Map<string, Command>();
  /** The commands the agent offered the user to run that this window ran
      and that have not ended: each goes to the agent as a turn once it
      ends. */
  offered = new Set<string>();
  /** What the user picked and wrote of each question still open, by its
      request and the mark it was put with, kept while it waits however often the dock is drawn again
      or shows something else. */
  questionDrafts = new Map<string, QuestionDraft>();
  /** The commands the agent offered that ended with a record no turn has
      taken yet, oldest first: the next turn to start takes them. */
  recorded: Command[] = [];
  /** The messages Up took back, oldest first, with the words, mentions
      and images of each the agent has let go of, the place among the
      messages sent the oldest of them had, and the composer's words as Up
      last left them: while they stand there unchanged, Up takes the one
      before, and each comes back in the order sent. */
  upChain = $state<{
    ids: string[];
    back: Record<string, { draft: string; mentions: string[]; images: IntegratedImage[] }>;
    from: number;
    draft: string;
  } | null>(null);
  /** Why the waiting messages could not be sent now, or a message taken
      back, until the waiting messages or the turn next change. */
  nowError = $state<string | null>(null);
  stopTimer: ReturnType<typeof setTimeout> | null = null;
  stopNotice = false;
  /** A compaction was asked for while a turn ran, and waits for it to
      end. */
  compactAsked = $state(false);
  /** The agent has said or done something of its own since it last came
      to rest: answered a message, written, thought, called a tool, asked,
      or failed. A spell of work that was only a compaction leaves it
      false. A turn already running when the window took the session up
      sets it, what came before being unknown. */
  worked = false;
  /** The run being started resumes a conversation nothing was said in,
      by this run or a run it resumed, so its agent has kept nothing of it
      to read. */
  unspoken = false;
  /** A snapshot confirms input before the first history page supplies
      the calls and turns to which live events belong. */
  readingThread: { handle: string; thread: Conversation; justReady: boolean; events: IntegratedEventBody[] } | null = null;
  /** Events heard while a snapshot is on its way. */
  held: IntegratedEventBody[] | null = null;
  /** The run whose snapshot was laid and the place among its events the
      snapshot stood, where its core said: what the run says at or before
      that place is in the snapshot already. */
  laid: { handle: string; seq: number } | null = null;
  /** An attach on its way, for a start to wait on. */
  attaching: Promise<Reattached> | null = null;
  /** The run of the session another device or computer started, while
      the row is taking it up. */
  takingUp: string | null = null;
  /** The run this window started for the row, until it ends: closing the
      row stops it, whoever else reports it. */
  startedHere: string | null = null;
  /** The first prompt was sent, for a session started with one. */
  prompted = false;
  /** The message that carried the first prompt. */
  promptMessage: string | null = null;
  /** The run behind the row began a conversation, resuming and forking
      none, and this window has heard all of it. */
  beganIt = false;
  /** The id that run gave the conversation it began, once it has: one
      refused as it opens gives none, and the row still goes by the
      conversation before it. */
  announced: string | null = null;
  /** The agent has answered something in the run behind the row: said a
      word, used a tool or asked. Its refusal of a turn for want of a
      sign-in is no answer. */
  answered = false;
  /** The turn was refused for want of a sign-in. */
  refused = false;
  /** The note on the agent picked that a message carried, and which. */
  agentTold: { message: string; note: string } | null = null;
  /** Messages another session, a plugin or Chord sent that a run never
      signed in left unanswered: the next run is sent them once it is up. */
  owed: { text: string; images: IntegratedImage[]; from: string }[] = [];
  /** The run behind the row is being started again under the workflow
      just picked. The session counts as ready meanwhile: a message sent
      waits for the new run, and a change of model or mode is made on it. */
  restarting = $state(false);
  /** Messages sent while the run behind the row starts again, in the order
      sent: each goes to the new run once it is up, or fails with why there
      is none. */
  queued: { words: string; images: number; go: (handle: string) => void; miss: (error: unknown) => void }[] = [];
  /** The agent's word that the usage limit refused the running turn, as
      it came just before the turn's end: the window used up and when it
      starts over, in seconds. */
  limitReached: { window: string | null; resetsAt: number | null } | null = null;
  /** A change of model, mode or effort to make on the run starting again
      once it is up. */
  after: Change | null = null;
  /** What the agent picked on the composer set the run to, and the model
      and effort the run was on before any pick. */
  picked: { change: Change; before: { model: string | null; effort: string | null } } | null = null;
  /** The changes asked of the run behind the row and not answered yet. */
  unanswered = new Set<Change>();
  /** The user chose the mode the session runs in. */
  modeChosen = false;
  /** The user chose the effort the session runs at. */
  effortChosen = false;
  /** The user chose the model the session runs on. */
  modelChosen = false;
  /** The run behind the row was started with a team on the model last
      chosen, which the team's lead model replaces where it gives one: the
      row takes the model once the run says what it runs on. */
  onTeamsModel = false;
  /** What the run behind the row was started on. */
  ranOn: Run | null = null;
  /** Where the run behind the row was started to compact, as the core
      said on its start or when the window took it up. */
  ranWith: RanWith | null = null;
  /** The agent the row was started on, once a workflow picked for it may
      have put it on another: no workflow puts it back. */
  startedOn = $state<HarnessId | null>(null);
  /** Going back is on its way: the message gone back to, as it stood,
      how it goes back, and the messages the thread let go of for it, until
      the core has answered. */
  goingBack = $state<{ message: Message; way: BackWay; gone: string[] } | null>(null);
  /** Counts the times going back did not go back, so a send held for it
      goes only where it did. */
  backMissed = $state(0);
  /** What the composer says of the last going back, until the next message
      is sent: the files put back, or why it did not go back. */
  backSaid = $state<string | null>(null);
  /** Files put back while the conversation stayed as it was, which the
      agent is told of ahead of the user's next message: each path on its
      machine, and the message it is as before, with that message's first
      line. */
  filesBack: FileBack[] = [];
  /** The composer's words as going back left them, and as they were
      before, so undoing it, or its failing, puts back what was there where
      they stand unchanged. */
  backDraft: { after: string; before: Pick<Link, "draft" | "images" | "mentions" | "files" | "mixedDraft"> } | null = null;
  /** What the user allowed for the rest of this run alone, in the words
      the offer said it keeps: what the run ends with it. A permission mode
      allowed so is not here, since the conversation's mode goes on into
      its next run. */
  granted = $state<string[]>([]);

  constructor(clock: () => number) {
    this.conversation = new Conversation(clock);
  }
}

const links = new Map<string, Link>();
/** What each session's running review looks at, in the agent's words,
    while one runs: kept apart from the links so a row or a pane bar drawn
    before its session's link was made still hears of it. */
const reviewingNow = new SvelteMap<string, string>();

/** What the session's running review looks at, or null while none runs. */
export function reviewingOf(key: string): string | null {
  return reviewingNow.get(key) ?? null;
}
/** The row each running session belongs to, by the core's id. */
const byHandle = new Map<string, string>();
/** Events of ids no row has claimed yet, by the core's id, with when the
    first came. */
const early = new Map<string, { at: number; events: IntegratedEventBody[]; dropped: boolean }>();
/** Ids this window stopped, whose last events are let go. */
const stopped = new Set<string>();

/** Runs whose rows close once their stop is through, by the core's id, and
    whether each has been heard to end. */
const closingRuns = new Map<string, boolean>();

/** Stops a run no row follows, letting its last events go. */
export function letGo(handle: string) {
  stopped.add(handle);
  claim(handle);
  core()
    .integratedStop(handle)
    .catch(() => {});
}
/** What waits on the end of a run this window stopped, by the core's id. */
const ending = new Map<string, () => void>();

/** How long a run started again waits for the run it stops to end. */
const END_WAIT = 20_000;

/** How long unclaimed events are kept, and how many for one id. */
const EARLY_FOR = 120_000;
const EARLY_MOST = 5000;

let clock: () => number = Date.now;

/** The row's link, made the first time it is asked for. A new session
    the user started shows what it starts on from the choices kept for its
    agent at once, until its agent says what it runs on. */
export function linkFor(key: string): Link {
  let link = links.get(key);
  if (link === undefined) {
    link = new Link(clock);
    links.set(key, link);
    link.conversation.keptTeamLines = () => {
      const row = byKey(key);
      return row === null ? [] : teamLinesOf(row.token);
    };
    const session = byKey(key);
    const carried = session === null || session.kind !== "integrated" ? null : carriedFor(session);
    if (carried !== null && session !== null && session.status === "starting")
      link.conversation.settings = { model: session.model, mode: carried.mode, effort: carried.effort };
  }
  return link;
}

/** The conversation behind a row. */
export function conversationOf(key: string): Conversation {
  return linkFor(key).conversation;
}

/** The row's link, when one was made for it; never makes one. */
export function linkOf(key: string): Link | null {
  return links.get(key) ?? null;
}

/** The core's id for a row's session, while it runs. */
export function handleOf(key: string): string | null {
  return links.get(key)?.handle ?? null;
}

/** The mode a session runs in now, where the window knows it: an
    integrated session's as its agent says, and a terminal's as its hooks
    last said, since a mode chosen in it is seen only through them. A
    terminal whose hooks do not say its mode has none known: the mode it
    was started in may have been narrowed since. Null where none is known. */
export function modeNow(session: Session): string | null {
  if (session.kind === "integrated") return linkOf(session.key)?.conversation.settings.mode ?? null;
  return capsOf(session.agent).reportsMode ? session.modeSeen : null;
}

/** The effort a session runs at, or last ran at, where it is known. */
export function effortNow(session: Session): string | null {
  const now = session.kind === "integrated" ? (linkOf(session.key)?.conversation.settings.effort ?? null) : null;
  if (now !== null) return now;
  return session.id === null ? null : (ranOn(session.id, session.agent)?.effort ?? null);
}

/** Whether the session's next start reads only, as a start here decides
    it, or null to leave it to the core. */
export function readsOnlyNext(session: Session): boolean | null {
  return readsOnlyAtStart(session) ?? null;
}

/** What a session waits on from the user: a question its agent asked, a
    permission request, or nothing. A question is said over a permission
    request. A turn question has no open request. */
export function waitsOn(session: Session): "question" | "permission" | null {
  if (session.kind !== "integrated") return session.needs;
  const first = waitingRequest(session);
  if (!first) return session.needsUser ? "question" : null;
  return first.asked.type === "questionAsked" ? "question" : "permission";
}

onWaitingCheck(waitsOn);

/** The selected policy, held to what its parent allows, and as it is without
    reading only. */
function policyWithin(agent: HarnessId, policy: import("./coreTypes").PolicyState): string {
  if (!policy.readsOnly) return policy.effective;
  const limit = policy.parentStanding;
  if (limit === null) return policy.selected ?? policy.effective;
  const allowed = harnessDescriptor(agent)?.conversationPolicies?.filter(choice => choice.standing <= limit);
  if (policy.selected && allowed?.some(choice => choice.id === policy.selected)) return policy.selected;
  return allowed?.sort((a, b) => b.standing - a.standing)[0]?.id ?? policy.effective;
}

onMovedForward((session, agent) => {
  const link = links.get(session.key);
  if (link === undefined) return null;
  const { settings } = link.conversation;
  const { mode, policy } = settings;
  // The next start takes the narrower choice from the two conversations.
  // A parent's limit still applies when the row changes conversation.
  link.conversation.settings = {
    ...settings, mode: null,
    policy: policy && agent === session.agent ? { ...policy, selected: null } : undefined,
  };
  return policy?.selected ? policyWithin(session.agent, policy) : mode;
});
onResumeRun((key) => void resume(key));

/** The words of the open request or the question left at turn end. */
export function waitsFor(session: Session): string | null {
  if (session.kind !== "integrated") return null;
  const first = waitingRequest(session);
  if (first === null) return session.needsUser ?? null;
  const call = first.asked.type === "permissionAsked" ? first.asked.call : null;
  const conversation = linkOf(session.key)?.conversation;
  return waitLine(
    first.asked,
    call === null ? null : (conversation?.call(call) ?? null),
    session.startIn ?? session.cwd ?? session.project,
  );
}

/** The first question an integrated session waits on, or where there is
    none the first permission request. */
export function waitingRequest(session: Session): Request | null {
  const open = linkOf(session.key)?.conversation.open ?? [];
  return (
    open.find((request) => request.asked.type === "questionAsked") ??
    open.find((request) => request.asked.type === "permissionAsked") ??
    null
  );
}

/** The id of a session's run while one is up: the pty's for a terminal,
    the core's for an integrated session. */
export function runIdOf(session: Session): string | null {
  return session.kind === "integrated" ? handleOf(session.key) : session.ptyId;
}

/** Listens to every integrated session's events for as long as the window
    is open. Answers with what stops listening. */
export async function listenIntegrated(): Promise<() => void> {
  try {
    return await core().onIntegratedEvent(heard);
  } catch {
    return () => {};
  }
}

/** One event from the core, for whichever row it belongs to. */
export function heard(event: IntegratedEvent) {
  const { id, ...body } = event;
  if (stopped.has(id)) {
    if (body.type === "ended") {
      stopped.delete(id);
      const done = ending.get(id);
      ending.delete(id);
      done?.();
    }
    return;
  }
  if (body.type === "ended" && closingRuns.has(id)) {
    closingRuns.set(id, true);
    return;
  }
  const key = byHandle.get(id);
  const link = key === undefined ? undefined : links.get(key);
  if (key === undefined || link === undefined) {
    keep(id, body as IntegratedEventBody);
    return;
  }
  if (link.held !== null) {
    link.held.push(body as IntegratedEventBody);
    return;
  }
  // An event that reaches the window after the snapshot taken after it.
  // Events come in order, so none of those follows one that came later.
  if (link.laid !== null) {
    const seq = seqOf(body as IntegratedEventBody);
    if (link.laid.handle === id && seq !== undefined && seq <= link.laid.seq) return;
    link.laid = null;
  }
  deliver(key, link, body as IntegratedEventBody);
}

function keep(id: string, body: IntegratedEventBody) {
  const now = Date.now();
  for (const [other, kept] of early)
    if (now - kept.at > EARLY_FOR) early.delete(other);
  let kept = early.get(id);
  if (kept === undefined) {
    kept = { at: now, events: [], dropped: false };
    early.set(id, kept);
  }
  if (kept.events.length < EARLY_MOST) kept.events.push(body);
  else kept.dropped = true;
}

function claim(id: string): IntegratedEventBody[] {
  const kept = early.get(id)?.events ?? [];
  early.delete(id);
  return kept;
}

/** Whether an event is the agent's own doing rather than its keeping house.
    Housekeeping is a compaction and what a run reports of itself: its
    state, settings, limits, context and notices, a retry, a turn's start
    and end, and the user's messages and commands. A turn that answers a
    message is the agent's doing, and so is everything else, an event of a
    kind not named here included. */
function isWork(body: IntegratedEventBody): boolean {
  switch (body.type) {
    case "turnStarted":
      return body.messages.length > 0;
    case "compacting":
    case "compacted":
    case "compactFailed":
    case "goal":
    case "goalReport":
    case "state":
    case "ready":
    case "configured":
    case "readsOnly":
    case "commands":
    case "titled":
    case "agentTitled":
    case "limits":
    case "limitReached":
    case "context":
    case "notice":
    case "mcpApp":
    case "mcpSignIn":
    case "retrying":
    case "skipped":
    case "turnEnded":
    case "message":
    case "command":
    case "commandOutput":
    case "answered":
    case "withdrawn":
    case "ended":
      return false;
    default:
      return true;
  }
}

/** Follows the id the run gives the conversation it began, and whether it
    has answered anything. */
function heardAnswer(link: Link, body: IntegratedEventBody) {
  switch (body.type) {
    case "ready":
      if (link.beganIt) link.announced = body.sessionId;
      break;
    case "turnStarted":
      link.refused = false;
      break;
    case "text":
    case "thinking":
    case "toolStarted":
    case "plan":
    case "permissionAsked":
    case "questionAsked":
    case "compacted":
      if (!link.refused) link.answered = true;
      break;
    case "error":
      if (body.kind === "notLoggedIn") link.refused = true;
      break;
  }
}

function needsAttention(body: IntegratedEventBody) {
  return body.type === "questionAsked" || body.type === "permissionAsked" ||
    (body.type === "state" && body.state === "asking") ||
    (body.type === "turnEnded" && !!body.needsUser) || body.type === "ended" ||
    (body.type === "error" && body.kind === "notLoggedIn") ||
    (body.type === "mcpSignIn" && body.state === "needed");
}

function releaseThread(key: string, link: Link, reading: NonNullable<Link["readingThread"]>) {
  if (link.readingThread !== reading) return;
  link.readingThread = null;
  if (byKey(key) === null || links.get(key) !== link || link.handle !== reading.handle || link.conversation !== reading.thread) return;
  for (const event of reading.events) deliver(key, link, event);
}

function deliver(key: string, link: Link, body: IntegratedEventBody) {
  const reading = link.readingThread;
  if (reading && reading.handle === link.handle && reading.thread === link.conversation) {
    // A message can settle a request. Publish it and everything before it
    // synchronously, even when the transcript is still on its way.
    const startup = body.type === "ready" || (reading.justReady && body.type === "readsOnly");
    reading.justReady = body.type === "ready";
    if (!startup) {
      reading.events.push(body);
      if (needsAttention(body)) releaseThread(key, link, reading);
      return;
    }
  }
  if (body.type === "rewound") {
    wentBack(key, link, body);
    return;
  }
  if (body.type === "message" && link.briefing) {
    const pending = wentOn(key)?.briefing;
    const given = wentOn(key)?.given;
    const requeued = body.state === "queued" && body.text != null && given && !body.text.includes(given + "\n\n");
    if (link.briefing.message === body.message && (body.state === "withdrawn" || body.state === "dropped" || requeued)) {
      link.briefing.message = null;
      if (given) briefingBack(key, given);
    } else if (pending && body.text?.includes(pending + "\n\n")) {
      link.briefing = { message: body.message };
      briefingFor(key);
    }
  }
  const before = link.conversation.state;
  const previousPolicy = body.type === "conversationPolicy" ? link.conversation.settings.policy?.effective : undefined;
  // A message this window asked to take back goes back to its composer the
  // moment the agent lets go of it, whatever the answer to the asking.
  const back =
    body.type === "message" && body.state === "withdrawn" ? link.takingBack.get(body.message) : undefined;
  if (back !== undefined) link.takingBack.delete(back.id);
  const backRun =
    body.type === "command" && body.state === "withdrawn" ? link.commandsBack.get(body.command) : undefined;
  if (backRun !== undefined) link.commandsBack.delete(backRun.id);
  const granting = body.type === "answered" && body.choice === "allowSession" ? grantOf(link, body.request) : null;
  if (body.type === "turnEnded" || body.type === "turnStarted" || body.type === "ended") clearStop(link);
  const ending = body.type === "turnEnded" ? link.conversation.turn : null;
  // A message this window did not send is the user's from another device,
  // where nothing says that another sent it. An answer says which computer
  // gave it.
  const usedElsewhere =
    (body.type === "message" &&
      link.conversation.messages[body.message] === undefined &&
      senderOf({ id: body.message, sender: body.sender }) === null) ||
    (body.type === "answered" && body.by !== undefined && body.inChat === undefined);
  link.conversation.apply(body);
  heardAnswer(link, body);
  // A turn started by a notification can take a user's message midway.
  // Main-thread output also means the agent has gone on by itself.
  const taken = body.type === "message" && body.state === "taken" && senderOf(link.conversation.messages[body.message]) === null;
  if (autoResume.limited[key] !== undefined) {
    const worked = (body.type === "text" || body.type === "thinking" || body.type === "toolStarted") && body.parent === null;
    if (taken || worked) turnMoved(key, true);
  }
  const reviewing = link.conversation.reviewing;
  if (reviewing === null) reviewingNow.delete(key);
  else if (reviewingNow.get(key) !== reviewing) reviewingNow.set(key, reviewing);
  // What the user gave a question goes with it once it is settled; one
  // withdrawn as the app ends stays kept for when it comes back.
  if (body.type === "answered" && link.conversation.sessionId !== null) dropDraft(link.conversation.sessionId, body.request);
  // So does what was given to one another request took the place of.
  if (
    link.questionDrafts.size > 0 &&
    (body.type === "answered" ||
      body.type === "withdrawn" ||
      body.type === "ended" ||
      body.type === "questionAsked" ||
      body.type === "permissionAsked")
  ) {
    const open = new Set(link.conversation.open.map((each) => draftKey(each.request, each.asked.mark)));
    for (const key of [...link.questionDrafts.keys()]) if (!open.has(key)) link.questionDrafts.delete(key);
  }
  if (body.type === "readsOnly" && !link.conversation.precaution) agentReadsOnly(key, byKey(key)?.id ?? null, body.on);
  if (granting !== null) link.granted = [...link.granted, granting];
  if (back !== undefined) restore(key, back);
  if (backRun !== undefined) restoreCommand(key, backRun);
  // A turn that starts takes every record that waits for one.
  if (body.type === "turnStarted") link.recorded = [];
  if (body.type === "command" && link.offered.has(body.command) && body.state !== "queued" && body.state !== "running") {
    link.offered.delete(body.command);
    const command = link.conversation.commands[body.command];
    // A record the core could not write never comes to the agent.
    const recorded =
      body.error === null && (body.state === "done" || body.state === "stopped" || body.state === "timedOut");
    if (recorded && command !== undefined) {
      link.recorded = [...link.recorded, { ...command }];
      offeredRan(key, link.recorded);
    }
  }
  // What failed to go now, or to come back, is old news once the waiting
  // messages or the turn move on.
  if (!link.stopNotice && (body.type === "message" || body.type === "command" || body.type === "turnStarted" || body.type === "turnEnded"))
    link.nowError = null;
  if (body.type === "message" && body.state !== "sent" && link.sentNow.includes(body.message))
    link.sentNow = link.sentNow.filter((id) => id !== body.message);
  if (body.type === "turnStarted" && link.sentNow.length > 0)
    link.sentNow = link.sentNow.filter((id) => !body.messages.includes(id));
  // A message sent to go now: once it waits, everything waiting goes; one
  // the agent took at once has nothing to wait for.
  if (body.type === "turnEnded") link.nowOnQueue = false;
  if (link.nowOnQueue && body.type === "message" && body.text !== null && senderOf({ id: body.message }) === null) {
    link.nowOnQueue = false;
    if (body.state === "queued") void sendNow(key);
  }
  if (isWork(body)) link.worked = true;
  // A run whose briefing waits is spoken to once a command makes it do
  // something: run a tool, or answer with words of the model's own.
  if (
    (body.type === "toolStarted" ||
      (body.type === "turnEnded" && (body.usage?.outputTokens ?? 0) + (body.usage?.reasoningTokens ?? 0) > 0)) &&
    wentOn(key)?.briefing != null &&
    wentOn(key)?.heard !== true
  )
    spoke(key);
  if (
    body.type === "compacting" ||
    body.type === "compacted" ||
    body.type === "compactFailed" ||
    body.type === "turnEnded" ||
    body.type === "ended"
  )
    link.compactAsked = false;
  if (body.type === "message" || body.type === "turnStarted" || body.type === "ended")
    settleNotes(key, link);
  // What was weighed of a rest no longer holds once a turn starts.
  if (body.type === "turnStarted" || body.type === "ended") reached.delete(key);
  if (body.type === "ended") compactedAtFigure.delete(key);
  const session = byKey(key);
  if (session === null) return;
  if (usedElsewhere) usedOnScreen(session.token);
  if (session.needsUser && (body.type === "message" || body.type === "command")) {
    // Older hosts report only the sender and delivery state.
    const settles = body.settlesQuestion ?? (body.type === "command"
      ? body.state === "queued" || body.state === "running"
      : body.author ? body.author === "user" : usedElsewhere || taken);
    if (settles) userWrote(key);
  }
  if (body.type === "conversationPolicy" && body.policy.effective === "auto" && previousPolicy !== "auto")
    void restoreOutage(session.project, previousPolicy !== undefined);
  if (body.type === "notice" && body.reviewerOutage) void checkOutage(session.project);
  if (body.type === "permissionDecision" && body.decision.review && !body.decision.review.cached &&
      reviewerOutages.has(hostOf(session.project))) void checkOutage(session.project);
  // A run seen below its figure compacts at it again once it is back.
  if (body.type === "context" && body.used !== null && body.used < (goesOnAt(session) ?? 0))
    compactedAtFigure.delete(key);
  if (body.type === "message" || body.type === "turnStarted") emptyDraft(session.token, false);
  switch (body.type) {
    case "ready":
      identify(session, body.sessionId);
      if (unspoken(session)) emptyDraft(session.token, true);
      // This run started on the workflow the row follows now.
      rememberWorkflow(session);
      keepRunMode(session, link);
      // A session under a Codex profile lists what the profile offers,
      // which says nothing of what the account does.
      if (session.profile === null) {
        heardOffers(
          session.agent,
          session.account,
          body.models.map((model) => model.value),
          body.defaultModel ?? body.models.find((model) => model.value === "default")?.resolved ?? null,
        );
        heardCatalog(session.agent, hostOf(session.project), session.account, body.models);
      }
      if (capsOf(session.agent).defaultModelOnly) session.runsOn = body.model ?? body.defaultModel ?? null;
      else if (link.onTeamsModel) {
        // The team gave its lead another model or effort than the ones
        // last chosen: those are not what the run started on.
        if (session.carried !== null && body.model !== session.carried.model)
          session.carried = { ...session.carried, model: null, effort: null };
        session.model = body.model;
      }
      // A run on the team's model keeps the effort it reports: the team
      // may have given one other than the effort last chosen.
      keepRanOn(session, body.sessionId, link.onTeamsModel ? body.effort : (session.carried?.effort ?? null));
      link.onTeamsModel = false;
      if (!harnessAt(session.project, session.agent)?.conversationPolicies && session.modeGiven !== null && session.modeNamed === session.modeGiven && body.mode !== session.modeGiven)
        void fallBack(key, link, session.agent, session.modeGiven, body.mode);
      else if (session.carried !== null) link.settlingChoice = fallBackCarried(key, link, session, session.carried);
      break;
    case "conversationPolicy":
      keepRunMode(session, link);
      break;
    case "configured":
      if (!capsOf(session.agent).defaultModelOnly) session.model = body.model;
      else {
        // A new model is the one chosen; an effort or a mode changed on
        // the agent's default leaves the session on no model chosen.
        if (body.model !== session.runsOn) session.model = body.model;
        session.runsOn = body.model;
      }
      if (session.id !== null) keepRanOn(session, session.id, body.effort, link.modelChosen);
      keepRunMode(session, link);
      break;
    case "agentSettings":
      if (session.id !== null) keepRunSettings(session.id, session.agent, chosenValues(body.settings));
      break;
    case "titled":
      renamed(key, body.title);
      break;
    case "agentTitled":
      titled(key, body.title);
      break;
    case "limits":
      heardLimits(hostOf(session.project), session.account, body, savedLogin(session)?.folder || undefined);
      break;
    case "limitReached":
      if (body.reviewTakeover) {
        reviewTakeovers.add(session.token);
        runOver(key);
      }
      link.limitReached = { window: body.window, resetsAt: body.resetsAt };
      break;
    case "state":
      if (body.state === "idle" && session.turnEnd !== "cut" && session.turnEnd !== "failed")
        session.background = leftRunning(link.conversation.tasks);
      settle(session, body.state, before, link, false, body.stopped);
      if (body.state === "idle") void weighFigure(key);
      break;
    case "taskFinished":
      // What it left running no longer names what has finished; the turn
      // that takes the result up says the rest again as it ends.
      if (!session.working && session.background.length > 0) session.background = leftRunning(link.conversation.tasks);
      // A rest a subagent held is weighed once it is done.
      void weighFigure(key);
      break;
    case "turnStarted": {
      session.turnEnd = null;
      link.limitReached = null;
      // A reviewer taken up again after its limit answers for itself.
      reviewTakeovers.delete(session.token);
      const automatic = body.messages.every((id) => senderOf(link.conversation.messages[id]) !== null);
      if (session.needsUser && (body.settlesQuestion ?? !automatic)) userWrote(key);
      turnMoved(key, true, automatic);
      beganTurn(session);
      break;
    }
    case "turnEnded":
      // Interrupted is the user's stop; a turn that failed ended on an
      // error, a usage limit among them, which is said for what it is.
      session.turnEnd = body.outcome === "done" ? "done" : body.outcome === "interrupted" ? "cut" : "failed";
      if (body.outcome === "done" && body.needsUser) turnQuestion(session, body.needsUser);
      session.background = body.outcome === "done" ? leftRunning(link.conversation.tasks) : [];
      session.failure = body.outcome === "failed" ? failureOf(null, body.error === null ? null : shown(body.error)) : null;
      logUsage(session, "turn", {
        outcome: body.outcome,
        tokens: body.usage,
        context: link.conversation.context?.used ?? null,
      });
      // Only the agent's own word that the usage limit refused the turn
      // is taken as that: the event just before a turn that failed.
      if (body.outcome === "failed" && link.limitReached !== null && !reviewTakeovers.has(session.token))
        limitEnded(key, link.limitReached.window, link.limitReached.resetsAt);
      else {
        const empty = body.outcome === "done" && !body.usage?.outputTokens && !body.usage?.reasoningTokens;
        turnMoved(key, false, empty);
        const reset = autoResume.stopped[key]?.resetsAt ?? autoResume.limited[key];
        if (reset !== undefined) {
          if (ending !== null) ending.notificationOnly = true;
          link.conversation.stoppedAt = { window: "session", resetsAt: reset / 1000 };
        }
      }
      link.limitReached = null;
      break;
    case "ended":
      link.limitReached = null;
      runOver(key);
      ended(session, link, body.code, body.clean, { stopped: body.stopped, question: body.needsUser });
      break;
  }
}

/** The work a run leaves going in its background as its turn ends, each
    by what it says it does: a shell command or another task of the
    agent's still running, which it takes up in a turn of its own once it
    finishes. A subagent at work keeps the run working, and housekeeping
    the agent does on its own account is no work of the session's. At
    most the first three are named, as a terminal session's stop gives. */
export function leftRunning(tasks: Task[]): string[] {
  return tasks
    .filter((task) => task.status === "running" && !task.ambient && task.kind !== "agent")
    .slice(0, BACKGROUND_MOST)
    .map((task) => task.description?.trim() || (task.kind === "shell" ? "a command" : "a task"));
}

/** How many tasks left running in the background a session names. */
const BACKGROUND_MOST = 3;

/** The words of what allowing a request for the session keeps, while the
    request is open: null for a request this run did not ask, and for a
    permission mode, which the conversation keeps into its next run. */
function grantOf(link: Link, id: string): string | null {
  const request = link.conversation.requests.find((known) => known.request === id);
  if (request === undefined || request.state !== "open" || request.asked.type !== "permissionAsked") return null;
  const kept = request.asked.choices.find((offer) => offer.choice === "allowSession")?.remembers ?? null;
  if (kept === null || !kept.endsWith(FOR_SESSION) || KEEPS_MODE.test(kept)) return null;
  return kept.slice(0, -FOR_SESSION.length);
}

/** How an offer says it keeps what it allows until the run ends. One that
    keeps it for the rest of a turn has let go of it by the time the
    session is at rest. */
const FOR_SESSION = " for the rest of this session";
/** How Claude Code's offer to switch the permission mode for the rest of
    the session says what it keeps. */
const KEEPS_MODE = /permission mode for the rest of this session$/;

/** The conversation's id is the row's: what resuming takes, and what the
    agent's own tools name the session by. */
function identify(session: Session, id: string) {
  if (session.id === id) return;
  const before = session.id;
  earlierIdChanged(session.key, before, id);
  session.id = id;
  keepToken(session);
  adopt(session.project, id);
  identified(session.key, id);
  agentIdentified(session.key, id, before);
  readsOnlyIdentified(session.key, id, before);
  // A conversation that went on from another goes by the row's name.
  keepName(session);
}

/** The row says what the session's events say it is doing. A session that
    stops working or asking on its own while nobody looks is unread, with the first
    line of what the agent last said unless it left a line of its own, when
    the agent did something of its own meanwhile: a compaction the agent
    does by itself while idle is housekeeping, and marks nothing. */
function settle(
  session: Session,
  state: IntegratedState,
  before: IntegratedState | null,
  link: Link,
  reattached = false,
  stopped = false,
) {
  const working = state === "working";
  const asking = state === "asking";
  const changed = session.working !== working || (session.needs === "permission") !== asking;
  session.working = working;
  session.needs = asking ? "permission" : null;
  if (changed) {
    session.changedAt = Date.now();
    // A window taking up a run already going draws it as it is, which is
    // no activity of the session.
    if (!reattached) touched(session);
  }
  if (stopped) {
    link.worked = false;
    return;
  }
  if (asking && before !== "asking") rang(session.key);
  else if (state === "idle" && before !== null && before !== "idle") {
    const worked = link.worked;
    link.worked = false;
    if (!worked) return;
    const line = lastWords(link.conversation.entries);
    lineComing(session.key);
    if (session.note === null && line !== null) noted(session.key, line);
    else rang(session.key);
  }
}

/** The first line of the last thing the agent said in the main thread in
    its latest turn: its last words, or the thinking drawn in sight after
    them. A turn that said nothing leaves no line, and a turn that made a
    review says the review is done. */
export function lastWords(entries: Conversation["entries"]): string | null {
  const latest = entries.findLast((entry): entry is Extract<typeof entry, { kind: "agent" }> => entry.kind === "agent");
  if (
    latest !== undefined &&
    entries.some((entry) => entry.kind === "review" && entry.turn === latest.turn && entry.review !== null)
  )
    return REVIEW_DONE;
  let turn: number | null = null;
  for (let at = entries.length - 1; at >= 0; at--) {
    const entry = entries[at];
    if (entry.kind !== "agent") continue;
    if (turn !== null && entry.turn !== turn) return null;
    turn = entry.turn;
    const said = lastSaid(entry.parts);
    if (said !== null) return said;
  }
  return null;
}

function lastSaid(parts: Part[]): string | null {
  const thoughts = thoughtAnswers(parts, true);
  for (let at = parts.length - 1; at >= 0; at--) {
    const part = parts[at];
    if (part.kind !== "text" && !(part.kind === "thinking" && thoughts.has(part))) continue;
    const line = part.text
      .split("\n")
      .map((candidate) =>
        candidate
          .replace(/^[#>*\-\s]+/, "")
          .replace(/\*\*|__|`/g, "")
          .trim(),
      )
      .find((candidate) => candidate !== "");
    if (line !== undefined) return line;
  }
  return null;
}

function ended(session: Session, link: Link, code: number | null, clean: boolean, { stopped, question }: { stopped?: boolean; question?: TurnQuestion } = {}) {
  if (link.handle !== null) byHandle.delete(link.handle);
  link.handle = null;
  link.startedHere = null;
  // A run a reopen stopped goes on the other way, and its row never ends.
  if (runEnded(session.key)) return;
  session.status = clean && !link.conversation.notLoggedIn ? "exited" : "crashed";
  hostQuestion(session, stopped ? undefined : question);
  session.exitCode = code;
  session.working = false;
  session.needs = null;
  session.changedAt = Date.now();
  if (!stopped && !session.needsUser) rang(session.key);
  // The transcript is complete now, so the history it belongs in moved.
  void loadHistory(session.project);
}

/**
 * Starts the agent behind a row whose status is starting: a new session,
 * or the one the row resumes, told the workflow it follows as a terminal
 * session is. In a folder the agent does not trust yet the start is
 * refused, and the row waits for the user's answer.
 */
export async function launch(key: string): Promise<void> {
  const session = byKey(key);
  if (session === null || session.kind !== "integrated") return;
  const link = linkFor(key);
  if (link.attaching !== null && (await link.attaching) === "up") return;
  if (link.handle !== null || link.busy) return;
  if (kept.has(key) && (await tookUpKept(key))) return;
  if (link.handle !== null || link.busy) return;
  link.busy = true;
  link.untrusted = false;
  // What a resumed session said before goes above what this run says; a
  // fork nothing was said in yet shows what it goes on from.
  const again = forks.again(key);
  if (again === null && startUnsettled(session) && !(await onCurrent(key))) {
    link.busy = false;
    return;
  }
  if (again === null) earlierAtStart(session, link.conversation, !link.unspoken);
  else earlierOfFork(session, link.conversation, again);
  try {
    // A resumed row finds out here what it follows, and a lost workflow
    // fails it with the question for the user.
    const told = await toldAtStart(key);
    const starting = byKey(key);
    if (told === null || starting === null) {
      link.busy = false;
      return;
    }
    // A cold and large conversation goes on fresh from its notes, under
    // its earlier messages, which are still drawn from the old one. A fork
    // nothing was said in yet is forked again instead.
    if (starting.resumedFrom !== null && again === null) {
      const notesAt = goesOnAt(starting);
      const resume = await takeUp(starting, notesAt === null ? {} : { figure: notesAt });
      // The row follows the conversation it goes on with or from, and a row
      // with nothing to go on from follows none.
      starting.resumedFrom = resume ?? wentOn(key)?.from ?? null;
      // A fresh run resumed before its briefing went was not begun here.
      link.conversation.wentOn = resume === null && wentOn(key) !== null;
      link.conversation.afterLimit = null;
      // A row whose id held nothing goes on with what is stored, and says so.
      const lost = lostAt(key);
      if (lost !== null)
        link.conversation.apply({ type: "notice", level: "info", message: lostText(starting.agent, lost) });
      // The row keeps the name it showed, which its old conversation gave.
      if (link.conversation.wentOn) starting.title ??= knownName(starting);
    }
    await begin(key, link, starting, told);
  } catch (error) {
    await startFailed(key, link, error);
  }
  settleRun(key);
}

/** What the view says of a start that found nothing stored under the id
    the row took up. It names the id by its start, which History finds the
    conversation by should it be stored where the agent did not look. */
function lostText(agent: HarnessId, lost: Lost): string {
  const short = lost.id.slice(0, 8);
  const kept = `${harnessLabel(agent)} kept no record of this session's last run, ${short}`;
  const found = ` History finds it by ${short} if it is stored elsewhere.`;
  if (lost.to !== null) return `${kept}, so it goes on from the conversation before it.${found}`;
  const before = lost.earlier ? ", nor of the conversations before it" : "";
  const notes = lost.notes ? " from its notes" : "";
  return `${kept}${before}, so it goes on as a fresh conversation${notes}.${found}`;
}

/** What a session another started as one of its agents tells the core, so
    it joins the starter's run where the starter is in one. */
function joiningOf(key: string, starting: Session): { joining?: Joining } {
  const by = starterTokenOf(starting);
  const agent = agentOfRow(key, starting.id);
  if (by === null || agent === null) return {};
  return { joining: { by, agent: agent.title, ...(starting.prompt ? { brief: starting.prompt } : {}) } };
}

/** What a start tells the core of the run it is in: the team it leads,
    which begins the run on its first start and engages it again on every
    later one, an ended run's too, so a row that says it leads a team
    always runs as its lead; else the run it joins as another's agent.
    Never both, and no team while agents are switched off. */
function runOfStart(
  key: string,
  link: Link,
  starting: Session,
): { team?: string; again?: boolean; fromHere?: boolean; joining?: Joining } {
  if (starting.team === null) return joiningOf(key, starting);
  if (!switches.agents) return {};
  if (startsFromHere(starting.token)) return { team: starting.team, fromHere: true };
  const first = starting.resumedFrom === null && link.conversation.untouched;
  return first ? { team: starting.team } : { team: starting.team, again: true };
}

/** Asks the core to start the agent behind a row, as the row is now and
    told what it is told, and takes the run up once it is. */
async function begin(key: string, link: Link, starting: Session, told: Told, stopping?: Promise<void>) {
  if (starting.team !== null && !switches.agents) startedWithout(link, starting.team, "off");
  const runsAs = runsAsOf(starting);
  link.ranOn = {
    agent: starting.agent,
    told: toldText(told.instructions, told.startOnly),
    team: starting.team,
    runsAs,
  };
  link.granted = [];
  settleAutoResume(key);
  const policies = harnessAt(starting.project, starting.agent)?.conversationPolicies;
  const mode = policies ? undefined : startMode(starting, link);
  const previous = link.conversation.settings.policy;
  starting.modeNamed = mode ?? null;
  const run = runOfStart(key, link, starting);
  // A new session the user started, leading a team from its first start,
  // begins on the model and at the effort the team gives its lead where
  // it gives them. The core decides: it is told which of the model and
  // effort sent are only those last chosen for the agent, rather than
  // chosen for this row.
  const teamFirst = run.team !== undefined && run.again !== true && carriedFor(starting) !== null;
  link.onTeamsModel = teamFirst && !link.modelChosen;
  // A session started at an effort its starter named starts there, else
  // as an agent at the agent's effort, and one taken up again at the
  // effort it last ran at, each lowered as a carried one is where its
  // model does not take it.
  const startsAt =
    ownStartsAt(key) ??
    (switches.agents ? agentStartsAt(key) : null) ??
    (starting.resumedFrom === null ? null : (ranOn(starting.resumedFrom, starting.agent)?.effort ?? null));
  const kept = link.fromMachine ?? carriedFor(starting);
  link.reportingMachineChoice = link.fromMachine !== null;
  link.fromMachine = null;
  const carried =
    startsAt === null ? kept : { model: kept?.model ?? null, effort: startsAt, mode: kept?.mode ?? null };
  const effort = startEffort(starting, link, carried);
  const lastChosen = teamFirst
    ? { model: !link.modelChosen, effort: !(link.effortChosen && starting.profile === null) && startsAt === null }
    : undefined;
  starting.carried =
    carried === null
      ? null
      : { model: carried.model, effort: effort ?? null, mode: mode === carried.mode ? carried.mode : null };
  const went = wentOn(key);
  const agentSettings = {
    ...startAgentSettings(starting),
    ...(capsOf(starting.agent).offersStepTools && (!switches.steps || hostOf(starting.project) !== null)
      ? { stepTools: switches.steps ? "on" : "off" }
      : {}),
  };
  // A fork's start forks the conversation of the session it is a fork of,
  // and one nothing was said in yet forks it again.
  const fork = forks.start(key);
  const forked = fork === null ? forks.again(key) : null;
  // A run that went on from notes starts fresh, unless the row follows
  // that fresh run itself, taken up again before its briefing went.
  const from = went === null || went.id === starting.resumedFrom ? (starting.resumedFrom ?? undefined) : undefined;
  link.beganIt = from === undefined && fork === null && forked === null;
  link.announced = null;
  link.answered = false;
  link.refused = false;
  link.conversation.precaution = false;
  const most = policies || mode !== undefined || starting.resumedFrom === null ? null : mostOf(starting.resumedFrom);
  const started = await launchWithTrust(key, {
    agent: starting.agent,
    project: starting.project,
    cwd: starting.startIn ?? undefined,
    session: from,
    ...(went?.briefing == null ? {} : { briefing: {
      from: went.from, context: went.context, briefing: went.briefing, spoken: went.spoken,
      lost: went.lost, alone: went.alone,
    } }),
    token: starting.token,
    model: starting.model ?? undefined,
    ...(policies ? { policy: { selected: previous?.selected ?? policyKept(starting.agent, starting.resumedFrom === null ? null : modeOf(starting.resumedFrom)), parentStanding: previous?.parentStanding ?? null } } : { mode }),
    ...(most === null ? {} : { mostMode: most }),
    effort,
    configDir: sessionDir(starting),
    account: dirsFor(starting.account),
    // A row with neither a switch turned by hand nor an agent known leaves
    // it to the core, which keeps a member that reads only reading only.
    readsOnly: readsOnlyAtStart(starting),
    ...(runsAs === null ? {} : { harnessAgent: runsAs }),
    profile: starting.profile ?? undefined,
    ...told,
    ...originOf(starting),
    continues: takesOverFrom(key, from ?? null) ?? undefined,
    name: rowName(starting) ?? undefined,
    ...aboutOf(starting, "integrated"),
    ...run,
    ...(lastChosen === undefined ? {} : { lastChosen }),
    ...(Object.keys(agentSettings).length === 0 ? {} : { agentSettings }),
    ...(fork === null ? {} : { fork }),
    ...(forked === null ? {} : { forked }),
  }, async (options) => {
    // Capture this pick before a second one changes the row, but let
    // the core accept the stop before claiming the token again.
    if (stopping) await stopping;
    return core().integratedStart(options);
  });
  // Another device or computer started the session again as this start was
  // on its way, and the row follows that run: this one is let go, so the
  // session never runs twice.
  const other = link.takingUp ?? link.handle;
  if (other !== null && other !== started.id) {
    // Only once that run is taken up: where it was gone, or the machine
    // was not reached ("failed"), the row keeps this one, so it never stops
    // the only run it knows works.
    const began = link.beganIt;
    const up = link.handle !== null || (link.attaching !== null && (await link.attaching) === "up");
    if (up && link.handle !== started.id) {
      letGo(started.id);
      return;
    }
    link.beganIt = began;
  }
  link.busy = false;
  if (link.beganIt) link.announced = started.sessionId;
  if (run.fromHere === true) startedFromHere(starting.token);
  const owed = keepOwedTeamLine(starting.token);
  if (owed !== null) link.conversation.teamLine(owed.text, owed.at);
  const row = byKey(key);
  if (row === null) {
    // The row was closed while the agent came up: nothing owns it now.
    stopped.add(started.id);
    claim(started.id);
    core()
      .integratedStop(started.id)
      .catch(() => {});
    return;
  }
  row.following = false;
  link.briefing = started.briefing ? { message: started.briefing.message ?? null } : undefined;
  if (started.briefing) coreBriefing(key, started.briefing, from);
  link.startedHere = started.id;
  link.handle = started.id;
  link.laid = null;
  // A fork that could not be made again goes on as a fresh conversation,
  // without what it was forked from above it.
  if (forked !== null && started.unforked !== undefined) {
    const notice = forks.unmade(key, started.unforked);
    row.resumedFrom = null;
    const fresh = new Conversation(clock);
    fresh.keptTeamLines = link.conversation.keptTeamLines;
    fresh.settings = link.conversation.settings;
    clearStop(link);
    link.conversation = fresh;
    fresh.apply({ type: "notice", level: "info", message: notice });
  }
  if (started.ledNone !== undefined) ledNone(row, link, started.ledNone);
  link.ranWith = { compactAt: started.compactAt, compactsAsSet: started.compactsAsSet };
  heardRanWith(hostOf(row.project), link.ranWith);
  byHandle.set(started.id, key);
  if (row.status !== "running") {
    row.status = "running";
    // A row its agent's setting moved says nothing new.
    if (!movingBySetting(key)) row.changedAt = Date.now();
  }
  runUp(key);
  // Chosen while this run started: made on it now, the choice already kept.
  if (!link.restarting && link.after !== null) {
    const later = link.after;
    link.after = null;
    void configure(key, later, false);
  }
  row.error = null;
  row.exitCode = null;
  // A fork started again under a new id lets the old one go before the
  // row follows the new one.
  if (forked !== null && started.unforked === undefined)
    forks.started(key, started.sessionId, forked, started.fork ?? null);
  for (const body of claim(started.id)) deliver(key, link, body);
  if (link.conversation.settings.policy?.effective === "auto") void restoreOutage(row.project);
  if (started.sessionId !== null) identify(row, started.sessionId);
  if (fork !== null) forks.started(key, started.sessionId, null, started.fork ?? null);
  // Every start and resume keeps the copy of the workflow this run was
  // started on, which a reload goes on with; an agent that makes its own
  // id is kept once ready names it.
  rememberWorkflow(row);
  sendWaiting(row, link);
}

/** Work addressed to this row goes to whichever run won its start. */
function sendWaiting(row: Session, link: Link) {
  const key = row.key;
  if (row.prompt !== null && !link.prompted && link.handle !== null) {
    link.prompted = true;
    const message = row.pluginPrompt;
    delete row.pluginPrompt;
    link.promptMessage = send(key, row.prompt, [], starterOf(key) ?? pluginMarkFor(key), [], undefined, message);
  }
  // A run refused as it came up has ended already: the next is sent them.
  if (link.handle !== null) for (const one of link.owed.splice(0)) send(key, one.text, one.images, one.from);
}

/** Says in the conversation that a lead's start leads none of its team,
    and why: on every such start. */
function startedWithout(link: Link, team: string, why: LedNone) {
  const words =
    why === "off"
      ? "agents and teams are switched off"
      : why === "gone"
        ? "it is no longer in use"
        : "its run is no longer kept";
  link.conversation.apply({ type: "notice", level: "info", message: `Started without the team ${team}: ${words}.` });
}

/** A lead started again leads none of its team, as the core answered. A
    team gone, or a run no longer kept, leaves the row leading none from
    now on; agents switched off leave it the team for when they are on. */
function ledNone(row: Session, link: Link, why: LedNone) {
  const team = row.team;
  if (team === null) return;
  startedWithout(link, team, why);
  if (why === "off") return;
  row.team = null;
  if (link.ranOn !== null) link.ranOn = { ...link.ranOn, team: null };
  keepToken(row);
}

/** What a row's start does where the row is a fork: what it tells the
    core to fork, and what follows the core's answer. */
interface ForkHooks {
  start: (key: string) => ForkFrom | null;
  /** Where the row was forked from, where it is a fork nothing was said
      in yet, which its start forks again. */
  again: (key: string) => SessionFork | null;
  started: (key: string, conversation: string | null, again: SessionFork | null, told: SessionFork | null) => void;
  /** A fork started again could not be made again, for why: the row is
      no longer a fork. Answers what its thread says of it. */
  unmade: (key: string, why: string) => string;
  /** True where the row was a fork, which its failure is then said for. */
  failed: (key: string, why: string) => boolean;
}

let forks: ForkHooks = {
  start: () => null,
  again: () => null,
  started: () => {},
  unmade: (_key, why) => why,
  failed: () => false,
};

/** Sets what a fork's start does. */
export function onForks(hooks: ForkHooks) {
  forks = hooks;
}

/** What the core answers, in part, for a start of a session another
    device is starting again at that moment. */
const STARTED_ELSEWHERE = "being started again on another device";

/** Takes the first prompt not sent yet and the messages waiting for the
    run off a row, in the order they were to go. A terminal is typed words
    alone, so images left out are named. */
function takeUnsent(row: Session, link: Link, error: unknown): string[] {
  const words = (text: string, images: number) =>
    images === 0 ? text : `${text} (${images === 1 ? "an image" : `${images} images`} left out)`.trim();
  const unsent = row.prompt !== null && !link.prompted ? [row.prompt] : [];
  for (const one of link.owed.splice(0)) unsent.push(words(one.text, one.images.length));
  for (const one of link.queued.splice(0)) {
    // What went ahead of the words counts as not told.
    one.miss(error);
    unsent.push(words(one.words, one.images));
  }
  return unsent.filter((text) => text.trim() !== "");
}

async function startFailed(key: string, link: Link, error: unknown) {
  link.busy = false;
  // A window can win the start without sending a started event.
  const row = byKey(key);
  if (error instanceof LiveRun && row) {
    if (error.terminal) {
      const unsent = takeUnsent(row, link, error);
      followTerminal(row, error.handle);
      if (unsent.length > 0) unsentTo(key, unsent);
      return;
    }
    if (await reattach(key, error.handle, true, { following: true }) === "up") {
      sendWaiting(row, link);
      return;
    }
  }
  // The core tells of the other device's run before it lets the start
  // that lost go: a row already taking that run up follows it, and fails
  // only where the run it took up was gone.
  if (message(error).includes(STARTED_ELSEWHERE) && (link.takingUp !== null || link.handle !== null)) {
    const attaching = link.handle === null ? link.attaching : null;
    if (attaching !== null)
      void attaching.then((how) => {
        if (how !== "up" && link.handle === null && byKey(key) !== null) failed(key, message(error));
      });
    return;
  }
  const session = byKey(key);
  if (session === null || forks.failed(key, message(error))) return;
  if (isUntrusted(error)) {
    link.busy = true;
    const folder = session.startIn ?? session.project;
    try {
      link.trustPlace = trustPlace(folder, await trustStatus(trustOptions(session)));
    } catch (error) {
      link.trustPlace = undefined;
      if (links.get(key) === link && byKey(key) !== null && link.handle === null)
        failed(key, message(error));
      return;
    } finally {
      link.busy = false;
    }
    if (links.get(key) !== link || byKey(key) === null || link.handle !== null) return;
    link.untrusted = true;
    failed(key, "The folder is not trusted yet.");
  } else failed(key, message(error));
}

/** A change of the settings a run is on, of whether it reads only, and of
    the agent's own settings by key. */
type Change = { policy?: import("./coreTypes").Policy; model?: string; mode?: string; effort?: string; readsOnly?: boolean; agent?: AgentValues };

/** The values of the agent's own settings chosen for the session, one
    chosen at its default among them, and none its configuration sets. */
function chosenValues(settings: AgentSetting[]): AgentValues {
  return Object.fromEntries(
    settings.flatMap((setting) => (setting.chosen === undefined ? [] : [[setting.key, setting.chosen]])),
  );
}

/** The agent's own settings a run starts on: those chosen for its
    conversation where it goes on from one, else for a new session the user
    started those last chosen for its agent. A session under a Codex
    profile, whose file says such things, and one another session started
    take none of those kept for the agent. */
function startAgentSettings(starting: Session): AgentValues {
  const id = starting.id ?? starting.resumedFrom;
  if (id !== null) return ranOn(id, starting.agent)?.agentSettings ?? {};
  if (carriedFor(starting) === null || starting.profile !== null) return {};
  return chosenFor(starting.agent).agentSettings ?? {};
}

/** What a run is started on, to tell whether the run behind a row is the
    one the row says: the agent, the workflow's instructions and whether
    they take the agent's own subagents away, and the team it leads. */
interface Run {
  agent: HarnessId;
  told: string | null;
  team: string | null;
  /** The harness's own agent the run was started as, by name, or null. */
  runsAs: string | null;
}

function runOf(session: Session): Run {
  const workflow = session.workflow;
  return {
    agent: session.agent,
    told: workflow === null ? null : toldText(orchestratorPrompt(workflow), startsOnly(workflow)),
    team: session.team,
    runsAs: runsAsOf(session),
  };
}

/** The harness's own agent the row's run is started as: its agent's, where
    that runs as itself on the row's harness and agents are switched on. */
function runsAsOf(session: Session): string | null {
  return switches.agents ? runsAsOn(session.key, session.id, session.agent) : null;
}

function toldText(instructions: string | undefined, startOnly: boolean | undefined): string | null {
  return instructions === undefined ? null : `${startOnly === true}\n${instructions}`;
}

function sameRun(a: Run | null, b: Run): boolean {
  return a !== null && a.agent === b.agent && a.told === b.told && a.team === b.team && a.runsAs === b.runsAs;
}

/**
 * Whether a row is a new conversation nothing has been said in yet: one
 * the user started, not resumed and not started by another session, its
 * run starting or running, with no message sent and no turn run. Such a
 * row can still be put under another workflow.
 */
export function unspoken(session: Session): boolean {
  if (session.kind !== "integrated" || session.resumedFrom !== null || session.prompt !== null) return false;
  if (session.status !== "starting" && session.status !== "running") return false;
  if (starterOf(session.key) !== null) return false;
  const link = links.get(session.key);
  return link === undefined || (!link.untrusted && link.conversation.untouched);
}

/**
 * Puts a new conversation nothing has been said in under a workflow, or
 * under none, by its name: the row is the workflow's orchestrator from
 * now, as a session started under it is, and the run behind it starts
 * again under it, keeping the row and its token. The restart waits for a
 * start that is on its way, and never comes after a message: the run is
 * stopped before a message could be sent to it. The words being written
 * stay where they are, and a message sent meanwhile waits for the new run.
 */
export function follow(key: string, name: string | null) {
  const session = byKey(key);
  if (session === null || !unspoken(session) || (session.workflow?.name ?? null) === name) return;
  const workflow = name === null ? null : (workflowNamed(name) ?? null);
  if (name !== null && workflow === null) return;
  const link = linkFor(key);
  link.startedOn ??= session.agent;
  if (!putUnder(key, workflow, link.startedOn)) return;
  if (workflow !== null) session.team = null;
  settleRun(key);
}

/**
 * Makes a new conversation nothing has been said in the lead of a team, by
 * its name, or of none: it leaves any workflow and runs alone on the agent
 * it was started on, and the run behind it starts again as the team's
 * lead, as `follow` starts it again under a workflow.
 */
export function lead(key: string, name: string | null) {
  const session = byKey(key);
  if (session === null || !unspoken(session) || session.team === name) return;
  if (name !== null) hintSettled("team");
  const link = linkFor(key);
  link.startedOn ??= session.agent;
  if (session.workflow !== null) {
    if (!putUnder(key, null, link.startedOn)) return;
  } else if (!link.modelChosen && carriedFor(session) !== null) {
    // A model a team's lead took is the team's: a change of team starts
    // again from the model last chosen, unless the user picked one.
    session.model = modelToStart(session.agent, session.account);
  }
  session.team = name;
  settleRun(key);
}

/** What the thread says where a session took up a team, left one, or
    switched from one to another. */
export function teamLineWords(left: string | null, leads: string | null): string {
  if (left === null) return `Leads ${leads} from here`;
  if (leads === null) return `Left ${left} here`;
  return `Left ${left}, leads ${leads} from here`;
}

/** Whether a session something was said in can take up a team, leave the
    one it leads or switch now: at rest, with its run up, nothing on its
    way and nothing asked of the user. */
export function teamTakesNow(key: string): boolean {
  const session = byKey(key);
  const link = links.get(key);
  return (
    session !== null &&
    link !== undefined &&
    session.id !== null &&
    link.handle !== null &&
    !link.busy &&
    !link.restarting &&
    !session.working &&
    link.conversation.open.length === 0 &&
    link.queued.length === 0
  );
}

/**
 * Has a session something was said in lead a team from here, by its name,
 * leave the one it leads for none, or switch from one to another. The run
 * behind the row is stopped and its conversation resumed under what the
 * row now says: a team taken up begins its run anew, counting from the
 * commit its folder is at, with what is not committed as its change. A
 * run the session led is ended first, which the core does only once its
 * lead is stopped; the sessions its team started keep running, in no
 * run. The agent the session worked as is dropped on taking a team up.
 * The model and the effort stay as they are, and what the row leads is
 * kept for its conversation, so a reload goes on with it: until a start of
 * it goes through, the team taken up begins from here. A line in the
 * thread says what changed, kept for the conversation too, once the run
 * the session led has ended. Where the run could not be ended, the row
 * leads the team it led, as it did, and the thread says nothing of it.
 * `held` is how many files are not committed where the team is taken up,
 * as last read. A conversation nothing was said in goes the way `lead`
 * takes. Answers whether it went.
 */
export async function leadFromHere(key: string, name: string | null, held: number | null = null): Promise<boolean> {
  const session = byKey(key);
  if (session === null || session.team === name) return false;
  if (unspoken(session)) {
    lead(key, name);
    return true;
  }
  const link = links.get(key);
  if (link === undefined || !teamTakesNow(key)) return false;
  const left = session.team;
  if (name !== null) hintSettled("team");
  if (name !== null && agentOfRow(key, session.id) !== null) {
    // Dropped without a word to the run, which is stopped next.
    pickAgent(key, session.id, null);
    keepLastAgent("composer", null);
    link.picked = null;
  }
  const leads = (team: string | null) => {
    session.team = team;
    keepToken(session);
  };
  const takenUp = takenUpOf(session.token);
  leads(name);
  session.resumedFrom = session.id;
  if (name !== null) tookUpHere(session.token, held);
  else noneTakenUp(session.token);
  // Once the run the session led has ended, or where it led none.
  const at = Date.now();
  const text = teamLineWords(left, name);
  const went = () => {
    owesNoTeamLine(session.token);
    keepTeamLine(session.token, { text, at });
    link.conversation.teamLine(text, at);
    if (name !== null) rereadHeld(session.token, session.startIn ?? session.project);
  };
  if (left === null) went();
  else owesTeamLine(session.token, { text, at });
  const handle = link.handle!;
  link.handle = null;
  link.conversation.letGo();
  byHandle.delete(handle);
  stopped.add(handle);
  const stopping = core()
    .integratedStop(handle)
    .catch(() => {});
  link.busy = true;
  link.restarting = true;
  try {
    // The core keeps the run of a lead it still runs, so the end waits
    // for the stop.
    await stopping;
    if (left !== null) {
      try {
        await core().runEnd(session.project, session.token);
      } catch (error) {
        // The run goes on, so the row still leads it as it did.
        leads(left);
        putBack(session.token, takenUp);
        owesNoTeamLine(session.token);
        throw error;
      }
      went();
    }
    await begin(key, link, session, toldFor(session));
    if (left !== null) void readRun(key);
  } catch (error) {
    await startFailed(key, link, error);
    link.after = null;
    upAgain(link, error);
    return false;
  }
  await applyAfter(key, link, true);
  upAgain(link);
  return true;
}

/** The agent a new conversation runs on under no workflow: the one it was
    started on. */
export function aloneOn(session: Session): HarnessId {
  return links.get(session.key)?.startedOn ?? session.agent;
}

/** Starts the run behind a new conversation again when it is not the one
    its row now says: once no start is on its way, and only while nothing
    has been said in it. */
function settleRun(key: string) {
  const session = byKey(key);
  const link = links.get(key);
  if (session === null || link === undefined || link.busy || link.handle === null) return;
  if (!unspoken(session) || sameRun(link.ranOn, runOf(session))) return;
  void restart(key, session, link);
}

/** Applies a new conversation's account and harness before it has spoken. */
export function settleChatStart(key: string, choice: { account?: string | null; agent?: HarnessId } = {}) {
  const session = byKey(key);
  if (session === null || !unspoken(session)) return;
  if (choice.account !== undefined) { session.account = choice.account; session.accountNamed = true; }
  if (choice.agent !== undefined && session.agent !== choice.agent) { session.agent = choice.agent; session.model = null; }
  settleRun(key);
}

async function restart(key: string, session: Session, link: Link) {
  const handle = link.handle;
  if (handle === null) return;
  link.busy = true;
  link.restarting = true;
  const sameAgent = link.ranOn?.agent === session.agent;
  if (!sameAgent) {
    link.effortChosen = false;
    link.modelChosen = false;
  }
  // The new run starts in the user's last choice of mode: one asked for
  // while a run started again, else one asked of the run being left and
  // not answered yet. A model or an effort asked of that run goes with
  // it, since the pick sets the model and an effort is the model's.
  const asked: Change = Object.assign({}, ...link.unanswered);
  link.unanswered.clear();
  const mode = link.after?.mode ?? asked.mode;
  // Stopped at once, so nothing is sent to the run being left, and what it
  // says from here is let go.
  link.handle = null;
  link.conversation.letGo();
  byHandle.delete(handle);
  stopped.add(handle);
  const stopping = core()
    .integratedStop(handle)
    .catch(() => {});
  link.conversation.restarted(session.model, sameAgent);
  // The new run says what it runs on once it is up.
  session.runsOn = null;
  if (sameAgent && mode !== undefined) link.conversation.settings = { ...link.conversation.settings, mode };
  // What was asked while a run started again, other than the mode, is
  // made on the new run once it is up: a model only where no workflow
  // sets it.
  const { mode: _mode, model, ...rest } = link.after ?? {};
  const later: Change = { ...rest, ...(model === undefined || session.workflow !== null ? {} : { model }) };
  link.after = Object.keys(later).length === 0 ? null : later;
  leaveRun(session);
  try {
    // The core holds a team's run by its lead's token until it ends, and
    // tells a start under that token it leads the team: a run that led a
    // team and starts again leading none ends the team's run first.
    // The core keeps the run of a lead it still runs, so the end waits
    // for the stop.
    if (link.ranOn?.team != null && session.team === null) {
      await stopping;
      await core().runEnd(session.project, session.token);
    }
    await begin(key, link, session, toldFor(session), stopping);
  } catch (error) {
    await startFailed(key, link, error);
    link.after = null;
    upAgain(link, error);
    return;
  }
  // A pick made while this run came up starts it again at once, and what
  // was asked meanwhile waits for that run.
  const row = byKey(key);
  if (row !== null && link.handle !== null && unspoken(row) && !sameRun(link.ranOn, runOf(row))) {
    settleRun(key);
    return;
  }
  await applyAfter(key, link, true);
  upAgain(link);
  settleRun(key);
}

/** Makes on the run now behind the row what was asked while it started
    again, before a message waiting for it is sent: as the user's choice
    where `chosen` says so. */
async function applyAfter(key: string, link: Link, chosen: boolean) {
  const change = link.after;
  link.after = null;
  if (change === null || link.handle === null) return;
  link.busy = true;
  await configure(key, change, chosen);
  link.busy = false;
}

/** The run behind the row is up again, or did not come up: the messages
    sent meanwhile go to it in the order sent, or fail with `error`, before
    the row takes messages as it did. */
function upAgain(link: Link, error: unknown = null) {
  const handle = link.handle;
  for (const { go, miss } of link.queued.splice(0)) {
    if (handle !== null) go(handle);
    else miss(error ?? new Error("the session did not start again"));
  }
  link.restarting = false;
}

/** Whether a row takes a message now: its run is up and not being
    stopped, or starting again, when the message waits for the new run. */
export function takesMessage(key: string): boolean {
  const link = links.get(key);
  if (link === undefined || isStopping(key)) return false;
  return link.handle !== null || (link.restarting && byKey(key)?.status === "running");
}

/** The mode a session starts in: the one it last ran in, where the window
    knows it and the agent offers it, and for a new conversation another
    session started, the mode its starter gave it. Otherwise none is named,
    and the agent decides as it does in a terminal: by the mode a resumed
    conversation last ran in, where the agent keeps that, else by the
    user's own settings. A mode from those settings that the agent does
    not offer is left to them again rather than replaced. */
export function startMode(session: Session, link: Link): string | undefined {
  const given = session.resumedFrom === null ? (session.modeGiven ?? undefined) : undefined;
  // A new one the user started begins in the mode last chosen for its
  // agent.
  const carried = link.fromMachine?.mode ?? carriedFor(session)?.mode ?? undefined;
  const mode = link.conversation.settings.mode;
  if (mode !== null) {
    if (!offers(link, mode)) return given ?? carried;
    // A new conversation nothing has been said in starts again as a new
    // one would, unless the user chose its mode.
    return unspoken(session) && !link.modeChosen ? (given ?? carried) : mode;
  }
  if (session.resumedFrom !== null) return modeOf(session.resumedFrom) ?? undefined;
  // One reopened before anything was said in it starts in the mode kept
  // for the conversation it leaves.
  return given ?? (session.id === null ? undefined : modeOf(session.id)) ?? carried;
}

/** The effort a session starts at: for a new one the user started, the
    one last chosen for its agent, unless the user chose another for it
    already. Otherwise none is named, and the agent runs at its own. */
function startEffort(session: Session, link: Link, carried: Carried | null): string | undefined {
  if (carried === null) return undefined;
  const effort = link.conversation.settings.effort;
  if (link.effortChosen && effort !== null && session.profile === null) return effort;
  return carried.effort ?? undefined;
}

/** The model the agent runs a session given none on, among those it
    offers: the one the user's own configuration names, else the one the
    agent marks as its default, else its entry for its default, else the
    first it lists. */
export function defaultOffered(ready: Ready): Ready["models"][number] {
  const { models } = ready;
  return (
    models.find((model) => ready.defaultModel != null && model.value === ready.defaultModel) ??
    models.find((model) => model.isDefault === true) ??
    models.find((model) => model.value === "default") ??
    models[0]
  );
}

/**
 * A new session that did not start on what was last chosen for its agent
 * goes on the nearest it can take, and says so: the agent's default model
 * where the account does not offer the one chosen, the nearest narrower
 * mode where the agent did not take the one chosen, and the nearest lower
 * effort where the model does not take the one chosen. The chips then
 * show what it runs on. What is kept stays as it was.
 */
async function fallBackCarried(key: string, link: Link, session: Session, carried: Carried) {
  const ready = link.conversation.ready;
  if (ready === null) return;
  const change: Change = {};
  const said: string[] = [];
  const switched = link.reportingMachineChoice;
  link.reportingMachineChoice = false;
  if (carried.model !== null && ready.models.length > 0 && offeredModel(link.conversation, carried.model) === null) {
    const instead = defaultOffered(ready);
    change.model = instead.value;
    const name = (instead.name ?? instead.value).replace(/\s*\(.*\)\s*$/, "").trim();
    said.push(`${modelLabel(session.agent, carried.model)} is not offered here, so the session runs on ${name}.`);
  }
  if (carried.mode !== null && session.modeNamed === carried.mode && ready.mode !== carried.mode) {
    let mode = nextNarrower(session.agent, carried.mode);
    while (mode !== null && !offers(link, mode)) mode = nextNarrower(session.agent, mode);
    if (switched && (mode === null || mode === ready.mode))
      said.push(`${nameOfMode(session.agent, carried.mode)} mode is not available on this computer.`);
    if (mode !== null && mode !== ready.mode) {
      change.mode = mode;
      said.push(
        `${nameOfMode(session.agent, carried.mode)} mode, last chosen, is not available here, so it runs in ${nameOfMode(session.agent, mode)} mode, the nearest below that it can take.`,
      );
    }
  }
  if (carried.effort !== null && change.model === undefined) {
    const effort = nearestEffort(link, ready, carried.effort);
    if (effort !== carried.effort && effort !== ready.effort) change.effort = effort;
    if (switched && ready.effort !== carried.effort && !link.conversation.efforts.includes(carried.effort))
      said.push(`${carried.effort} effort is not available on this computer.`);
  }
  if (Object.keys(change).length > 0) await configure(key, change, false);
  for (const message of said) link.conversation.apply({ type: "notice", level: "info", message });
}

/** The effort a session runs at when it was asked to run at `effort`: that
    one where the model takes it or lists none, else the nearest lower. */
function nearestEffort(link: Link, ready: Ready, effort: string): string {
  const efforts = link.conversation.efforts;
  if (efforts.length === 0 || efforts.includes(effort) || ready.effort === effort) return effort;
  return lowerEffort(effort, efforts, effortScale(ready.models)) ?? effort;
}

/** The effort the row's session runs at, which was asked to start at
    `asked`: the same where the model takes it, the nearest lower where it
    does not, and `asked` while the agent has not said. */
export function effortRunsAt(key: string, asked: string): string {
  const link = linkOf(key);
  const ready = link?.conversation.ready ?? null;
  return link === null || ready === null ? asked : nearestEffort(link, ready, asked);
}

/** The efforts from the least to the most, for an effort none of the
    agent's models lists. */
const EFFORT_ORDER = ["minimal", "low", "medium", "high", "xhigh", "max", "ultra"];

/** The efforts the agent's models take, from the least to the most as
    each model lists its own: one a model lists after another comes after
    it here. */
export function effortScale(models: { efforts: string[] }[]): string[] {
  const scale: string[] = [];
  for (const { efforts } of models) {
    let after = -1;
    efforts.forEach((effort, index) => {
      let at = scale.indexOf(effort);
      if (at < 0) {
        // Just before the next the model lists that is already placed,
        // else just after the last.
        const next = efforts
          .slice(index + 1)
          .map((one) => scale.indexOf(one))
          .find((one) => one > after);
        at = next ?? after + 1;
        scale.splice(at, 0, effort);
      }
      after = at;
    });
  }
  return scale;
}

/** The highest of `efforts` below `effort`, else the lowest of them, on
    the agent's own scale where it holds `effort`; null where no scale
    does. */
export function lowerEffort(effort: string, efforts: string[], scale: string[]): string | null {
  const order = scale.includes(effort) ? scale : EFFORT_ORDER;
  const at = order.indexOf(effort);
  if (at < 0) return null;
  const known = efforts.filter((one) => order.includes(one));
  const below = known.filter((one) => order.indexOf(one) < at);
  const sorted = (list: string[]) => [...list].sort((a, b) => order.indexOf(a) - order.indexOf(b));
  return sorted(below).at(-1) ?? sorted(known)[0] ?? null;
}

/**
 * A session its starter gave a mode the agent did not take, as auto where
 * the account or the model has none, runs in the nearest narrower mode the
 * agent offers rather than the one the agent chose for itself, so it holds
 * no more than its starter and no less than it may.
 */
async function fallBack(key: string, link: Link, agent: HarnessId, given: string, took: string | null) {
  let mode = nextNarrower(agent, given);
  while (mode !== null && !offers(link, mode)) mode = nextNarrower(agent, mode);
  if (mode === null || mode === took) return;
  await configure(key, { mode });
  if (link.conversation.settings.mode !== mode) return;
  const name = (value: string) => link.conversation.ready?.modes.find((known) => known.value === value)?.name ?? value;
  link.conversation.apply({
    type: "notice",
    level: "info",
    message: `The session that started it runs in ${name(given)} mode, so it runs in ${name(mode)} mode, the nearest below that it can take.`,
  });
}

/** Whether the agent behind the link offers a mode to switch to. */
function offers(link: Link, mode: string): boolean {
  return link.conversation.ready?.modes.some((known) => known.value === mode) ?? false;
}

/** Keeps the mode the conversation runs in now, for the next time it
    starts. */
function keepRunMode(session: Session, link: Link) {
  if (session.id === null) return;
  const { mode, policy } = link.conversation.settings;
  if (harnessAt(session.project, session.agent)?.conversationPolicies) {
    // Reading only can temporarily hold the run in Plan.
    if (policy?.selected) keepMode(session.id, policyWithin(session.agent, policy), true);
    return;
  }
  keepMode(session.id, mode, mode !== null && offers(link, mode));
}

function trustOptions(session: Session) {
  return {
    agent: session.agent,
    project: session.project,
    cwd: session.startIn ?? undefined,
    configDir: sessionDir(session),
  };
}

/** Confirm the folder shown and retry the original start. */
export async function trust(key: string): Promise<void> {
  const session = byKey(key);
  if (session === null || session.kind !== "integrated" || firstStartProblem(session)) return;
  const link = linkFor(key);
  if (link.busy || !link.untrusted) return;
  link.busy = true;
  try {
    await core().integratedTrust({ ...trustOptions(session), expected: link.trustPlace?.target });
  } catch (error) {
    link.busy = false;
    link.untrusted = false;
    failed(key, message(error));
    return;
  }
  link.busy = false;
  link.untrusted = false;
  again(session);
  await launch(key);
}

/** Runs the agent's own sign-in for the session's account, which opens
    the browser, and once the agent says the account is signed in, starts
    the session again by itself. A sign-in that fails says why. */
export async function signIn(key: string): Promise<void> {
  const session = byKey(key);
  if (session === null || session.kind !== "integrated") return;
  const link = linkFor(key);
  if (link.signIn.phase === "waiting") return;
  const id = crypto.randomUUID();
  link.signIn = { phase: "waiting", id };
  let outcome: SignInOutcome;
  try {
    outcome = await core().signIn({ id, agent: session.agent, configDir: sessionDir(session) });
  } catch (error) {
    outcome = { outcome: "failed", reason: message(error) };
  }
  // A sign-in cancelled, or another begun, has the card already.
  if (link.signIn.phase !== "waiting" || link.signIn.id !== id) return;
  if (outcome.outcome === "failed") {
    link.signIn = { phase: "failed", reason: outcome.reason };
    return;
  }
  link.signIn = { phase: "out" };
  if (outcome.outcome !== "signedIn") return;
  // The other sessions of the account that wait on the card are signed in
  // as well; one that waits on the same sign-in hears it from its own call.
  const dir = sessionDir(session);
  for (const [other, waiting] of links) {
    const row = byKey(other);
    if (other === key || row === null || row.kind !== "integrated" || row.agent !== session.agent) continue;
    if (sessionDir(row) !== dir || !waiting.conversation.notLoggedIn) continue;
    if (waiting.signIn.phase !== "waiting") void startAgain(other);
  }
  await startAgain(key);
}

/** Cancels the sign-in the card runs, which ends the agent's command once
    no other session waits on it. One whose command has ended already is
    not cancelled: the card waits on, for what the agent says of it. */
export function cancelSignIn(key: string) {
  const link = links.get(key);
  if (link === undefined || link.signIn.phase !== "waiting") return;
  const waiting = link.signIn;
  link.signIn = { phase: "out" };
  core()
    .signInCancel(waiting.id)
    .then((cancelled) => {
      if (!cancelled && link.signIn.phase === "out" && links.get(key) === link) link.signIn = waiting;
    })
    .catch(() => {});
}

/** Starts a session that is not signed in again, on its own conversation
    where it holds anything: a run still up under the account it could not
    use is stopped first. */
export async function startAgain(key: string): Promise<void> {
  const link = links.get(key);
  if (link === undefined || link.busy) return;
  link.signIn = { phase: "out" };
  const handle = link.handle;
  if (handle !== null) {
    link.handle = null;
    link.conversation.letGo();
    byHandle.delete(handle);
    stopped.add(handle);
    await core().integratedStop(handle).catch(() => {});
  }
  await resume(key);
}

/**
 * The run behind the row began a conversation, ended at the sign-in and
 * answered nothing. Where it gave that conversation an id, the id holds
 * nothing to go on with, and the next start passes over it. One refused as
 * it opened gave none: the row still goes by the conversation before it,
 * if any, which is taken up as ever. What was sent to the run is not lost
 * either way. The user's own words go back to the composer, as words no
 * run came up for do, for the user to send once signed in. A first prompt
 * is sent by the next run as by any first one, and so is what another
 * session, a plugin or Chord sent, whose composer nobody looks at.
 */
function startsOver(key: string, session: Session, link: Link) {
  if (!link.conversation.notLoggedIn || !link.beganIt || link.answered) return;
  if (session.id !== null && session.id === link.announced) neverAnswered(key, session.id);
  const left = link.conversation.unsaid();
  for (const said of left) {
    toldBy.get(said.id)?.();
    toldBy.delete(said.id);
    lineBack(session.token, said.id);
    if (link.agentTold?.message === said.id) agentAheadBack(key, link.agentTold.note);
  }
  settleNotes(key, link);
  for (const said of left.reverse()) {
    if (said.id === link.promptMessage) {
      link.prompted = false;
      continue;
    }
    const from = sentFrom(said.id);
    if (from === null) restore(key, { ...said, placed: true }, "end");
    else {
      const text = unsent(spoken(said.text, false).text, mentionsOf(said.id)).draft;
      link.owed.unshift({ text, images: ownImages(said.text, said.images), from });
    }
  }
}

/** Starts a row that ended or failed again, resuming its conversation when
    it has one, or anew where its only run never got past the sign-in. What
    the window drew of it stays, and goes on. */
export async function resume(key: string): Promise<void> {
  const session = byKey(key);
  if (session === null || session.kind !== "integrated" || firstStartProblem(session)) return;
  const link = linkFor(key);
  if (link.handle !== null || link.busy) return;
  if (kept.has(key) && (await tookUpKept(key))) return;
  startsOver(key, session, link);
  if (session.id !== null) {
    const conversation = link.conversation;
    const said = conversation.order.length > 0 || Object.keys(conversation.turns).length > 0;
    link.unspoken = !said && (session.resumedFrom === null || link.unspoken);
    session.resumedFrom = session.id;
    followsAgain(key);
  }
  link.conversation.resumed();
  again(session);
  await launch(key);
}

function again(session: Session) {
  session.activeAt = knownActive(session);
  renewToken(session);
  session.status = "starting";
  session.error = null;
  session.exitCode = null;
  session.changedAt = Date.now();
}

/** How taking up a session from before a reload went: it is the row's
    again, the core runs no such session, or the core could not be asked
    for a passing reason and may still run it. */
export type Reattached = "up" | "gone" | "failed";

/** A change of conversation or ownership takes effect with the snapshot.
    Reading the same run again keeps its ownership. `of` is the harness and
    the account a conversation the row moves to is kept under. */
type Attachment = { held?: boolean; conversation?: string; following?: boolean; of?: { agent: HarnessId; account: string | null } };

/** Rows on another machine whose session could not be taken up because
    the machine was out of reach, by row key: the handle it may still run
    under there, kept in the record and tried again once the machine is
    back. No run starts for such a row while its session may still run. */
const kept = new SvelteMap<string, { handle: string; spoken: boolean; attachment: Attachment }>();

/** Closing here leaves the run on its machine without an open row
    to record who started it. A replacement under the same token belongs
    to whoever started that replacement. */
function detachedRun(session: Session) {
  return "chord.detachedRun." + JSON.stringify([session.project, session.token]);
}

function keepToTakeUp(key: string, handle: string, spoken: boolean, attachment: Attachment) {
  const session = byKey(key);
  if (session === null || hostOf(session.project) === null) return;
  kept.set(key, { handle, spoken, attachment });
}

/** The handle a row's session may still run under on a machine that was
    out of reach when it was to be taken up, or null. */
export function keptHandle(key: string): string | null {
  return kept.get(key)?.handle ?? null;
}

/** Lets go of the handle a row was kept under, for a machine that runs
    nothing under it any more. */
export function dropKept(key: string) {
  kept.delete(key);
}

/** Tries again to take up each session on `host` that could not be
    taken up while it was out of reach. */
export function retakeConversations(host: string) {
  for (const [key, { handle, spoken, attachment }] of [...kept]) {
    const session = byKey(key);
    if (session === null) {
      kept.delete(key);
      continue;
    }
    if (hostOf(session.project) !== host || linkFor(key).busy || handleOf(key) !== null) continue;
    // A row that was to start while it waited starts once the machine
    // says it runs the session no longer.
    void reattach(key, handle, spoken, attachment).then((how) => {
      if (how === "gone" && byKey(key)?.status === "starting") void launch(key);
    });
  }
}

/** Before a row starts a run: where its session may still run on a
    machine, that session is taken up instead. True when the row is not to
    start a run: it took the session up, or the machine is still out of
    reach and the session may run there yet, which leaves a row that was
    starting to wait as it is until the machine is back. */
async function tookUpKept(key: string): Promise<boolean> {
  const waiting = kept.get(key);
  if (waiting === undefined) return false;
  const how = await reattach(key, waiting.handle, waiting.spoken, waiting.attachment);
  return how !== "gone";
}

/** What the core answers, in part, for a handle it runs no session under. */
const NO_SUCH_SESSION = "no such session";
/** Why a row does not take up the session under its handle when that
    session is another conversation than the row's. */
const ANOTHER_SESSION = "another session";

function freshConversation(was: Conversation): Conversation {
  const fresh = new Conversation(clock);
  fresh.keptTeamLines = was.keptTeamLines;
  fresh.settings = was.settings;
  return fresh;
}

/**
 * Takes up a session the core may still be running from before the window
 * was reloaded. The snapshot says what no event will say again; the events
 * heard while it was asked for come before it. "up" when the session was
 * there and is the row's; "gone" when the core runs nothing under the
 * handle, or runs another session under it, or the agent ended.
 */
export function reattach(key: string, handle: string, spoken = true, attachment: Attachment = {}): Promise<Reattached> {
  const { following } = attachment;
  const link = linkFor(key);
  // A session pick and the project's running list can find the same run
  // together. Only one reader owns the events around its snapshot.
  if (link.takingUp === handle && link.attaching !== null) return link.attaching;
  const attempt = (async (): Promise<Reattached> => {
    if (link.handle !== null) return "up";
    const row = byKey(key);
    if (row && hostOf(row.project) !== null) {
      // A restored row knows its run even while the machine is away.
      if (!(following ?? row.following) || windowStorage.getItem(detachedRun(row)) === handle)
        link.startedHere = handle;
    }
    link.busy = true;
    link.takingUp = handle;
    byHandle.set(handle, key);
    // Where early events were left out, only those heard after them follow
    // on unbroken.
    const unbrokenFrom = early.get(handle)?.dropped === true ? (early.get(handle)?.events.length ?? 0) : 0;
    link.held = claim(handle);
    // What the run said while the window was away is not known here.
    link.beganIt = false;
    link.announced = null;
    try {
      const snapshotting = core().integratedSnapshot(handle);
      const picked = byKey(key);
      const opening = attachment.held && picked && hostOf(picked.project)
        ? { login: loginUnread(picked) ? readLoginStore(picked.project) : Promise.resolve() }
        : undefined;
      // A token's start can reach us before the host reports its new id.
      // Only a briefing from this row can account for a different ready id.
      const announced = following || wentOn(key) ? await snapshotting : null;
      const current = byKey(key);
      const conversation = announced?.briefing && announced.briefing.from === current?.id &&
        (attachment.conversation === undefined || attachment.conversation === current.id)
        ? announced.ready?.sessionId
        : attachment.conversation;
      const moved = conversation !== undefined && current !== null && current.id !== conversation;
      const row = moved ? { ...current, ...attachment.of, id: conversation, resumedFrom: conversation } : current;
      const again = moved ? null : forks.again(key);
      // Another window may have continued the conversation since the run
      // we saw end. Keep the old thread until the new run is confirmed.
      const thread = !moved && link.conversation.ended === null ? link.conversation : freshConversation(link.conversation);
      const earlier =
        row === null || thread.earlier !== null || thread.entries.length > 0
          ? null
          : again === null
            ? layEarlier(row, thread, runFrom(snapshotting), undefined, spoken, null, opening)
            : layEarlier({ ...row, resumedFrom: again.from }, thread, runFrom(snapshotting), undefined, true, again);
      const snapshot = await snapshotting;
      const session = byKey(key);
      if (
        session === null ||
        (snapshot.ready !== null && row?.id != null && snapshot.ready.sessionId !== row.id) ||
        // A row named by its id takes up only a run that has said that id:
        // one that has not may be a newer session the core numbered the
        // same, and the row would be a running session named by an id no
        // process of it holds.
        (snapshot.ready === null && session.id !== null && session.token === session.id)
      )
        throw new Error(ANOTHER_SESSION);
      // A held run can take input once its snapshot confirms its identity.
      const background = opening && again === null ? earlier : null;
      if (!background) await earlier;
      if (byKey(key) !== session) throw new Error(ANOTHER_SESSION);
      // Even the events preceding the snapshot belong to this run.
      if (snapshot.briefing) {
        const id = snapshot.ready?.sessionId ?? conversation;
        coreBriefing(key, snapshot.briefing, id === session.id ? id : undefined);
      }
      thread.precaution = snapshot.precaution ?? false;
      if (moved) {
        const { id, agent } = session;
        Object.assign(session, attachment.of);
        // A team's run holds its lead for as long as it goes on.
        // A precaution of its start says nothing of the conversation.
        const running = session.team !== null ? false : thread.precaution ? null : (snapshot.settings.readsOnly ?? false);
        if (id !== null) limitsGoOn({ key, project: session.project, from: { id, agent }, to: { id: conversation, agent: session.agent }, running });
        identify(session, conversation);
      }
      if (thread !== link.conversation) {
        clearStop(link);
        link.conversation = thread;
        session.exitCode = null;
        session.error = null;
      }
      const heard = link.held ?? [];
      link.held = null;
      // A core that marks the snapshot's place in its events has those
      // before it laid under it and the rest played after it, as they came.
      // From one that does not, the events heard after any left out count
      // over the snapshot where they say what the session waits on.
      const { before, after, marked } = aroundSnapshot(heard, snapshot);
      const at = snapshot.seq;
      link.handle = handle;
      if (following !== undefined)
        session.following = following && link.startedHere !== handle && hostOf(session.project) !== null;
      if (hostOf(session.project) !== null) {
        if (session.following) link.startedHere = null;
        windowStorage.removeItem(detachedRun(session));
      }
      link.laid = at === undefined ? null : { handle, seq: at };
      link.ranWith = { compactAt: snapshot.compactAt, compactsAsSet: snapshot.compactsAsSet };
      heardRanWith(hostOf(session.project), link.ranWith);
      session.status = "running";
      restoreAttachedDraft(session);
      for (const body of before) deliver(key, link, body);
      const was = link.conversation.state;
      if (snapshot.needsUser !== undefined) hostQuestion(session, snapshot.needsUser);
      link.conversation.restore(snapshot, marked ? [] : heard.slice(unbrokenFrom));
      // The state as the snapshot, and the events heard with it, leave it.
      const state = link.conversation.state ?? snapshot.state;
      if (link.conversation.current !== null || state !== "idle") link.worked = true;
      if (snapshot.limits !== null) heardLimits(hostOf(session.project), session.account, snapshot.limits, savedLogin(session)?.folder || undefined);
      // Only a session that was spoken to has earlier messages to point
      // at, where they could not be read.
      link.conversation.late = spoken && link.conversation.earlier !== "read";
      // The same session goes on, not one resumed from its transcript: it
      // keeps the name it had.
      session.resumedFrom = null;
      if (snapshot.ready !== null) {
        identify(session, snapshot.ready.sessionId);
        if (snapshot.settings.policy) keepRunMode(session, link);
        if (session.profile === null)
          heardCatalog(session.agent, hostOf(session.project), session.account, snapshot.ready.models);
        if (capsOf(session.agent).defaultModelOnly)
          session.runsOn = snapshot.settings.model ?? snapshot.ready.defaultModel ?? null;
      }
      // A fresh run from notes not briefed yet is briefed with its first
      // message still.
      if (session.id !== null) rejoinedRun(key, session.id);
      // A fresh run whose briefing had not gone before the reload is
      // briefed with its next message still.
      link.briefing = snapshot.briefing ? { message: snapshot.briefing.message ?? null } : undefined;
      if (!snapshot.briefing && snapshot.ready !== null) briefingKept(key, snapshot.ready.sessionId);
      void rejoined(key);
      kept.delete(key);
      if (background) {
        const reading = link.readingThread = { handle, thread, justReady: false, events: [] as IntegratedEventBody[] };
        void background.catch(error => thread.unread(message(error))).then(() => releaseThread(key, link, reading));
      }
      for (const body of after) deliver(key, link, body);
      if (link.conversation.settings.policy?.effective === "auto" || reviewerOutages.has(hostOf(session.project)))
        void restoreOutage(session.project);
      // Events buffered while reattaching can describe an app that froze the window.
      link.conversation.retireApps();
      // The row is settled as everything heard leaves the session: a
      // request answered after the snapshot does not ring. A state played
      // after it settled the row already, and rang where it rings.
      const now = link.conversation.state ?? state;
      // What the run still has going in its background holds the rest as
      // its turn's end did before the reload.
      if (now === "idle") session.background = leftRunning(link.conversation.tasks);
      settle(session, now, after.some((body) => body.type === "state") ? now : was, link, true);
      return "up";
    } catch (error) {
      link.held = null;
      if (byHandle.get(handle) === key) byHandle.delete(handle);
      const said = message(error);
      const gone = said === ANOTHER_SESSION || said.includes(NO_SUCH_SESSION) || said === "the agent ended";
      if (gone) kept.delete(key);
      else keepToTakeUp(key, handle, spoken, attachment);
      return gone ? "gone" : "failed";
    } finally {
      link.busy = false;
      if (link.takingUp === handle) link.takingUp = null;
    }
  })();
  link.attaching = attempt;
  // The run's context is not known until a turn ends, so one taken up at
  // rest is weighed by what its transcript says.
  void attempt.then((how) => {
    if (link.attaching === attempt) link.attaching = null;
    if (how === "up") void weighFigure(key, true);
  });
  return attempt;
}

/**
 * Reads a session again from its machine, which could not send what the
 * window missed: the conversation is laid anew from the session's
 * transcript and snapshot. With a line, the session was on screen, and the
 * line is drawn where the thread was redrawn: after the message the turn
 * that was cut off answered.
 */
export async function readAgain(key: string, handle: string, line: string | null): Promise<Reattached> {
  return layAgain(key, handle, line, false);
}

/**
 * Has a row follow the run another client started its session again on,
 * laid anew from it. `conversation` is the one that run has where the row
 * is on another. The run the row leaves is stopped once the new one
 * is taken up, so the session never runs twice; where the new run was
 * gone, the row keeps the run and the thread it had.
 */
export async function followElsewhere(key: string, handle: string, conversation?: string, of?: Attachment["of"]): Promise<Reattached> {
  const had = linkFor(key).handle;
  const how = await layAgain(key, handle, null, true, { following: true, ...(conversation === undefined ? {} : { conversation, of }) });
  if (how === "up" && had !== null && had !== handle) letGo(had);
  return how;
}

/** The host's own window reports a restart or /clear through the session
    it holds. Only a row already following the token takes up the change. */
export function followHeldRun(row: Session, handle: string, conversation: string | null, following = true, of?: Attachment["of"]): Promise<Reattached> {
  const link = linkFor(row.key);
  if (link.takingUp === handle && link.attaching !== null) return link.attaching;
  const attachment = { held: true, conversation: conversation ?? undefined, following: link.handle === handle ? undefined : following, of };
  if (link.handle === null) return reattach(row.key, handle, conversation !== null, attachment);
  if (link.handle === handle && (conversation === null || row.id === conversation)) return Promise.resolve("up");
  return layAgain(row.key, handle, null, true, attachment);
}

async function layAgain(key: string, handle: string, line: string | null, keeps: boolean, attachment?: Attachment): Promise<Reattached> {
  const link = linkFor(key);
  const had = link.handle;
  const beganIt = link.beganIt;
  const announced = link.announced;
  if (link.handle !== null && byHandle.get(link.handle) === key) byHandle.delete(link.handle);
  link.handle = null;
  const was = link.conversation;
  const said = was.entries.filter((entry) => entry.kind === "user").length;
  const fresh = freshConversation(was);
  clearStop(link);
  link.conversation = fresh;
  const how = await reattach(key, handle, true, attachment);
  if (how === "up" && line !== null) fresh.readAgainAt(said, line);
  if (how !== "up" && keeps && had !== null && link.handle === null) {
    link.handle = had;
    byHandle.set(had, key);
    link.conversation = was;
    link.beganIt = beganIt;
    link.announced = announced;
    // What `had` sent while it was off `byHandle` waits among the early
    // events.
    for (const body of claim(had)) deliver(key, link, body);
    return how;
  }
  if (how === "gone") {
    const session = byKey(key);
    if (session !== null) endedThere(session, link);
  }
  // The read did not reach the machine: the row keeps its handle and the
  // thread it had, so the next time the machine is back it is read again.
  if (how === "failed" && link.handle === null) {
    kept.delete(key);
    link.handle = handle;
    byHandle.set(handle, key);
    link.conversation = was;
  }
  return how;
}

/** A quiet line at the end of a conversation's thread: why it stopped
    before it was taken up again. */
export function updateLine(key: string, text: string) {
  links.get(key)?.conversation.lineAtEnd(text);
}

/** A quiet line in a conversation's thread under what it said before:
    why it stopped before this run took it up again. */
export function lineUnderEarlier(key: string, text: string) {
  linkFor(key).conversation.lineUnderEarlier(text);
}

/** A session ended on its machine while the window was away from it. */
export function endedAway(key: string, stopped = false) {
  const link = links.get(key);
  const session = byKey(key);
  if (link === undefined || session === null || link.handle === null) return;
  endedThere(session, link, stopped);
}

/** The row and its thread end as the agent's own end would end them: the
    turn that was cut off stops working, and the thread stops where it
    stood, as nothing here heard how the turn went. */
function endedThere(session: Session, link: Link, stopped = false) {
  // What the run said while the window was away is not known here.
  link.beganIt = false;
  link.announced = null;
  link.conversation.apply({ type: "state", state: "idle" });
  link.conversation.endedUnheard();
  const question = session.needsUser ? { line: session.needsUser, id: session.questionId ?? null } : undefined;
  ended(session, link, null, false, { stopped, question });
}

/** What goes ahead of the user's words in a message to a session, and
    what counts it as told once the agent takes the message, from the
    module that knows what the sessions it started have done: told by it.
    `untold` counts it as not told again, for a message the conversation
    went back on. */
export interface Note {
  text: string;
  deliver: () => void;
  untold?: () => void;
  lost?: () => void;
}

let noteFor: (key: string) => Note | null = () => null;

export function notesFrom(how: (key: string) => Note | null) {
  noteFor = how;
}

let offeredRan: (key: string, commands: readonly Command[]) => void = () => {};

/** What is done when a command the agent offered the user ends with a
    record that goes to the agent, done, stopped or out of time: given the
    session's offered commands whose records no turn has taken yet. */
export function onOfferedRan(how: (key: string, commands: readonly Command[]) => void) {
  offeredRan = how;
}

/** The commands the agent offered the user that ended with a record the
    agent has not taken yet, oldest first. */
export function offeredWaiting(key: string): readonly Command[] {
  return links.get(key)?.recorded ?? [];
}

/** A file put back while the conversation stayed as it was. */
interface FileBack {
  path: string;
  message: string;
  line: string;
}

/** What follows a message the agent has not taken yet, by the message's
    id, with the row it went to: what happens once the agent takes it into
    a turn, and what happens when it never reaches the agent. */
const notes = new Map<string, { key: string; taken: () => void; lost: () => void; untold: () => void }>();

/** What counts the note a taken message carried as not told again, by the
    message's id, for a conversation that goes back on it. */
const toldBy = new Map<string, () => void>();

/** Settles what follows each message the agent has taken into a turn, or
    that never reaches it: it failed, was dropped, or the session went
    first. */
function settleNotes(key: string, link: Link | undefined) {
  for (const [id, held] of [...notes]) {
    if (held.key !== key) continue;
    const state = link?.conversation.messages[id]?.state;
    if (state === "taken") {
      notes.delete(id);
      held.taken();
      toldBy.set(id, held.untold);
    } else if (state === undefined || state === "dropped" || state === "failed") {
      notes.delete(id);
      held.lost();
    }
  }
}

/** Whether a message from the user to this session waits for its agent to
    take it, of those sent from `since` on where that is given. */
export function userWaiting(key: string, since: number | null = null): boolean {
  const conversation = links.get(key)?.conversation;
  if (conversation === undefined) return false;
  return Object.values(conversation.messages).some(
    (message) =>
      (message.state === "sending" || waitsForTurn(message) || message.state === "sent") &&
      (since === null || (message.at !== null && message.at >= since)) &&
      senderOf(message) === null,
  );
}

/** Whether the user is writing to this session: words or images in its
    composer, or a message of theirs that waits for the agent. */
export function userWriting(key: string): boolean {
  const link = links.get(key);
  if (link === undefined) return false;
  return link.draft.trim() !== "" || link.images.length > 0 || userWaiting(key);
}

/** What a composer holds that was not sent. */
type Unsent = Pick<Link, "draft" | "images" | "mentions" | "files" | "mixedDraft" | "teamWaiting">;

function takeDraft(key: string): Unsent {
  const link = links.get(key);
  if (link === undefined) return { draft: "", images: [], mentions: [], files: [], mixedDraft: false, teamWaiting: null };
  if (link.opening) {
    link.draft = [...link.opening.messages, link.draft].filter(Boolean).join("\n\n");
    link.opening = null;
  }
  const { draft, images, mentions, files, mixedDraft, teamWaiting } = link;
  Object.assign(link, { draft: "", images: [], mentions: [], files: [] });
  return { draft, images, mentions, files, mixedDraft, teamWaiting };
}

/** Adds `drafts` to what the row's composer holds, still not sent. */
function putDraft(key: string, drafts: Unsent[]) {
  const all = drafts.filter((one) => !holdsNothing(one));
  if (all.length === 0) return;
  const link = linkFor(key);
  const files = [...link.files, ...all.flatMap((one) => one.files)];
  link.draft = [link.draft, ...all.map((one) => one.draft)].filter((words) => words.trim() !== "").join("\n\n");
  link.mixedDraft ||= all.some((one) => one.mixedDraft);
  // A row that leads a team already sends the words to that one.
  if (link.draft !== "" && byKey(key)?.team === null) link.teamWaiting ??= all.findLast((one) => one.teamWaiting !== null)?.teamWaiting ?? null;
  link.images = [...link.images, ...all.flatMap((one) => one.images)];
  link.mentions = [...new Set([...link.mentions, ...all.flatMap((one) => one.mentions)])];
  link.files = files.filter((file, at) => files.findIndex((other) => other.path === file.path) === at);
}

/** Restore prepends each message, so read replies in reverse send order.
    Until the first wait the draft is still on the live row. After it,
    the local row holds the draft and the live row has closed. */
async function restoreFailed(key: string, to: string) {
  const link = links.get(key);
  if (!link) return;
  let target = link;
  const { conversation } = link;
  for (const id of [...conversation.order].reverse()) {
    const pending = link.pendingSends.get(id);
    if (pending) {
      await pending;
      if (!byKey(to)) return;
      target = linkFor(to);
    }
    const said = conversation.messages[id];
    if (said?.state === "failed" && senderOf(said) === null && here(said.by)) restoreWords(target, said);
  }
  // Commands go after the user's words, in the order they were entered.
  for (const id of conversation.order) {
    const command = conversation.commands[id];
    if (command?.state === "unsent") appendCommand(target, command);
  }
}

function trackSend(link: Link, id: string, done: Promise<void>) {
  link.pendingSends.set(id, done);
  void done.then(() => link.pendingSends.delete(id));
}

onDrafts({ take: takeDraft, put: putDraft, restoreFailed });

/** The files a composer said stay here, by its row and their path. */
const toldStays = new Set<string>();

/** Brings what was being written in the row the session kept on this
    machine to `session`, which is the same one open live on the machine it
    went on on. A file outside the project stays with the row here, since an
    agent on another machine cannot read it, and the composer says so. */
export function bringUnsent(session: Session, source?: Session) {
  const here = source ?? (hostOf(session.project) === null ? undefined : rowHere(session.token));
  const link = here === undefined ? undefined : links.get(here.key);
  if (here === undefined || link === undefined || (!source && movedAwayOf(session.token) === null)) return;
  const stay = link.files.filter((file) => file.from !== null);
  const untold = stay.filter((file) => !toldStays.has(`${session.key} ${file.path}`));
  const goes = link.draft !== "" || link.images.length > 0 || link.mentions.length > 0 || link.files.length > stay.length;
  if (!goes && untold.length === 0) return;
  link.files = link.files.filter((file) => file.from === null);
  moveDrafts([here.key], session.key);
  link.files = stay;
  if (untold.length === 0) return;
  for (const file of untold) toldStays.add(`${session.key} ${file.path}`);
  linkFor(session.key).backSaid = `Not brought along: ${untold.map((file) => file.name).join(", ")}. An agent on another machine cannot read files of this one from outside the project.`;
}

/** Sends the workbench's own message to an idle session, which the thread
    shows as the workbench's. `lost` runs when it never reaches the agent.
    Null when there is no agent to send it to. */
export function sendAsWorkbench(key: string, text: string, lost: () => void): string | null {
  const id = send(key, text, [], WORKBENCH);
  if (id !== null) notes.set(id, { key, taken: () => {}, lost, untold: lost });
  return id;
}

/** Sends the user's message under an id of the window's own. A row with no
    name yet takes the first line of its first message. */
/**
 * By run, the send still reading an image of an earlier message before it
 * goes, settled once that send has gone or failed. A send to the run waits
 * behind it, so the agent takes messages in the order they were sent.
 */
const readingBefore = new Map<string, Promise<void>>();

/** Sends a message to the agent: the user's, or with `from` another
    session's, which the thread then shows under that session's name. The
    user's goes with the workbench's note on the sessions it started ahead
    of their words, when there is one. While the run starts again, the
    message waits for the new run. `composed` says it was written in the
    composer, which takes its words back where the new run never comes up.
    While the run is weighed at its figure, the message goes once the
    weighing is done, under the id answered now. */
export function send(
  key: string,
  words: string,
  images: IntegratedImage[] = [],
  from: string | null = null,
  mentions: readonly Sent[] = [],
  composed?: { words: string; board?: boolean },
  id: string = crypto.randomUUID(),
): string | null {
  words = withoutArrowControls(words);
  const link = links.get(key);
  const session = byKey(key);
  if (link === undefined || session === null || !takesMessage(key) || transfers[key] || startingThere[session.token]) return null;
  // It went on on another machine: no message of anyone's runs a turn here.
  if (heldHere(session) !== null) return null;
  if (words.trim() === "" && images.length === 0) return null;
  if (unspoken(session)) conversationBegan();
  spokeTo(session.token);
  if (from === null) usedOnScreen(session.token);
  // A message the harness runs as a command goes alone, as typed: nothing
  // joined ahead of it would leave it a command. What waits to go ahead of
  // a message waits on for the next one that is not a command.
  const command = asCommand(session, link)({ text: words, images });
  if (!command && waitsForWeighing(key)) {
    weighing.get(key)?.push(() => void send(key, words, images, from, mentions, composed, id));
    return id;
  }
  // Decided before the message counts as on its way. A run at its figure
  // goes on from its notes before a message that is not a command, which
  // then carries the briefing; a command goes to the run as it is.
  const request = from === null && !command && composed ? userRequest(withoutArrowControls(composed.words)) : undefined;
  const fresh = !command && goOnAtFigureNow(key);
  const anew = fresh ? null : (newFigure(key) ?? newAgentRun(key));
  touched(session);
  // From here on it has gone on here, and is not offered to move back.
  stayHere(session.token);
  wentOnThere(session.token);
  const note = from === null && !command ? noteFor(key) : null;
  // Files put back while the conversation stayed are told ahead of the
  // user's own next message, and again where it never reaches the agent or
  // the conversation goes back on it.
  const files = from === null && !command ? link.filesBack : [];
  const told = files.length === 0 ? null : filesBackNote(files);
  // A run that went on from notes is briefed ahead of its first message
  // that is not a command, whoever sends it, the workbench's own wake
  // among them. It counts as spoken to only once briefed.
  const pending = !command && wentOn(key)?.briefing != null;
  let briefing: string | null = null;
  // The agent picked on the composer is told ahead of the user's own next
  // message, once. While agents are switched off the message goes plain
  // and the pick is let go: the conversation has begun without it.
  if (from === null && !command && !switches.agents && agentWaits(key)) {
    pickAgent(key, session.id, null);
    link.picked = null;
  }
  const agent = from === null && !command && switches.agents ? agentAhead(key) : null;
  // Reading only turned on or off by hand is told there too, where the
  // agent's own note does not say it.
  const turned =
    from === null && !command
      ? tellReadsOnly(
          key,
          session.id,
          readsNow(link, session),
          agent === null ? null : agentNoteSaysReadsOnly(agent),
          pending,
        )
      : null;
  const turnedLine = turned?.line === true ? readsOnlyLine(readsNow(link, session), commandsGoBy(link, session)) : null;
  // The user's messages a usage limit left unanswered go with the next
  // message, whoever sends it, word for word with their images: what a
  // message that carried them held, and what the user typed of each. Only
  // what the window kept as the user's typing goes, never a note the
  // workbench joined to it or another's words. A message it can show to
  // be neither the user's typing nor another's is left out, and the
  // thread tells the user under this message to send it again. A message
  // that left some out stands for them as one that carried them does. A
  // command carries none, and its turn neither joins them nor ends them.
  const backlog = command
    ? []
    : link.conversation.unanswered(
        (said) => carries(said.text) || leftOutOf(said.id) !== null,
        asCommand(session, link),
      );
  let lost = 0;
  const went: string[] = [];
  const carried = backlog.flatMap((said) => {
    const held = carriedBy(said.text, said.images);
    const own = typedWords(said.text, said.images, typedOf(said.id));
    if (own === null && senderOf(said) === null) lost += 1;
    if (own !== null || held.length > 0) went.push(said.id);
    return [...held, ...(own === null ? [] : [own])];
  });
  const unanswered =
    carried.length === 0
      ? null
      : unansweredNote(carried.map((said) => ({ text: said.text, images: said.images.length })));
  // A session continued from another machine is told so ahead of the
  // first message the user sends it that reaches the agent.
  const continued = from === null && !command ? takeLine(session.token, id) : null;
  let text = [continued, unanswered, agent, turnedLine, told, note?.text ?? null, words]
    .filter((part) => part !== null)
    .join("\n\n");
  const sent = [...carried.flatMap((said) => said.images), ...images];
  mentionedIn(id, mentions);
  if (from === null) typedAs(id, words.length, images.length);
  if (lost > 0) leftOut(id, lost);
  link.conversation.sending(id, text, sent, request);
  for (const said of went) link.conversation.wentWith(said);
  link.backSaid = null;
  if (files.length > 0) link.filesBack = [];
  if (note !== null || files.length > 0 || continued !== null || turned !== null) {
    const token = session.token;
    notes.set(id, {
      key,
      taken: () => {
        note?.deliver();
        if (continued !== null) lineDelivered(token, id);
      },
      lost: () => {
        note?.lost?.();
        tellFilesAgain(link, files);
        turned?.back();
        if (continued !== null) lineBack(token, id);
      },
      untold: () => {
        note?.untold?.();
        turned?.back();
        tellFilesAgain(link, files);
      },
    });
  }
  // A message sent is the agent spoken to, by the user or by a session
  // that started it.
  session.engaged = true;
  // The user's own message reads the session and ends a mark on it; a
  // director's leaves the user's mark as it is.
  if (from === null) userWrote(key);
  newTurnLine(session);
  if (from !== null) sentBy(id, from);
  sentAt(id, Date.now());
  // Named for now by its first line with words, without the workbench's
  // sentence after a started session's prompt, until the agent names it.
  // The workbench's own message names nothing, and nor does a slash
  // command: the row waits for a message that is not.
  if (session.title === null && knownName(session) === null && from !== WORKBENCH) {
    const draft = unsent(spoken(text, from === null).text, mentions).draft;
    const first = draft.split("\n").find((candidate) => candidate.trim() !== "");
    const line = first === undefined || readsAsCommand(first) ? null : nameLine(draft);
    // A line that reads as another live session's name, or as "You",
    // names nothing.
    const title =
      line === null ? null : line.length > NAME_LENGTH ? `${line.slice(0, NAME_LENGTH - 1)}…` : line;
    if (title !== null && !nameTaken(title, key) && !reservedName(title)) namedForNow(key, title);
  }
  if (agent !== null) link.agentTold = { message: id, note: agent };
  const missed = (error: unknown) => {
    link.conversation.sendFailed(id, refusedWhy(link, session.project, message(error)));
    settleNotes(key, link);
    if (briefing !== null) briefingBack(key, briefing);
    if (agent !== null) agentAheadBack(key, agent);
  };
  // The questions it answers are those open when it goes, which a wait
  // behind a restart may have changed.
  const go = (handle: string) => {
    // A message can wait for a fresh run before its core has answered.
    // Only a core that did not accept the briefing needs it in the text.
    if (!link.briefing && !command) {
      briefing = briefingFor(key, true, true);
      if (briefing !== null) {
        const at = continued === null ? 0 : continued.length + 2;
        text = text.slice(0, at) + briefing + "\n\n" + text.slice(at);
        link.conversation.messages[id].text = text;
      }
    }
    const answering = from === null && !command ? questionsAMessageAnswers(link) : [];
    // An image of an earlier message that came apart from its history goes
    // whole: it is read from there first, and what is sent after it waits.
    const ahead = readingBefore.get(handle);
    let going: Promise<unknown>;
    if (ahead === undefined && !sent.some(apart)) going = core().integratedSend(handle, id, text, sent, answering, senderFor(id), request);
    else {
      const issued = (ahead ?? Promise.resolve())
        .then(() => allWhole(sent))
        .then((images) => ({ sending: core().integratedSend(handle, id, text, images, answering, senderFor(id), request) }));
      const turn = issued.then(
        () => undefined,
        () => undefined,
      );
      readingBefore.set(handle, turn);
      void turn.then(() => {
        if (readingBefore.get(handle) === turn) readingBefore.delete(handle);
      });
      going = issued.then(({ sending }) => sending);
    }
    const done = going
      .then(() => {
        if (briefing !== null) briefingGone(key, briefing);
      })
      .catch(missed);
    if (from === null) trackSend(link, id, done);
  };
  // The user's words, where the run they waited for never came up, go back
  // to the composer they were written in.
  const miss = (error: unknown) => {
    missed(error);
    const said = link.conversation.messages[id];
    if (!composed || composed.board || said === undefined) return;
    restore(key, said, "end");
    link.nowError = `Not sent: ${message(error)}`;
  };
  // While the row starts again, and until what was sent meanwhile has
  // gone, a message waits its turn behind them.
  if (link.handle !== null && anew === null && !link.restarting && link.queued.length === 0) go(link.handle);
  else {
    link.queued.push({ words, images: images.length, go, miss });
    if (anew !== null) void startAnew(key, link, anew);
  }
  return id;
}

/**
 * Whether a message sent to a row now first starts its run again as the
 * harness's own agent its row now works as, or as none, and what the
 * thread says of it: a run at rest, started as another than its row's
 * agent runs as, or as one where its row's agent no longer runs as
 * itself. Null where the message goes to the run as it is.
 */
function newAgentRun(key: string): { said: string } | null {
  const found = resting(key);
  if (found === null || found.link.restarting || found.link.ranOn === null) return null;
  const { session, link } = found;
  const wanted = runsAsOf(session);
  if (link.ranOn!.runsAs === wanted) return null;
  if (link.conversation.tasks.some((task) => task.status === "running" && !task.ambient)) return null;
  if (wakeUpPending(link.conversation)) return null;
  const label = harnessLabel(session.agent);
  return {
    said:
      wanted === null
        ? `${label} started again on this conversation as its own default agent.`
        : `${label} started again on this conversation as its agent "${wanted}".`,
  };
}

/**
 * Whether a message sent to a row now first starts its run again, and
 * what the thread says of it: a Claude Code run at rest, with nothing on
 * its way and nothing of its own a stop would end, that was started to
 * compact elsewhere than its settings now say. Never where the core did
 * not say what the run was given, nor where the user's own Claude Code
 * figure wins over any given. Null where the message goes to the run as
 * it is.
 */
function newFigure(key: string): { said: string } | null {
  const found = atRest(key);
  if (found === null || found.link.restarting) return null;
  const { session, link } = found;
  if (!capsOf(session.agent).compactsAtFigure) return null;
  if (link.conversation.tasks.some((task) => task.status === "running" && !task.ambient)) return null;
  if (wakeUpPending(link.conversation)) return null;
  // A run that went on from notes and has not been briefed yet takes its
  // briefing with this message, as it is.
  if (wentOn(key)?.briefing != null) return null;
  const wanted = compactsAt(session);
  if (!figureChanged(link.ranWith, wanted)) return null;
  // A run that goes on from its notes at its figure and was told the
  // figure itself compacts there, which is no further than the figure
  // above it would have it go: it takes that one at its next start.
  const notesAt = goesOnAt(session);
  if (notesAt !== null && link.ranWith?.compactAt === notesAt) return null;
  const figure = (tokens: number) => `${tokens.toLocaleString("en")} tokens`;
  const how =
    notesAt !== null
      ? `go on from its notes at ${figure(notesAt)}`
      : wanted === null
        ? "compact where its own limit says"
        : `compact at ${figure(wanted)}`;
  return { said: `${harnessLabel(session.agent)} started again on this conversation to ${how}, as the settings now say.` };
}

/**
 * Starts a row's run at rest again as a resume of its own conversation,
 * the way a resumed row starts, so it takes what the settings say now:
 * its model, effort, mode, account, folder and workflow stay as a resume
 * keeps them, and nothing goes on from notes. The run is stopped, and the
 * new one started once it has ended. The row counts as starting again
 * until then, so every message sent meanwhile waits for the run that
 * follows, in the order sent, and the row is not reopened the other way.
 * A mode, model or effort asked of the run being left and not answered
 * yet, or asked meanwhile, is made on the new run: the mode as it starts,
 * the rest before the first message goes, a model only where no workflow
 * sets it. The thread says so once the new run is up.
 *
 * A run still there after a while fails the start again as a failed start
 * does: the messages fail, the user's words go back to the composer, and
 * the end the core still owes is let go as one this window asked for. So
 * do the messages of a row closed meanwhile, or no longer the integrated
 * row this began for.
 */
async function startAnew(key: string, link: Link, figure: { said: string }): Promise<void> {
  const handle = link.handle;
  if (handle === null) return;
  link.restarting = true;
  link.busy = true;
  const asked: Change = Object.assign({}, ...link.unanswered);
  link.unanswered.clear();
  const carried: Change = { ...asked, ...link.after };
  link.after = Object.keys(carried).length === 0 ? null : carried;
  link.handle = null;
  link.conversation.letGo();
  byHandle.delete(handle);
  stopped.add(handle);
  const gone = await endOf(handle);
  const row = byKey(key);
  const ours = row !== null && row.kind === "integrated" && !reopeningRow(key) && links.get(key) === link;
  if (row === null || !ours || !gone) {
    const why =
      row === null
        ? "the session was closed"
        : !ours
          ? "the session was reopened another way"
          : `${agentName(row)} did not stop in time to start again`;
    const error = new Error(why);
    link.after = null;
    // A row closed or reopened meanwhile is no longer this run's to mark.
    if (ours) await startFailed(key, link, error);
    else link.busy = false;
    upAgain(link, error);
    return;
  }
  const { mode, model, ...rest } = link.after ?? {};
  const before = link.conversation.settings.mode;
  if (mode !== undefined) link.conversation.settings = { ...link.conversation.settings, mode };
  const later: Change = { ...rest, ...(model === undefined || row.workflow !== null ? {} : { model }) };
  link.after = Object.keys(later).length === 0 ? null : later;
  const granted = link.granted.length > 0;
  row.resumedFrom = row.id;
  try {
    await begin(key, link, row, toldFor(row));
  } catch (error) {
    if (mode !== undefined) link.conversation.settings = { ...link.conversation.settings, mode: before };
    await startFailed(key, link, error);
    link.after = null;
    upAgain(link, error);
    return;
  }
  if (link.handle !== null) {
    const again = granted ? " What was allowed for the rest of the last run is asked again." : "";
    link.conversation.apply({ type: "notice", level: "info", message: `${figure.said}${again}` });
  }
  await applyAfter(key, link, false);
  upAgain(link);
}

/** Stops a run, and resolves once it has ended: false where it has not
    ended in time. A run the core no longer has has ended. */
function endOf(handle: string): Promise<boolean> {
  return new Promise((resolve) => {
    const timer = setTimeout(() => {
      ending.delete(handle);
      resolve(false);
    }, END_WAIT);
    const done = () => {
      clearTimeout(timer);
      resolve(true);
    };
    ending.set(handle, done);
    core()
      .integratedStop(handle)
      .catch(() => {
        if (ending.get(handle) !== done) return;
        ending.delete(handle);
        stopped.delete(handle);
        done();
      });
  });
}

/** Runs a line the user typed after a `!`, without it, in the session's
    folder, under an id of the window's own. One the agent `offered` the
    user to run goes to the agent as a turn once it ends; any other is
    context the agent reads with its next. Null when there is no agent to
    run it for, or nothing to run. */
export function run(key: string, text: string, offered = false): string | null {
  const link = links.get(key);
  const session = byKey(key);
  if (link === undefined || link.handle === null || session === null) return null;
  const line = text.trim();
  if (line === "") return null;
  const id = crypto.randomUUID();
  if (offered) link.offered.add(id);
  turnMoved(key, true);
  link.conversation.stoppedAt = null;
  link.conversation.running(id, line);
  link.backSaid = null;
  link.nowError = null;
  // The command and its output go into the conversation the agent reads.
  session.engaged = true;
  userWrote(key);
  usedOnScreen(session.token);
  const done = core()
    .integratedRun(link.handle, id, line, offered)
    .catch((error) => {
      link.offered.delete(id);
      link.conversation.runFailed(id, message(error));
    });
  trackSend(link, id, done);
  return id;
}

/** Stops a running command; it ends as stopped. */
export function stopCommand(key: string, id: string) {
  const link = links.get(key);
  const command = link?.conversation.commands[id];
  if (link === undefined || link.handle === null || command?.state !== "running") return;
  core()
    .integratedStopCommand(link.handle, id)
    .catch((error) => (link.nowError = `Not stopped: ${message(error)}`));
}

/** Takes back a command that waits. Its line goes back to the composer
    when the core lets go of it, and it stays in the thread while it has
    not. Resolves false, saying why, when it began first. */
export async function takeBackCommand(key: string, id: string): Promise<boolean> {
  const link = links.get(key);
  const command = link?.conversation.commands[id];
  if (link === undefined || link.handle === null || command === undefined) return false;
  link.nowError = null;
  link.commandsBack.set(id, { ...command });
  try {
    await core().integratedWithdraw(link.handle, id);
    return true;
  } catch (error) {
    link.commandsBack.delete(id);
    if (link.conversation.commands[id] === undefined) return true;
    link.nowError = `Not taken back: ${message(error)}`;
    return false;
  }
}

function appendCommand(link: Link, command: Command) {
  const line = `!${command.text}`;
  link.upChain = null;
  link.draft = link.draft.trim() === "" ? line : `${link.draft}\n\n${line}`;
}

/** Puts a command's line back in the session's composer, with its `!`,
    with the keyboard at its end. Into a composer that holds words it goes
    after them, so what was written is not run as part of it. One that
    never stood in the thread leaves it. */
export function restoreCommand(key: string, command: Command) {
  const link = links.get(key);
  if (link === undefined) return;
  appendCommand(link, command);
  if (!command.placed) link.conversation.forget(command.id);
  void tick().then(() => {
    const field = document.querySelector<HTMLTextAreaElement>(
      `[data-session="${key}"] [data-testid="composer-input"]`,
    );
    field?.focus();
    field?.setSelectionRange(field.value.length, field.value.length);
  });
}

/** How often a running row is looked at again for having gone cold, as
    it comes on screen or the window comes forward. */
const LOOK_EVERY = 5 * 60_000;
/** The least rest after which a conversation can be cold: its shortest
    cache, five minutes, less the core's margin on it. */
const REST_LEAST = 5 * 60_000 - 30_000;
const looked = new Map<string, number>();
/** How long the core's answer that a row is warm stands: the core judges
    a conversation cold this long before its cache lapses at the least. */
const WARM_STANDS = 30_000;
/** When each row was last answered warm, or its judging failed. */
const warmAt = new Map<string, number>();

/** Whether the run has a wake-up of its own pending, which a stop would
    end: one its last turn scheduled and did not stop again, or a timed
    prompt that took, no deletion followed, and, where it fires once, has
    not come due. */
export function wakeUpPending(conversation: Conversation, now = Date.now()): boolean {
  const said = conversation.entries.flatMap((entry) => (entry.kind === "agent" ? [entry] : []));
  const last = said.at(-1)?.turn;
  const timed: { result: string; once: boolean; due: number | null }[] = [];
  let woken = false;
  for (const entry of said)
    for (const part of entry.parts) {
      if (part.kind !== "tool" || part.error) continue;
      const input = (part.input ?? {}) as { cron?: unknown; recurring?: unknown; id?: unknown; stop?: unknown };
      if (part.name === "CronCreate") {
        const once = input.recurring === false;
        timed.push({
          result: part.result ?? "",
          once,
          due: once && typeof input.cron === "string" ? cronNext(input.cron, part.at) : null,
        });
      } else if (part.name === "CronDelete") {
        const named = typeof input.id === "string" && input.id !== "" ? timed.findIndex((job) => job.result.includes(input.id as string)) : -1;
        timed.splice(named === -1 ? 0 : named, 1);
      } else if (part.name === "ScheduleWakeup" && entry.turn === last) woken = input.stop !== true;
    }
  return woken || timed.some((job) => !job.once || (job.due !== null && job.due > now));
}

/** The first minute after `after` that a five-field cron expression, in
    local time, matches, within a year; null where none does or it does
    not read. */
export function cronNext(cron: string, after: number): number | null {
  const fields = cron.trim().split(/\s+/);
  if (fields.length !== 5) return null;
  const spans: [number, number][] = [[0, 59], [0, 23], [1, 31], [1, 12], [0, 7]];
  const sets = fields.map((field, at) => cronField(field, ...spans[at]));
  if (sets.some((set) => set === null)) return null;
  const [minutes, hours, days, months, weekdays] = sets as Set<number>[];
  if (weekdays.has(7)) weekdays.add(0);
  const anyDay = fields[2] === "*";
  const anyWeekday = fields[4] === "*";
  const start = new Date(after);
  start.setSeconds(0, 0);
  for (let day = 0; day <= 366; day++) {
    const date = new Date(start.getFullYear(), start.getMonth(), start.getDate() + day);
    if (!months.has(date.getMonth() + 1)) continue;
    const byDay = days.has(date.getDate());
    const byWeekday = weekdays.has(date.getDay());
    if (!(anyDay && anyWeekday ? true : anyDay ? byWeekday : anyWeekday ? byDay : byDay || byWeekday)) continue;
    for (const hour of [...hours].sort((a, b) => a - b))
      for (const minute of [...minutes].sort((a, b) => a - b)) {
        const at = new Date(date.getFullYear(), date.getMonth(), date.getDate(), hour, minute).getTime();
        if (at > after) return at;
      }
  }
  return null;
}

/** The values one cron field names between `low` and `high`, or null
    where it does not read. */
function cronField(field: string, low: number, high: number): Set<number> | null {
  const values = new Set<number>();
  for (const piece of field.split(",")) {
    const match = /^(\*|(\d+)(?:-(\d+))?)(?:\/(\d+))?$/.exec(piece);
    if (match === null) return null;
    const from = match[1] === "*" ? low : Number(match[2]);
    const to = match[1] === "*" ? high : match[3] !== undefined ? Number(match[3]) : match[4] !== undefined ? high : from;
    const step = match[4] !== undefined ? Number(match[4]) : 1;
    if (from < low || to > high || from > to || step < 1) return null;
    for (let value = from; value <= to; value += step) values.add(value);
  }
  return values;
}

/** When the run's last turn ended, or null where none has. A turn of
    commands alone, `aside` from the conversation, does not end a rest. */
function restedSince(conversation: Conversation, aside: (said: Message) => boolean): number | null {
  const commandsAlone = (ids: readonly string[]) =>
    ids.length > 0 &&
    ids.every((id) => conversation.messages[id] !== undefined && aside(conversation.messages[id]));
  const ended = Object.values(conversation.turns)
    .filter((turn) => !commandsAlone(turn.messages))
    .map((turn) => turn.endedAt)
    .filter((at): at is number => at !== null);
  return ended.length === 0 ? null : Math.max(...ended);
}

/** Whether a message to the row's run goes, or went, to its agent as a
    command, which is aside from the conversation's words. */
function asCommand(session: Session, link: Link): (said: { text: string; images: readonly unknown[] }) => boolean {
  if (!capsOf(session.agent).commands) return () => false;
  const listed = link.conversation.ready?.commands ?? null;
  return (said) => goesAsCommand(said.text, said.images.length, listed);
}

/** A row whose run is at rest with nothing on its way, and large: one a
    stop ends nothing of, and whose next message would read all of it. */
function restingLarge(key: string, now: number): { session: Session; link: Link } | null {
  const session = byKey(key);
  const link = links.get(key);
  if (session === null || link === undefined || session.kind !== "integrated") return null;
  if (session.id === null || session.status !== "running") return null;
  // A harness whose records never go on from notes is taken up whole.
  if (!capsOf(session.agent).goesOnFromNotes) return null;
  if (link.busy || link.handle === null || session.working || link.sendingNow || link.goingBack !== null) return null;
  // A message on its way, the user's or another session's, goes to the run
  // it was sent to.
  if (link.conversation.working || link.conversation.waiting.length > 0 || link.conversation.commanding) return null;
  if (link.conversation.open.length > 0) return null;
  // Only a run this window has seen grow large: one whose context is not
  // known yet has just started, or is taken up after a reload.
  const used = link.conversation.context?.used ?? null;
  if (used === null || used < LARGE) return null;
  if (link.conversation.tasks.some((task) => task.status === "running" && !task.ambient)) return null;
  if (wakeUpPending(link.conversation)) return null;
  const rested = restedSince(link.conversation, asCommand(session, link));
  if (rested !== null && now - rested < REST_LEAST) return null;
  return { session, link };
}

/**
 * Goes on from its notes with a row whose run is at rest and whose
 * conversation went cold and large while it ran, as when the user comes
 * back to it after a pause: its run is started again fresh, under the
 * same row, so the next message is not read with the whole conversation.
 * Looked at as the row comes on screen or the window comes forward, at
 * most every few minutes, and as the user sends after a rest, when the
 * composer holds the message until this is decided. Nothing is spent
 * until a message goes. Only for a run whose context this window has seen
 * pass the size, with nothing on its way and nothing of its own that a
 * stop would end.
 *
 * The run counts as starting again while the core judges it, so the
 * composer holds what is sent meanwhile; a message another session sends
 * meanwhile waits for the judging and goes to the run, which is then left
 * as it is. Whether it
 * goes on is decided, and the run stopped, in one step after the judging,
 * so no message lands in the conversation being left.
 */
export async function goOnIfCold(key: string, now = Date.now(), sending = false): Promise<boolean> {
  const found = restingLarge(key, now);
  if (found === null || found.link.restarting) return false;
  // A warm answer stands for a while, so the message held while it was
  // given goes at once rather than being judged again.
  if (now - (warmAt.get(key) ?? -Infinity) < WARM_STANDS) return false;
  // A run that went on and has not been briefed yet is new.
  if (wentOn(key)?.briefing != null) return false;
  const { session, link } = found;
  if (!sending && now - (looked.get(key) ?? 0) < LOOK_EVERY) return false;
  looked.set(key, now);
  const id = session.id;
  const handle = link.handle;
  if (id === null || handle === null) return false;
  link.restarting = true;
  let resume: string | null;
  try {
    resume = await takeUp({ ...session, resumedFrom: id }, { running: true });
  } catch {
    resume = id;
  }
  const again = restingLarge(key, Date.now());
  const row = again?.session ?? null;
  if (resume !== null || row === null || link.handle !== handle || row.id !== id) {
    if (resume === null) forgetWent(key);
    else warmAt.set(key, Date.now());
    upAgain(link);
    return false;
  }
  return startFresh(key, link, row, id, handle, null);
}

/** Stops the row's run and starts a fresh conversation in its place that
    goes on from the notes of the one with this id, under what the thread
    holds. The row counts as starting again until it is up. `afterLimit`
    is when the usage limit reset that it goes on by itself after, null
    where it goes on for another reason. */
async function startFresh(
  key: string,
  link: Link,
  row: Session,
  id: string,
  handle: string,
  afterLimit: number | null,
): Promise<boolean> {
  if (row.workflow === null && row.profile === null && !choseDefault(id, row.agent))
    row.model ??= ranOn(id, row.agent)?.model ?? wentOn(key)?.model ?? null;
  row.title ??= knownName({ ...row, resumedFrom: id });
  row.resumedFrom = id;
  link.conversation.wentOn = true;
  link.conversation.afterLimit = afterLimit;
  link.conversation.beganHere(Date.now());
  // The fresh run's context is known once it has read something.
  link.conversation.context = null;
  link.handle = null;
  link.conversation.letGo();
  byHandle.delete(handle);
  stopped.add(handle);
  link.busy = true;
  await core().integratedStop(handle).catch(() => {});
  link.prompted = true;
  try {
    await begin(key, link, row, toldFor(row));
  } catch (error) {
    await startFailed(key, link, error);
    link.after = null;
    upAgain(link, error);
    return false;
  }
  await applyAfter(key, link, true);
  upAgain(link);
  return true;
}

/** A row whose run is at rest with nothing on its way, which a stop ends
    no turn of. */
function atRest(key: string): { session: Session; link: Link } | null {
  const found = resting(key);
  return found !== null && capsOf(found.session.agent).restartsOnGoingBack ? found : null;
}

/** A row whose run is at rest and can be resumed, whatever its harness:
    running, its conversation known, and nothing on its way or asked. */
function resting(key: string): { session: Session; link: Link } | null {
  const session = byKey(key);
  const link = links.get(key);
  if (session === null || link === undefined || session.kind !== "integrated") return null;
  if (session.id === null || session.status !== "running") return null;
  if (link.busy || link.handle === null || session.working || link.sendingNow || link.goingBack !== null) return null;
  if (session.needs !== null || link.conversation.working || link.conversation.waiting.length > 0) return null;
  if (link.conversation.commanding || link.conversation.open.length > 0) return null;
  return { session, link };
}

/**
 * Goes on by itself with a row whose turn the usage limit cut short, now
 * that the limit has reset at `resetAt`: its run is started again as a
 * fresh conversation from its notes, under the same row, whatever its
 * size and however long it rested, so the whole of it is never read
 * again. Only at rest, and only where the core wrote the briefing; false,
 * with the run left as it is, otherwise. While notes are switched off the
 * run at rest goes on as it is, on the whole of its conversation.
 */
export async function goOnAfterLimit(key: string, resetAt: number): Promise<boolean> {
  const found = resting(key);
  if (found === null || found.link.restarting) return false;
  if (!switches.notes) return true;
  // A run that went on and has not been briefed yet goes on as it is: its
  // next message carries the briefing.
  if (wentOn(key)?.briefing != null) return true;
  const { session, link } = found;
  const id = session.id;
  const handle = link.handle;
  if (id === null || handle === null) return false;
  link.restarting = true;
  let resume: string | null;
  try {
    resume = await takeUp({ ...session, resumedFrom: id }, { always: true, running: true });
  } catch {
    resume = id;
  }
  const row = resting(key)?.session ?? null;
  if (resume !== null || row === null || link.handle !== handle || row.id !== id) {
    if (resume === null) forgetWent(key);
    upAgain(link);
    return false;
  }
  return startFresh(key, link, row, id, handle, resetAt);
}

/** Each row whose run reached its figure at rest, by key: the id of the
    conversation weighed, when, and the judgement it goes on from its
    notes with, or null where it compacts instead. Let go as a turn starts
    or the run ends. */
const reached = new Map<string, { id: string; at: number; judged: GoingOn | null }>();
/** The rows being weighed, by key, with what was sent to each meanwhile:
    it goes once the weighing is done, in the order sent. */
const weighing = new Map<string, (() => void)[]>();
/** The rows whose run was asked to compact at its figure, which is not
    asked again until its context is seen below the figure. */
const compactedAtFigure = new Set<string>();
/** How long a judgement made at a rest stands for the message that ends
    it. One older is made again first, so the briefing holds the notes as
    they are when the message goes. */
const WEIGHED_STANDS = 30_000;
/** The longest a message waits for a weighing before it goes on without. */
const WEIGH_MOST = 15_000;

/**
 * A row whose run has reached its figure at rest, or with `unknown` may
 * have where its context is not known yet, as after a reload: a started
 * Claude Code conversation in Chord with nothing on its way, no subagent
 * in its background, started on Chord's figure rather than the user's
 * own, and not already gone on with a briefing still to give. `keeps` marks one a
 * stop would end something of: a shell running in its background, or a
 * wake-up pending. Compacting keeps those, so such a run compacts at its
 * figure rather than going on from its notes.
 */
function atFigure(
  key: string,
  unknown = false,
): { session: Session; link: Link; used: number | null; keeps: boolean } | null {
  const found = atRest(key);
  if (found === null || found.link.restarting || found.link.queued.length > 0) return null;
  const { session, link } = found;
  const figure = goesOnAt(session);
  const used = link.conversation.context?.used ?? null;
  if (figure === null || (used === null ? !unknown : used < figure)) return null;
  if (link.ranWith?.compactsAsSet !== false) return null;
  const running = link.conversation.tasks.filter((task) => task.status === "running" && !task.ambient);
  if (running.some((task) => task.kind !== "shell")) return null;
  if (wentOn(key)?.briefing != null) return null;
  return { ...found, used, keeps: running.length > 0 || wakeUpPending(link.conversation) };
}

/**
 * Weighs a row whose run has come to rest, or whose rest changed: where
 * it has reached its figure, the core is asked for the briefing it goes
 * on with and the session's notes are read, once for each rest. One that
 * keeps notes is left to go on from them before its next message: nothing
 * is started here, so a session that is done is never started again for
 * nothing. One that keeps none, whose conversation the core cannot judge,
 * or that a stop would end something of, is asked to compact now. What is
 * sent meanwhile waits for the weighing. With `unknown` a run whose
 * context is not known yet is weighed by what its transcript says.
 */
async function weighFigure(key: string, unknown = false): Promise<void> {
  const found = atFigure(key, unknown);
  const id = found?.session.id ?? null;
  if (found === null || id === null || weighing.has(key) || reached.get(key)?.id === id) return;
  const { session, used, keeps } = found;
  const figure = goesOnAt(session) ?? Infinity;
  const weighed: { id: string; at: number; judged: GoingOn | null } = { id, at: Date.now(), judged: null };
  reached.set(key, weighed);
  weighing.set(key, []);
  let context = used;
  let judged: GoingOn | null = null;
  // A run whose context is known and that compacts whatever the notes say
  // needs no judging.
  if (!keeps || used === null) {
    let timer: ReturnType<typeof setTimeout> | undefined;
    try {
      const timeout = new Promise<null>((resolve) => (timer = setTimeout(() => resolve(null), WEIGH_MOST)));
      const answer = await Promise.race([judgeAtFigure(session, id), timeout]);
      context ??= answer?.judged.context ?? null;
      judged = answer !== null && answer.notes && !keeps ? answer.judged : null;
    } catch {
      judged = null;
    } finally {
      clearTimeout(timer);
    }
  }
  const ours = reached.get(key) === weighed;
  if (ours) {
    weighed.judged = context !== null && context >= figure ? judged : null;
    // The compaction is asked for only while the run still rests on the
    // conversation weighed.
    const still = atFigure(key, true);
    if (weighed.judged === null && context !== null && context >= figure && still?.session.id === id)
      compactAtFigure(key);
  }
  const waited = weighing.get(key) ?? [];
  weighing.delete(key);
  for (const go of waited) go();
}

/** Asks the row's run to compact at its figure, once until its context is
    seen below it again. */
function compactAtFigure(key: string) {
  if (compactedAtFigure.has(key)) return;
  compactedAtFigure.add(key);
  void compact(key, "", true);
}

/** Whether a message sent to the row now waits for its run to be weighed
    at its figure: while a weighing runs, and where what was weighed at
    the rest is old enough to be weighed again first. */
function waitsForWeighing(key: string): boolean {
  if (weighing.has(key)) return true;
  const weighed = reached.get(key);
  if (weighed?.judged == null || Date.now() - weighed.at < WEIGHED_STANDS) return false;
  reached.delete(key);
  void weighFigure(key);
  return weighing.has(key);
}

/** Goes on from its notes with a row weighed at its figure, before the
    message about to be sent goes: the run is stopped and a fresh one
    started in its place, which the message waits for and carries the
    briefing to. False, with the run left as it is, where the row is not
    at its figure, was not weighed, or compacts instead. */
function goOnAtFigureNow(key: string): boolean {
  const weighed = reached.get(key);
  const found = atFigure(key, true);
  if (weighed?.judged == null || found === null || found.keeps || found.session.id !== weighed.id) return false;
  const { session, link } = found;
  const handle = link.handle;
  if (handle === null) return false;
  const judged = weighed.judged;
  reached.delete(key);
  link.restarting = true;
  goOnAtFigure(session, weighed.id, judged);
  void startFresh(key, link, session, weighed.id, handle, null).then((up) => {
    if (up) wentOnAtFigure(session, weighed.id, judged);
  });
  return true;
}

setHands({
  // What the composer held while the run started goes first, as the
  // window draws the run as up.
  goOn: async (key, resetAt) => {
    const went = await goOnAfterLimit(key, resetAt);
    await tick();
    return went;
  },
  send: (key, text, lost) => sendAsWorkbench(key, text, lost) !== null,
  written: userWaiting,
  say: (key, text, warning) =>
    links.get(key)?.conversation.apply({ type: "notice", level: warning ? "warning" : "info", message: text }),
});

/**
 * Starts a row's run that went on from its notes again on the whole of
 * its earlier conversation, as the user asked from its row's menu: the
 * old conversation is resumed, read again in full. Only at rest: a turn
 * running is not cut short for it. A row left from the last quit does so
 * once it starts.
 */
export async function resumeWhole(key: string): Promise<boolean> {
  const session = byKey(key);
  const link = links.get(key);
  const went = session === null ? null : wholeOf(session);
  if (session === null || went === null) return false;
  // A row left from the last quit resumes it whole once it starts.
  if (session.status === "dormant") {
    prepareWholeResume(session, went.from);
    earlierIdChanged(key, session.id, went.from);
    session.id = went.from;
    return true;
  }
  if (link === undefined) return false;
  // Not while the agent waits on the user: the request would go with the
  // run left.
  if (link.busy || link.handle === null || session.working || link.conversation.open.length > 0) return false;
  prepareWholeResume(session, went.from);
  link.conversation.wentOn = false;
  link.conversation.afterLimit = null;
  link.conversation.beganHere(Date.now());
  const handle = link.handle;
  link.handle = null;
  link.conversation.letGo();
  byHandle.delete(handle);
  stopped.add(handle);
  link.busy = true;
  await core().integratedStop(handle).catch(() => {});
  try {
    await begin(key, link, session, toldFor(session));
  } catch (error) {
    await startFailed(key, link, error);
    return false;
  }
  return true;
}

/** Compacts the conversation through the agent's own compaction, with
    what the summary should keep. Resolves true once the core has asked
    for it, and false when it could not, saying why. */
export async function compact(key: string, instructions = "", automatic = false): Promise<boolean> {
  const link = links.get(key);
  const session = byKey(key);
  if (link === undefined || link.handle === null || session === null) return false;
  const words = instructions.trim();
  link.compactError = null;
  // A run that resumes a conversation nothing was said in has nothing to
  // compact until a turn of its own is done.
  if (link.unspoken && !Object.values(link.conversation.turns).some((turn) => turn.messages.length > 0 && turn.outcome === "done")) {
    link.compactError = `${harnessLabel(session.agent)} has nothing to compact yet`;
    return false;
  }
  if (!automatic) turnMoved(key, true);
  link.compactAsked = link.conversation.current !== null;
  try {
    await core().integratedCompact(link.handle, words === "" ? undefined : words);
    return true;
  } catch (error) {
    link.compactAsked = false;
    link.compactError = message(error);
    return false;
  }
}

/** Asks the agent to review `target`, in a turn of its own. Resolves true
    once the core has sent it, and false when it could not, saying why. */
export async function review(key: string, target: ReviewTarget): Promise<boolean> {
  const link = links.get(key);
  const session = byKey(key);
  if (link === undefined || link.handle === null || session === null) return false;
  link.reviewError = null;
  turnMoved(key, true);
  link.conversation.reviewAsked(target);
  try {
    await core().integratedReview(link.handle, target);
    return true;
  } catch (error) {
    link.conversation.reviewAsked(null);
    link.reviewError = message(error);
    return false;
  }
}

/** Writes a message asking the agent to fix what a review found into the
    composer, after anything written there, for the user to send. `target`
    is what the review looked at, in the agent's words. */
export function fixReview(key: string, target = "") {
  const link = links.get(key);
  if (link === undefined) return;
  const said = fixMessage(target);
  link.mixedDraft = true;
  link.upChain = null;
  link.draft = link.draft.trim() === "" ? said : `${link.draft}\n\n${said}`;
  void tick().then(() => {
    const field = document.querySelector<HTMLTextAreaElement>(
      `[data-session="${key}"] [data-testid="composer-input"]`,
    );
    field?.focus();
    field?.setSelectionRange(field.value.length, field.value.length);
  });
}

const STOP_NOTICE = "The agent has not stopped yet. You can choose Stop from the session menu and go on from the same conversation.";

function clearStop(link: Link) {
  if (link.stopTimer !== null) clearTimeout(link.stopTimer);
  link.stopTimer = null;
  link.conversation.interrupting = false;
  if (link.stopNotice && link.nowError === STOP_NOTICE) link.nowError = null;
  link.stopNotice = false;
}

function stopLate(link: Link) {
  if (![...links.values()].includes(link)) return;
  clearStop(link);
  link.stopNotice = true;
  link.nowError = STOP_NOTICE;
}

function awaitStop(link: Link, conversation: Conversation, turn: number | null) {
  if (![...links.values()].includes(link) || link.conversation !== conversation || turn === null || conversation.current !== turn) return;
  clearStop(link);
  link.conversation.interrupting = true;
  link.stopTimer = setTimeout(() => {
    if (link.conversation === conversation && conversation.current === turn) stopLate(link);
  }, 10_000);
}

/** Stops the running turn. Messages that wait go on waiting. */
export function interrupt(key: string) {
  const link = links.get(key);
  if (link === undefined || link.handle === null) return;
  if (link.conversation.current === null && !link.conversation.working) return;
  // Only a turn has an end to wait for; with none running the interrupt
  // stops waiting on what was left at work, and nothing is stopping.
  const conversation = link.conversation;
  const turn = conversation.current;
  clearStop(link);
  // The clock runs from the request: one that is never answered is told
  // of like a turn that does not end.
  awaitStop(link, conversation, turn);
  core().integratedInterrupt(link.handle)
    .catch(() => {
      if (link.conversation === conversation && (turn === null || conversation.current === turn)) stopLate(link);
    });
}

/** Why the messages that wait cannot be sent now, in the window's words,
    or null when they can: a turn runs to send them into, nothing waits on
    the user, and no compaction runs, as the core has it. */
export function sendNowBlocked(key: string): string | null {
  const link = links.get(key);
  if (link === undefined || link.handle === null) return "The agent is not running";
  const conversation = link.conversation;
  if (!conversation.waiting.some(waitsForTurn)) return "No message waits";
  if (onTheirWay(key)) return "Sending it now";
  if (conversation.open.length > 0) return "Answer the request below first";
  if (conversation.compacting) return "It goes once the compaction is done";
  if (conversation.current === null) return "It goes as soon as the agent takes it";
  if (conversation.interrupting) return "It goes once the turn has stopped";
  return null;
}

/** Whether the waiting messages were sent now and are on their way into a
    turn: from the asking until the agent takes each, drops it, or says it
    waits again. */
export function onTheirWay(key: string): boolean {
  const link = links.get(key);
  if (link === undefined) return false;
  if (link.sendingNow) return true;
  return link.conversation.waiting.some((message) => waitsForTurn(message) && link.sentNow.includes(message.id));
}

/** Sends the messages that wait now, in the order sent, the way the
    session's agent takes them: Claude Code takes them into its running
    turn or stops the turn for them, as it decides; Codex has them added to
    its running turn. They stay on their way until the agent takes them. */
export async function sendNow(key: string): Promise<boolean> {
  const link = links.get(key);
  if (link === undefined || link.handle === null) return false;
  if (sendNowBlocked(key) !== null) return false;
  link.nowError = null;
  link.sendingNow = true;
  link.sentNow = link.conversation.waiting.filter(waitsForTurn).map((said) => said.id);
  const conversation = link.conversation;
  const turn = conversation.current;
  try {
    const sent = await core().integratedSendNow(link.handle);
    // The turn stopped for them ends as interrupted, its end to come; one
    // that has ended, or the next that has begun, is left as it is.
    if (sent?.sendNow === "stopped" && turn !== null && link.conversation.current === turn)
      awaitStop(link, conversation, turn);
    if (sent?.sendNow === "nothingWaiting") link.sentNow = [];
    return true;
  } catch (error) {
    link.sentNow = [];
    link.nowError = `Not sent now: ${message(error)}`;
    return false;
  } finally {
    link.sendingNow = false;
  }
}

/** Takes back a message the agent has not taken yet. Its words and images
    go back to the composer when the agent lets go of it, whatever comes of
    the asking, and stay in the thread while it has not. Resolves false,
    saying why, when the agent took it first. */
export async function takeBack(key: string, id: string): Promise<boolean> {
  const link = links.get(key);
  const said = link?.conversation.messages[id];
  if (link === undefined || link.handle === null || said === undefined) return false;
  link.nowError = null;
  link.takingBack.set(id, { ...said, images: [...said.images] });
  try {
    await core().integratedWithdraw(link.handle, id);
    return true;
  } catch (error) {
    link.takingBack.delete(id);
    // Let go of after all, as when the agent dropped it with others: its
    // words are back already.
    if (link.conversation.messages[id] === undefined) return true;
    link.nowError = `Not taken back: ${message(error)}`;
    return false;
  }
}

/** Puts a message's words, mentions and images back in the session's
    composer, ahead of what is written there, with the keyboard on it and
    the caret where `caret` says. One that never stood in the thread leaves
    it. One Up took back, while the composer holds only what Up took back,
    goes among those in the order they were sent, with the caret at the
    start. A plugin's line is let go of, and nothing comes to the composer. */
export function restore(key: string, said: Message, caret: "start" | "end" | null = null) {
  const link = links.get(key);
  if (link === undefined) return;
  // A plugin's line taken back is let go of: its words are none of the
  // user's to send.
  if (senderOf(said)?.plugin === true) {
    if (!said.placed) link.conversation.forget(said.id);
    return;
  }
  if (restoreWords(link, said)) caret = "start";
  if (!said.placed) link.conversation.forget(said.id);
  void tick().then(() => {
    const field = document.querySelector<HTMLTextAreaElement>(
      `[data-session="${key}"] [data-testid="composer-input"]`,
    );
    field?.focus();
    if (field !== null && caret !== null) {
      const at = caret === "start" ? 0 : field.value.length;
      field.setSelectionRange(at, at);
    }
  });
}

/** Restores only the draft, without moving focus. Answers whether Up
    gathered this message with the others it took back. */
function restoreWords(link: Link, said: Message): boolean {
  const back = unsent(spoken(said.text, senderOf(said) === null).text, mentionsOf(said.id));
  if (back.draft.trim() && back.draft.trim() !== said.userRequest) link.mixedDraft = true;
  const images = ownImages(said.text, said.images);
  const chain = link.upChain;
  if (chain !== null && chain.ids.includes(said.id) && link.draft === chain.draft) {
    chain.back[said.id] = { draft: back.draft, mentions: back.picked, images };
    const kept = chain.ids.flatMap((id) => chain.back[id] ?? []);
    link.draft = kept.map((one) => one.draft).join("\n");
    link.mentions = [...new Set(kept.flatMap((one) => one.mentions))];
    link.images = kept.flatMap((one) => one.images);
    chain.draft = link.draft;
    return true;
  }
  if (chain !== null && link.draft !== chain.draft) link.upChain = null;
  link.draft = link.draft.trim() === "" ? back.draft : `${back.draft}\n\n${link.draft}`;
  link.mentions = [...new Set([...link.mentions, ...back.picked])];
  link.images = [...images, ...link.images];
  return false;
}

/**
 * Up in the composer takes a waiting message of the user's own back: with
 * the composer holding nothing, the newest; with it holding only what Up
 * took back, unchanged, the one before those. `own` says which messages
 * are the user's own. None that is on its way already, or being taken
 * back, is taken. False when there is none to take, or the composer holds
 * something else, and Up does what it does in a field.
 */
export function takeBackUp(key: string, own: (message: Message) => boolean): boolean {
  const link = links.get(key);
  if (link === undefined || link.handle === null || onTheirWay(key)) return false;
  const empty = link.draft.trim() === "" && link.images.length === 0 && link.files.length === 0;
  const chain = link.upChain;
  const going = chain !== null && link.draft === chain.draft && (chain.draft !== "" || chain.ids.length > 0);
  if (!going && !empty) return false;
  const order = link.conversation.order;
  const oldest = going ? chain.from : order.length;
  const next = link.conversation.waiting.findLast(
    (message) =>
      message.state === "queued" &&
      own(message) &&
      !link.takingBack.has(message.id) &&
      order.indexOf(message.id) < oldest,
  );
  if (next === undefined) return false;
  const from = order.indexOf(next.id);
  link.upChain = going
    ? { ...chain, ids: [next.id, ...chain.ids], from }
    : { ids: [next.id], back: {}, from, draft: link.draft };
  void takeBack(key, next.id);
  return true;
}

/** Whether Up, pressed again, has one before to take back: the composer
    holds only what Up took back, and an older message of the user's own
    waits that is not being taken back. */
export function upHasMore(key: string, own: (message: Message) => boolean): boolean {
  const link = links.get(key);
  const chain = link?.upChain ?? null;
  if (link === undefined || chain === null || link.draft !== chain.draft || chain.ids.length === 0) return false;
  const order = link.conversation.order;
  return link.conversation.waiting.some(
    (message) =>
      message.state === "queued" &&
      own(message) &&
      !link.takingBack.has(message.id) &&
      order.indexOf(message.id) < chain.from,
  );
}

/** Whether the composer holds only what Up took back, as Up left it. */
export function upHolds(key: string): boolean {
  const link = links.get(key);
  const chain = link?.upChain ?? null;
  return link !== undefined && chain !== null && chain.draft !== "" && link.draft === chain.draft;
}

/** How a conversation goes back to before a message, as the user chose:
    the conversation alone, the conversation and the files, or only the
    files. */
export type BackWay = "conversation" | "both" | "files";

/** Each file by its name, the last part of its path, or as much of the
    path as tells it from another of the same name. */
export function shortNames(files: string[]): string[] {
  const parts = files.map((file) => file.replaceAll("\\", "/").split("/").filter((part) => part !== ""));
  return parts.map((one, at) => {
    for (let take = 1; take < one.length; take += 1) {
      const name = one.slice(-take).join("/");
      if (!parts.some((other, there) => there !== at && other.slice(-take).join("/") === name)) return name;
    }
    return one.join("/") || files[at];
  });
}

/** Words joined with commas and an and. */
export function joined(words: string[]): string {
  if (words.length <= 1) return words[0] ?? "";
  return `${words.slice(0, -1).join(", ")} and ${words.at(-1)}`;
}

/** Every file by its name, joined with an and. */
export function fileNames(files: string[]): string {
  return joined(shortNames(files));
}

/** The files put back, by name, and when they are as of. */
function putBackAt(files: string[], at: string): string {
  return `${fileNames(files)} ${files.length === 1 ? "is as it was" : "are as they were"} at ${at}`;
}

/** The first line of what a message of the user's own said, cut short. */
function firstLineOf(said: Message): string {
  const line =
    spoken(said.text, true)
      .text.split("\n")
      .find((candidate) => candidate.trim() !== "")
      ?.trim() ?? "";
  return line.length > 80 ? `${line.slice(0, 79)}…` : line;
}

/** Files were put back as before `said` while the conversation stayed as
    it was: the agent is told ahead of the user's next message. A file put
    back again is told as it is now. */
function filesToTell(link: Link, said: Message, files: string[]) {
  const line = firstLineOf(said);
  const told = files.map((file) => ({ path: pathOn(file), message: said.id, line }));
  link.filesBack = [...link.filesBack.filter((one) => !told.some((now) => now.path === one.path)), ...told];
}

/** A message that told the agent of files put back never reached it, or
    the conversation went back on it: they are told again, where the
    message they are as before is still in the conversation and they have
    not been put back since. */
function tellFilesAgain(link: Link, files: FileBack[]) {
  const again = files.filter(
    (one) =>
      link.conversation.messages[one.message] !== undefined && !link.filesBack.some((now) => now.path === one.path),
  );
  link.filesBack = [...again, ...link.filesBack];
}

/** The time of day a message was sent, as the thread shows it. */
function timeOf(at: number | null): string {
  return at === null ? "then" : timeOfDay(at);
}

/**
 * Takes a session at rest back to before a message of the user's, the way
 * chosen, with `shown` the files a preview showed the user, which are those
 * put back. Going back with the conversation cuts the thread before the
 * message and puts its words in the composer ahead of what is there at
 * once, so they can be edited while the core goes back; where it does not
 * go back, the thread is whole again and the words leave the composer
 * where they stand unchanged. While the core goes back the session takes
 * no message: what is sent waits, as for a session starting again, and
 * goes only where it went back. What the run says meanwhile waits too: a
 * Claude Code session is started again under a new id, and the run gone
 * back from has ended by the time the core answers. Resolves to why it
 * did not go back, or null.
 */
export async function goBack(key: string, id: string, way: BackWay, shown: string[]): Promise<string | null> {
  const link = links.get(key);
  const session = byKey(key);
  const said = link?.conversation.messages[id];
  if (link === undefined || session === null || link.handle === null) return "The session is not running.";
  if (said === undefined) return "That message is not in the conversation.";
  if (link.goingBack !== null) return "It is going back already.";
  const handle = link.handle;
  const was = session.id;
  const conversation = way !== "files";
  const restarts = conversation && capsOf(session.agent).restartsOnGoingBack;
  const asked = { message: { ...said, images: [...said.images] }, way };
  link.nowError = null;
  link.backSaid = null;
  link.held = [];
  if (restarts) link.restarting = true;
  const gone = conversation ? cutBack(key, link, asked.message) : [];
  link.goingBack = { ...asked, gone };
  const agent = agentName(session);
  const at = timeOf(said.at);
  let went: Awaited<ReturnType<ReturnType<typeof core>["integratedRewind"]>>;
  try {
    went = await core().integratedRewind(handle, id, { conversation, files: way === "conversation" ? null : shown });
  } catch (error) {
    missedBack(link);
    settleBack(key, link, link.held ?? []);
    link.goingBack = null;
    return message(error);
  }
  const held = link.held ?? [];
  if (went.id !== handle) {
    // The run gone back from has ended; what it said last is let go.
    byHandle.delete(handle);
    link.handle = null;
    link.conversation.letGo();
    if (went.id === null) {
      missedBack(link);
      settleBack(key, link, held);
      link.goingBack = null;
      const why = `${agent} could not start again: ${went.error ?? "no reason was given"}.`;
      if (went.files.length === 0) {
        link.conversation.apply({ type: "error", kind: "process", message: why });
        return why;
      }
      // The files went back before the start failed, so they stay back.
      const files = `The files went back all the same: ${putBackAt(went.files, at)}.`;
      filesToTell(link, said, went.files);
      link.conversation.apply({ type: "error", kind: "process", message: `${why} ${files}` });
      link.backSaid = `It did not go back: ${why} ${files} ${agent} is told with your next message.`;
      return why;
    }
    link.handle = went.id;
    byHandle.set(went.id, key);
    link.laid = null;
    if (went.fallback !== null) missedBack(link);
    replaceWith(key, was, went.sessionId);
    settleBack(key, link, claim(went.id));
    if (went.sessionId !== null) identify(session, went.sessionId);
  } else settleBack(key, link, held);
  link.goingBack = null;
  if (went.fallback !== null) {
    if (went.files.length === 0) {
      link.backSaid = `It did not go back: ${went.fallback}. The conversation goes on as it was.`;
      return went.fallback;
    }
    filesToTell(link, said, went.files);
    link.backSaid = `It did not go back: ${went.fallback}. The conversation goes on as it was, but ${putBackAt(went.files, at)}. ${agent} is told with your next message.`;
    return went.fallback;
  }
  // A conversation gone back no longer holds what files put back earlier
  // were to be told against, and files that went back with it agree with
  // it.
  if (conversation) {
    const now = went.files.map(pathOn);
    link.filesBack = link.filesBack.filter((one) => !gone.includes(one.message) && !now.includes(one.path));
  }
  if (went.files.length > 0) {
    if (!conversation) filesToTell(link, said, went.files);
    link.backSaid = `${putBackAt(went.files, at)}. What commands changed stays.${conversation ? "" : ` ${agent} is told with your next message.`}`;
  }
  // Going back of the conversation alone by starting again can be undone,
  // until anything is said from there.
  if (restarts && went.files.length === 0) link.conversation.undoable(true);
  return null;
}

/** The conversation a going back, or its undoing, started takes the
    place of `was`, the one the row had when it was asked, before the new
    run's first word names it to the row. */
function replaceWith(key: string, was: string | null, id: string | null) {
  if (was !== null && id !== null) replacedBy(key, was, id);
}

/** The name the agent goes by, for what the window says of it. */
function agentName(session: Session): string {
  return harnessLabel(session.agent);
}

/** Plays what a run said while going back was asked, and lets the session
    take messages again. */
function settleBack(key: string, link: Link, events: IntegratedEventBody[]) {
  link.held = null;
  upAgain(link);
  for (const body of events) deliver(key, link, body);
}

/** Cuts the thread before the message going back is to, and puts its
    words in the composer ahead of what is there, the caret at the end;
    returns the messages that left the thread. */
function cutBack(key: string, link: Link, said: Message): string[] {
  const gone = link.conversation.rewound(said.id, clock());
  const before = { draft: link.draft, images: link.images, mentions: link.mentions, files: link.files, mixedDraft: link.mixedDraft };
  link.upChain = null;
  restore(key, { ...said, placed: true }, "end");
  link.backDraft = { after: link.draft, before };
  return gone;
}

/** The conversation did not go back: the thread is whole again, the
    composer is as it was where the words going back put there stand
    unchanged, and a send held for going back does not go. */
function missedBack(link: Link) {
  if (link.goingBack === null || link.goingBack.way === "files") return;
  link.backMissed += 1;
  link.conversation.unrewound();
  putBackDraft(link);
}

/** The composer as it was before going back, where the words it put
    there stand unchanged. */
function putBackDraft(link: Link) {
  const kept = link.backDraft;
  link.backDraft = null;
  if (kept === null || link.draft !== kept.after) return;
  link.draft = kept.before.draft;
  link.mixedDraft = kept.before.mixedDraft;
  link.images = kept.before.images;
  link.mentions = kept.before.mentions;
  link.files = kept.before.files;
}

/** The session went back: the conversation is cut before the message,
    where the window that asked has not cut it already, and the reports
    the messages that left carried count as not told again. A continued
    session's line that one of them carried waits for the next message,
    found by the session's token and the message's id, which both outlast
    a restart. */
function wentBack(key: string, link: Link, body: Extract<IntegratedEventBody, { type: "rewound" }>) {
  if (!body.conversation) return;
  if (link.briefing?.message === (body.briefingReturned ?? body.message)) {
    link.briefing.returned = link.briefing.message;
    link.briefing.message = null;
    const given = wentOn(key)?.given;
    if (given) briefingBack(key, given);
  }
  const asked = link.goingBack?.message.id === body.message ? link.goingBack : null;
  const gone = asked?.gone ?? link.conversation.rewound(body.message, clock(), body.by);
  const token = byKey(key)?.token ?? null;
  for (const id of gone) {
    toldBy.get(id)?.();
    toldBy.delete(id);
    if (token !== null) lineBack(token, id);
  }
}

/** Undoes going back that started the session again: it starts again on
    the conversation as it was, which comes back to the thread, and the
    words going back put in the composer leave it where they stand
    unchanged. Resolves to why it was not undone, or null. */
export async function undoGoBack(key: string): Promise<string | null> {
  const link = links.get(key);
  const session = byKey(key);
  if (link === undefined || session === null || link.handle === null) return "The session is not running.";
  const handle = link.handle;
  const was = session.id;
  link.held = [];
  link.restarting = true;
  let went: Awaited<ReturnType<ReturnType<typeof core>["integratedRewindUndo"]>>;
  try {
    went = await core().integratedRewindUndo(handle);
  } catch (error) {
    settleBack(key, link, link.held ?? []);
    link.nowError = `Not undone: ${message(error)}`;
    return message(error);
  }
  const held = link.held ?? [];
  byHandle.delete(handle);
  link.handle = null;
  link.conversation.letGo();
  if (went.id === null) {
    settleBack(key, link, held);
    const why = `${agentName(session)} could not start again: ${went.error ?? "no reason was given"}.`;
    link.conversation.apply({ type: "error", kind: "process", message: why });
    return why;
  }
  link.handle = went.id;
  byHandle.set(went.id, key);
  link.laid = null;
  link.conversation.unrewound();
  if (link.briefing?.returned) {
    link.briefing.message = link.briefing.returned;
    delete link.briefing.returned;
    if (was === went.sessionId) briefingFor(key);
  }
  replaceWith(key, was, went.sessionId);
  settleBack(key, link, claim(went.id));
  if (went.sessionId !== null) identify(session, went.sessionId);
  putBackDraft(link);
  link.backSaid = null;
  return null;
}

/** The mark the request `request` was last put with, if any. An answer
    names it, so that it settles no other request put under the same id. */
const markOf = (link: Link | undefined, request: string) =>
  link?.conversation.requests.find((known) => known.request === request)?.asked.mark;

/** The user answered what the session waits on, which is use of it as
    writing in it is. */
function answeredHere(key: string) {
  const session = byKey(key);
  if (session !== null) usedOnScreen(session.token);
}

/** Answers a permission request with one of the choices it offered. */
export function answer(key: string, request: string, choice: PermissionChoice, words?: string) {
  const link = links.get(key);
  if (link === undefined || link.handle === null) return;
  const mark = markOf(link, request);
  answeredHere(key);
  link.conversation.answering(request, true);
  core()
    .integratedAnswer(link.handle, request, choice, words?.trim() ? words.trim() : undefined, mark)
    .catch((error) => answerRefused(link, request, mark, message(error)));
}

/** Opens the page an MCP server asked the user to open, in the browser,
    and once it is open lets the server go on. A page that does not open
    leaves the request waiting, with why. */
export function openPage(key: string, request: string, page: string) {
  const link = links.get(key);
  const handle = link?.handle ?? null;
  if (link === undefined || handle === null) return;
  const current = link.conversation.open.find(one => one.request === request);
  if (current?.answering) return;
  if (!current || current.asked.type !== "permissionAsked" ||
      (current.asked.page !== undefined && current.asked.page !== page)) {
    sayError("This question has already been answered or closed.");
    return;
  }
  const mark = current.asked.mark;
  answeredHere(key);
  link.conversation.answering(request, true);
  core()
    .openUrl(page)
    .then(
      // Only the run that asked takes the answer, and only for the request
      // whose page opened.
      () => {
        if (!link.conversation.open.includes(current) || markOf(link, request) !== mark) {
          sayError("This question has already been answered or closed.");
          return;
        }
        if (link.handle === handle) answer(key, request, "allow");
        else link.conversation.answering(request, false);
      },
      (error) => {
        if (markOf(link, request) === mark)
          link.conversation.answering(request, false, `The page did not open: ${message(error)}`);
      },
    );
}

/** The sign-ins asked for and not yet answered, by session and server. */
const signingIn = new Set<string>();

/** Signs in again to the MCP server named, in the browser: the agent gives
    the page, which opens here, and its note tells how it ends. One that
    cannot begin says why on the same note. */
export function signInToServer(key: string, server: string) {
  const link = links.get(key);
  const handle = link?.handle ?? null;
  const asked = `${key}\n${server}`;
  if (link === undefined || handle === null || signingIn.has(asked)) return;
  signingIn.add(asked);
  const failed = (error: unknown) =>
    link.conversation.apply({ type: "mcpSignIn", server, state: "failed", error: message(error) });
  core()
    .integratedSignIn(handle, server)
    .then((page) => core().openUrl(page).catch(failed), failed)
    .finally(() => signingIn.delete(asked));
}

/** The questions the user's own message would answer, by request: those
    the agent waits on in its own thread with no answer on its way, and the
    pages an MCP server offers to open there, which the message leaves
    unopened. Where the agent takes one so, each is settled with no answer
    and the agent reads the message in that turn. The message goes to the
    main thread, so a subagent's question stays open, as any other
    permission request does, and the message waits behind it. */
export function questionsAMessageAnswers(link: Link): string[] {
  return link.conversation.open
    .filter(
      (request) =>
        (request.asked.type === "questionAsked" ||
          (request.asked.type === "permissionAsked" && request.asked.page !== undefined)) &&
        request.asked.parent === null &&
        !request.answering,
    )
    .map((request) => request.request);
}

/** What a question's draft goes by in the window: its request and mark. */
const draftKey = (request: string, mark: string | undefined) => JSON.stringify([request, mark ?? null]);

/** What the user has picked and written so far of the question `request`
    the session `key` waits on, kept with the session until the question is
    settled, and in the window's storage by conversation, so a question
    that comes back after a restart or a reload has it too. Each call while
    it waits gives the same draft. */
export function questionDraft(key: string, request: string): QuestionDraft {
  const link = links.get(key);
  const mark = markOf(link, request);
  const kept = link?.questionDrafts.get(draftKey(request, mark));
  if (kept !== undefined) return kept;
  const conversation = link?.conversation.sessionId ?? null;
  const stored = conversation === null ? null : keptDraft(conversation, request, mark);
  const draft = $state<QuestionDraft>(stored ?? { picked: [], own: [] });
  link?.questionDrafts.set(draftKey(request, mark), draft);
  return draft;
}

/** Keeps the draft of the question `request` in the window's storage as
    it now stands. */
export function keepQuestionDraft(key: string, request: string, questions: IntegratedQuestion[]) {
  const link = links.get(key);
  const mark = markOf(link, request);
  const draft = link?.questionDrafts.get(draftKey(request, mark));
  const conversation = link?.conversation.sessionId ?? null;
  if (draft === undefined || conversation === null) return;
  keepDraft(conversation, request, draft, questions, mark);
}

/** Answers a question: per question, the options picked or the user's own
    words; null declines to answer. */
export function reply(key: string, request: string, answers: string[][] | null) {
  const link = links.get(key);
  if (link === undefined || link.handle === null) return;
  const mark = markOf(link, request);
  answeredHere(key);
  link.conversation.answering(request, true);
  core()
    .integratedReply(link.handle, request, answers, mark)
    .catch((error) => answerRefused(link, request, mark, message(error)));
}

/** What the core answers an answer to a request the agent waits on no
    longer: another computer's answer, as a rule, which it tells every
    window of next. */
const NOT_WAITING = "is not waiting on that";
/** How long a refusal for an answer that came first elsewhere is held for
    word of that answer. */
const ANSWERED_ELSEWHERE_MS = 1000;

/** The core refused this window's answer. One refused for an answer that
    came first on another computer is held until word of that answer
    closes the request with no error; where none comes, it shows. Nothing
    is said on a request put in the place of the one answered. */
function answerRefused(link: Link, request: string, mark: string | undefined, error: string) {
  if (error.includes(NOT_WAITING)) sayError("This question has already been answered or closed.");
  if (markOf(link, request) !== mark) return;
  if (!error.includes(NOT_WAITING)) {
    link.conversation.answering(request, false, error);
    return;
  }
  const open = () =>
    link.conversation.requests.some(
      (known) => known.request === request && known.state === "open" && known.asked.mark === mark,
    );
  if (!open()) return;
  setTimeout(() => {
    if (open()) link.conversation.answering(request, false, error);
  }, ANSWERED_ELSEWHERE_MS);
}

/** What the core answers a message sent while the session goes back. */
const GOING_BACK = "the session is going back";

/** Why the core refused a message, as the thread says it: one refused as
    another computer takes the session back names that computer. */
function refusedWhy(link: Link, project: string, error: string): string {
  const host = hostOf(project);
  if (!error.includes(GOING_BACK) || link.goingBack !== null || host === null) return error;
  return `${theOtherOn(host)} is taking this session back`;
}

/** Switches the model, the mode or the effort the session runs on: the
    user's choice, unless `chosen` says it is the workbench's own. Answers
    whether the run took it, or will once it is up. */
export async function configure(key: string, change: Change, chosen = true): Promise<boolean> {
  const link = links.get(key);
  if (link === undefined) return false;
  if (chosen && change.mode !== undefined) link.modeChosen = true;
  if (chosen && change.effort !== undefined) link.effortChosen = true;
  if (chosen && change.model !== undefined) link.modelChosen = true;
  // A run a reopen is stopping takes nothing more: a mode chosen meanwhile
  // is the one the next run starts in, the other way.
  if (reopeningRow(key)) {
    const id = byKey(key)?.id ?? null;
    if (change.mode !== undefined && id !== null && offers(link, change.mode)) {
      keepMode(id, change.mode, true);
      link.conversation.settings = { ...link.conversation.settings, mode: change.mode };
    }
    return false;
  }
  const handle = link.handle;
  if (handle === null) {
    const session = byKey(key);
    // Made on the new run once it is up, as one asked while the first run
    // starts is.
    if (link.restarting || (link.busy && session?.status === "starting")) {
      link.after = {
        ...link.after,
        ...change,
        ...(change.agent === undefined ? {} : { agent: { ...link.after?.agent, ...change.agent } }),
      };
      return true;
    }
    if (session !== null && unbegun(link, session)) setChosenBeforeStart(link, session, change);
    return false;
  }
  link.configureError = null;
  link.unanswered.add(change);
  try {
    const settings = await core().integratedConfigure(handle, change);
    // A run since left behind answers for itself, not for the one now
    // behind the row.
    if (link.handle === handle) link.conversation.settings = settings;
    return true;
  } catch (error) {
    if (link.handle === handle) link.configureError = message(error);
    return false;
  } finally {
    link.unanswered.delete(change);
  }
}

/** The user turns reading only on or off for the session, whichever mode
    it is in: at once in the run, and kept for its next ones. The agent is
    told ahead of the user's next message. Nothing is kept of a switch the
    core refuses, as it does one off in the lead of a team's run that holds
    it. */
export async function turnReadsOnly(key: string, on: boolean) {
  const link = links.get(key);
  if (link === undefined) return;
  // A run a reopen is stopping takes nothing more: the switch is kept for
  // the next one.
  if (reopeningRow(key)) {
    keepTurned(key, on);
    link.conversation.readsOnly = on;
    return;
  }
  const change: Change = { readsOnly: on };
  turns.add(change);
  if ((await configure(key, change, false)) && links.has(key)) keepTurned(key, on);
}

/** The changes asked of a run that are the user's own turn of reading
    only. */
const turns = new WeakSet<Change>();

function keepTurned(key: string, on: boolean) {
  turnedByHand(key, byKey(key)?.id ?? null, on, agentWaits(key));
}

/** Keeps a turn of reading only that the run being stopped has not
    answered, unless an agent picked since decides it: the next run starts
    on it. */
function keepUnansweredTurn(key: string, link: Link) {
  const last = [...link.unanswered].findLast((change) => change.readsOnly !== undefined);
  if (last?.readsOnly !== undefined && turns.has(last)) keepTurned(key, last.readsOnly);
}

/** Whether the row's run starts reading only: as it was turned by hand,
    else as its agent does, or undefined to leave it to the core. Turned
    off by hand, the lead of a team still starts as its team says. */
function readsOnlyAtStart(session: Session): boolean | undefined {
  const hand = readsOnlyByHand(session.key, session.id);
  if (hand !== null) return hand || session.team === null ? hand : undefined;
  return switches.agents ? agentOfRow(session.key, session.id)?.readsOnly : undefined;
}

/** Whether the session reads only as its next message goes: as it starts,
    which a run on its way up has not said yet, else as the run says. */
function readsNow(link: Link, session: Session): boolean {
  return readsOnlyAtStart(session) ?? link.conversation.readsOnly;
}

/** What decides on a command while the session reads only: the user, where
    a read-only sandbox puts what needs more to them, else the mode its
    harness holds it by or the one it is in. */
function commandsGoBy(link: Link, session: Session): CommandsGoBy {
  const hold = harnessDescriptor(session.agent)?.readsOnly;
  const mode = hold?.by === "mode" ? hold.mode : link.conversation.settings.mode;
  if (mode === null) return null;
  return asksUserInSandbox(session.agent, mode) ? "user" : { mode: nameOfMode(session.agent, mode) };
}

/** The effort `agent` sets a session on `harness` to, or null for none:
    its own where its model is unset or on that harness, lowered to the
    nearest the model takes. */
export function agentEffort(conversation: Conversation, agent: Agent, harness: HarnessId): string | null {
  const own = agent.model !== null && agent.model.harness === harness;
  if (agent.effort === null || (agent.model !== null && !own)) return null;
  const efforts = own
    ? (offeredModel(conversation, agent.model!.model)?.efforts ?? conversation.efforts)
    : conversation.efforts;
  return efforts.length === 0 || efforts.includes(agent.effort)
    ? agent.effort
    : lowerEffort(agent.effort, efforts, effortScale(conversation.ready?.models ?? []));
}

/** Whether the row's first run is still to be asked for: what it starts
    on is the row's own to say until then. */
function unbegun(link: Link, session: Session): boolean {
  return link.handle === null && !link.busy && !link.restarting && session.status === "starting";
}

/** Sets a row whose first run is still to be asked for on `change`, so
    the run starts on it: the model and the effort, which a Codex profile's
    file says and no agent does. */
function setBeforeStart(key: string, link: Link, session: Session, change: Change, effort: string | null) {
  if (session.profile !== null) {
    startAtEffort(key, null);
    return;
  }
  if (change.model !== undefined) session.model = change.model;
  startAtEffort(key, effort);
  link.conversation.settings = {
    ...link.conversation.settings,
    model: session.model,
    ...(change.effort === undefined ? {} : { effort: change.effort }),
  };
}

/** Sets a row whose first run is still to be asked for on what the user
    chose, so the run starts on it: the model and the effort, which a Codex
    profile's file says instead. A mode is left to the run: a row offers
    none until its agent has said which it has. */
function setChosenBeforeStart(link: Link, session: Session, change: Change) {
  const own = session.profile === null;
  if (own && change.model !== undefined) session.model = change.model;
  link.conversation.settings = {
    ...link.conversation.settings,
    ...(own && change.model !== undefined ? { model: change.model } : {}),
    ...(own && change.effort !== undefined ? { effort: change.effort } : {}),
  };
}

/** The row's session works as `agent` from its next message, or as none:
    on the agent's model where that is on the session's harness, at its
    effort where the session offers it, and reading only or not as the
    agent does. A session whose first run is still to be asked for starts
    on them. Leaving an agent for none leaves the model and the effort as
    they are, and reading only as the user turned it by hand. The pick is
    the last for `purpose`, the composer's unless another is named, and no
    purpose's where that is null. What a pick set is taken back while
    agents are switched off, and set again once they are on. An installed
    agent that runs as itself on the session's harness sets none of them:
    the run is started as it, again where it runs already, before the next
    message. */
export function workAs(key: string, picked: Agent | null, purpose: AgentPurpose | null = "composer") {
  const session = byKey(key);
  if (session === null || session.kind !== "integrated") return;
  const link = linkFor(key);
  const agent = picked === null ? null : agentOn(picked, session.agent);
  // No agent says nothing of reading only, so a switch turned by hand stays.
  if (agent !== null) goesByAgent(key, session.id);
  pickAgent(key, session.id, agent);
  if (purpose !== null) keepLastAgent(purpose, agent?.key ?? null);
  const change: Change = { readsOnly: agent?.readsOnly ?? readsOnlyByHand(key, session.id) ?? false };
  // An agent's model is for its own harness: on another, the session keeps
  // its own.
  if (agent?.model != null && agent.model.harness === session.agent) change.model = agent.model.model;
  const effort = agent === null ? null : agentEffort(link.conversation, agent, session.agent);
  if (effort !== null) change.effort = effort;
  const waiting = unbegun(link, session);
  const before = link.picked?.before ?? {
    model: waiting ? session.model : link.conversation.settings.model,
    effort: link.conversation.settings.effort,
  };
  link.picked = agent === null ? null : { change, before };
  if (waiting) setBeforeStart(key, link, session, change, effort);
  else if (unspoken(session) && !sameRun(link.ranOn, runOf(session))) {
    // A new conversation whose run was started as another of the harness's
    // own agents starts again as this one, and takes the rest on the new
    // run. One already spoken in starts again before its next message.
    link.after = { ...link.after, ...change };
    settleRun(key);
  } else void configure(key, change, false);
}

/** Agents are switched off or on: a pick still to be told sets nothing
    while they are off, the run back on the model and effort it had before
    and reading only no longer unless the user turned it on, and sets the run again once they are on. A
    run that started on the agent's model with none chosen before goes back
    to the one its harness runs by default. A session whose first run is
    still to be asked for starts as the switch then stands. A session
    already told of its agent is left as it is. */
onAgentsSwitched((on) => {
  for (const [key, link] of links) {
    const picked = link.picked;
    const session = byKey(key);
    if (picked === null || session === null || !agentWaits(key)) continue;
    if (unbegun(link, session)) {
      if (on) setBeforeStart(key, link, session, picked.change, picked.change.effort ?? null);
      else if (session.profile === null) {
        if (picked.change.model !== undefined) session.model = picked.before.model;
        link.conversation.settings = { ...link.conversation.settings, ...picked.before };
      }
      continue;
    }
    const hand = readsOnlyByHand(key, session.id);
    if (on) {
      void configure(key, hand === null ? picked.change : { ...picked.change, readsOnly: hand }, false);
      continue;
    }
    const back: Change = { readsOnly: hand ?? false };
    const ready = link.conversation.ready;
    const model =
      picked.before.model ?? (ready === null || ready.models.length === 0 ? null : defaultOffered(ready).value);
    if (picked.change.model !== undefined && model !== null) back.model = model;
    if (picked.change.effort !== undefined && picked.before.effort !== null) back.effort = picked.before.effort;
    void configure(key, back, false);
  }
});

/** Leave the draft in place until the original machine accepts the stop. */
export async function stopForSwitch(key: string) {
  const link = links.get(key);
  if (!link?.handle) throw new Error("The agent is still starting.");
  const handle = link.handle;
  const session = byKey(key);
  const completed = session && deferStop(session.project, session.token, handle);
  link.handle = null;
  byHandle.delete(handle);
  stopped.add(handle);
  if (completed) {
    void core().integratedStop(handle).then(completed).catch(() => stopped.delete(handle));
    return;
  }
  try {
    await core().integratedStop(handle);
  } catch (error) {
    stopped.delete(handle);
    if (links.get(key) === link) {
      byHandle.set(handle, key);
      link.handle = handle;
    }
    throw error;
  }
}

/** Closing detaches a follower. Only the window that started the run
    stops it on close, unless the user explicitly chose Stop. */
async function stop(session: Session): Promise<void> {
  cancelTransfer(session.key);
  const link = links.get(session.key);
  cancelSignIn(session.key);
  if (link !== undefined) clearStop(link);
  links.delete(session.key);
  reviewingNow.delete(session.key);
  reached.delete(session.key);
  compactedAtFigure.delete(session.key);
  forgetAgentRow(session.key);
  forgetReadsOnlyRow(session.key);
  settleNotes(session.key, undefined);
  const left = link?.handle ?? keptHandle(session.key) ?? link?.takingUp;
  if (left && left === link?.startedHere && hostOf(session.project) !== null &&
      (session.following || link.handle === null)) {
    try {
      windowStorage.setItem(detachedRun(session), left);
    } catch {
      // With no storage the run still stays on its machine.
    }
  }
  if (link?.handle === null || link === undefined) return;
  const handle = link.handle;
  byHandle.delete(handle);
  if (session.following) return;
  stopped.add(handle);
  await core()
    .integratedStop(handle)
    .catch(() => {
      stopped.delete(handle);
    });
}

onIntegratedClose(stop);

/** What was not sent when a session was stopped, by its project and
    conversation, for the row that resumes it. One nothing was said to has
    no conversation, so its words are kept by its row. */
const unsentOf = new Map<string, Unsent>();
/** The prompt its starter gave a started session that was stopped before it
    took it, by row: it leads what `unsentOf` keeps, and is not the user's
    to be handed in a new session. */
const promptOf = new Map<string, string>();
const unsentKey = (project: string, id: string) => JSON.stringify([project, id]);

/** Takes what the user wrote and the agent never took off a row whose run
    has stopped: the messages in `waiting` still not taken, in the order
    they were sent, ahead of what the composer holds. */
function takeWaiting(session: Session, link: Link, waiting: string[]): Unsent {
  const { conversation } = link;
  for (const id of [...waiting].reverse()) {
    const said = conversation.messages[id];
    if (said !== undefined && said.state !== "taken") restoreWords(link, said);
  }
  for (const id of conversation.order) {
    const command = conversation.commands[id];
    if (command?.state === "unsent") appendCommand(link, command);
  }
  const before = takeUnsent(session, link, new Error("The session was stopped."));
  link.draft = [...before, link.draft].filter((words) => words.trim() !== "").join("\n\n");
  return takeDraft(session.key);
}

/** Has the core stop the row's run before the row closes. False when the
    run goes on. What was not sent is kept for the row that resumes the
    conversation. */
async function stopFirst(session: Session): Promise<boolean> {
  const link = links.get(session.key);
  if (link === undefined) return true;
  const waitingNow = () => link.conversation.order.filter((id) => {
    const said = link.conversation.messages[id];
    return (
      said !== undefined && senderOf(said) === null && here(said.by) &&
      (said.state === "sending" || said.state === "sent" || waitsForTurn(said))
    );
  });
  // Read before the stop, whose end settles them, and after it for one
  // that came in between.
  const before = waitingNow();
  const handle = link.handle;
  if (handle !== null) {
    closingRuns.set(handle, false);
    let failed: unknown = null;
    try {
      await core().integratedStop(handle);
    } catch (error) {
      failed = error;
    }
    const ended = closingRuns.get(handle) === true;
    closingRuns.delete(handle);
    if (failed !== null && !ended && !runGone(failed)) return false;
    if (failed === null && !ended) stopped.add(handle);
    byHandle.delete(handle);
    link.handle = null;
  }
  const both = new Set([...before, ...waitingNow()]);
  const given = rowStarter(session) !== null && !link.prompted ? session.prompt : null;
  const unsent = takeWaiting(session, link, link.conversation.order.filter((id) => both.has(id)));
  if (holdsNothing(unsent)) return true;
  if (given !== null && !resumable(session)) promptOf.set(session.key, given);
  unsentOf.set(resumable(session) ? unsentKey(session.project, session.id!) : session.key, unsent);
  return true;
}

function holdsNothing(one: Unsent): boolean {
  return one.draft === "" && one.images.length === 0 && one.mentions.length === 0 && one.files.length === 0;
}

/** Whether a stopped row nothing was said to left words that were not
    sent. */
export function leftUnsent(key: string): boolean {
  return unsentOf.has(key);
}

/** Puts them in the composer of the row `to`. */
export function takeLeftUnsent(from: string, to: string) {
  const unsent = unsentOf.get(from);
  if (unsent === undefined) return;
  unsentOf.delete(from);
  promptOf.delete(from);
  putDraft(to, [unsent]);
}

/** What was left by stopped rows nothing was said to that no line can
    resume any more, by project, for the next new session there. */
const forNext = new Map<string, Unsent[]>();

/** Keeps the words such a row left for the next new session the user
    starts in its project. */
export function keepForNext(key: string, project: string) {
  const unsent = unsentOf.get(key);
  if (unsent === undefined) return;
  unsentOf.delete(key);
  const given = promptOf.get(key);
  promptOf.delete(key);
  if (given !== undefined && unsent.draft.startsWith(given)) unsent.draft = unsent.draft.slice(given.length).trimStart();
  if (holdsNothing(unsent)) return;
  forNext.set(project, [...(forNext.get(project) ?? []), unsent]);
}

onStartedNew((session) => {
  // A terminal has no composer to put them in.
  if (session.kind !== "integrated") return;
  const kept = forNext.get(session.project);
  if (kept === undefined) return;
  forNext.delete(session.project);
  putDraft(session.key, kept);
});

onIntegratedStopFirst(stopFirst);

// The row that resumes a stopped conversation has what was being written.
onResumed((session, id) => {
  if (session.kind !== "integrated") return;
  const key = unsentKey(session.project, id);
  const unsent = unsentOf.get(key);
  if (unsent === undefined) return;
  unsentOf.delete(key);
  putDraft(session.key, [unsent]);
});

/** The row's agent is stopped and the row kept: its run ends as any run
    does, its end told by the core. */
function halt(session: Session) {
  const link = links.get(session.key);
  if (link === undefined || link.handle === null) {
    runEnded(session.key);
    return;
  }
  // A mode asked of the run and not answered yet is the user's last choice,
  // which the next run starts in.
  const asked: Change = Object.assign({}, ...link.unanswered);
  if (asked.mode !== undefined && session.id !== null && offers(link, asked.mode))
    keepMode(session.id, asked.mode, true);
  keepUnansweredTurn(session.key, link);
  const handle = link.handle;
  core()
    .integratedStop(handle)
    .catch(() => {
      // Gone already: no end will be told of it.
      if (link.handle === handle) ended(session, link, null, true);
    });
}

onIntegratedHalt(halt);

onStartingAgain((key) => links.get(key)?.restarting ?? false);

// Anything said in a conversation, or before it in an earlier run, is
// there to resume; one never spoken to, nothing read before it, is not.
onSaid((session) => {
  const link = links.get(session.key);
  return session.resumedFrom !== null || session.prompt !== null || link === undefined || !link.conversation.untouched;
});

function message(error: unknown): string {
  const text = error instanceof Error ? error.message : String(error);
  return text.replace(/^Error:\s*/, "");
}

/** Test seam. */
export function resetIntegrated(time: () => number = Date.now) {
  for (const link of links.values()) clearStop(link);
  links.clear();
  byHandle.clear();
  kept.clear();
  early.clear();
  closingRuns.clear();
  unsentOf.clear();
  promptOf.clear();
  stopped.clear();
  ending.clear();
  notes.clear();
  toldBy.clear();
  looked.clear();
  warmAt.clear();
  reached.clear();
  weighing.clear();
  compactedAtFigure.clear();
  clock = time;
}
