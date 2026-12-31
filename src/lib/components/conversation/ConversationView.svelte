<script lang="ts">
  import HostingOffer from "$lib/components/HostingOffer.svelte";
  import HintLine from "./HintLine.svelte";
  import { linkOpened } from "$lib/linkOpened";
  import { open as openInBrowser } from "$lib/browser.svelte";
  import { amongFirstConversations } from "$lib/firstConversations";
  import { hintSettled } from "$lib/hints.svelte";
  import { browserMoment, LocalPage, teamKnown, teamMoment } from "$lib/sessionHints.svelte";
  import MoveLine from "$lib/components/MoveLine.svelte";
  import { continuing, onItsWay, undoMove } from "$lib/continuing.svelte";
  import { hearUndo, sentOf, undoSent, wentOnThere } from "$lib/sending.svelte";
  import { movedAwayOf } from "$lib/movedAway.svelte";
  import { arrivedTip } from "$lib/moveWords";
  import { setContext } from "svelte";
  import { AppView } from "$lib/conversation.svelte";
  import McpApp from "./McpApp.svelte";
  import { stoppedApps } from "$lib/pageWatch.svelte";
  import { appSession, appVisible } from "$lib/mcpApp";
  import TrustScope from "../TrustScope.svelte";
  import { capsOf, harnessAt, harnessDescriptor, harnessProfile } from "$lib/harness.svelte";
  import { dirFor } from "$lib/accounts.svelte";
  import { core } from "$lib/core";
  import { elsewhere } from "$lib/computers.svelte";
  import { hostOf } from "$lib/remote.svelte";
  import { askRestart, awayFoot, blockedFoot, composerOff, machineName } from "$lib/reconnect.svelte";
  import { openSignInTerminal, signInCommandOf } from "$lib/signInTerminal.svelte";
  import {
    aloneOn,
    bringUnsent,
    linkFor,
    onTheirWay,
    restore,
    restoreCommand,
    fixReview,
    resume,
    run,
    sendNow,
    sendNowBlocked,
    stopCommand,
    takeBack,
    takeBackCommand,
    takeBackUp,
    trust,
    signIn,
    signInToServer,
    cancelSignIn,
    startAgain,
    undoGoBack,
    unspoken,
    upHasMore,
    upHolds,
    keptHandle,
  } from "$lib/integrated.svelte";
  import { backOf, canGoBack, closeBack, markedOf, openBack, unrested } from "$lib/rewind.svelte";
  import { actionOf, describe } from "$lib/keys.svelte";
  import { stepsGist, workflows } from "$lib/workflows.svelte";
  import { answerThere, claimLocal, questions } from "$lib/desktopQuestions.svelte";
  import { agentMissing, close, firstStartProblem, profileGone, resumeWithout, resumeWithoutProfile, type Session } from "$lib/sessions.svelte";
  import { dismissedOutages } from "$lib/reviewers.svelte";
  import { openReviewer, openRemoteMachines, openSetup } from "$lib/settings.svelte";
  import { senderOf } from "$lib/senders.svelte";
  import { spoken } from "$lib/instructions";
  import { agentByTitle } from "$lib/agents.svelte";
  import { agentSettings } from "$lib/settingChoices";
  import { notRead } from "$lib/thread";
  import { goTo, projectLabel, sessionRoot } from "$lib/workspace.svelte";
  import { focusPane } from "$lib/layout.svelte";
  import {
    canForkAt,
    dismissForkFailure,
    fork,
    forkAgain,
    forkFailureOf,
    forkFailureText,
    forkLinesOf,
    isForking,
  } from "$lib/forks.svelte";
  import { mentionOpener, openNamed } from "$lib/show.svelte";
  import { fileLinks, type FileLinks } from "$lib/fileLinks";
  import { cameAndWent, fileNamed, namesRead, paneReads, readNames } from "$lib/fileNames.svelte";
  import { turnChange } from "$lib/turnChange";
  import { files, setScope, showBrowser, showDiff, showPicture, showRangeChanges } from "$lib/files.svelte";
  import { reviewedChanges, type ReviewedChanges } from "$lib/review";
  import { unsent } from "$lib/mention";
  import { mentionsOf } from "$lib/mentioned.svelte";
  import { answerable, dockedFor } from "$lib/docked.svelte";
  import { markCall, shownCall, takeCall } from "$lib/callShown.svelte";
  import { openSubagentThread, provideThreadOpener } from "$lib/subagentThread.svelte";
  import { foldKey, locate } from "$lib/thread";
  import { waitsForTurn, type Message } from "$lib/conversation.svelte";
  import Composer from "./Composer.svelte";
  import Dock from "./Dock.svelte";
  import FindBar from "./FindBar.svelte";
  import LimitNotice from "./LimitNotice.svelte";
  import { takeSpot } from "$lib/spot";
  import { Steps, currentSteps, shownSteps } from "$lib/steps.svelte";
  import StepList from "./StepList.svelte";
  import StepLine from "./StepLine.svelte";
  import RunStrip from "./RunStrip.svelte";
  import GoalLine from "./GoalLine.svelte";
  import {
    anchorGoal,
    goalCheckLines,
    goalChecksOf,
    goalKey,
    goalForms,
    goalLinesOf,
    goalOf,
    openGoalForm,
    type GoalAnchor,
  } from "$lib/goals.svelte";
  import { loadProjectTeams, teamByName, teams, teamsFor } from "$lib/teams.svelte";
  import Icon from "./Icon.svelte";
  import Thread from "./Thread.svelte";
  import Plain from "./Plain.svelte";
  import { flushSync, tick, untrack, type Snippet } from "svelte";
  import { agentHeld, agentVisible, enterReview, layout, overlayHoldsKeyboard } from "$lib/layout.svelte";
  import { switches } from "$lib/switches.svelte";
  import { chats, isChat, isChatsFolder, lookAgain } from "$lib/chats.svelte";
  import { shareCaller } from "$lib/stepCaller";

  /**
   * What the agent pane draws for an integrated session in place of a
   * terminal: the thread, and under it what the user does next. Before the
   * session can run it may need the user: a folder to trust, or a sign-in
   * the user does in a terminal. A session that ended or could not start
   * says why and offers to start again.
   */
  interface Props {
    floating?: boolean;
    chatCards?: Snippet<[number]>;
    session: Session;
    /** The session on screen in the pane. */
    active: boolean;
    /** Something stands over it, such as a subagent's conversation: it
        stays as it is and out of the keyboard's and the screen reader's
        reach. */
    covered?: boolean;
  }

  let { session, active, covered = false, chatCards, floating = false }: Props = $props();

  // The steps of its calls on a conductor's tool say where each was
  // carried out, which the session's token tells.
  shareCaller(() => session.token);

  let link = $derived(linkFor(session.key));
  setContext(appSession, () => link.handle);
  setContext(appVisible, () => active && !covered);
  let conversation = $derived(link.conversation);
  let profile = $derived(harnessProfile(session.agent));
  let caps = $derived(capsOf(session.agent));
  let agent = $derived(profile.product);
  let folder = $derived(session.startIn ?? session.project);

  /** The conversation's goal, and its lines in the thread. */
  let goal = $derived(goalOf(session.project, session.id));
  let goalLines = $derived([
    ...goalLinesOf(session.project, session.id),
    ...goalCheckLines(goalChecksOf(session.project, session.id), conversation.entries),
  ]);
  /** Its sessions take a goal: the harness runs one, and the conversation
      has begun, which names it. */
  let goals = $derived(caps.goals !== null && session.id !== null);

  // Where the conversation stands, for a goal line written while it is on
  // the page.
  $effect(() => {
    if (session.id === null) return;
    const key = goalKey(hostOf(session.project), session.id);
    const live = conversation;
    return anchorGoal(key, (): GoalAnchor => {
      return {
        after: live.entries.at(-1)?.key ?? null,
        agent: live.entries.findLast((entry) => entry.kind === "agent")?.key ?? null,
        running: live.current !== null,
        harness: session.agent,
      };
    });
  });

  /** The goal form, opened from the composer's plus or `/goal`: filled
      with the goal there is where nothing is written, and keeping its
      budget either way. */
  function goalForm(draft: string) {
    if (goal === null) openGoalForm(session.key, draft);
    else openGoalForm(session.key, draft === "" ? goal.objective : draft, goal.budget);
  }

  let goalLine = $state<GoalLine | null>(null);

  /** `/goal clear`: clears the goal there is, through its line, which says
      why when the core refuses. */
  function goalCleared() {
    goalLine?.clearAsked();
  }

  /** Opens the changes a review looked at in the viewer's diff, at the
      first file changed: the working tree's, or a range of commits listed
      in their place. */
  async function showChanges(changes: ReviewedChanges) {
    if (changes.type !== "uncommitted") return showRangeChanges(changes);
    await setScope("changed");
    const first = files.changed[0];
    if (first !== undefined) await showDiff(first.path, null);
    else enterReview();
  }

  /** What a review's card offers: Fix these, and Show changes for a review
      of changes the diff shows, which all but one by the user's own words
      are. */
  const reviews = {
    fix: (target: string) => fixReview(session.key, target),
    changes: (asked: Parameters<typeof reviewedChanges>[0], target: string) => {
      const changes = reviewedChanges(asked, target);
      return changes === null ? null : () => void showChanges(changes);
    },
  };

  /** The keyboard back to the composer, once a control above it closes. */
  function toComposer() {
    view?.querySelector<HTMLTextAreaElement>("[data-testid='composer-input']")?.focus();
  }

  /** The folder the session's files are listed from, which the names in
      its answers are looked up in, and where in it the agent runs. */
  let filesRoot = $derived(sessionRoot(session));
  let runsIn = $derived(session.cwd ?? session.startIn ?? session.project);

  /** What the names were last read for: the folder, and the files that had
      come and gone in it. */
  let readFor: { root: string; moved: string | null } | null = null;
  // The names are the pane's own listing while it has one. Otherwise they
  // are read as the conversation comes to the front, as a turn ends, and as
  // files come and go, though not while the agent works: what it makes is
  // known from the pane's list of changes.
  $effect(() => {
    const root = filesRoot;
    if (!active || floating || root === null || conversation.entries.length === 0) {
      readFor = null;
      return;
    }
    const moved = cameAndWent(root);
    if (paneReads(root) || (conversation.current !== null && namesRead(root))) {
      readFor = null;
      return;
    }
    const was = readFor;
    readFor = { root, moved };
    // The pane's first word of what had come and gone is no change of it.
    if (was?.root === root && (was.moved === moved || was.moved === null)) return;
    untrack(() => void readNames(root));
  });

  /** What the turn of the run `row` did to a file, while the file still
      holds it. */
  async function changeIn(row: string, path: string) {
    const run = conversation.entries.find((entry) => entry.key === row);
    if (run?.kind !== "agent" || filesRoot === null) return null;
    const parts = conversation.entries.flatMap((entry) => (entry.kind === "agent" && entry.turn === run.turn ? entry.parts : []));
    return turnChange(filesRoot, path, parts, (named) => fileNamed(named, filesRoot!, runsIn)?.path === path);
  }

  setContext<FileLinks>(fileLinks, {
    find: (text) => (floating || filesRoot === null ? null : fileNamed(text, filesRoot, runsIn)),
    open: (file, row, from) => {
      clickOpened = true;
      void openNamed(session.key, file, () => changeIn(row, file.path), {
        hold: () => thread?.hold(from) === true,
        focus: () => {
          // The conversation is drawn again where the viewer had its place.
          if (from.getClientRects().length === 0) flushSync();
          layout.focus = "agent";
          from.focus({ preventScroll: true });
        },
      });
    },
  });

  /** The last click opened a file from its name. */
  let clickOpened = false;

  /** A second press of that click, as of a double click, does nothing of
      its own, whatever stands under it by then: the name moved, or in a
      narrow window the file tree. The keyboard stays in the viewer. */
  function onPressAgain(e: MouseEvent) {
    if (e.detail < 2) clickOpened = false;
    if (!clickOpened) return;
    e.preventDefault();
    e.stopPropagation();
    if (layout.mode === "reviewing") focusPane("changes");
  }

  function onClickAgain(e: MouseEvent) {
    if (!clickOpened || e.detail < 2) return;
    e.preventDefault();
    e.stopPropagation();
  }

  /** The turn that ended while this window watched, until the next. */
  let ended = $state<number | null>(null);
  $effect(() => {
    const running = conversation.current;
    if (running === null) return;
    return () => (ended = running);
  });

  const page = new LocalPage();
  setContext(linkOpened, (href: string) => {
    if (remote === null) page.opened(href);
  });
  $effect(() => {
    if (!active || conversation.current !== null) untrack(() => page.forget());
  });

  /** The one-time hint whose moment has come here. */
  let moment = $derived.by(() => {
    if (!active || covered || floating || over || conversation.current !== null || docked.length > 0) return null;
    if (link.draft !== "" || link.images.length > 0 || link.files.length > 0) return null;
    return (
      browserMoment(page.back, (url) => void openInBrowser(url).then(showBrowser)) ??
      teamMoment(session, ended, (team) => {
        link.draft = "Have this change reviewed, and fix what the review finds.";
        link.teamWaiting = team;
        void tick().then(toComposer);
      })
    );
  });

  $effect(() => {
    if (teamKnown(session, ended)) untrack(() => hintSettled("team"));
  });

  let dock = $state<Dock | null>(null);
  let thread = $state<Thread | null>(null);
  /** Whether the conversation has been in front. Its thread is drawn from
      then on, so the sessions a start brings up behind the one in front
      draw nothing until they are looked at. */
  let seen = $state(false);
  $effect(() => {
    if (active) seen = true;
  });

  // The steps that started a subagent with a conversation of its own lead
  // to it.
  provideThreadOpener(
    capsOf(untrack(() => session.agent)).subagentThreads
      ? (call, opened) => openSubagentThread({ key: session.key, call, thread: opened })
      : null,
  );
  /** The find bar stands over the thread. */
  let finding = $state(false);
  /** What waits in the dock: the session's own requests and those of the
      sessions it started. */
  let docked = $derived(dockedFor(session.key));
  /** The agent's own name, as the one who speaks and asks. */
  let name = $derived(profile.name);

  /** A message that was not delivered goes back to be sent again. One the
      agent dropped stays in the thread, where it happened; one that never
      reached it leaves the thread for the composer. */
  function putBack(message: Message) {
    restore(session.key, message);
  }

  /** The chords that send now and take back, from the composer as well
      as the thread, each named only while no action of the keymap holds
      it. */
  const SEND_NOW_CHORD = { key: "Enter", shift: false, alt: false };
  const TAKE_BACK_CHORD = { key: "Enter", shift: true, alt: false };
  let sendChord = $derived(actionOf(SEND_NOW_CHORD) === null ? describe(SEND_NOW_CHORD) : null);
  let takeChord = $derived(actionOf(TAKE_BACK_CHORD) === null ? describe(TAKE_BACK_CHORD) : null);

  /** The messages that wait for a turn, in the order sent. */
  let queued = $derived(conversation.waiting.filter(waitsForTurn));
  let blocked = $derived(sendNowBlocked(session.key));
  let going = $derived(onTheirWay(session.key));

  /** What the messages that wait can do, and what the line under them
      says they wait for. */
  let waiting = $derived.by(() => {
    const many = queued.length > 1;
    const chord = sendChord === null ? "" : ` (${sendChord})`;
    const title =
      caps.sendNow === "interrupts"
        ? `Sends ${many ? `the ${queued.length} waiting messages now, in order` : "this now"}: ${name} takes ${many ? "them" : "it"} into the running turn, or stops the turn for ${many ? "them" : "it"}${chord}`
        : `Adds ${many ? `the ${queued.length} waiting messages` : "this"} to the running turn${many ? ", in order," : ""} without stopping it${chord}`;
    const line = going
      ? "Sending now"
      : conversation.open.length > 0
        ? "Waits for the turn. Answer the request below to send it now"
        : conversation.compacting
          ? "Waits for the compaction to finish"
          : "Waiting for the agent to finish what it is doing";
    return {
      sendNow: () => void sendNow(session.key),
      takeBack: (message: Message) => void takeBack(session.key, message.id),
      line,
      canSend: blocked === null,
      canTake: !going,
      title,
      takeTitle: "Takes it back into the composer",
      takeChord: takeChord ?? "",
    };
  });

  /** Whether what is written can go now with the messages that wait: a
      turn runs, and nothing holds the waiting messages back. */
  let draftGoesNow = $derived(
    (link.draft.trim() !== "" || link.images.length > 0) &&
      conversation.current !== null &&
      conversation.open.length === 0 &&
      !conversation.compacting &&
      !going,
  );

  /** A message of the user's own sent from this computer, rather than
      another session's or one sent from another computer, whose words
      belong to that computer's composer. */
  const own = (message: Message) => senderOf(message) === null && elsewhere(message.by) === null;

  /** Whether Up in the composer takes a waiting message back: the
      composer holds nothing, and nothing in the dock takes Up first. */
  let upActs = $derived(
    link.draft === "" && link.images.length === 0 && link.files.length === 0 && docked.length === 0,
  );

  /** What the composer says of the messages that wait: the keys that send
      them now and take the newest back, after Up took one back what Up and
      Enter do next, or why the last try failed. */
  let nowHint = $derived.by(() => {
    if (link.nowError !== null) return link.nowError;
    if (upHolds(session.key))
      return upHasMore(session.key, own)
        ? "↑ again takes back the one before. ↵ sends this to wait again."
        : "↵ sends this to wait again.";
    const owned = queued.filter(own).length;
    const send =
      sendChord === null
        ? null
        : draftGoesNow
          ? `${sendChord} sends this${queued.length > 0 ? " and what waits" : ""} now`
          : blocked === null
            ? `${sendChord} sends ${queued.length > 1 ? "them" : "it"} now`
            : null;
    const take =
      owned === 0 || !waiting.canTake
        ? null
        : upActs
          ? `↑ takes ${owned > 1 ? "the newest" : "it"} back`
          : takeChord !== null
            ? `${takeChord} takes ${owned > 1 ? "the newest" : "it"} back`
            : null;
    const said = [send, take].filter((part) => part !== null).join(", ");
    return said === "" ? null : `${said.charAt(0).toUpperCase()}${said.slice(1)}.`;
  });

  /** Sends the waiting messages now; false when they cannot go now. With
      something written while a turn runs, that is sent, and goes now with
      them once the agent has it waiting. */
  function sendWaiting(written: boolean): boolean {
    if (written) {
      if (!draftGoesNow) return false;
      link.nowOnQueue = true;
      return true;
    }
    if (blocked !== null) return false;
    void sendNow(session.key);
    return true;
  }

  /** The newest of the user's own waiting messages, back into the
      composer; false when there is none. */
  function takeNewest(): boolean {
    const newest = queued.findLast(own);
    if (newest === undefined || !waiting.canTake) return false;
    void takeBack(session.key, newest.id);
    return true;
  }

  // The list over the composer is made as the view is, so what reads it
  // from a derived value follows it. A view is its session's for life.
  untrack(() => backOf(session.key));
  /** Whether the session can go back to an earlier message now. */
  let backable = $derived(canGoBack(session.key));
  /** The message the list over the composer marks, which the thread draws
      as the place it would go back to. */
  let marked = $derived(markedOf(session.key));

  /** Where this conversation was forked, or this fork begins. */
  let forkLines = $derived(
    forkLinesOf(session.key, (key) => {
      if (goTo(key)) focusPane("agent");
    }),
  );
  /** The fork asked from here failed, and says why above the composer. */
  let forkFailure = $derived(forkFailureOf(session.key));

  /** "Fork from here" on a message: a new session from before it. */
  function forkHere(message: Message) {
    if (fork(session.key, message.id) !== null) focusPane("agent");
  }

  /** "Go back to here" on a message: the choices for it, over the
      composer, with the keyboard there. */
  function goBackHere(message: Message) {
    void openBack(session.key, message.id, true);
    const field = view?.querySelector<HTMLTextAreaElement>("[data-testid='composer-input']");
    field?.focus();
  }

  // Where the reader was in a copy of this conversation is where it opens,
  // once what was said before is laid.
  $effect(() => {
    if (!active || thread === null || conversation.earlier === "loading") return;
    const shown = thread;
    const { token } = session;
    untrack(() => {
      const spot = takeSpot(token);
      if (spot !== null) void tick().then(() => shown.goToSpot(spot));
    });
  });

  // The thread brings the marked message into view as the mark moves.
  $effect(() => {
    if (marked === null || thread === null) return;
    const key = conversation.entries.find((entry) => entry.kind === "user" && entry.message === marked)?.key;
    if (key !== undefined) untrack(() => void thread?.reveal(key, "center"));
  });

  // A turn the agent starts by itself, as background work that finishes
  // can make it, closes the list, saying why.
  $effect(() => {
    const back = backOf(session.key);
    if (back.phase === null || link.goingBack !== null || unrested(session.key) === null) return;
    untrack(() => {
      closeBack(session.key);
      link.backSaid = `${name} began working by itself, so the list closed.`;
    });
  });

  /** The keyboard on the dock, when something waits there. */
  function toDock(): boolean {
    if (docked.length === 0 || dock === null) return false;
    dock.focus();
    return true;
  }

  /** Once an answer is on its way the keyboard goes to what still waits at
      the dock, or back to the composer. */
  function answered() {
    queueMicrotask(() => {
      const field = document.querySelector<HTMLTextAreaElement>(
        `[data-session="${session.key}"] [data-testid="composer-input"]`,
      );
      if (docked.length > 0) dock?.stay();
      else field?.focus();
    });
  }

  let view = $state<HTMLDivElement | null>(null);
  /** The pane's width, once measured: a tight pane keeps less in the
      composer's slash menu, and a menu that opens over the conversation is
      no wider than it. What lays out the thread does not wait for it: the
      styles below take the pane's width in the same layout as the width
      itself. The view is not a size container: WebKit puts a scroller
      inside one back where it was after a style change, and the thread
      would not stay at its foot. */
  let width = $state(0);

  // A call this session is to be opened at, once it is on screen: the call
  // comes into view with the folds around it and the call itself open, and
  // is marked for a moment.
  $effect(() => {
    shownCall.asked;
    if (!active || thread === null || shownCall.key !== session.key) return;
    untrack(() => void openAt(takeCall(session.key)));
  });

  async function openAt(id: string | null) {
    const call = id === null ? null : conversation.call(id);
    const where = id === null ? null : locate(conversation, id, offLine !== null);
    if (call === null || where === null || where.entry === null || thread === null) return;
    for (const fold of [...where.folds, foldKey("step", call)]) conversation.opened.add(fold);
    await tick();
    // The call's own row in the middle of the view, the thread no longer
    // following its foot, so what the run goes on to say leaves it there.
    await thread.reveal(where.entry, "center", `[data-call="${CSS.escape(call.call)}"] > [data-testid='step-head']`);
    markCall(call.call);
  }

  // With no composer to type in, the keyboard goes where the next step is:
  // Resume once the session is over, the card that asks before it can run.
  // A card is read before its buttons are reached, so it takes the keyboard
  // itself rather than its first choice.
  $effect(() => {
    layout.focusRequest;
    const where = link.untrusted
      ? "[data-testid='trust-gate'] .card"
      : conversation.notLoggedIn
        ? "[data-testid='login-gate'] .card"
        : over
          ? "[data-testid='resume-session'], [data-testid='resume-without-workflow'], [data-testid='resume-without-profile']"
          : null;
    if (floating || where === null || !active || layout.focus !== "agent") return;
    untrack(() => {
      void tick().then(() => {
        if (view === null || overlayHoldsKeyboard()) return;
        const owner = document.activeElement;
        if (owner !== null && owner !== document.body && view.contains(owner) && owner.matches("button, input, textarea"))
          return;
        view.querySelector<HTMLElement>(where)?.focus();
      });
    });
  });

  function answerFolder(allow: boolean, remote: ReturnType<typeof questions>[number] | undefined) {
    if (remote) return void answerThere(session, remote, allow ? "allow" : "deny");
    if (session.questionRow?.needsTrust) return;
    const here = () => allow ? void trust(session.key) : close(session.key);
    if (link.trustPlace) claimLocal(link.trustPlace, allow, here);
    else here();
  }
  /** Chord gives a chat its folder's trust while the folder holds only
      what Chord wrote, so a chat that asks names what else it holds. */
  let chatsFolder = $derived(isChatsFolder(folder));
  $effect(() => {
    if (link.untrusted && chatsFolder) void lookAgain();
  });

  let over = $derived(
    session.status === "exited" || session.status === "crashed" || session.status === "failed",
  );

  /** It is on its way here from its machine, or back to it: its run there
      has ended, and it takes no message until it has arrived. */
  let onWay = $derived(onItsWay(session.token));

  /** It moved here in this window, or can still be moved back. */
  let arrived = $derived.by(() => {
    const arrival = hostOf(session.project) === null ? continuing.arrived[session.token] : null;
    return arrival && session.arrivedWhole ? { ...arrival, switchFromNotes: false } : arrival ?? null;
  });
  /** It went there from here, and is open live. */
  let sent = $derived(hostOf(session.project) === null ? null : sentOf(session.token));
  // What was being written here while it waited to go is written on there.
  $effect(() => {
    if (sent !== null) untrack(() => bringUnsent(session));
  });
  $effect(() => {
    if (sent !== null && sent.undo === null) untrack(() => void hearUndo(session.token));
  });
  // A turn there, whoever asked for it, ends the way back.
  $effect(() => {
    if (sent !== null && sent.undo !== false && session.working) untrack(() => wentOnThere(session.token));
  });

  /** The machine a session waits for, kept there while it was out of reach. */
  let waitingOn = $derived(keptHandle(session.key) === null ? null : hostOf(session.project));

  let intro = $derived(
    session.status === "starting" && waitingOn !== null
      ? `Reconnecting to ${machineName(waitingOn)}. The session keeps running there, and shows here once it is back.`
      : session.status === "starting"
      ? `Starting ${agent}…`
      : session.resumedFrom === null
        ? isChat(session)
          ? `A chat with ${agent}, outside any project${session.workflow === null ? "." : `, following ${session.workflow.name}. It directs; ${stepsGist(session.workflow)}.`}`
        : session.workflow === null
          ? `A new ${agent} session in ${projectLabel(session.project)}, with your own login and settings.`
          : `A new ${agent} session in ${projectLabel(session.project)}, following ${session.workflow.name}. It directs; ${stepsGist(session.workflow)}.`
        : conversation.earlier === "read"
          ? "No earlier messages were found for this session."
          : `This session was resumed. Its earlier messages ${notRead(conversation.earlierWhy)}`,
  );

  /** What somebody new to Chord can ask for here, under the first line of
      a new conversation. An added harness has none of Chord's tools, so it
      could do none of it. */
  let introMore = $derived(
    session.status === "starting" ||
      session.resumedFrom !== null ||
      (harnessAt(session.project, session.agent) ?? harnessDescriptor(session.agent))?.added ||
      !amongFirstConversations()
      ? null
      : isChat(session)
        ? "Ask it anything, or to start a session in one of your projects."
        : "Ask it to show you a file, open the app it builds beside you, or start another session.",
  );

  /** Nothing has been said in it yet, so its workflow can still be
      chosen, where there is a workflow to choose or one to leave. */
  let choosable = $derived(unspoken(session) && (workflows.list.length > 0 || session.workflow !== null));
  /** The team a new session will lead from its first message, once read. */
  let picked = $derived(
    switches.agents && session.team !== null && unspoken(session)
      ? (teamByName(session.team, teamsFor(session.project)) ?? null)
      : null,
  );
  /* Read again whenever the project's teams are let go, as a settings
     change does. */
  $effect(() => {
    if (switches.agents && session.team !== null && teams.byProject[session.project] === undefined)
      void loadProjectTeams(session.project);
  });

  /** It ended on its machine while the window was away from it. */
  let away = $derived(awayFoot(session.key, session.project));
  /** Its machine is out of reach, and why it takes no message. */
  let offLine = $derived(onWay ? `Message ${name}` : composerOff(session.project));
  /** Its machine runs a Chord this app cannot use: why, in place of the
      composer. */
  let cannotUse = $derived(over ? null : blockedFoot(session.project));
  let strip = $state<RunStrip | null>(null);
  const steps = new Steps(
    () => over || cannotUse ? null : currentSteps(conversation),
    () => docked.some(answerable),
    (plan) => !!plan.listKey && conversation.opened.has(plan.listKey),
    toComposer,
  );
  setContext(shownSteps, steps);
  let onGoal = $derived(goals && goal !== null && !goalForms.has(session.key) && strip?.showingRun());

  /** The other computer that stopped it, where one did. */
  let stoppedFrom = $derived(elsewhere(conversation.ended?.by));

  /** Why the session is over, in a sentence. */
  let blockedStart = $derived(firstStartProblem(session));
  let why = $derived.by(() => {
    if (blockedStart) return blockedStart;
    if (away !== null) return away;
    // The workflow it followed is lost: the error says so, and what to do.
    if (session.workflowLost !== null && session.error !== null) return session.error;
    if (session.status === "failed") return `${agent} could not start: ${session.error ?? "no reason was given"}.`;
    if (stoppedFrom !== null) return `Stopped from ${stoppedFrom}.`;
    const said = conversation.errors.filter((error) => error.kind !== "notLoggedIn").at(-1);
    if (session.status === "exited") return "The session ended.";
    if (said !== undefined) return `The session stopped: ${said.message}.`;
    return session.exitCode === null
      ? "The session stopped."
      : `The session stopped with code ${session.exitCode}.`;
  });

  /** How the user signs in, for an account of their own. */
  let signInCommand = $derived(signInCommandOf(session));

  /** The account a sign-in is for, where it is one of the user's own with
      a directory for the agent: the agents' own needs no name. */
  let account = $derived(dirFor(session.account, session.agent) === undefined ? null : session.account);

  /** The machine a session on another one runs on, by its name. */
  let remote = $derived.by(() => {
    const host = hostOf(session.project);
    return host === null ? null : machineName(host);
  });

  /** The sign-in command was copied a moment ago. */
  let copied = $state(false);
  let copiedTimer: ReturnType<typeof setTimeout> | undefined;

  function copyCommand() {
    void core()
      .copyText(signInCommand)
      .then(() => {
        copied = true;
        clearTimeout(copiedTimer);
        copiedTimer = setTimeout(() => (copied = false), 1500);
      })
      .catch(() => {});
  }

  /** Puts the keyboard on the card's button once it is drawn, as the one
      it was on goes. */
  function keyboardTo(testid: string) {
    void tick().then(() => view?.querySelector<HTMLElement>(`[data-testid='${testid}']`)?.focus());
  }

  function begin() {
    const signing = signIn(session.key);
    keyboardTo("login-cancel");
    void signing.then(() => {
      // The keyboard goes where the outcome's next step is, if it was on
      // the card: Sign in again after a failure, the composer once the
      // session starts.
      const owner = document.activeElement;
      if (owner !== null && owner !== document.body && !view?.contains(owner)) return;
      if (link.signIn.phase === "failed") keyboardTo("login-sign-in");
      else if (!conversation.notLoggedIn) keyboardTo("composer-input");
    });
  }

  function cancel() {
    cancelSignIn(session.key);
    keyboardTo("login-sign-in");
  }
</script>

<svelte:window
  onblur={() => page.left()}
  onfocus={() => page.returned()}
  onmousedowncapture={onPressAgain}
  onclickcapture={onClickAgain}
/>

{#snippet command()}
  <div class="cmd">
    <code data-testid="login-command">{signInCommand}</code>
    <span class="copied" role="status">{copied ? "Copied" : ""}</span>
    <button class="copy" tabindex="0" title="Copy" aria-label="Copy the command" onclick={copyCommand} data-testid="login-copy"
      ><Icon name="copy" size={14} /></button
    >
  </div>
{/snippet}

<div
  class={["conv", { active, tight: width > 0 && width <= 420 }]}
  inert={covered}
  bind:this={view}
  bind:clientWidth={width}
  style:right={active && agentHeld() !== 0 ? `${-agentHeld()}px` : null}
  data-testid="conversation"
  data-session={session.key}
>
  {#if link.untrusted && !blockedStart}
    {const showing = $derived(questions(session).find(q => q.kind === "folder"))}
    {#key showing?.mark ?? link.trustPlace}
    <div class="gate" data-testid="trust-gate">
      <div class="card" tabindex="-1" role="group" aria-labelledby="gate-{session.key}">
        <span class="badge"><Icon name="lock" size={16} /></span>
        <h2 id="gate-{session.key}">{link.trustPlace?.repository ? "Trust this repository?" : "Trust this folder?"}</h2>
        {#if chatsFolder && chats.foreign.length > 0}
          <p data-testid="trust-foreign">
            Chord's chats folder, <code>{folder}</code>, holds files Chord did not write, which every chat
            reads and which can run hooks and MCP servers on {#if remote}<Plain text={remote} />{:else}this machine{/if}: {chats.foreign.join(", ")}.
          </p>
          <p data-testid="trust-once">
            Trust and start lets this chat start with them once. Nothing is recorded, so each chat asks
            again while they are there. Remove them to start chats without asking.
          </p>
        {:else}
          <p>
            {agent} has not been told that the files in <code><Plain text={link.trustPlace?.folder ?? folder} /></code> can be trusted. A trusted
            folder's settings can run hooks and MCP servers on {#if remote}<Plain text={remote} />{:else}this machine{/if}, so trust it only if you know
            where its files came from.
          </p>
          {#if link.trustPlace}<p><TrustScope place={link.trustPlace} agent={session.agent} /></p>{/if}
        {/if}
        <div class="buttons">
          <button class="primary" tabindex="0" disabled={link.busy} onclick={() => answerFolder(true, showing)} data-testid="trust-folder"
            >Trust and start</button
          >
          <button tabindex="0" onclick={() => answerFolder(false, showing)} data-testid="trust-not-now">Not now</button>
        </div>
      </div>
    </div>
    {/key}
  {:else if conversation.notLoggedIn}
    <div class="gate" data-testid="login-gate" data-state={remote !== null ? "remote" : !profile.login ? "terminal" : link.signIn.phase}>
      <div class="card" tabindex="-1" role="group" aria-labelledby="gate-{session.key}">
        {#if remote !== null}
          <span class="badge"><Icon name="lock" size={16} /></span>
          <h2 id="gate-{session.key}">{agent} is not signed in on {remote}{#if account !== null}<span class="acct" data-testid="login-account">{account}</span>{/if}</h2>
          <p>
            Open a terminal there to run its sign-in on {remote}, and follow what it prints. The session starts again
            once you close the terminal.
          </p>
          <div class="buttons">
            <button class="primary" tabindex="0" onclick={() => openSignInTerminal(session.key)} data-testid="login-terminal"
              >Open a terminal there</button
            >
            <button tabindex="0" disabled={link.busy} onclick={() => startAgain(session.key)} data-testid="login-retry"
              >Try again</button
            >
          </div>
          <p class="itself">Or run it in a terminal of your own on {remote}:</p>
          {@render command()}
        {:else if !profile.login}
          <span class="badge"><Icon name="lock" size={16} /></span>
          <h2 id="gate-{session.key}">{agent} is not signed in</h2>
          <p>
            It signs in from its own prompt. Open it in a terminal, sign in there, then try again. One sign-in covers
            every account.
          </p>
          <div class="buttons">
            <button class="primary" tabindex="0" onclick={() => openSignInTerminal(session.key)} data-testid="login-terminal"
              >Open in a terminal</button
            >
            <button tabindex="0" disabled={link.busy} onclick={() => startAgain(session.key)} data-testid="login-retry"
              >Try again</button
            >
          </div>
        {:else if link.signIn.phase === "waiting"}
          <span class="badge"><span class="spin"></span></span>
          <h2 id="gate-{session.key}">Waiting for the browser{#if account !== null}<span class="acct" data-testid="login-account">{account}</span>{/if}</h2>
          <p>Finish signing in to {agent} in the browser window that opened.</p>
          <div class="buttons">
            <button tabindex="0" onclick={() => cancel()} data-testid="login-cancel">Cancel</button>
          </div>
          <span class="runs">Running <code>{profile.signIn}</code></span>
        {:else if link.signIn.phase === "failed"}
          <span class="badge bad"><Icon name="lock" size={16} /></span>
          <h2 id="gate-{session.key}">Sign-in did not finish{#if account !== null}<span class="acct" data-testid="login-account">{account}</span>{/if}</h2>
          <p class="reason" data-testid="login-reason">{link.signIn.reason}</p>
          <p>Sign in again, or run this in a terminal:</p>
          {@render command()}
          <div class="buttons">
            <button class="primary" tabindex="0" disabled={link.busy} onclick={() => begin()} data-testid="login-sign-in"
              >Sign in</button
            >
            <button tabindex="0" disabled={link.busy} onclick={() => startAgain(session.key)} data-testid="login-retry"
              >Try again</button
            >
          </div>
        {:else}
          <span class="badge"><Icon name="lock" size={16} /></span>
          <h2 id="gate-{session.key}">{agent} is not signed in{#if account !== null}<span class="acct" data-testid="login-account">{account}</span>{/if}</h2>
          <p>
            Sign in opens your browser to sign {account !== null ? "this account" : agent} in. The session starts once you
            have.
          </p>
          <div class="buttons">
            <button class="primary" tabindex="0" disabled={link.busy} onclick={() => begin()} data-testid="login-sign-in"
              >Sign in</button
            >
            <button tabindex="0" disabled={link.busy} onclick={() => startAgain(session.key)} data-testid="login-retry"
              >Try again</button
            >
          </div>
        {/if}
      </div>
    </div>
  {:else}
    <FindBar bind:open={finding} {conversation} {thread} root={folder} stalled={offLine !== null} {active} host={view} />
    {#snippet recoveredApps()}
      {#each stoppedApps(link.handle) as app (app.token)}
        {const recovered = $derived(new AppView(app.server, app.name ?? "App", app.token))}
        <McpApp app={recovered} row={app.token} result="" stopped />
      {/each}
    {/snippet}
    {#if active || seen}
      <Thread
        reviewerNotice={{
          machine: remote ?? "this machine",
          dismissed: id => dismissedOutages.has(id),
          settings: () => openReviewer(session.project),
          dismiss: id => {
            dismissedOutages.add(id);
            toComposer();
          },
        }}
        {recoveredApps}
        {chatCards}
        bind:this={thread}
        room={finding ? 28 : 0}
        inView={active && (floating || agentVisible())}
        {conversation}
        stalled={offLine !== null}
        root={folder}
        {intro}
        {introMore}
        agent={name}
        models={caps.turnModels}
        onPutBack={putBack}
        {waiting}
        sender={(message) => senderOf(message)}
        opener={(path) => mentionOpener(session.key, path)}
        onImage={showPicture}
        {marked}
        {goalLines}
        {reviews}
        onGoBack={backable ? goBackHere : null}
        {forkLines}
        machine={remote}
        arrived={sent !== null
          ? { ...sent, at: sent.at ?? movedAwayOf(session.token)?.at ?? Date.now(), to: true, tip: arrivedTip(sent), onUndo: sent.undo && !onWay ? () => void undoSent(session.token) : null }
          : arrived === null
          ? null
          : { ...arrived, tip: arrivedTip(arrived), onUndo: arrived.undo && !onWay ? () => void undoMove(session.token) : null }}
        onForkHere={(message) => canForkAt(session.key, message)}
        onFork={forkHere}
        onUndo={() => void undoGoBack(session.key)}
        onSignIn={remote === null ? (server) => signInToServer(session.key, server) : null}
        commands={{
          stop: (command) => stopCommand(session.key, command.id),
          takeBack: (command) => void takeBackCommand(session.key, command.id),
          putBack: (command) => restoreCommand(session.key, command),
        }}
        onRun={(command) => void run(session.key, command, true)}
        agentSettings={(title) => {
          const named = agentByTitle(title, session.project);
          return named === undefined ? "" : agentSettings(conversation, named, session.agent);
        }}
      />
    {/if}
    <div class="foot" data-foot style:--conv-width={width > 0 ? `${width}px` : null}>
      {#if active && !covered && !floating}
        <HintLine {moment} atEnd={() => thread?.endShows() ?? false} {toComposer} />
        <HostingOffer />
      {/if}
      <MoveLine token={session.token} />
      {#if over && !onWay}
        <div class="ended" data-testid="session-ended">
          <span class="why"
            ><Plain text={why} />{#if away !== null || stoppedFrom !== null}<small class="why-more">Resume picks up the conversation where it ended.</small
              >{/if}</span
          >
          {#if blockedStart}
            <!-- Only the original start can enforce this row’s limits. -->
          {:else if session.workflowLost !== null}
            <!-- The workflow this session followed is gone with its copy:
                 going on without one is the user's to say. -->
            <button class="primary" tabindex="0" disabled={link.busy} onclick={() => resumeWithout(session.key)} data-testid="resume-without-workflow"
              >Resume without a workflow</button
            >
          {:else if profileGone(session)}
            <!-- Its Codex profile is no longer among the account's files:
                 going on without one is the user's to say. -->
            <button class="primary" tabindex="0" disabled={link.busy} onclick={() => resumeWithoutProfile(session.key)} data-testid="resume-without-profile"
              >Resume without the profile</button
            >
          {:else}
            {#if agentMissing(session)}
              <button tabindex="0" onclick={openSetup} data-testid="open-setup">Open Setup</button>
            {/if}
            <button class="primary" tabindex="0" disabled={link.busy} onclick={() => resume(session.key)} data-testid="resume-session"
              >{session.status === "failed" ? "Try again" : "Resume"}</button
            >
          {/if}
        </div>
      {:else if cannotUse !== null}
        <div class="ended" data-testid="session-blocked">
          <span class="why">{cannotUse.text}<small class="why-more">{cannotUse.more}</small></span>
          {#if cannotUse.action === "restart"}
            <button tabindex="0" onclick={() => askRestart(cannotUse!.host)} data-testid="blocked-restart">Restart…</button>
          {:else if cannotUse.action === "show"}
            <button tabindex="0" onclick={openRemoteMachines} data-testid="blocked-show">Show how</button>
          {/if}
        </div>
      {:else}
        <LimitNotice sessionKey={session.key} {conversation} />
        {#if forkFailure !== null}
          <div class="fork-failed" role="alert" data-testid="fork-failed">
            <p><b>Could not fork.</b> <Plain text={forkFailureText(session.key)} /></p>
            <span class="fork-acts">
              <button tabindex="0" onclick={() => forkAgain(session.key) !== null && focusPane("agent")} data-testid="fork-again"
                >Try again</button
              >
              <button class="quiet" tabindex="0" onclick={() => dismissForkFailure(session.key)} data-testid="fork-dismiss"
                >Dismiss</button
              >
            </span>
          </div>
        {/if}
        <div class={["lead", { leaving: steps.leaving }]} data-testid="lead-box">
          {#if switches.agents}<RunStrip bind:this={strip} sessionKey={session.key} {conversation} {active} {picked} />{/if}
          {#if onGoal && steps.open && steps.line}
            <StepList plan={steps.line.plan} still={steps.line.still} />
          {/if}
          {#if goals}
            <GoalLine
              bind:this={goalLine}
              sessionKey={session.key}
              project={session.project}
              id={session.id}
              harness={session.agent}
              handle={link.handle}
              {goal}
              {conversation}
              onBack={toComposer}
            >
              {#snippet count()}
                {#if onGoal}<StepLine {steps} compact />{/if}
              {/snippet}
            </GoalLine>
          {/if}
          {#if steps.line && !onGoal}
            <div data-part="steps">
              {#if steps.open}<StepList plan={steps.line.plan} still={steps.line.still} />{/if}
              <StepLine {steps} />
            </div>
          {/if}
        </div>
        <Dock bind:this={dock} sessionKey={session.key} agent={name} {active} onAnswered={answered} off={offLine !== null} />
        <Composer
          {floating}
          sessionKey={session.key}
          {conversation}
          agent={name}
          ready={offLine === null && session.status === "running" && (link.handle !== null || link.restarting)}
          {offLine}
          {onWay}
          forking={isForking(session.key)}
          {active}
          onDock={toDock}
          onSendNow={sendWaiting}
          onTakeBack={takeNewest}
          onUp={() => takeBackUp(session.key, own)}
          {backable}
          {nowHint}
          answers={docked.some(answerable)}
          defaultModel={session.model === null}
          slash={caps.commands}
          root={sessionRoot(session)}
          dir={session.cwd ?? folder}
          project={projectLabel(session.project)}
          harness={session.agent}
          alone={harnessProfile(aloneOn(session)).name}
          workflow={session.workflow}
          {choosable}
          fresh={unspoken(session)}
          goal={goals ? { has: goal !== null, open: goalForm, clear: goalCleared } : null}
        />
      {/if}
    </div>
  {/if}
</div>

<style>
  .conv {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    background: var(--clear-surface);
    font-family: var(--chrome);
    /* The conversation's type scale, from the look's own sizes: what is
       said, what goes beside it, what notes it, and the finest print,
       all at the size chosen for conversations. */
    --conv-size: calc(13.5px * var(--text-scale, 1));
    --conv-small: calc(var(--row-size) * var(--text-scale, 1));
    --conv-meta: calc(var(--meta-size) * var(--text-scale, 1));
    --conv-fine: calc((var(--meta-size) - 0.5px) * var(--text-scale, 1));
    /* How long a line of words grows before it wraps. */
    --conv-measure: 140ch;
  }

  /* The thread and the composer span the pane, with a gutter that grows a
     little with it: a fortieth of the pane's own width. Where these are
     used, the thread's padding, the foot's and the find bar's place, a
     percentage is of the pane's width, which they take in the same layout
     as the width itself. A pane 520px wide or narrower keeps less room at
     its sides: `--conv-wide` is no length there and longer than any room
     here past it, so `max(narrow, min(wide, var(--conv-wide)))` is the
     narrow pane's length in a narrow pane and the wide one's elsewhere. */
  .conv > :global(*) {
    --conv-gutter: clamp(24px, 2.5%, 48px);
    --conv-wide: calc((100% - 520px) * 1000);
  }

  :global(:root:not([data-look="modern"])) .conv {
    --conv-size: calc(12.5px * var(--text-scale, 1));
  }

  /* A conversation not in front is out of layout, so a window that holds
     many costs no more to lay out or restyle than one that holds the one
     on screen. Its thread keeps its place and goes back to it. */
  .conv:not(.active) {
    display: none;
  }

  .foot {
    flex: 0 1 auto;
    display: flex;
    flex-direction: column;
    min-height: 0;
    padding: 0 max(14px, min(var(--conv-gutter), var(--conv-wide))) 14px;
  }

  /* The thread is never shorter than its own room above and below, which
     would else be drawn over what stands under it. */
  .conv > :global(.frame) {
    min-height: 44px;
  }

  /* Only the card on the dock gives way where the conversation is short. */
  .foot > :global(*) {
    flex: none;
  }

  .foot > .lead {
    width: 100%;
  }

  /* A run, a goal and the agent's steps share at most two lines.
     The run's request takes precedence over the goal's colour. */
  .lead:has(> [data-part="steps"]),
  .lead:has(> :global([data-part="run"]) ~ :global([data-part="goal"])) {
    max-width: 740px;
    margin: 0 auto 6px;
    border-radius: calc(var(--radius) + 5px);
    background: var(--field-bg);
    box-shadow: inset 0 0 0 1px var(--divider, var(--rule));
  }

  .lead:has(> :global([data-part] ~ [data-part])):has(> :global([data-part="goal"][data-tone="warm"])) {
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--dormant) 55%, var(--divider, var(--rule)));
  }

  .lead:has(> :global([data-part] ~ [data-part])):has(> :global([data-part="goal"][data-tone="form"])) {
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--accent) 60%, var(--divider, var(--rule)));
  }

  .lead:has(> :global([data-part="run"][data-tone="ask"] ~ [data-part])) {
    box-shadow: inset 0 0 0 1px var(--accent);
  }

  .lead.leaving:has(> [data-part="steps"]:only-child) {
    opacity: 0;
    margin-bottom: 0;
    transition: opacity .2s, margin-bottom .18s .16s;
  }

  .lead :global([data-part] ~ [data-part="steps"]) {
    border-top: 1px solid var(--divider, var(--rule));
  }

  .lead :global([data-part]:has(~ [data-part="steps"])),
  .lead :global([data-part="run"]:has(~ [data-part="goal"])),
  .lead :global([data-part="run"] ~ [data-part="goal"]) {
    max-width: none;
    margin: 0;
    background: none;
    box-shadow: none;
  }

  .lead :global([data-part="run"] ~ [data-part="goal"]) {
    border-top: 1px solid var(--divider, var(--rule));
    border-top-left-radius: 0;
    border-top-right-radius: 0;
  }

  .ended {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 9px 10px 9px 14px;
    border-radius: calc(var(--radius) * 2);
    background: var(--surface-2);
    box-shadow: inset 0 0 0 1px var(--divider, var(--rule));
    font-size: var(--conv-small);
    color: var(--ink-2);
  }

  .why {
    flex: 1;
    min-width: 0;
  }

  /* A fork that failed, above the composer of the conversation it was
     asked from: what the harness said, and the ways on. */
  .fork-failed {
    display: flex;
    align-items: center;
    gap: 12px;
    margin: 0 0 8px;
    padding: 8px 10px 8px 12px;
    border-radius: var(--radius);
    background: color-mix(in srgb, var(--del) 7%, var(--surface));
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--del) 45%, var(--rule));
    font-size: var(--conv-small);
    color: var(--ink-2);
  }

  .fork-failed p {
    flex: 1;
    min-width: 0;
    margin: 0;
    overflow-wrap: anywhere;
  }

  .fork-failed b {
    font-weight: 600;
    color: var(--del);
  }

  .fork-acts {
    flex: none;
    display: flex;
    gap: 6px;
  }

  .fork-acts button {
    height: calc(24px * max(1, var(--text-scale, 1)));
    padding: 0 10px;
    font-weight: 400;
  }

  .fork-acts button.quiet {
    box-shadow: none;
    color: var(--ink-2);
  }

  .why-more {
    display: block;
    margin-top: 2px;
    color: var(--ink-3);
    font-size: calc(var(--label-size) * var(--text-scale, 1));
  }

  .gate {
    flex: 1;
    display: grid;
    place-items: center;
    padding: 24px;
    overflow: auto;
  }

  .card {
    max-width: 440px;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 10px;
    padding: 20px 22px;
    border-radius: calc(var(--radius) * 2);
    background: var(--clear-surface);
    box-shadow: inset 0 0 0 1px var(--divider, var(--rule));
  }

  .card:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }

  .badge {
    display: grid;
    place-items: center;
    width: 30px;
    height: 30px;
    border-radius: calc(var(--radius) * 4);
    background: var(--accent-soft);
    color: var(--accent);
  }

  h2 {
    margin: 0;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px 8px;
    font-size: calc(var(--conv-size) + 0.5px);
    font-weight: 600;
    color: var(--ink);
  }

  .card p {
    margin: 0;
    font-size: var(--conv-small);
    line-height: 1.55;
    color: var(--ink-2);
  }

  .card p[data-testid="trust-foreign"] {
    overflow-wrap: anywhere;
  }

  code {
    font-family: var(--mono);
    font-size: var(--conv-fine);
    padding: 1px 5px;
    border-radius: var(--radius-sm);
    background: var(--surface-2);
    color: var(--ink);
    overflow-wrap: anywhere;
  }

  .buttons {
    display: flex;
    gap: 8px;
    margin-top: 4px;
  }

  button {
    height: calc(28px * max(1, var(--text-scale, 1)));
    padding: 0 12px;
    border: 0;
    border-radius: var(--radius);
    background: none;
    box-shadow: inset 0 0 0 1px var(--rule-strong);
    font: inherit;
    font-size: var(--conv-small);
    font-weight: 500;
    color: var(--ink);
    white-space: nowrap;
    cursor: pointer;
  }

  button:hover {
    background: var(--surface-2);
  }

  button.primary {
    background: var(--accent);
    box-shadow: none;
    color: var(--surface);
  }

  button.primary:hover {
    background: color-mix(in srgb, var(--accent) 88%, var(--ink));
  }

  button:active:not(:disabled) {
    background: var(--surface-2);
    box-shadow: inset 0 0 0 1px var(--ink-3);
  }

  button.primary:active:not(:disabled) {
    background: color-mix(in srgb, var(--accent) 78%, var(--ink));
  }

  button.primary:focus-visible {
    outline-offset: 2px;
  }

  button:disabled {
    opacity: 0.5;
    cursor: default;
  }

  /* The account a sign-in is for, beside the harness's name. */
  .acct {
    display: inline-flex;
    align-items: center;
    height: calc(19px * max(1, var(--text-scale, 1)));
    padding: 0 7px;
    border-radius: 999px;
    background: var(--surface-2);
    box-shadow: inset 0 0 0 1px var(--divider, var(--rule));
    font-size: var(--conv-fine);
    font-weight: 500;
    color: var(--ink-2);
  }

  .badge.bad {
    background: color-mix(in srgb, var(--del) 14%, transparent);
    color: var(--del);
  }

  /* A turning ring while the browser has the sign-in. */
  .spin {
    width: 14px;
    height: 14px;
    border-radius: 50%;
    border: 2px solid color-mix(in srgb, var(--accent) 25%, transparent);
    border-top-color: var(--accent);
    animation: turn 0.9s linear infinite;
  }

  @keyframes turn {
    to {
      transform: rotate(360deg);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .spin {
      animation: none;
    }
  }

  /* What runs while the card waits on it. */
  .runs {
    font-size: var(--conv-fine);
    color: var(--ink-3);
  }

  .runs code {
    padding: 0;
    background: none;
    color: var(--ink-3);
  }

  .card p.reason {
    color: var(--del);
    overflow-wrap: anywhere;
  }

  /* The command to run instead, whole, with its copy button. */
  .cmd {
    align-self: stretch;
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 4px 4px 4px 10px;
    border-radius: var(--radius);
    background: var(--surface-2);
  }

  .cmd code {
    flex: 1;
    min-width: 0;
    padding: 0;
    background: none;
  }

  button.copy {
    flex: none;
    display: grid;
    place-items: center;
    width: 24px;
    height: 24px;
    padding: 0;
    box-shadow: none;
    color: var(--ink-3);
  }

  button.copy:hover {
    color: var(--ink);
    background: color-mix(in srgb, var(--surface-2) 70%, var(--ink) 8%);
  }

  .copied:empty {
    display: none;
  }

  .copied {
    font-size: var(--conv-fine);
    color: var(--accent);
    padding-right: 4px;
  }
</style>
