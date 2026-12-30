<script lang="ts">
  import { SIGN_IN } from "$lib/machines.svelte";
  import { fromAction } from "svelte/attachments";
  import { splitEarlier } from "$lib/sessionFold";
  import { loginLabel } from "$lib/logins.svelte";
  import { accountHarnesses } from "$lib/accounts.svelte";
  import { othersNamed, waitsThere } from "$lib/computers.svelte";
  import Pane from "$lib/components/Pane.svelte";
  import ConfirmStrip from "$lib/components/ConfirmStrip.svelte";
  import Switch from "$lib/components/Switch.svelte";
  import InfoTip from "$lib/components/InfoTip.svelte";
  import { hasOpenInfoTip } from "$lib/infoTip";
  import { stopsIn } from "$lib/tabStops";
  import { putAway } from "$lib/popover";
  import { hangBeside, hangMenu } from "$lib/hangMenu";
  import { continuing, moveHere, moving } from "$lib/continuing.svelte";
  import { forgetSecret, heldBy, secretWaits } from "$lib/secrets.svelte";
  import { holdsWords } from "$lib/secretText";
  import { coversBrowser } from "$lib/browser.svelte";
  import {
    closeAsking,
    closingCancel,
    closingDrop,
    closingSave,
    editor,
    unsavedNames,
    ownerSettled,
  } from "$lib/editor.svelte";
  import { capsOf, harnessLabel, isReady } from "$lib/harness.svelte";
  import { fork, forkGlyphTitle, forkOffer, isFork } from "$lib/forks.svelte";
  import { accountLabel, accountOf, hasAccounts } from "$lib/accounts.svelte";
  import { core, type ProjectInfo } from "$lib/core";
  import { busyGoing, closingAside, closingQuestion, type BusyShell, type Closed } from "$lib/leaving.svelte";
  import { closeOwner as closeShells } from "$lib/terminals.svelte";
  import {
    isStopping,
    bringBack,
    resumeWholeTerminal,
    byActivity,
    byKey,
    stopSession,
    resumeStopped,
    resumable,
    startLike,
    drafting,
    forProject,
    otherWayFor,
    midTurn,
    reopenOtherWay,
    everyPast,
    pastStarter,
    historyLabel,
    hasName,
    rowName,
    isLive,
    dotAge,
    recency,
    markRead,
    markUnread,
    shownName,
    lastActive,
    awaitingTime,
    activeShown,
    turnAt,
    readsLikeAnother,
    loadHistory,
    loadMissingHistories,
    rowModelLine,
    sessionModelName,
    earlierLabel,
    outsideFor,
    pastIn,
    sessions,
    since,
    disown,
    knownActive,
    type HistoryEntry,
    type Session,
  } from "$lib/sessions.svelte";
  import {
    bringForward,
    close as closeProject,
    goTo,
    onScreen,
    openPath,
    openProject,
    makeInactive,
    removeLeftover,
    pick,
    projectLabel,
    projectLabelIn,
    workspace,
  } from "$lib/workspace.svelte";
  import RunFollow from "$lib/components/RunFollow.svelte";
  import { runs, stepNow } from "$lib/runs.svelte";
  import { memberWords, rowStep, waitingOnYou } from "$lib/runSteps";
  import { switches } from "$lib/switches.svelte";
  import { finishedBy, type FinishedChild, chatLine, chatOf, chatStarted, childrenOf as allChildren, conducting, isAsking, isDone, ownFor,
    parentOf, isPutAway, startedCounts, stateWord } from "$lib/orchestrator.svelte";
  import { chats, isChat, isChatsFolder } from "$lib/chats.svelte";
  import { bringsBack, heldNow, holdWords, listed, reopenEnds } from "$lib/sessionMoves.svelte";
  import { folderShown, folderToRead, startsIn } from "$lib/orchestratorFolder.svelte";
  import {
    asksForTrust,
    trustPending,
    placeTextOf,
    unheard,
    COLD_MOST,
    WAKES_MAX,
    wakesSpent,
    wakeHeld,
    wokenBy,
    type Woken,
  } from "$lib/conductor.svelte";
  import { isInstalled } from "$lib/hook.svelte";
  import { thisKind } from "$lib/hosting.svelte";
  import { clones, cancelClone, diagnostic, dismissClone, type CloneRow } from "$lib/cloneJobs.svelte";
  import { besideProject } from "$lib/remotePath";
  import { hostOf, openNewProject, openMachine, openRemote, remote, switchChoice, type Choice, pathOn, retryClone } from "$lib/remote.svelte";
  import { apart } from "$lib/relay.svelte";
  import {
    actOnReach,
    cloneConnection,
    askStopSessions,
    awayNote,
    closeReach,
    disconnect,
    machineName,
    offFor,
    offTurns,
    offWord,
    reachOf,
    REACH_ACTION,
    stopLine,
    tryNow,
    updateNote,
  } from "$lib/reconnect.svelte";
  import OffWord from "$lib/components/OffWord.svelte";
  import { openResume } from "$lib/resume.svelte";
  import { hasNotes, openNotes } from "$lib/notes";
  import { tokensText, wholeOf } from "$lib/goingOn.svelte";
  import { resumesWords } from "$lib/autoResume.svelte";
  import { keepForNext, leftUnsent, resumeWhole, takeLeftUnsent, waitingRequest, waitsOn } from "$lib/integrated.svelte";
  import { lastSegment } from "$lib/paths";
  import {
    FOLDED,
    folded as foldedWidth,
    focusPane,
    layout,
    peekSessions,
    peekable,
    sessionsDrawnOpen,
    sessionsShown,
    sessionsVisible,
    setProjectSort,
    type PaneId,
    type ProjectSort,
  } from "$lib/layout.svelte";
  import { projectSummary, type ProjectActivity } from "$lib/projectSummary";
  import { earlierOpen, foldProjects as fold, openEarlier, orderAgain, placesOf, projectFolded as foldedProject, holdings, lastUsed, projects as projectState, sortProjects, splitProjects, steady, wasShown } from "$lib/projects.svelte";
  import { unfoldSessions, viewerSettled } from "$lib/viewers.svelte";
  import { isStartedFolded, setStartedFolded } from "$lib/startedFolds.svelte";
  import MachinePicker from "$lib/components/MachinePicker.svelte";
  import { machineLists } from "$lib/machineLists.svelte";
  import { ALL, HERE, activeAt, hostFor, machineGroups, machineStatus, needs, running as runsThere, type Listed } from "$lib/machineGroups";
  import { cancelOpening, finishOpening, connect, machineLabel, machineView, openListed, pickMachine, revealMachine, setRead, unavailable } from "$lib/machineView.svelte";
  import { inEarlier, moveToEarlier, takeFromEarlier } from "$lib/earlier.svelte";
  import { asWindowRow, destinationsOf, asksForUser, awaitsAnswer, drawnHere, listedHoldsOne, listedCalls, listedInEarlier, onlyOpened, setAside, standsInEarlier, staysVisible } from "$lib/putAway.svelte";
  import { compact } from "$lib/compact.svelte";
  import { shown } from "$lib/unseen";
  import { openGoTo, openNew, projectForNew, resumePast } from "$lib/palette.svelte";
  import { openSettings } from "$lib/settings.svelte";
  import { chordFor, describe } from "$lib/keys.svelte";
  import { tick, untrack } from "svelte";
  import { rowFade, rowMove } from "$lib/motion";
  import { seenPlace } from "$lib/seen.svelte";
  import { linkOf, reviewingOf } from "$lib/integrated.svelte";
  import type { SessionKind } from "$lib/sessionKind.svelte";
  import { subagentNote, subagentSaid, subagentWords, subagentsOf, type Subagent } from "$lib/subagents";
  import { showCall } from "$lib/callShown.svelte";
  import { closeSubagentThread, openSubagentThread, openThreadOf, subagentThread } from "$lib/subagentThread.svelte";
  import Plain from "$lib/components/conversation/Plain.svelte";
  import Icon from "$lib/components/conversation/Icon.svelte";
  import { markLabel, marksOf, shownMarks } from "$lib/pluginMarks.svelte";
  import {
    closeElsewhere,
    elsewhere as away,
    elsewhereFor,
    elsewhereName,
    isHosted,
    leaveHosted,
    projectShowing,
    lastThere,
    rowParts,
    movePart,
    showElsewhere,
    waitingAlone,
  } from "$lib/elsewhere.svelte";
  import { movedAwayOf, movedHost, movedMachine, movedNote } from "$lib/movedAway.svelte";
  import { canMoveHere } from "$lib/elsewhere.svelte";
  import { openOnOf } from "$lib/openable";
  import { startingThere } from "$lib/draftTransfer.svelte";
  import { sendable } from "$lib/moveCommands";
  import { askTargets, moveTo as sendTo, targetsFor, thereOf } from "$lib/sending.svelte";
  import type { ElsewhereSession } from "$lib/core";
  import MachineTag from "$lib/components/MachineTag.svelte";
  import { goalOf, rowGoalNote, sawGoal } from "$lib/goals.svelte";
  import { reviewingSaid } from "$lib/review";

  /** New session from a project's own button or menu: the palette's new
      session, on the line of the defaults Enter starts. */
  async function offer(path: string) {
    if (!owner(path) || await ensureProject(path)) openNew(path);
  }

  const machines = $derived(machineView.machines);
  const picked = $derived(machineView.pick);
  const machine = $derived(machineView.selected);
  $effect(() => {
    const item = machineView.pending;
    if (!item) return;
    const list = machines;
    untrack(() => finishOpening(item, list));
  });
  $effect(() => {
    if (!machineView.pending) return;
    window.addEventListener("pointerdown", cancelOpening, true);
    return () => window.removeEventListener("pointerdown", cancelOpening, true);
  });
  const connecting = $derived(machines.filter(m => m.state === "connecting").map(m => m.device));
  let delayed = $state<string[]>([]);
  const timers = new Map<string, ReturnType<typeof setTimeout>>();
  $effect(() => {
    const ids = connecting;
    for (const [id, timer] of timers) {
      if (ids.includes(id)) continue;
      clearTimeout(timer);
      timers.delete(id);
      delayed = untrack(() => delayed.filter(d => d !== id));
    }
    for (const id of ids) {
      if (!timers.has(id)) timers.set(id, setTimeout(() => delayed.push(id), 3000));
    }
  });
  $effect(() => () => { for (const timer of timers.values()) clearTimeout(timer); });
  const showStatus = (target: Listed["machine"]) => target.state === "connecting"
    ? delayed.includes(target.device) : target.state !== "online";
  let picker = $state<MachinePicker>();
  const hereCount = $derived(sessions.all.filter(s => !hostOf(s.project) && !isChat(s) && !movedAwayOf(s.token)
    && (s.unread || isAsking(s) || asksForTrust(s.token) || waitsOn(s) !== null)).length);

  $effect(() => {
    if (machineView.removed) pickMachine(HERE);
  });

  const folds = $state<Record<string, Record<string, boolean>>>({});
  let opened = $state<Record<string, boolean>>({});
  $effect.pre(() => {
    const id = picked;
    untrack(() => { folds[id] ??= {}; opened = folds[id]; });
  });
  const foldKey = (path: string) => picked === ALL ? "all:" + path : path;
  const projectFolded = (path: string) => foldedProject(foldKey(path));
  const foldProjects = (paths: string[], closed: boolean) => fold(paths.map(foldKey), closed);
  /** Whether a project's Earlier fold is open, which is kept between runs. */
  const showsEarlier = (path: string) => earlierOpen(foldKey(path));
  const toggleEarlier = (path: string) => openEarlier(foldKey(path), !showsEarlier(path));
  const owner = (path: string) => machines.find(m => hostFor(m) === hostOf(path));
  const isOpenHere = (path: string) => workspace.open.some(p => p.path === path);

  const closableProject = (path: string) => folder?.path === path || isOpenHere(path);
  async function ensureProject(path: string) {
    const target = owner(path);
    if (!target) return true;
    if (unavailable(target)) return false;
    if (isOpenHere(path)) return true;
    return await connect(target) && await openProject(path, "background") !== null;
  }

  async function projectDialog(choice: Choice) {
    const target = machine;
    if (!target) {
      if (choice === "open") return pick();
      openNewProject();
    } else {
      if (unavailable(target)) return;
      openRemote();
      await openMachine(target.device);
      if (remote.device !== target.device) return;
    }
    if (remote.choice !== "clone") switchChoice(choice);
  }

  /** The minute the times on the rows are read against, and the split
      into active and inactive with them. */
  let now = $state(Date.now());

  $effect(() => {
    const timer = setInterval(() => (now = Date.now()), 30_000);
    return () => clearInterval(timer);
  });

  /** Whether the pointer is over the pane, and whether the keyboard is
      moving through it. While either is, the order holds still: what is
      under the pointer or the cursor stays there, and the order settles
      once both have stopped. Rows still come and go. The keyboard counts
      once it walks the rows or arrives by a chord, not when a click has
      only left it in the pane, so the pointer leaving after a click
      settles the order. */
  let pointerIn = $state(false);
  let walking = $state(false);
  let holding = $derived(pointerIn || walking);

  /** Whether a press of the pointer in the pane is under way, which is
      how the keyboard arriving with a click is told from a chord. */
  let pressing = false;

  /** Whether the keyboard came to the pane by a chord or has walked its
      rows since the pointer last pressed in it: then it is the keyboard's,
      and in compact mode stays while the pointer is away. A menu closed
      with Escape leaves it the pointer's. */
  let keyed = $state(false);
  $effect(() => {
    if (!layout.sessionsPeek) keyed = false;
  });

  function onFocusin(e: FocusEvent) {
    if (nav.contains(e.relatedTarget as Node | null)) return;
    walking = !pressing;
  }

  function onFocusout(e: FocusEvent) {
    if (nav.contains(e.relatedTarget as Node | null)) return;
    walking = false;
  }

  /** The orders last drawn: the projects, the inactive ones, and each
      project's rows by its path, and the sort they were drawn in. A new
      sort is the user asking for a new order, and it is drawn at once. */
  let shownSort: ProjectSort | null = null;
  let shownActive: string[] = [];
  let shownInactive: string[] = [];
  const shownRows = new Map<string, string[]>();
  /** The rows last drawn behind each project's Earlier fold, by slot, with
      when each was last active and whether it was moved there. */
  const shownTails = new Map<string, Map<string, { at: number; moved: boolean }>>();
  /** The rows at rest last drawn in each project, by slot: those that
      stood, and those behind Earlier that nobody moved there. */
  const shownRest = new Map<string, { standing: Set<string>; folded: Set<string> }>();
  /** The rows of each project that stay behind Earlier though fewer rows
      stand at rest than may, by slot. */
  const staysFolded = new Map<string, Set<string>>();
  /** What each project is ordered by, as last drawn. */
  let shownPlaces = new Map<string, number>();
  /** When the pane came up, which tells a project used since from one that
      was used before. */
  const paneCameAt = Date.now();
  /** Projects picked under Inactive with the pointer. Each stays there
      until the pointer leaves the pane or a session of it is on screen. */
  let waking = $state<string[]>([]);

  /** The order to draw: the one wanted, or while the order holds, the one
      drawn with the new ids put in. */
  function held(shown: string[], wanted: string[]): string[] {
    return holding && shown.length ? steady(shown, wanted) : wanted;
  }

  /** The split last drawn, and its projects in order, to hand back while
      nothing in it has changed. */
  let shownSplit: { active: ProjectInfo[]; inactive: ProjectInfo[] } | null = null;
  let shownProjects: ProjectInfo[] = [];

  function sameList<T>(a: T[], b: T[]): boolean {
    return a.length === b.length && a.every((item, at) => item === b[at]);
  }

  function sameIds(a: { id: string }[], b: { id: string }[]): boolean {
    return a.length === b.length && a.every((item, at) => item.id === b[at].id);
  }

  /** The project on screen, which everything here that follows the
      project on screen follows, so the project a started session runs in
      is not drawn as on screen while its starter's is. */
  let screenProject = $derived.by(() => {
    const path = onScreen();
    if (path === null || owner(path) || !isHosted(path)) return path;
    const token = sessions.active === null ? undefined : byKey(sessions.active)?.token;
    return token === undefined ? path : (projectShowing(token) ?? path);
  });

  $effect(() => {
    // Kept up while it stands there, so leaving it folds nothing.
    if (screenProject !== null) wasShown(screenProject, Math.max(now, Date.now()));
  });

  /** The orchestrator folder, while it is listed: a project like the ones
      you opened, though nothing new starts in it. */
  let folder = $derived.by((): ProjectInfo | null => {
    const dir = folderShown(screenProject);
    if (dir === null) return null;
    return { path: dir, name: lastSegment(dir), repository: null, isGit: true };
  });

  /** The projects, the orchestrator folder among them while it is listed,
      split into the ones in use and the ones folded under Inactive, each
      in the order the sort menu says. The project on screen is in use, and
      while the session on screen hangs under its starter in another
      project, that is the starter's. */
  const view = $derived.by(() => {
    const open = workspace.open.filter(p => owner(p.path) || !isHosted(p.path));
    if (folder && !open.some(p => p.path === folder?.path)) open.push(folder);
    const { active, inactive } = splitProjects(open.map(p => p.path), screenProject, layout.projectSort, now);
    const known = new Set([...active, ...inactive]);
    return machineGroups(picked, machines, open.filter(p => known.has(p.path) || owner(p.path))
      .sort((a,b) => Number(!!hostOf(a.path)) - Number(!!hostOf(b.path))), new Set(active), lastUsed, projectState.filed);
  });
  const visibleProjects = $derived(view.groups.map(group => group.project));
  const heldByPath = $derived(new Map(sessions.all.map(s => [JSON.stringify([s.project, s.token]), s])));
  const heldSession = (item: Listed) => heldByPath.get(JSON.stringify([item.path, item.row.token]));
  const useWindowRow = (item: Listed) => asWindowRow(heldSession(item), path => view.byPath.has(path));
  const listedKeys = $derived(new Set([...view.listed.values()].filter(item => !useWindowRow(item)).map(item => heldSession(item)?.key)));
  const pathsOf = (path: string) => view.byPath.get(path)?.paths ?? [path];
  const destinations = $derived(destinationsOf(view.listed.values()));
  const visibleHere = (session: Session) => drawnHere(session, picked === ALL, destinations);
  /** The rows on a starter's rail, the lines of those put away or stopped
      in the places they had. */
  function childrenOf(parent: Session): Session[] {
    const id = `session:${parent.key}`;
    const kids = leftLines[id]?.said === "Stopped" && lineOf(id) !== null
      ? leftLines[id].kids.flatMap(key => byKey(key) ?? [])
      : allChildren(parent).filter(kid => visibleHere(kid) && (!isPutAway(kid) || leftLines[`session:${kid.key}`] !== undefined));
    for (const line of stoppedLines(parent)) kids.splice(Math.min(line.under, kids.length), 0, line.session);
    return kids;
  }
  const localRows = (path: string) => pathsOf(path).flatMap(ownFor).filter(s =>
    !underLines.has(s.key) && !listedKeys.has(s.key) && !startingThere[s.token] && visibleHere(s));
  const machineRows = (path: string) => view.byPath.get(path)?.rows.filter(item => !useWindowRow(item) && !underLines.has(heldSession(item)?.key ?? "")) ?? [];
  const localTokens = $derived(new Set(sessions.all.filter(s => !hostOf(s.project) && !movedAwayOf(s.token)).map(s => s.token)));
  const listedTokens = $derived(new Set([...view.listed.values()].map(item => item.row.token)));
  const waitingHere = (path: string) => continuing.waiting.length
    ? elsewhereFor(path).filter(one => !listedTokens.has(one.token) && continuing.waiting.some(run => run.token === one.token)) : [];

  let shownPick = "";
  const heldBack = $derived(pointerIn ? waking.filter(path => sessions.active === null || screenProject !== path) : []);
  /** By last use, each project keeps the place it had when the window
      started. One used since then that leaves Inactive goes after the
      others. */
  let split = $derived.by(() => {
    const byPath = new Map(view.groups.map(g => [g.project.path, g.project]));
    const dates = new Map(view.groups.map(g => [g.project.path, g.used]));
    const inUse = (path: string) => view.byPath.get(path)!.active && !heldBack.includes(path);
    const resorted = shownSort !== layout.projectSort || shownPick !== picked;
    const cameBack = resorted ? [] : shownInactive.filter(path => byPath.has(path) && inUse(path) &&
      ((projectState.used[path] ?? 0) > paneCameAt || projectState.filed[path] !== undefined));
    shownPlaces = placesOf(dates, path => sessions.history[path] !== undefined || owner(path) !== undefined,
      [...byPath.keys()].filter(inUse), cameBack);
    const order = sortProjects([...byPath.keys()], layout.projectSort, shownPlaces);
    const active = order.filter(inUse);
    const inactive = order.filter(path => !inUse(path));
    if (shownPick !== picked) {
      shownRows.clear();
      shownTails.clear();
      shownRest.clear();
      staysFolded.clear();
    }
    shownPick = picked;
    shownSort = layout.projectSort;
    const nextActive = resorted ? active : held(shownActive, active);
    const nextInactive = resorted ? inactive : held(shownInactive, inactive);
    // The same projects in the same order are the split already drawn, so
    // nothing that draws it is asked to again.
    const kept =
      shownSplit !== null &&
      sameList(nextActive, shownActive) &&
      sameList(nextInactive, shownInactive) &&
      [...nextActive, ...nextInactive].every((path, at) => byPath.get(path) === shownProjects[at]);
    shownActive = nextActive;
    shownInactive = nextInactive;
    if (kept) return shownSplit!;
    shownProjects = [...nextActive, ...nextInactive].map((path) => byPath.get(path)!);
    shownSplit = {
      active: nextActive.map((path) => byPath.get(path)!),
      inactive: nextInactive.map((path) => byPath.get(path)!),
    };
    return shownSplit;
  });

  /** The projects under Inactive when the pane last looked. One that
      leaves has its history read again: the clock that keeps histories
      fresh passes over inactive projects. */
  let wasInactive = new Set<string>();

  $effect(() => {
    const inactive = new Set(split.inactive.map((project) => project.path));
    for (const path of wasInactive) {
      if (!inactive.has(path) && workspace.open.some((project) => project.path === path)) void loadHistory(path);
    }
    wasInactive = inactive;
  });

  // One that waited for the pointer is drawn in use from here on, and
  // scrolled to.
  $effect(() => {
    const done = waking.filter(path => !heldBack.includes(path));
    if (done.length === 0) return;
    waking = waking.filter(path => !done.includes(path));
    const front = done.find(path => path === screenProject);
    if (front !== undefined) void untrack(() => reveal(front));
  });

  /** How many inactive projects stand under the fold before the rest go
      behind a row of their own. */
  const INACTIVE_SHOWN = 7;

  /** The inactive projects drawn once the fold is open: all of them, or
      the first few and a row for the rest. */
  let idle = $derived(
    opened["idle-more"] || split.inactive.length <= INACTIVE_SHOWN + 1
      ? split.inactive
      : split.inactive.slice(0, INACTIVE_SHOWN),
  );

  /** The orders the sort menu offers. */
  const SORTS: { sort: ProjectSort; label: string }[] = [
    { sort: "used", label: "Last used" },
    { sort: "name", label: "Name" },
  ];

  /** The sort menu, and the item its keyboard cursor is on while open. */
  let sortOpen = $state(false);
  let sortAt = $state(0);

  function openSort() {
    sortOpen = !sortOpen;
    menuOpen = false;
    projectMenu = null;
    sessionMenu = null;
    nav?.focus();
    sortAt = Math.max(
      0,
      SORTS.findIndex((choice) => choice.sort === layout.projectSort),
    );
  }

  let sortLabel = $derived(SORTS.find((choice) => choice.sort === layout.projectSort)?.label ?? "");

  /** Picking a sort, the one in use as well, puts the projects in order
      now. */
  function pickSort(sort: ProjectSort) {
    shownSort = null;
    orderAgain();
    setProjectSort(sort);
    sortOpen = false;
  }

  /** New session in a project's menu, an inactive project's as well: what
      its header's + does, and the pane scrolls to the project. */
  function startIn(path: string) {
    offer(path);
    void reveal(path);
  }

  /** An inactive project picked: it comes forward, which makes it active,
      the last of the active ones. With the keyboard that is at once, with
      the cursor on its header. Under the pointer it stays where it is until
      the pointer leaves. */
  async function wake(path: string, pointer = false) {
    if (owner(path) && !await ensureProject(path)) return;
    if (pointer && pointerIn && !waking.includes(path)) waking = [...waking, path];
    inPane(() => bringForward(path));
    if (pointer) return;
    cursor = `project:${path}`;
    await reveal(path);
  }

  /** Scrolls the pane to a project once it is drawn where it now stands. */
  async function reveal(path: string) {
    await tick();
    nav
      ?.querySelector(`[data-row="${CSS.escape(`project:${path}`)}"]`)
      ?.closest("section")
      ?.scrollIntoView({ block: "nearest" });
  }

  /** The menu beside the sort on the title's row: the ways to open a
      project, and the settings. Its keyboard cursor walks the items while
      it is open. */
  let menuOpen = $state(false);
  let menuAt = $state(0);

  interface MenuItem {
    id: string;
    label: string;
    title?: string;
    /** The chord that does the same, shown at the item's end. */
    chord?: string;
    /** It stops or removes something: set apart below a separator, and in
        the colour that says so. */
    destructive?: boolean;
    /** What it does, in a quiet line under its name. */
    detail?: string;
    /** Set apart from the items above it by a separator. */
    apart?: boolean;
    /** Kept with the item above it, destructive or not. */
    joined?: boolean;
    /** Opens a submenu of these beside it, in place of running. */
    children?: MenuItem[];
    disabled: boolean;
    run: () => void;
  }

  let menuItems = $derived<MenuItem[]>([
    { id: "open-project", label: "Open project…", disabled: workspace.opening, run: () => projectDialog("open") },
    { id: "new-project", label: "New project…", disabled: workspace.opening, run: () => projectDialog("new") },
    { id: "clone-project", label: "Clone a repository…", disabled: workspace.opening, run: () => projectDialog("clone") },
    {
      id: "menu-settings",
      apart: true,
      label: "Settings…",
      chord: describe(chordFor("settings")),
      disabled: false,
      run: () => openSettings(),
    },
  ]);

  /** A project's own menu, from the ⋯ on its header or its row under
      Inactive, or a right click on either: a new session in it, filing it
      under Inactive, and closing it. It opens upwards when the row is near the pane's foot,
      and its keyboard cursor walks the items while it is open. Which items
      it has is settled as it opens, so none moves under the cursor or the
      pointer; one that no longer applies is disabled. */
  let projectMenu = $state<{ path: string; up: boolean; fileable: boolean } | null>(null);
  let projectMenuAt = $state(0);

  let projectItems = $derived.by((): MenuItem[] => {
    if (projectMenu === null) return [];
    const { path, fileable } = projectMenu;
    const heldBy = fileable ? holdingWords(path) : null;
    const searchOnly = !outsideFor(path).length && outsideFor(path, null, true).length > 0;
    return [
      ...(startsIn(path)
        ? [{ id: "project-menu-new", label: "New session", disabled: !isReady(), run: () => startIn(path) }]
        : []),
      ...(searchOnly
        ? [{ id: "project-menu-past", label: "Search past sessions…", disabled: false, run: () => openResume(path) }]
        : []),
      ...(split.active.some(project => project.path === path)
        ? [
            {
              id: "project-menu-fold",
              label: projectFolded(path) ? "Expand" : "Collapse",
              disabled: false,
              run: () => foldProjects([path], !projectFolded(path)),
            },
            {
              id: "project-menu-fold-others",
              label: "Collapse all others",
              disabled: !split.active.some(project => project.path !== path && !projectFolded(project.path)),
              run: () => foldProjects(split.active.map(project => project.path).filter(other => other !== path), true),
            },
          ]
        : []),
      ...(fileable
        ? [
            {
              id: "project-menu-inactive",
              label: "Move to Inactive",
              disabled: heldBy !== null,
              ...(heldBy === null ? {} : { detail: heldBy }),
              run: () => {
                makeInactive(path);
                nav?.focus();
              },
            },
          ]
        : []),
      // A project on another machine lets go of the machine, or stops
      // what runs there.
      ...pathsOf(path).filter(p => hostOf(p) && isOpenHere(p)).flatMap((one, i) => remoteItems(one).map(item =>
        i === 0 ? item : { ...item, id: item.id + "-" + i })),
      ...(closableProject(path) ? [{
        id: "close-project",
        label: "Close project",
        destructive: true,
        disabled: false,
        run: () => void closeProjectAsking(path),
      }] : []),
    ];
  });

  /** The items for the machine a project is on: let go of it, with its
      sessions left running, or connect again once let go of; and stop its
      sessions there. None for a project here. */
  function remoteItems(path: string): MenuItem[] {
    const host = hostOf(path);
    if (host === null) return [];
    const name = machineName(host);
    const off = offFor(path);
    return [
      off === "disconnected"
        ? {
            id: "project-menu-connect",
            label: `Connect to ${name}`,
            detail: "Pick up its sessions where they are.",
            apart: true,
            disabled: false,
            run: () => void tryNow(host),
          }
        : {
            id: "project-menu-disconnect",
            label: `Disconnect from ${name}`,
            detail: "Leave its sessions running there. Chord picks them up when you connect.",
            apart: true,
            disabled: false,
            run: () => void disconnect(host),
          },
      {
        id: "project-menu-stop-sessions",
        label: `Stop sessions on ${name}`,
        detail: stopLine(host),
        destructive: true,
        joined: true,
        disabled: off !== null,
        run: () => askStopSessions(host),
      },
    ];
  }

  /** The other computers connected to a project's machine, as a sentence
      names them: null for a project here, or with nobody else there. */
  function alsoHereOn(path: string): string | null {
    const host = hostOf(path);
    return host === null ? null : othersNamed(host);
  }

  /** Whether the project's menu offers filing it under Inactive: any
      project in the list. The orchestrator folder is listed by its own rule
      and is never filed. */
  function canFile(path: string): boolean {
    return (isOpenHere(path) || !!owner(path)) && startsIn(path) && split.active.some((project) => project.path === path);
  }

  /** What keeps the project from being filed, in a line, or null when every
      session under it is at rest: the first of working, waiting for an
      answer, or unread. */
  function holdingWords(path: string): string | null {
    const watched = machineRows(path);
    const held = { ...holdings(path) };
    for (const { row } of watched) {
      if (row.waits) held.asking++;
      else if (row.unread) held.unread++;
      else if (row.running) held.working++;
    }
    const many = (count: number, one: string, more: string) => (count === 1 ? `A ${one}` : `${count} ${more}`);
    if (held.working > 0) return `${many(held.working, "session is", "sessions are")} working`;
    if (held.asking > 0) return `${many(held.asking, "session waits", "sessions wait")} for your answer`;
    if (held.unread > 0) return `${many(held.unread, "session is", "sessions are")} unread`;
    return null;
  }

  /** What the project's menu holds, as the ⋯ names it. */
  function moreTitle(path: string): string {
    const words = [
      startsIn(path) ? "new session" : null,
      ...(split.active.some(project => project.path === path)
        ? [projectFolded(path) ? "expand" : "collapse", "collapse all others"]
        : []),
      canFile(path) ? "make inactive" : null,
      "close",
    ];
    const said = words.filter((word) => word !== null).join(", ");
    return said.charAt(0).toUpperCase() + said.slice(1);
  }

  function openProjectMenu(path: string, e: MouseEvent | null) {
    e?.preventDefault();
    if (projectMenu?.path === path && e?.type === "click") {
      projectMenu = null;
      return;
    }
    const row =
      e !== null
        ? (e.currentTarget as HTMLElement).closest<HTMLElement>("[data-row]")
        : (nav?.querySelector<HTMLElement>(`[data-row="${CSS.escape(`project:${path}`)}"]`) ?? null);
    const tree = nav?.querySelector<HTMLElement>(".tree");
    // Upwards only with the room above: what overflows the foot scrolls into
    // reach, and what overflows the head does not.
    let up = false;
    if (row !== null && tree !== null && tree !== undefined) {
      const at = row.getBoundingClientRect();
      const within = tree.getBoundingClientRect();
      up = at.bottom > within.bottom - 125 && at.top - within.top >= 125;
    }
    menuOpen = false;
    sortOpen = false;
    sessionMenu = null;
    projectMenu = { path, up, fileable: canFile(path) };
    projectMenuAt = 0;
    if (row?.dataset.row !== undefined) cursor = row.dataset.row;
    nav?.focus();
  }

  function fromProjectMenu(item: MenuItem) {
    if (item.disabled) return;
    projectMenu = null;
    item.run();
  }

  /** A session's own menu, from a right click on its row or the menu key
      on the row under the cursor: marking it unread, or read, the session
      reopened the other way where its agent runs both ways, the chat that
      started it, and stopping it. It opens upwards near the
      pane's foot, and its keyboard cursor walks the items while it is
      open. */
  let sessionMenu = $state<{ id: string; up: boolean } | null>(null);
  let sessionMenuAt = $state(0);
  /** The submenu of the item the cursor is on is open, and the item its
      keyboard cursor is on, by its id, so that it stays on the same one
      when the others change: null while the keyboard is still in the menu. */
  let sessionSubOpen = $state(false);
  let sessionSubId = $state<string | null>(null);
  /** The machines Move to lists, by device, in the order it opened with. */
  let targetOrder = $state<string[]>([]);
  /** The row whose menu offers its notes: one that keeps any, found as
      the menu opens. */
  let sessionMenuNotes = $state<string | null>(null);

  /** The session of this window a row's menu is about: the row's own, or
      the one another machine's row stands for while it is open live. */
  const menuSession = (id: string): Session | null =>
    id.startsWith("machine:") ? (view.listed.has(id) ? heldSession(view.listed.get(id)!) ?? null : null) :
    id.startsWith("away:") ? liveOf(id.slice("away:".length)) : byKey(id.slice("session:".length));

  const removeLabel = () => `Remove from this ${thisKind()}’s list`;

  function readItem(item: Pick<Listed, "machine" | "row" | "path">): MenuItem {
    const read = item.row.unread;
    return { id: read ? "session-menu-read" : "session-menu-unread", label: read ? "Mark as read" : "Mark as unread",
      disabled: item.machine.state !== "online", run: () => setRead(item, read) };
  }

  let sessionItems = $derived.by((): MenuItem[] => {
    if (sessionMenu === null) return [];
    const { id } = sessionMenu;
    const went = id.startsWith("session:") ? wentThere(byKey(id.slice("session:".length))) : null;
    const run =
      went !== null && !moving(went.token) && canMoveHere(went)
        ? () => {
            choose(id.slice("session:".length));
            void moveHere(went.token);
          }
        : rows.find((row) => row.id === id)?.moveHere;
    const move: MenuItem[] = run ? [{ id: "session-menu-move-here", label: "Move here", disabled: false, run }] : [];
    const session = menuSession(id);
    const sourceMove = session && !hostOf(session.project) ? movedAwayOf(session.token) : null;
    if (session && sourceMove && sourceMove.stage !== "turn" && !went) {
      return [
        { id: "session-menu-copy", label: "Open copy", disabled: false, run: () => choose(session.key) },
        ...(sourceMove.stage === "done" ? [{ id: "session-menu-remove-here", label: removeLabel(), disabled: false,
          run: () => void closeSessionAsking(session) }] : []),
      ];
    }
    if (session && !hostOf(session.project) && went) {
      const home = machines.find(m => m.machine === went.machineId);
      const row = home?.rows.find(r => r.token === went.token);
      return [
        { id: "session-menu-open-there", label: canMoveHere(went) ? "Open on " + apart(went.machine ?? "another machine") : "Open copy",
          disabled: moving(session.token), run: () => choose(session.key) },
        ...(home && row ? [readItem({ machine: home, row, path: besideProject(hostFor(home), row.project) })] : []),
        { id: "session-menu-move-here", label: "Move here", disabled: !run, run: () => run?.() },
        { id: "session-menu-remove-here", label: removeLabel(), disabled: moving(session.token),
          run: () => void closeSessionAsking(session) },
      ];
    }
    const listed = view.listed.get(id);
    if (listed && (!session || !isLive(session))) {
      return [readItem(listed), ...move];
    }
    if (session === null) return move;
    const other = otherWayFor(session);
    const live = isLive(session);
    // Its move ends the run here or there itself.
    const onMove = moving(session.token);
    const wentOnNow = wholeOf(session);
    const byChat = chatOf(session);
    const held = heldBy(session.token);
    return [
      ...(listed ? [] : move),
      (listed?.row.unread ?? session.unread)
        ? {
            id: "session-menu-read",
            label: "Mark as read",
            title: "Show it as read without opening it",
            disabled: !!listed && listed.machine.state !== "online",
            run: () => listed ? setRead(listed, true) : markRead(session.key),
          }
        : {
            id: "session-menu-unread",
            label: "Mark as unread",
            title: "Show it as waiting for you until you next open it",
            disabled: !!listed && listed.machine.state !== "online",
            run: () => listed ? setRead(listed, false) : markUnread(session.key),
          },
      ...(listed ? move : []),
      ...(other === null || onMove
        ? []
        : [
            {
              id: "session-menu-reopen",
              label: other === "integrated" ? "Reopen as a conversation" : "Reopen in a terminal",
              title:
                other === "integrated"
                  ? "Stop it, and go on with the same conversation drawn here"
                  : "Stop it, and go on with the same conversation in the agent's own terminal",
              disabled: false,
              run: () => void reopenAsking(session, other),
            },
          ]),
      ...(forkOffer(session.key) === null
        ? []
        : [
            {
              id: "session-menu-fork",
              label: "Fork",
              title: forkOffer(session.key)!.title,
              ...(forkOffer(session.key)!.why === null ? {} : { detail: forkOffer(session.key)!.why! }),
              disabled: !forkOffer(session.key)!.can,
              run: () => {
                if (fork(session.key) !== null) focusPane("agent");
              },
            },
          ]),
      ...(wentOnNow === null
        ? []
        : [
            {
              id: "session-menu-whole",
              label:
                wentOnNow.context === null
                  ? "Resume whole conversation"
                  : `Resume whole, reads ${tokensText(wentOnNow.context)}`,
              title: "Go on with the whole earlier conversation read again, rather than from its notes",
              // The request the agent waits on would go with the run left.
              ...(session.kind === "integrated" && waitingRequest(session) !== null ? { detail: "Answer the agent first" } : {}),
              disabled: session.working || (session.kind === "integrated" && waitingRequest(session) !== null),
              run: () =>
                void (session.kind === "integrated"
                  ? resumeWhole(session.key)
                  : resumeWholeTerminal(session.key, wentOnNow.from)),
            },
          ]),
      ...(!sendable(session)
        ? []
        : [
            {
              id: "session-menu-move-to",
              label: "Move to",
              title: "Go on with it on another of your machines",
              disabled: false,
              children: targetsFor(session.token, targetOrder).map((target) => ({
                id: `session-menu-move-to-${target.device}`,
                label: target.name,
                detail: target.why ?? target.hint,
                disabled: target.why !== null,
                run: () => void sendTo(session.token, target.device),
              })),
              run: () => {},
            },
          ]),
      ...(sessionMenuNotes !== session.key
        ? []
        : [
            {
              id: "session-menu-notes",
              label: "Show notes",
              title: "Open the brief and notes this conversation keeps, in the viewer",
              disabled: false,
              run: () => void showNotes(session),
            },
          ]),
      ...(byChat === null
        ? []
        : [
            {
              id: "session-menu-chat",
              label: "Go to chat",
              title: `Open the chat that started it, ${shownName(byChat)}`,
              disabled: false,
              run: () => choose(byChat.key),
            },
          ]),
      // The secrets it holds, each forgotten on its own from a submenu.
      ...(held.length === 0
        ? []
        : [
            {
              id: "session-menu-secrets",
              label: "Secrets",
              title: holdsWords(held),
              disabled: false,
              children: held.map((name) => ({
                id: `session-menu-forget-${name}`,
                label: `Forget ${name}`,
                title: "Chord drops the value; the agent can no longer use it",
                disabled: false,
                run: () => void forgetSecret(session, name),
              })),
              run: () => {},
            },
          ]),
      // Its move ends the run itself.
      ...(!live || onMove ? [] : [{
        id: "session-menu-stop",
        label: "Stop session",
        destructive: true,
        disabled: isStopping(session.key) || outOfReach(session, listed),
        run: () => void closeSessionAsking(session),
      }]),
    ];
  });

  /** Whether a session's machine cannot be asked to stop it now. */
  function outOfReach(session: Session, listed?: Listed): boolean {
    return offFor(session.project) !== null || (listed !== undefined && listed.machine.state !== "online");
  }

  /** The account's row of a session that went on on another machine and is
      settled here, which the row it kept here stands for. */
  function wentThere(session: Session | null): ElsewhereSession | null {
    if (session === null) return null;
    const moved = movedAwayOf(session.token);
    return moved?.stage === "done" && !moved.deleted ? thereOf(session.token) : null;
  }

  /** What the row of a session that went from here says of it there. */
  const partsThere = (one: ElsewhereSession, note: string | null) =>
    rowParts(one, openOnOf(one)?.kind === "off" ? null : note);

  function openSessionMenu(id: string, e: MouseEvent | null) {
    e?.preventDefault();
    if (lineOf(id) !== null) return;
    const row = nav?.querySelector<HTMLElement>(`[data-row="${CSS.escape(id)}"]`) ?? null;
    const tree = nav?.querySelector<HTMLElement>(".tree");
    // Upwards at the foot of the tree. A chat's foot row, outside the tree,
    // goes up only where the window leaves no room under it.
    const up =
      row !== null && tree !== null && tree !== undefined && tree.contains(row)
        ? row.getBoundingClientRect().bottom > tree.getBoundingClientRect().bottom - 90
        : false;
    menuOpen = false;
    sortOpen = false;
    projectMenu = null;
    sessionMenu = { id, up };
    sessionMenuAt = 0;
    sessionSubOpen = false;
    sessionSubId = null;
    sessionMenuNotes = null;
    const session = menuSession(id);
    if (session !== null && sendable(session)) {
      askTargets(session);
      targetOrder = targetsFor(session.token).map((target) => target.device);
    }
    if (session !== null && !wentThere(session))
      void hasNotes(session).then((kept) => {
        if (kept && sessionMenu?.id === id) sessionMenuNotes = session.key;
      });
    cursor = id;
    nav?.focus();
  }

  /** An item of the session's menu runs and the menu closes behind it;
      one with a submenu opens it instead, with the keyboard in it when
      `keys` says so. */
  function fromSessionMenu(item: MenuItem | undefined, keys = false) {
    if (item === undefined || item.disabled) return;
    if (item.children !== undefined) {
      const at = sessionItems.indexOf(item);
      if (at !== -1) sessionMenuAt = at;
      sessionSubOpen = true;
      sessionSubId = keys ? (item.children[0]?.id ?? null) : null;
      return;
    }
    sessionMenu = null;
    sessionSubOpen = false;
    item.run();
  }

  /** The pointer came onto an item of the session's menu: one with a
      submenu opens it, and any other closes the one open. */
  function pointSessionItem(item: MenuItem, index: number) {
    if (item.children === undefined) {
      sessionSubOpen = false;
      sessionSubId = null;
      return;
    }
    sessionMenuAt = index;
    if (!sessionSubOpen) sessionSubId = null;
    sessionSubOpen = true;
  }

  /** Reopening a session the other way stops it, so while a turn runs,
      where its run would end something with it, or where its conversation
      went back to a point a terminal does not take, the pane asks first. */
  let reopenAsk = $state<{ key: string; to: SessionKind; held: boolean } | null>(null);

  async function reopenAsking(session: Session, to: SessionKind) {
    const key = session.key;
    const held = to === "terminal" && (await heldNow(session));
    const now = byKey(key);
    if (now === null) return;
    if (held || midTurn(now) || reopenEnds(now).length > 0) reopenAsk = { key, to, held };
    else void reopen(key);
  }

  function reopenConfirm() {
    const ask = reopenAsk;
    reopenAsk = null;
    if (ask !== null) {
      // Agreed: the terminal brings back what the conversation went back on.
      if (ask.held) bringBack(ask.key);
      void reopen(ask.key);
    }
    nav?.focus();
  }

  /** Why the last reopen or stop was given up, until it is put away. */
  let reopenError = $state<string | null>(null);

  async function reopen(key: string) {
    reopenError = null;
    const session = byKey(key);
    if (session === null) return;
    const name = closingName(session);
    if (!(await reopenOtherWay(key)) && byKey(key) !== null)
      reopenError = `${name} did not stop in time, so it was not reopened. It goes on as it was.`;
  }

  function reopenCancel() {
    reopenAsk = null;
    nav?.focus();
  }

  /** The conversation held where it went back is kept as it is by a
      message sent from there: the keyboard goes to its composer for one,
      and nothing is reopened. */
  function reopenWriteFirst() {
    const ask = reopenAsk;
    reopenAsk = null;
    if (ask !== null) choose(ask.key);
  }

  // The question goes with its session.
  $effect(() => {
    if (reopenAsk !== null && byKey(reopenAsk.key) === null) untrack(() => (reopenAsk = null));
  });

  /** The question about reopening a session, while it is up. */
  let reopenQuestion = $derived.by(() => {
    if (reopenAsk === null) return null;
    const session = byKey(reopenAsk.key);
    if (session === null) return null;
    const name = closingName(session);
    const ends = reopenEnds(session);
    return {
      question:
        reopenAsk.to === "integrated" ? `Reopen ${name} as a conversation?` : `Reopen ${name} in a terminal?`,
      detail: [
        ...(midTurn(session)
          ? [
              `${harnessLabel(session.agent)} is in the middle of a turn. Reopening stops it there, and the conversation goes on from where it stopped.`,
            ]
          : []),
        ...(ends.length > 0 ? [`Reopening ends ${listed(ends)}.`] : []),
        ...(reopenAsk.held ? [bringsBack(session.agent)] : []),
      ].join(" "),
    };
  });


  function openMenu() {
    menuOpen = !menuOpen;
    sortOpen = false;
    projectMenu = null;
    sessionMenu = null;
    menuAt = 0;
    nav?.focus();
  }

  /** An item runs and the menu closes behind it. */
  function fromMenu(item: MenuItem) {
    if (item.disabled) return;
    menuOpen = false;
    item.run();
  }

  /** The projects the header's + can start in, on the chosen computer. */
  const startPaths = $derived(machine
    ? [...split.active, ...split.inactive].map(p => p.path).filter(startsIn)
    : workspace.open.map(p => p.path).filter(p => (!machines.length || !hostOf(p)) && startsIn(p))
      .sort((a, b) => (lastUsed(b) ?? 0) - (lastUsed(a) ?? 0)));
  function newFromHead() {
    if (!isReady() || !startPaths.length) return;
    // The project on screen is filled in where it is one of them.
    const here = projectForNew();
    const path = here !== null && startPaths.includes(here) ? here : null;
    if (!machines.length) return openNew(path);
    if (startPaths.length === 1) void offer(startPaths[0]);
    else openNew(path, { paths: startPaths, prepare: ensureProject });
  }

  /** What the sessions a session started are doing, in words, each counted
      once: how many run, how many ask for a permission, and how many are
      done, by a turn that is over as much as by having ended. */
  /** The run a team's lead leads, once read. */
  function leadRunOf(session: Session) {
    if (session.team === null || !switches.agents) return null;
    const run = runs.of[session.key];
    return run != null && run.run.lead === session.token ? run : null;
  }

  function startedWords(kids: Session[]): string {
    // One whose line stands in its place is off the count already.
    const { running, asking, done } = startedCounts(kids.filter(kid => lineOf(`session:${kid.key}`) === null));
    return [
      running > 0 ? `${running} running` : null,
      asking > 0 ? `${asking} asking` : null,
      done > 0 ? `${done} done` : null,
    ]
      .filter((part) => part !== null)
      .join(", ");
  }

  /** What the sessions a starter started did that it has not heard, and how
      it hears of them, for the pointer resting on its line: the row itself
      says nothing of it, being the starter's to hear. Your next message
      tells it only where Chord gives it the note: running integrated, or
      with hooks. */
  function newsTitle(starter: Session, news: Session[]): string {
    const what = (kid: Session) =>
      !isLive(kid) ? "ended" : kid.needs === "permission" ? "is asking" : "stopped";
    const told = starter.kind === "integrated" || (capsOf(starter.agent).heard && isInstalled(starter.project));
    const hears = `It hears on its next wait${told ? ", or with your next message" : ""}.`;
    const held = wakeHeld(starter);
    const woken = wakesSpent(starter)
      ? ` Chord has woken it ${WAKES_MAX} times in a row, and wakes it again only after a turn it did not start, such as one of yours.`
      : starter.kind === "terminal" && drafting(starter.key)
        ? " Chord does not wake it while keys of yours are on its line: it waits until you send a line or clear it with Ctrl+C."
        : held === "cold"
          ? ` Chord tells it in one message once the others it started are done, or ${COLD_MOST / 60_000} minutes after the first of these stopped.`
          : held === "gathering"
            ? " Chord tells it shortly, with any of the others that stop meanwhile."
            : "";
    return `${shownName(starter)} has not heard: ${news.map((kid) => `${shownName(kid)} ${what(kid)}`).join(", ")}. ${hears}${woken}`;
  }

  function wokenName(by: Woken["by"][number]): string {
    const row = byKey(by.key);
    return row === null ? by.name : shownName(row);
  }

  /** What the sessions a starter was woken for did, for the pointer resting
      on its line. The row itself says nothing of it: that was the starter's
      to hear. */
  function wokenTitle(starter: Session, woken: Woken): string {
    const what = (by: Woken["by"][number]) =>
      `${wokenName(by)} ${by.rest === "ended" ? "ended" : by.rest === "permission" ? "asked for permission" : "stopped"}`;
    const list = woken.by.map(what);
    const said = list.length === 1 ? list[0] : `${list.slice(0, -1).join(", ")} and ${list.at(-1)}`;
    return `${shownName(starter)} was idle, so Chord sent it what happened: ${said}.`;
  }

  /** Whether a session's started sessions are folded into dots on its own
      row rather than hanging under it. Open is how a parent starts; a fold
      is kept across a restart. */
  function isCollapsed(session: Session): boolean {
    return isStartedFolded(session);
  }

  function toggleKids(session: Session) {
    setStartedFolded(session, !isStartedFolded(session));
  }

  /** Whether a session runs under another account than its project's,
      once there are accounts to tell apart. */
  function otherAccount(session: Session): boolean {
    return hasAccounts() && session.account !== accountOf(session.project);
  }

  /** A row under a project's name: a session, live or left from the last
      quit, or a past session of the project on screen, with when it
      was last active. */
  type Entry =
    | { kind: "listed"; id: string; slot: string; item: Listed; at: number }
    | { kind: "session"; id: string; slot: string; session: Session; at: number }
    | { kind: "past"; id: string; slot: string; transcript: HistoryEntry; at: number };

  /** Whether an entry was at rest and was only opened since, and then
      whether it stood for calling the user. */
  function openedOnly(entry: Entry) {
    if (entry.kind === "past") return null;
    if (entry.kind === "listed") return entry.item.row.running ? null : onlyOpened({ token: entry.item.row.token }, entry.at);
    return entry.session.working ? null : onlyOpened(entry.session, entry.at);
  }

  /** Whether an entry has something running behind it, or ran this time.
      Opening one at rest starts its agent, which does not count until
      something is said or done in it. */
  function running(entry: Entry): boolean {
    if (openedOnly(entry) !== null) return false;
    if (entry.kind === "listed") return runsThere(entry.item.row);
    return entry.kind === "session" && entry.session.status !== "dormant";
  }

  function wantsAttention(entry: Entry): boolean {
    const only = openedOnly(entry);
    if (only !== null) return only.stands || calls(entry);
    if (entry.kind === "listed") return needs(entry.item.row);
    return entry.kind === "session" && staysVisible(entry.session);
  }

  /** Whether an entry, or a session drawn under it, asks or is unread. */
  function calls(entry: Entry): boolean {
    if (entry.kind === "listed") return listedCalls(entry.item, heldSession(entry.item));
    return entry.kind === "session" && [entry.session, ...childrenOf(entry.session)].some(asksForUser);
  }

  /** Whether an entry is a session with a session it started that is live,
      asking or waiting to be read: its rail stands under it, and goes with
      the row if the row folds. */
  function holdsLive(entry: Entry): boolean {
    if (entry.kind === "listed") return listedHoldsOne(entry.item);
    return entry.kind === "session" && childrenOf(entry.session).some(kid => {
      const only = kid.working ? null : onlyOpened(kid, lastActive(kid));
      return only === null ? staysVisible(kid) : only.stands || asksForUser(kid);
    });
  }

  /** What stands in a row's place once its session was put away or
      stopped: what happened, and the way back. `run` is the way back, null
      where there is none. */
  interface LeftLine {
    said: "Moved to Earlier" | "Moved to Done" | "Stopped";
    name: string;
    height: number;
    /** The session put away, whose row returns in place if it asks. */
    session: Session;
    /** The row a machine lists, for a session drawn as one. */
    listed: Listed | null;
    /** Whether the row stood behind the Earlier fold. */
    tucked: boolean;
    /** A stopped session's place: its starter and its place among that
        one's, and its place among all rows. */
    starter: Session | null;
    under: number;
    at: number;
    /** The rows that stood under a stopped starter, by key. */
    kids: string[];
    run: (() => void) | null;
  }

  /** The lines, by row id. They stand while the pointer or the keyboard
      is in the list, as the order of the rows does. */
  let leftLines = $state<Record<string, LeftLine>>({});
  /** The sessions a stopped starter leaves, by key. They stand under its
      line while it does, so no other row takes its place, and as rows of
      their own once it goes. */
  const underLines = $derived(new Map(Object.entries(leftLines).flatMap(([id, line]) =>
    line.said === "Stopped" && lineOf(id) !== null ? line.kids.map(key => [key, line.session] as const) : [])));
  /** What a screen reader hears of the last one. */
  let leftSaid = $state("");
  /** When a line's button was last pressed, so the second press of a
      double click does not land on the row that came back. */
  let wentBackAt = 0;

  function lineOf(id: string): LeftLine | null {
    const line = leftLines[id];
    if (line === undefined) return null;
    if (line.said === "Stopped")
      return sessions.all.some(row => sameSession(row, line.session)) ? null : line;
    const active = line.listed === null ? (knownActive(line.session) ?? 0) : activeAt(view.listed.get(id)?.row ?? line.listed.row);
    const calls = line.listed === null ? asksForUser(line.session) : needs(view.listed.get(id)?.row ?? line.listed.row);
    return inEarlier(line.session, active) && !calls && !awaitsAnswer(line.session) && !childrenOf(line.session).some(asksForUser) ? line : null;
  }

  /** Whether two rows are of one session, as the row that resumes a
      stopped one and the one it had are. */
  const sameSession = (a: Session, b: Session) => a.token === b.token || (a.id !== null && a.id === b.id);

  /** The stopped sessions whose lines stand under `starter`, or with none
      under the project's name. */
  function stoppedLines(starter: Session | null, project: string | null = null): LeftLine[] {
    return Object.entries(leftLines).flatMap(([id, line]) =>
      line.said === "Stopped" && (starter === null ? line.starter === null : line.starter !== null && sameSession(line.starter, starter)) && (project === null || pathsOf(project).includes(line.session.project)) &&
      lineOf(id) !== null ? [line] : []);
  }

  /** The conversations whose line still stands in for their past row. */
  const linesFor = $derived(new Set(Object.entries(leftLines).flatMap(([row, line]) => lineOf(row) !== null ? [line.session.id] : [])));
  const lineStands = (id: string | null) => id !== null && linesFor.has(id);

  function leaveLine(id: string, line: LeftLine) {
    leftSaid = `${line.name}: ${line.said}`;
    // With neither the pointer nor the keyboard here, there is no line to
    // come back to.
    if (holding) leftLines[id] = line;
    else letGo(line);
  }

  /** Words left in a stopped session nothing was said to go to the next new
      session in its project, once no line can resume it. */
  function letGo(line: LeftLine) {
    if (line.said === "Stopped") keepForNext(line.session.key, line.session.project);
  }

  function settleLines() {
    const lines = Object.values(leftLines);
    if (lines.length === 0) return;
    leftLines = {};
    lines.forEach(letGo);
  }

  /** Gives the list the keyboard with the cursor on this row, so Enter is
      its line's way back. Whether the keyboard walks the rows stays as it
      was: the lines a click left still go with the pointer. */
  function keysTo(id: string) {
    const was = walking;
    cursor = id;
    nav?.focus({ preventScroll: true });
    walking = was;
  }

  /** A started session's row goes at once where its line takes its place,
      and fades where nothing does. */
  function kidFade(node: Element, key: string) {
    return lineOf(`session:${key}`) !== null ? { duration: 0 } : rowFade(node);
  }

  function goBack(id: string) {
    const line = lineOf(id);
    if (line === null || line.run === null) return;
    wentBackAt = performance.now();
    delete leftLines[id];
    line.run();
    leftSaid = line.said === "Stopped" ? `${line.name}: resumed` : `${line.name}: back where it was`;
    nav?.focus({ preventScroll: true });
  }

  /** The second click of a double click on a line's button would land on
      the row that came back, and open it. */
  function onSecondClick(e: MouseEvent) {
    if (e.detail < 2 || performance.now() - wentBackAt > 600) return;
    e.preventDefault();
    e.stopPropagation();
  }

  function rowHeight(id: string): number {
    return nav?.querySelector<HTMLElement>(`[data-row="${CSS.escape(id)}"]`)?.getBoundingClientRect().height ?? 0;
  }

  // The lines go once neither the pointer nor the keyboard is in the list,
  // when it folds or shows another machine, and on typing to an agent.
  $effect(() => {
    if (!holding || folded) untrack(settleLines);
  });
  let pickedThen = untrack(() => picked);
  $effect(() => {
    if (picked === pickedThen) return;
    pickedThen = picked;
    untrack(settleLines);
  });
  $effect(() => {
    const typed = (e: KeyboardEvent) => {
      const at = e.target instanceof Element ? e.target : null;
      if (at?.closest('[data-pane="agent"], [data-testid="quick-chats-window"]') && !["Shift", "Control", "Alt", "Meta"].includes(e.key)) settleLines();
    };
    window.addEventListener("keydown", typed, true);
    return () => window.removeEventListener("keydown", typed, true);
  });

  /** The past sessions of each project in use, latest first, and how many
      of its sessions this window does not list. */
  const pasts = $derived(new Map(split.active.map(({ path }) => {
    const { own, outside } = pastIn(path);
    const entries = own.map((transcript): Entry => {
      const id = `past:${transcript.id}`;
      return { kind: "past", id, slot: id, transcript, at: turnAt(transcript) };
    });
    return [path, { entries: entries.sort((a, b) => b.at - a.at), outside: outside.length }];
  })));
  const outsideOf = (path: string) => pasts.get(path)?.outside ?? 0;

  /** The slot each session's row was first drawn in, by token. A session
      keeps it as its row changes kind, so the row is not drawn anew: a past
      session opened, or one a machine lists that this window holds. */
  const slots = new Map<string, string>();

  function slotFor(path: string, id: string, token: string, from: string | null): string {
    let slot = slots.get(token);
    if (slot === undefined) {
      const past = `past:${from}`;
      slot = from !== null && shownRows.get(path)?.includes(past) ? past : id;
      slots.set(token, slot);
    }
    return slot;
  }

  /** What stands under a project's name: its sessions, latest active
      first, running or not, and its past sessions behind the Earlier fold.
      Once there are more than a few quiet rows, the tail of them stands
      there too, and so does a quiet row last active longer ago than the
      yellow window, whatever their number. A quiet row that is unread never
      goes behind the fold, nor does one with a session it started that is
      live, asking or unread: it stands, and counts toward the quiet rows
      that stand. A session the user moved into Earlier stands there,
      running or not, until it is active again. Opening a row changes none
      of this. While the order holds, every row behind the fold stays there:
      one that calls for the user says so on its row, or on the fold's line
      while that is closed, and comes out once the order settles. A row at
      rest that starts working brings no other out in its place. A quiet row
      left from the last quit with no time yet is drawn once its project's
      history gives it one, so it is never placed by when it was made. */
  function bodyOf(path: string): { entries: Entry[]; tail: Entry[] } {
    const stopped = stoppedLines(null, path).map(line => line.session);
    const wanted = byActivity([...localRows(path), ...stopped]).flatMap((session): Entry[] => {
      const id = `session:${session.key}`;
      const entry: Entry = { kind: "session", id, slot: slotFor(path, id, session.token, session.resumedFrom), session, at: lastActive(session) };
      return awaitingTime(session) && !wantsAttention(entry) && !holdsLive(entry) ? [] : [entry];
    });
    for (const item of machineRows(path)) {
      if (startingThere[item.row.token]) continue;
      if (localTokens.has(item.row.token) && continuing.arrived[item.row.token]) continue;
      wanted.push({ kind: "listed", id: item.id, slot: slotFor(path, item.id, item.row.token, null), item, at: activeAt(item.row) });
    }
    for (const entry of pasts.get(path)?.entries ?? [])
      if (entry.kind === "past" && !lineStands(entry.transcript.id)) wanted.push(entry);
    wanted.sort((a, b) => b.at - a.at);
    const bySlot = new Map<string, Entry>();
    for (const entry of wanted) {
      // Two rows never share a slot: the second takes one of its own.
      const own = bySlot.has(entry.slot) ? { ...entry, slot: `${entry.slot}:${entry.id}` } : entry;
      bySlot.set(own.slot, own);
    }
    const order = held(shownRows.get(path) ?? [], [...bySlot.keys()]);
    shownRows.set(path, order);
    const before = shownTails.get(path);
    const moved = (entry: Entry) => entry.kind === "past" || movedAway(entry);
    const folded = foldedStill(path, bySlot, moved);
    const out = splitEarlier(order.map(slot => bySlot.get(slot)!), now, entry => {
      const live = running(entry);
      const line = lineOf(entry.id) !== null;
      const keep = line || wantsAttention(entry) || holdsLive(entry);
      const away = moved(entry);
      const was = holding && !line ? before?.get(entry.slot) : undefined;
      // Taken out of Earlier by hand, it leaves at once.
      const takenOut = was !== undefined && was.moved && !away && !calls(entry) && entry.at <= was.at;
      return {
        at: entry.at,
        live,
        keep,
        moved: away || (was !== undefined && !takenOut) || (folded.has(entry.slot) && !live && !keep),
      };
    });
    shownTails.set(path, new Map(out.tail.map(entry => [entry.slot, { at: entry.at, moved: moved(entry) }])));
    const atRest = (entries: Entry[]) => new Set(entries.filter(entry => !running(entry) && !moved(entry)).map(entry => entry.slot));
    shownRest.set(path, { standing: atRest(out.entries), folded: atRest(out.tail) });
    return out;
  }

  /** The rows that stay behind a project's Earlier whatever the number
      standing. Once a row at rest starts working, those are all the rows
      folded then, so none takes its place. A standing row put away or gone
      leaves a place that the next one takes. */
  function foldedStill(path: string, bySlot: Map<string, Entry>, moved: (entry: Entry) => boolean): Set<string> {
    const rest = shownRest.get(path);
    const gone = (slot: string) => { const entry = bySlot.get(slot); return entry === undefined || moved(entry); };
    const works = (slot: string) => { const entry = bySlot.get(slot); return entry !== undefined && running(entry); };
    let folded = staysFolded.get(path) ?? new Set<string>();
    if (rest !== undefined) {
      if ([...rest.standing].some(gone)) folded = new Set();
      else if ([...rest.standing, ...rest.folded].some(works)) folded = rest.folded;
    }
    folded = new Set([...folded].filter(slot => !works(slot)));
    staysFolded.set(path, folded);
    return folded;
  }

  /** What the sessions behind a closed Earlier line ask of the user. */
  function foldCalls(tail: Entry[]) {
    const activity: ProjectActivity[] = [];
    const add = (asking: boolean, unread: boolean) => activity.push({ asking, unread, working: false, recent: false, earlier: true });
    for (const entry of tail) {
      if (!calls(entry)) continue;
      if (entry.kind === "session")
        for (const session of [entry.session, ...childrenOf(entry.session)]) add(session.needs !== null || isAsking(session), session.unread);
      else if (entry.kind === "listed") {
        const live = heldSession(entry.item);
        const asks = live !== undefined && isLive(live) ? live : null;
        add(entry.item.row.waits != null || (asks !== null && (asks.needs !== null || isAsking(asks))), entry.item.row.unread || asks?.unread === true);
        for (const { row } of entry.item.children) add(row.waits != null, row.unread);
      }
    }
    const { dot, waiting, asking, unread } = projectSummary(activity);
    return { dot, waiting, title: [asking && (asking === 1 ? "1 asks" : `${asking} ask`), unread && `${unread} done`].filter(Boolean).join(", ") };
  }

  /** Whether an entry is a session the user moved into Earlier and that
      stands there now. */
  function movedAway(entry: Entry): boolean {
    const line = lineOf(entry.id);
    if (line !== null) return line.tucked;
    if (entry.kind === "listed") return listedInEarlier(entry.item, heldSession(entry.item));
    return entry.kind === "session" && standsInEarlier(entry.session, childrenOf(entry.session));
  }

  /** Whether an entry is in Earlier whatever else the project holds: moved
      there, or quiet and past the age for it. A row folded only because
      the list is long is not, as others then stand above the fold. */
  function restsInEarlier(entry: Entry): boolean {
    if (movedAway(entry)) return true;
    return !running(entry) && !wantsAttention(entry) && !holdsLive(entry) && recency(entry.at, now) === "old";
  }

  /** Where a session's × puts it: in Earlier, or for a finished session
      another started, in Done under its starter. Null where the row has no
      ×: behind a fold already, while it or a session it started asks, for
      a started session still at work, which its starter waits on, and for
      one under its stopped starter's line, where no Done stands. */
  function leavesTo(session: Session, tucked: boolean): "Earlier" | "Done" | null {
    if (tucked || underLines.has(session.key) || isStopping(session.key) || awaitsAnswer(session) || childrenOf(session).some(awaitsAnswer)) return null;
    if (parentOf(session) === null) return "Earlier";
    return isDone(session) ? "Done" : null;
  }

  /** Where a listed row's × puts the session this window holds for it. */
  function listedLeavesTo(item: Listed): "Earlier" | null {
    const session = heldSession(item);
    if (!session || !isLive(session) || item.row.starter || parentOf(session)) return null;
    if (item.row.waits != null || item.children.some(child => child.row.waits != null) || tuckedRow(item.id)) return null;
    return leavesTo(session, false) === "Earlier" ? "Earlier" : null;
  }

  /** Puts a session away, working or not, and leaves a line in its place
      with the way back. Doing so counts as having read it, and the sessions
      it started with it. Nothing stops. */
  function leave(session: Session, to: "Earlier" | "Done", listed: Listed | null = null) {
    const id = listed?.id ?? `session:${session.key}`;
    const height = rowHeight(id);
    // One this window holds unread tells its machine itself.
    const read = (listed ? [listed, ...listed.children] : []).filter(item => item.row.unread && !heldSession(item)?.unread);
    for (const item of read) void setRead(item, true);
    const back = setAside(session);
    leaveLine(id, {
      said: `Moved to ${to}`, name: shownName(session), height, session, listed, tucked: false,
      starter: null, under: 0, at: 0, kids: [],
      run: () => {
        back();
        for (const item of read) void setRead(item, false);
      },
    });
    if (holding) keysTo(id);
  }

  /** What stands under a project, and whether its rows and their order are
      those last drawn, only what they say having changed. */
  type Body = ReturnType<typeof bodyOf> & { held: boolean };

  /** The bodies and the entries last drawn, by project and by row id. */
  let shownBodies = new Map<string, Body>();
  let shownEntries = new Map<string, Entry>();

  /** Count each row once. A starter's breathing dot can reflect its
      children's work, so only its own turn contributes here. */
  function summaryOf(path: string) {
    const activity: ProjectActivity[] = [];
    function add(session: Session, earlier: boolean) {
      activity.push({
        earlier,
        asking: isAsking(session) || asksForTrust(session.token) || waitsOn(session) !== null,
        unread: session.unread,
        working: session.working,
        recent: recency(activeShown(session, now), now) === "recent",
      });
    }
    function addAway(one: ElsewhereSession, earlier: boolean) {
      const live = liveOf(one.token);
      if (live) return add(live, earlier);
      activity.push({
        earlier,
        asking: continuing.waiting.some(run => run.token === one.token),
        unread: false,
        working: one.turn === "running",
        recent: recency(lastThere(one) ?? 0, now) === "recent",
      });
    }
    for (const session of localRows(path)) {
      const earlier = restsInEarlier({ kind: "session", id: `session:${session.key}`, slot: "", session, at: lastActive(session) });
      const went = wentThere(session);
      if (went) addAway(went, earlier);
      else add(session, earlier);
      for (const child of childrenOf(session)) add(child, earlier);
    }
    // Past rows are not counted one by one. Their latest matters,
    // including older transcripts outside Earlier, but never Done.
    let latest: number | null = null;
    for (const entry of everyPast(path)) {
      if (pastStarter(path, entry.id) === null) latest = Math.max(latest ?? 0, turnAt(entry));
    }
    if (latest !== null) {
      const age = recency(latest, now);
      activity.push({ asking: false, unread: false, working: false, recent: age === "recent", earlier: age === "old" });
    }
    for (const one of waitingHere(path)) addAway(one, false);
    function addListed(item: Listed, earlier: boolean) {
      const row = item.row;
      activity.push({ asking: !!row.waits, unread: row.unread, working: !!row.running, recent: recency(activeAt(row), now) === "recent", earlier });
      for (const child of item.children) addListed(child, earlier);
    }
    for (const item of machineRows(path)) {
      addListed(item, restsInEarlier({ kind: "listed", id: item.id, slot: "", item, at: activeAt(item.row) }));
    }
    const summary = projectSummary(activity);
    const { asking, unread, working } = summary;
    const state = activity.length === 0 ? "No sessions" : [
      asking && (asking === 1 ? "1 asks" : `${asking} ask`),
      unread && `${unread} done`,
      working && `${working} working`,
    ].filter(Boolean).join(", ") || "At rest";
    const host = hostOf(path);
    const target = owner(path);
    const offline = host !== null && (target ? target.state !== "online" : offFor(path) !== null);
    const title = offline ? `Can't reach ${machineName(host)}, ${state} when last seen` : state;
    return { ...summary, title, offline };
  }

  /** What stands under each project drawn, worked out once per change for
      the keyboard's rows and the template alike. A project whose rows have
      not changed keeps the very rows it was drawn with, so a change in one
      project redraws and measures that project alone. */
  let bodies = $derived.by(() => {
    const out = new Map<string, Body>();
    const was = shownEntries;
    shownEntries = new Map();
    const keep = (path: string) => {
      const fresh = bodyOf(path);
      const entries = fresh.entries.map(reuse(was));
      const tail = fresh.tail.map(reuse(was));
      const prev = shownBodies.get(path);
      out.set(
        path,
        prev !== undefined && sameList(prev.entries, entries) && sameList(prev.tail, tail)
          ? prev
          : { entries, tail, held: prev !== undefined && sameIds(prev.entries, entries) && sameIds(prev.tail, tail) },
      );
    };
    for (const project of split.active) keep(project.path);
    shownBodies = out;
    return out;
  });


  /** The entry already drawn for a row when it says the same. */
  function reuse(was: Map<string, Entry>) {
    return (entry: Entry): Entry => {
      const prev = was.get(entry.id);
      const same =
        prev !== undefined &&
        prev.at === entry.at &&
        prev.slot === entry.slot &&
        (prev.kind === "session"
          ? entry.kind === "session" && prev.session === entry.session
          : prev.kind === "past" && entry.kind === "past" && prev.transcript === entry.transcript);
      const kept = same ? prev : entry;
      shownEntries.set(kept.id, kept);
      return kept;
    };
  }

  const NO_BODY: Body = { entries: [], tail: [], held: false };

  function toggle(id: string) {
    opened[id] = !opened[id];
  }

  /**
   * Every row the keyboard can land on, in the order the pane shows them.
   * The pane is one tab stop with a cursor inside it, like the file tree:
   * Up and Down move the cursor, Enter does what a click on the row does.
   */
  interface Row {
    id: string;
    run: () => void;
    moveHere?: () => void;
    parent?: string;
    expanded?: boolean;
    toggle?: () => void;
  }

  /** A clone takes a place in the same order as its project, without
      asking for sessions or folding a folder that does not exist yet. */
  const projectSlots = $derived.by(() => {
    const projects = split.active.map(project => ({ path: project.path, project, clone: null }));
    if (!clones.rows.length) return projects;
    const pending = clones.rows.filter(({ job }) => view.includes(hostOf(job.project)) && (job.state !== "complete" || !workspace.open.some(p => p.path === job.project)));
    const dates = new Map([...shownPlaces, ...pending.map(row => [row.job.project, row.at] as const)]);
    const paths = projects.map(item => item.path);
    const wanted = sortProjects([...new Set([...paths, ...pending.map(row => row.job.project)])], layout.projectSort, dates);
    const order = new Map(steady(paths, wanted).map((path, at) => [path, at]));
    return [...projects, ...pending.map(clone => ({ path: clone.job.project, project: null, clone }))]
      .sort((a, b) => order.get(a.path)! - order.get(b.path)!);
  });

  function cloneAction(row: CloneRow) {
    const { job } = row;
    const reach = reachOf(job.path);
    if (reach) return { label: REACH_ACTION[reach.action], run: () => actOnReach(reach) };
    if (job.state === "failed") return { label: "Try again", run: () => void retryClone(job) };
    if (job.state === "complete" && row.error) {
      return { label: "Open", run: async () => {
        if (await openPath(job.project)) dismissClone(job.id);
      } };
    }
    if (job.state === "running" && !offFor(job.path)) return { label: "Cancel", run: () => void cancelClone(job) };
    return null;
  }

  /** Every row but the subagents', in the order the pane shows them. */
  let walk = $derived.by(() => {
    const out: Row[] = [
      { id: "sort", run: openSort },
      { id: "menu", run: openMenu },
      { id: "go", run: openGoTo },
      { id: "new", run: newFromHead },
    ];
    if (machines.length) out.push({ id: "machines", run: () => picker?.activate() });
    for (const { path, clone } of projectSlots) {
      if (clone) {
        const action = cloneAction(clone);
        const id = clone.job.id;
        if (action) out.push({ id: `clone:${id}`, run: action.run });
        if (clone.job.state === "failed" || (clone.job.state === "complete" && clone.error))
          out.push({ id: `dismiss:${id}`, run: () => dismissClone(id) });
        continue;
      }
      const id = `project:${path}`;
      const expanded = !projectFolded(path);
      out.push({ id, run: () => pickProject(path), expanded, toggle: () => foldProjects([path], expanded) });
      if (!expanded) continue;
      // The quiet line of a machine out of reach is a stop of its own, so
      // Try now and Connect are in the keyboard's reach.
      const reach = reachOf(path);
      if (reach !== null) out.push({ id: `reach:${path}`, parent: id, run: () => actOnReach(reach) });
      out.push(...body(path));
    }
    for (const path of workspace.leftover) out.push({ id: `leftover:${path}`, run: () => removeLeftover(path) });
    if (split.inactive.length > 0) {
      out.push({ id: "inactive", expanded: !!opened.inactive, run: () => toggle("inactive") });
      if (opened.inactive) {
        for (const project of idle) {
          const path = project.path;
          out.push({ id: `idle:${path}`, parent: "inactive", run: () => void wake(path) });
        }
        if (idle.length < split.inactive.length) out.push({ id: "idle-more", parent: "inactive", run: () => toggle("idle-more") });
      }
    }
    if (alone.length > 0) {
      out.push({ id: "waits", expanded: waitsOpen, run: () => (opened.waits = !waitsOpen) });
      if (waitsOpen)
        for (const one of alone) out.push({ id: `away:${one.session.token}`, parent: "waits", run: () => pickAway(null, one.session) });
    }
    return out;
  });

  /** The runs of continuing that wait on the user with no project in use
      to be shown under, in the fold of their own at the foot. */
  let alone = $derived(waitingAlone().filter(one => !listedTokens.has(one.session.token)));
  /** That fold stands open until the user closes it, and once it empties
      it opens again for the next run that waits. */
  let waitsOpen = $derived(opened.waits ?? true);

  $effect(() => {
    if (alone.length === 0) delete opened.waits;
  });

  /** The projects drawn in use, which a run that waits is shown under; a
      run of one under Inactive goes in the fold at the foot. */
  $effect(() => {
    const paths = split.active.map((project) => project.path);
    if (!sameList(paths, away.inUse)) away.inUse = paths;
  });

  /** Every row, a session's subagents right under it. */
  let rows = $derived.by(() => {
    const out: Row[] = [];
    for (const row of walk) {
      out.push(row);
      if (!row.id.startsWith("session:")) continue;
      const key = row.id.slice("session:".length);
      for (const one of subGroups.get(key) ?? []) out.push({ id: subId(key, one.call), parent: row.id, run: () => openSubagent(key, one) });
    }
    return out;
  });

  /** A subagent's row id: its session's key and the call that started it. */
  function subId(key: string, call: string): string {
    return `sub:${key}\n${call}`;
  }

  /** The session a subagent's row hangs under, by its row id. */
  function subOwner(id: string): string | null {
    if (!id.startsWith("sub:")) return null;
    const cut = id.indexOf("\n");
    return cut === -1 ? null : id.slice("sub:".length, cut);
  }

  /** A session's subagents as its conversation has them. Only an
      integrated session's of a harness that says what its subagents do
      are known: a terminal's hooks do not say enough. */
  function liveSubagents(session: Session): Subagent[] {
    if (session.kind !== "integrated" || !capsOf(session.agent).knowsSubagents || !isLive(session)) return [];
    const link = linkOf(session.key);
    return link === null ? [] : subagentsOf(link.conversation);
  }

  /** The row the pointer is on, by its row id, while it is in the pane. */
  let pointed = $state<string | null>(null);

  function onPointerover(e: PointerEvent) {
    pointed = (e.target as HTMLElement).closest<HTMLElement>("[data-row]")?.dataset.row ?? null;
  }

  /** The subagents each session's rows show last drawn, by its key. */
  const shownSubs = new Map<string, Subagent[]>();

  /** Where the pointer and the keyboard are in the order of the rows: a
      subagent's row counts as just under its session's. */
  function anchors(): number[] {
    const at = (id: string | null): number | null => {
      if (id === null) return null;
      const owner = subOwner(id);
      const index = walk.findIndex((row) => row.id === (owner === null ? id : `session:${owner}`));
      return index === -1 ? null : owner === null ? index : index + 0.5;
    };
    const keys = walking ? (cursor ?? (sessions.active === null ? null : `session:${sessions.active}`)) : null;
    return [at(keys), pointerIn ? at(pointed) : null].filter((index) => index !== null);
  }

  /**
   * The subagents each session's rows show, by its key. They come and go
   * as the conversations say, except where that would move the row under
   * the pointer or the keyboard's place: a session's rows above either
   * keep what they show until both have moved off or away. Kept, a row
   * that has gone stays, its subagent as done, and one that has come
   * waits, while each row kept shows its subagent as it now stands.
   */
  let subGroups = $derived.by(() => {
    const held = anchors();
    const out = new Map<string, Subagent[]>();
    for (const [index, row] of walk.entries()) {
      if (!row.id.startsWith("session:")) continue;
      const key = row.id.slice("session:".length);
      const session = byKey(key);
      const live = session === null ? [] : liveSubagents(session);
      const before = shownSubs.get(key) ?? [];
      const drawn = held.some((at) => at > index) ? kept(before, live) : live;
      if (drawn.length > 0) out.set(key, drawn);
    }
    shownSubs.clear();
    for (const [key, drawn] of out) shownSubs.set(key, drawn);
    return out;
  });

  /** The rows drawn before, each with its subagent as it now stands, or
      as done once it has gone. */
  function kept(before: Subagent[], live: Subagent[]): Subagent[] {
    const now = new Map(live.map((one) => [one.call, one]));
    return before.map(
      (one) => now.get(one.call) ?? (one.state === "running" || one.state === "asking" ? { ...one, state: "done" } : one),
    );
  }

  /** Picking a subagent's row opens its own conversation where it has
      one, read only over its session's; else its session at the call that
      started it, the call open and marked. */
  function openSubagent(key: string, one: Subagent) {
    const session = byKey(key);
    const thread = session !== null && capsOf(session.agent).subagentThreads ? one.thread : null;
    if (!goTo(key)) return;
    if (thread !== null) openSubagentThread({ key, call: one.call, thread });
    else {
      closeSubagentThread();
      showCall(key, one.call);
    }
    focusPane("agent");
  }

  /** What a screen reader is told of subagents as they start, politely:
      each session's starts gathered over a moment and said in one line,
      each subagent once, and none whose call was made before the pane
      came, as those read from what a conversation said before were. */
  let subagentSaidNow = $state("");
  const toldOf = new Set<string>();
  const cameAt = Date.now();
  /** How long starts are gathered before they are said. */
  const GATHER_MS = 1500;
  /** The starts gathered, by session, with the session's name and what
      each was asked. */
  let gathered = new Map<string, { name: string; about: (string | null)[] }>();
  let gathering: ReturnType<typeof setTimeout> | null = null;

  // The session on screen has shown where its goal stands, so its row's
  // note waits for the next change.
  $effect(() => {
    const session = sessions.all.find((one) => one.key === sessions.active);
    if (session !== undefined) sawGoal(session.key, goalOf(session.project, session.id));
  });

  $effect(() => {
    for (const session of sessions.all)
      for (const one of liveSubagents(session)) {
        if (toldOf.has(one.call)) continue;
        if (one.began < cameAt) {
          toldOf.add(one.call);
          continue;
        }
        // What it was asked is said once the call says it.
        if (one.about === null && one.state === "running") continue;
        toldOf.add(one.call);
        if (one.state === "running" || one.state === "asking") untrack(() => gather(session, one.about));
      }
  });

  $effect(() => () => {
    if (gathering !== null) clearTimeout(gathering);
  });

  function gather(session: Session, about: string | null) {
    const held = gathered.get(session.key) ?? { name: shownName(session), about: [] };
    held.about.push(about === null ? null : shown(about));
    gathered.set(session.key, held);
    gathering ??= setTimeout(sayGathered, GATHER_MS);
  }

  function sayGathered() {
    gathering = null;
    const lines = [...gathered.values()].map(({ name, about }) =>
      about.length === 1
        ? `${name} started a subagent${about[0] === null ? "" : ` for ${about[0]}`}.`
        : `${name} started ${about.length} subagents.`,
    );
    gathered = new Map();
    const text = lines.join(" ");
    if (subagentSaidNow !== text) subagentSaidNow = text;
    else {
      subagentSaidNow = "";
      queueMicrotask(() => (subagentSaidNow = text));
    }
  }

  /** A starter's finished sessions, but for one whose line still stands in
      its place. */
  function doneUnder(starter: Session | HistoryEntry) {
    return finishedBy(starter).filter(child =>
      "session" in child ? lineOf(`session:${child.session.key}`) === null : !lineStands(child.transcript.id));
  }

  function finishedUnder(entry: Entry) {
    if (entry.kind === "listed") return [];
    return doneUnder(entry.kind === "session" ? entry.session : entry.transcript);
  }

  function openFinished(child: FinishedChild) {
    if ("session" in child) choose(child.session.key);
    else resume(child.path, child.transcript);
  }

  /** A project's rows in the order drawn: its sessions, each with the
      sessions it started under it, the quiet rows, the fold of the rest
      of them and, while it is open, those rows under it and the way to the
      sessions this window does not list. */
  function body(path: string): Row[] {
    const out: Row[] = [];
    const { entries, tail } = bodies.get(path) ?? NO_BODY;
    const project = `project:${path}`;
    function walkListed(item: Listed, parent: string) {
      const expanded = item.children.length ? !opened[item.id] : undefined;
      out.push({ id: item.id, parent, run: () => inPane(() => openListed(item)), expanded, toggle: () => toggle(item.id),
        moveHere: !item.row.starter && !moving(item.row.token) && item.machine.state === "online" ? () => {
          openListed(item, true);
          void moveHere(item.row.token);
        } : undefined });
      if (expanded) for (const child of item.children) walkListed(child, item.id);
    }
    function walkKids(session: Session, parent: string) {
      if (isCollapsed(session)) return;
      for (const kid of childrenOf(session)) {
        const id = `session:${kid.key}`;
        out.push({ id, parent, run: () => (lineOf(id) !== null ? goBack(id) : choose(kid.key)) });
      }
    }
    const walkEntry = (entry: Entry, parent: string) => {
      if (lineOf(entry.id) !== null) {
        out.push({ id: entry.id, parent, run: () => goBack(entry.id) });
        if (entry.kind === "session" && lineOf(entry.id)?.said === "Stopped") walkKids(entry.session, entry.id);
        return;
      }
      if (entry.kind === "listed") return walkListed(entry.item, parent);
      if (entry.kind === "past") {
        out.push({ id: entry.id, parent, run: () => resume(path, entry.transcript) });
      } else {
        const session = entry.session;
        const kids = childrenOf(session);
        const expanded = kids.length ? !isCollapsed(session) : undefined;
        out.push({ id: entry.id, parent, run: () => choose(session.key), expanded, toggle: () => toggleKids(session) });
        walkKids(session, entry.id);
      }
      const done = finishedUnder(entry);
      if (!done.length) return;
      const fold = `done:${entry.id}`;
      out.push({ id: fold, parent: entry.id, expanded: !!opened[fold], run: () => toggle(fold) });
      if (opened[fold]) for (const child of done) {
        out.push({ id: `${fold}:${child.id}`, parent: fold, run: () => openFinished(child) });
      }
    };
    for (const entry of entries) walkEntry(entry, project);
    const more = `more:${path}`;
    const outside = outsideOf(path);
    if (tail.length > 0) {
      out.push({ id: more, parent: project, expanded: showsEarlier(path), run: () => toggleEarlier(path) });
      if (showsEarlier(path)) {
        for (const entry of tail) walkEntry(entry, more);
        if (outside > 0) out.push({ id: `earlier:${path}`, parent: more, run: () => openResume(path) });
      }
    } else if (outside > 0) out.push({ id: more, parent: project, run: () => openResume(path) });
    for (const one of waitingHere(path))
      out.push({ id: `away:${one.token}`, parent: project, run: () => pickAway(path, one) });
    return out;
  }

  /** The last request to show a row that came from a pick in the pane. */
  let pickedHere: typeof workspace.reveal = null;
  /** Runs a pick made in the pane, which leaves the list where it is
      scrolled. */
  function inPane<T>(pick: () => T): T {
    const out = pick();
    pickedHere = workspace.reveal;
    return out;
  }

  // A session or project picked anywhere else is scrolled to where it
  // stands, or its project's name while its row is folded away. Nothing
  // unfolds for it.
  $effect(() => {
    const request = workspace.reveal;
    if (!request) return;
    untrack(() => {
      if (machines.length && !request.keepsMachine) revealMachine(request.path);
      if (request === pickedHere) return;
      void tick().then(() => (nav?.querySelector(".session.on, .done-child.on") ?? nav?.querySelector(".marked"))?.scrollIntoView({ block: "nearest" }));
    });
  });
  const activeSession = $derived(sessions.active ? byKey(sessions.active) : null);
  function isShown(item: Listed) {
    return away.open !== null ? away.open === item.row.token && away.listed?.project === item.path
      : activeSession?.token === item.row.token && activeSession.project === item.path;
  }

  /** Only the current home can stand in for the source row. */
  function liveOf(token: string) {
    const moved = movedAwayOf(token);
    if (moved?.deleted) return null;
    return sessions.all.find(session => session.token === token && isLive(session) &&
      (moved ? hostOf(session.project) === movedHost(moved) : hostOf(session.project) !== null)) ?? null;
  }

  /** A pick opens the session on its machine, or shows it where it is
      open already. */
  function pickAway(path: string | null, one: ElsewhereSession, mode: "pick" | "still" = "pick") {
    const live = liveOf(one.token);
    if (live !== null) {
      inPane(() => goTo(live.key));
      focusPane("agent");
      return;
    }
    if (path !== null && workspace.active !== path) inPane(() => bringForward(path));
    showElsewhere(one.token, mode);
    focusPane("agent");
  }

  /** The project whose name carries the mark of what is on screen: the
      one on screen, while no row drawn is. */
  const markedProject = $derived.by(() => {
    if (screenProject === null) return null;
    const drawn = new Set(rows.map(row => row.id));
    const token = away.open ?? activeSession?.token;
    if (token === undefined) return screenProject;
    const shown = drawn.has(`away:${token}`) || [...drawn].some(id => id.startsWith("done:") && id.endsWith(`:${activeSession?.key}`)) ||
      sessions.all.some(session => session.token === token && drawn.has(`session:${session.key}`)) ||
      [...view.listed.values()].some(item => isShown(item) && drawn.has(item.id));
    return shown ? null : screenProject;
  });
  const isMarked = (path: string) => markedProject !== null && (path === markedProject || pathsOf(path).includes(markedProject));

  let cursor = $state<string | null>(null);
  let nav: HTMLDivElement;

  /** The cursor, or where it starts: the session you are in, else the top. */
  let current = $derived.by(() => {
    if (cursor !== null && rows.some((row) => row.id === cursor)) return cursor;
    const listed = view.listed.size && [...view.listed.values()].find(isShown);
    if (listed && rows.some(row => row.id === listed.id)) return listed.id;
    const active = sessions.active === null ? null : `session:${sessions.active}`;
    if (active !== null && rows.some((row) => row.id === active)) return active;
    const project = screenProject === null ? null : `project:${screenProject}`;
    if (project !== null && rows.some((row) => row.id === project)) return project;
    return rows[0]?.id ?? null;
  });

  /** Whether a row stands in its project's tail, behind the Earlier fold. */
  function tuckedRow(id: string): boolean {
    for (const body of bodies.values()) if (body.tail.some((entry) => entry.id === id)) return true;
    return false;
  }

  /** Whether a row's × puts its session away. */
  function putsAway(id: string): boolean {
    if (lineOf(id) !== null) return false;
    const listed = view.listed.get(id);
    if (listed) return listedLeavesTo(listed) !== null;
    const session = id.startsWith("session:") ? byKey(id.slice("session:".length)) : null;
    return session !== null && !wentFromHere(session) && leavesTo(session, tuckedRow(id)) !== null;
  }

  /** What × on the row under the cursor does, and nothing on a row that
      has none. */
  function remove(id: string) {
    if ((id.startsWith("idle:") || id.startsWith("project:")) && !closableProject(id.slice(id.indexOf(":")+1))) return;
    // On a line it only steps to the next row it can put away.
    if (lineOf(id) !== null) {
      const next = rows.slice(rows.findIndex(row => row.id === id) + 1).find(row => putsAway(row.id));
      if (next) moveTo(rows.indexOf(next));
      return;
    }
    const listed = view.listed.get(id);
    if (listed) {
      const session = heldSession(listed);
      if (session && listedLeavesTo(listed)) leave(session, "Earlier", listed);
      return;
    }
    if (id.startsWith("idle:")) {
      void closeProjectAsking(id.slice("idle:".length));
    } else if (id.startsWith("project:")) {
      void closeProjectAsking(id.slice("project:".length));
    } else if (id.startsWith("session:")) {
      const session = byKey(id.slice("session:".length));
      if (session === null) return;
      if (wentFromHere(session)) void closeSessionAsking(session);
      else {
        const to = leavesTo(session, tuckedRow(id));
        if (to) leave(session, to);
      }
    } else if (id.startsWith("reach:")) {
      const reach = reachOf(id.slice("reach:".length));
      if (reach !== null) closeReach(reach);
    }
  }

  /** Whether a row stands for a session that went on on another machine. */
  function wentFromHere(session: Session): boolean {
    return !hostOf(session.project) && movedAwayOf(session.token)?.stage === "done";
  }

  // A question in the pane, about closing a session or a project or about
  // reopening a session the other way, is answered in the pane: when the
  // pane folds, a peek put away above all, or in compact mode goes out of
  // sight by any way at all, the question goes with it, and nothing is
  // closed or reopened.
  $effect(() => {
    if (!(folded || (compact.on && !layout.sessionsPeek))) return;
    untrack(() => {
      if (editor.closing !== null) closingCancel();
      reopenAsk = null;
    });
  });

  /** The question about closing a session or a project, while it is up. */
  let closingStrip = $state<HTMLDivElement | null>(null);

  /** The session as the question names it: what its row reads as, its
      project too where a row in another project reads the same, as a
      started session's row names the project it runs in, and the age its
      row shows where another live row in its project reads the same. */
  function closingName(session: Session): string {
    const name = shownName(session);
    const elsewhere = sessions.all.some(
      (other) => other.key !== session.key && other.project !== session.project && shownName(other) === name,
    );
    const named = elsewhere ? `${name} in ${projectLabel(session.project)}` : name;
    return readsLikeAnother(session) ? `${named}, ${since(activeShown(session, now), now)}` : named;
  }

  /** The sessions and projects whose shells are being read before the
      close asked for goes ahead, so a second click meanwhile asks nothing
      twice. */
  const reading = new Set<string>();

  /** Reads what a close would stop, once at a time for each thing closed. */
  function readBusy(id: string, closed: Closed): Promise<BusyShell[]> | null {
    if (reading.has(id)) return null;
    reading.add(id);
    const read = busyGoing(closed);
    void read.finally(() => reading.delete(id));
    return read;
  }

  /** Stops a session, asking first when tabs beside it hold the only
      copy of unsaved edits or one of its shells is busy. Once it has
      stopped, its shells close with it, whatever runs in them, and its row
      goes. Where the stop fails, everything stands as it was and the pane
      says so. A row left here by a session that went on on another machine
      is taken off the list. */
  async function closeSessionAsking(session: Session) {
    const { key, project } = session;
    const move = hostOf(project) ? null : movedAwayOf(session.token);
    if (move?.stage === "done") {
      if (!moving(session.token)) {
        session.removedHere = move.at;
        if (sessions.active === key) sessions.active = null;
      }
      return;
    }
    const read = readBusy(`session:${key}`, { session: key });
    if (read === null) return;
    const busy = await read;
    closeAsking(
      closingName(session),
      [key],
      () => void stopNow(session),
      "session",
      busy,
    );
  }

  /** The sessions whose stop is on its way. */
  const stoppingNow = new Set<string>();

  async function stopNow(session: Session) {
    const { key, project } = session;
    if (stoppingNow.has(key)) return;
    stoppingNow.add(key);
    reopenError = null;
    const name = closingName(session);
    // The row that stands for it: its own, or the one its machine lists.
    const listed = [...view.listed.values()].find(item => heldSession(item)?.key === key && !useWindowRow(item)) ?? null;
    const id = listed?.id ?? `session:${key}`;
    const starter = parentOf(session) ?? underLines.get(key) ?? null;
    const seen = seenPlace(session.token);
    const place = {
      name: shownName(session), height: rowHeight(id), tucked: tuckedRow(id), starter,
      under: starter === null ? 0 : childrenOf(starter).findIndex(kid => kid.key === key),
      at: sessions.all.findIndex(row => row.key === key),
      kids: listed === null ? childrenOf(session).map(kid => kid.key) : [],
    };
    // What was clicked goes, and would take the keyboard with it.
    if (holding) keysTo(id);
    const front = sessions.active === key;
    const said = resumable(session);
    let at = id;
    const closed = () => {
      at = cursor ?? id;
      // A machine's own row stays in its list and says itself that it ended.
      if (listed === null) {
        leaveLine(id, {
          said: "Stopped", session, listed: null, ...place,
          run: said
            ? () => {
                const row = resumeStopped(session, place.at, front);
                if (row !== null) seen(row.token);
              }
            : leftUnsent(key)
              ? () => {
                  const row = startLike(session, place.at, front);
                  takeLeftUnsent(key, row.key);
                  seen(row.token);
                }
              : null,
        });
      } else keepForNext(key, project);
    };
    try {
      if (outOfReach(session) || !(await stopSession(key, closed))) {
        reopenError = `${name} did not stop. It goes on as it was.`;
        return;
      }
    } finally {
      stoppingNow.delete(key);
    }
    closeShells({ project, session: key });
    leaveHosted(project);
    // The composer of the session that was on screen goes with it, and the
    // cursor with its project where no other session of it is here.
    await tick();
    if (!holding) return;
    cursor ??= at;
    const owner = document.activeElement;
    if (owner === null || owner === document.body || owner.matches("[data-agent-rest]")) keysTo(cursor);
  }

  /** Closes a project, asking first when tabs beside it or beside one of
      its sessions hold the only copy of unsaved edits, or a shell that
      started in it is busy. */
  async function closeProjectAsking(path: string) {
    const owners = [...forProject(path).map((session) => session.key), `project:${path}`];
    const read = readBusy(`project:${path}`, { project: path });
    if (read === null) return;
    const busy = await read;
    closeAsking(projectLabel(path), owners, () => closeProject(path), "project", busy);
  }

  /** The question about busy shells, when nothing is unsaved as well. */
  let busyAsk = $derived(
    editor.closing === null ? null : closingQuestion(editor.closing.kind, editor.closing.what, editor.closing.busy),
  );

  /** The pane the focus state named last time this was looked at, so an
      arrival from another pane can be told from the keyboard coming back. */
  let previous: PaneId = layout.focus;

  // Focusing the pane by key puts the keyboard here, so the arrows work at
  // once. Arriving from another pane starts the cursor over from the session
  // you are in rather than from whatever a click left it on; the keyboard
  // coming back from a dialog finds the cursor where it was. A click inside
  // already has the keyboard.
  $effect(() => {
    layout.focusRequest;
    const here = layout.focus === "sessions";
    const arrived = here && previous !== "sessions";
    previous = layout.focus;
    if (!here || !nav || nav.contains(document.activeElement)) return;
    // A question in the pane keeps the keyboard it was given.
    if (closingStrip?.contains(document.activeElement)) return;
    // So does a stop in the header: the menu button off macOS, which Tab
    // reaches before the rows. The header's tools are no stops; the rows
    // walk them, and a click on one gives the rows the keyboard.
    const owner = document.activeElement;
    const header = nav.closest("section")?.querySelector(":scope > header");
    if (owner instanceof HTMLElement && owner.tabIndex >= 0 && header?.contains(owner)) return;
    if (arrived && !pressing) {
      cursor = null;
      keyed = true;
    }
    nav.focus();
  });

  /** Picking a session is wanting to type into it, and to see its project:
      one under another project brings that project forward first. No row
      moves for it. */
  function choose(key: string) {
    cancelOpening();
    const session = byKey(key);
    closeSubagentThread();
    // One that went on on another machine is where it is open live.
    const live = session === null || movedAwayOf(session.token) === null ? null : liveOf(session.token);
    if (!inPane(() => goTo(live?.key ?? key))) return;
    focusPane("agent");
  }

  /** Show notes picks the session's row, then opens its notes over what
      the switch put in the viewer. A session left from the last quit starts
      its agent once it is on screen, so its notes open with no switch. */
  async function showNotes(session: Session) {
    const { key } = session;
    if (key === sessions.active || session.status === "dormant") {
      await openNotes(session);
      return;
    }
    choose(key);
    await tick();
    await Promise.all([viewerSettled(), ownerSettled()]);
    await openNotes(session, () => sessions.active === key);
  }

  /** A past session resumes where it ran: in its worktree when it had
      one, and under the account it ran under. A worktree the app made for
      it is still its own. */
  function resume(path: string, transcript: HistoryEntry) {
    if (inPane(() => resumePast(path, transcript)) !== null) focusPane("agent");
  }

  function moveTo(index: number) {
    if (rows.length === 0) return;
    const at = Math.max(0, Math.min(index, rows.length - 1));
    cursor = rows[at].id;
    nav.querySelector(`[data-row="${CSS.escape(cursor)}"]`)?.scrollIntoView({ block: "nearest" });
  }

  /** Whether a key event originated on an interactive control embedded inside
      the project menu (such as an info tip button or retry)
      that owns its own Enter/Space activation. */
  function isEmbeddedProjectMenuControl(target: EventTarget | null): boolean {
    return (
      target instanceof HTMLElement &&
      target.closest('[data-testid="project-menu"] button:not([role="menuitem"])') !== null
    );
  }

  /** Walks Tab and Shift+Tab across interactive controls embedded inside the
      open project menu, returning true when Tab was kept inside the menu. */
  function onProjectMenuTab(e: KeyboardEvent): boolean {
    const menu = nav?.closest("section[data-pane]")?.querySelector<HTMLElement>('[data-testid="project-menu"]');
    if (menu === null || menu === undefined) return false;
    const stops = stopsIn(menu);
    if (stops.length === 0) return false;
    const active = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const at = active !== null ? stops.indexOf(active) : -1;
    if (!e.shiftKey) {
      if (at === -1) {
        stops[0].focus();
        e.preventDefault();
        return true;
      }
      if (at + 1 < stops.length) {
        stops[at + 1].focus();
        e.preventDefault();
        return true;
      }
      return false;
    }
    if (at > 0) {
      stops[at - 1].focus();
      e.preventDefault();
      return true;
    }
    if (at === 0) {
      nav?.focus();
      e.preventDefault();
      return true;
    }
    return false;
  }

  function onKeydown(e: KeyboardEvent) {
    walking = true;
    if (current === "machines" && picker?.keyboard(e)) {
      e.preventDefault();
      return;
    }
    if (/^(Arrow|Home$|End$)/.test(e.key)) keyed = true;
    if (projectMenu !== null) {
      if (e.key === "Escape" && hasOpenInfoTip()) return;
      if ((e.key === "Enter" || e.key === " ") && isEmbeddedProjectMenuControl(e.target)) return;
      if (e.key === "Tab" && !e.altKey && !e.ctrlKey && !e.metaKey && onProjectMenuTab(e)) return;
    }
    if (
      (sortOpen && onSortKeydown(e)) ||
      (menuOpen && onMenuKeys(e)) ||
      (projectMenu !== null && onProjectMenuKeys(e)) ||
      (sessionMenu !== null && onSessionMenuKeys(e))
    ) {
      nav.focus();
      e.preventDefault();
      return;
    }
    const at = rows.findIndex((row) => row.id === current);
    // The menu key, or Shift+F10 where there is none, opens the menu of
    // the session or project under the cursor, as a right click on it does.
    if (e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey)) {
      if (current && (current.startsWith("session:") || view.listed.has(current) || rows[at]?.moveHere || menuSession(current) !== null)) openSessionMenu(current, null);
      else if (current?.startsWith("project:")) openProjectMenu(current.slice("project:".length), null);
      e.preventDefault();
      return;
    }
    switch (e.key) {
      case "ArrowDown":
        moveTo(at + 1);
        break;
      case "ArrowUp":
        moveTo(at - 1);
        break;
      case "Home":
        moveTo(0);
        break;
      case "End":
        moveTo(rows.length - 1);
        break;
      case "ArrowLeft":
      case "ArrowRight":
        if (projectMenu || sessionMenu || menuOpen || sortOpen || !walkLevel(at, e.key === "ArrowLeft")) return;
        break;
      case "Tab":
        // The keyboard leaving the pane takes an open menu with it. A peeked
        // pane stands over the panes beside it, so Tab puts it back, as
        // Escape does, rather than reach what is under it.
        closeMenus();
        if (!layout.sessionsPeek) return;
        peekSessions(false);
        e.preventDefault();
        return;
      case "Escape":
        // Closes the menu, then puts a peeked pane back: Escape
        // elsewhere is the agent's, or closes the viewer.
        if (menuOpen) menuOpen = false;
        else if (layout.sessionsPeek) peekSessions(false);
        else return;
        e.stopPropagation();
        break;
      case "Enter":
      case " ":
        if (at === -1) return;
        // Held down, it goes on from a line no further than the line.
        if (e.repeat && (lineOf(rows[at].id) !== null || performance.now() - wentBackAt < 1000)) break;
        rows[at].run();
        break;
      case "Delete":
      case "Backspace":
        if (current === null) return;
        if (!e.repeat) remove(current);
        break;
      default:
        return;
    }
    // The arrows put the keyboard back on the pane, so Enter is the row
    // under the cursor and not a button a click left focused.
    nav.focus();
    e.preventDefault();
  }

  /** Fold before climbing, open before descending. Only a group whose
      click selects something needs a separate toggle. */
  function walkLevel(at: number, left: boolean): boolean {
    const row = rows[at];
    if (!row) return false;
    if (row.expanded === left) {
      (row.toggle ?? row.run)();
      return true;
    }
    const next = left ? rows.findIndex(other => other.id === row.parent) : at + 1;
    if (next < 0 || (!left && rows[next]?.parent !== row.id)) return false;
    moveTo(next);
    return true;
  }

  /** While the menu is open the arrows walk its items, Enter runs one and
      Escape closes it. False for a key the menu leaves alone. */
  function onMenuKeys(e: KeyboardEvent): boolean {
    switch (e.key) {
      case "ArrowDown":
        menuAt = Math.min(menuAt + 1, menuItems.length - 1);
        return true;
      case "ArrowUp":
        menuAt = Math.max(menuAt - 1, 0);
        return true;
      case "Enter":
      case " ":
        fromMenu(menuItems[menuAt]);
        return true;
      case "Escape":
        menuOpen = false;
        e.stopPropagation();
        return true;
      default:
        return false;
    }
  }

  /** While a project's menu is open the arrows walk its items, Enter runs
      one and Escape closes it. False for a key the menu leaves alone. */
  function onProjectMenuKeys(e: KeyboardEvent): boolean {
    switch (e.key) {
      case "ArrowDown":
        projectMenuAt = Math.min(projectMenuAt + 1, projectItems.length - 1);
        return true;
      case "ArrowUp":
        projectMenuAt = Math.max(projectMenuAt - 1, 0);
        return true;
      case "Enter":
      case " ":
        fromProjectMenu(projectItems[projectMenuAt]);
        return true;
      case "Escape":
        if (hasOpenInfoTip()) return false;
        projectMenu = null;
        e.stopPropagation();
        return true;
      default:
        return false;
    }
  }

  /** While a session's menu is open the arrows walk its items, Enter runs
      one and Escape closes it. False for a key the menu leaves alone. */
  function onSessionMenuKeys(e: KeyboardEvent): boolean {
    const item = sessionItems[sessionMenuAt];
    const children = item?.children;
    // Inside a submenu the arrows walk its items, Enter runs one, and Left
    // or Escape go back to the item it opens from.
    const at = children?.findIndex((child) => child.id === sessionSubId) ?? -1;
    if (sessionSubOpen && at >= 0 && children !== undefined) {
      switch (e.key) {
        case "ArrowDown":
          sessionSubId = children[Math.min(at + 1, children.length - 1)].id;
          return true;
        case "ArrowUp":
          sessionSubId = children[Math.max(at - 1, 0)].id;
          return true;
        case "Enter":
        case " ":
          fromSessionMenu(children[at]);
          return true;
        case "ArrowLeft":
        case "Escape":
          sessionSubOpen = false;
          sessionSubId = null;
          e.stopPropagation();
          return true;
        default:
          return false;
      }
    }
    switch (e.key) {
      case "ArrowDown":
        sessionMenuAt = Math.min(sessionMenuAt + 1, sessionItems.length - 1);
        sessionSubOpen = false;
        return true;
      case "ArrowUp":
        sessionMenuAt = Math.max(sessionMenuAt - 1, 0);
        sessionSubOpen = false;
        return true;
      case "ArrowRight":
        if (children === undefined) return false;
        fromSessionMenu(item, true);
        return true;
      case "ArrowLeft":
        if (!sessionSubOpen) return false;
        sessionSubOpen = false;
        return true;
      case "Enter":
      case " ":
        fromSessionMenu(item, true);
        return true;
      case "Escape":
        if (sessionSubOpen) sessionSubOpen = false;
        else sessionMenu = null;
        e.stopPropagation();
        return true;
      default:
        return false;
    }
  }

  /** While the sort menu is open the arrows walk its items, Enter picks
      one and Escape closes it. False for a key the menu leaves alone. */
  function onSortKeydown(e: KeyboardEvent): boolean {
    switch (e.key) {
      case "ArrowDown":
        sortAt = Math.min(sortAt + 1, SORTS.length - 1);
        return true;
      case "ArrowUp":
        sortAt = Math.max(sortAt - 1, 0);
        return true;
      case "Enter":
      case " ":
        pickSort(SORTS[sortAt].sort);
        return true;
      case "Escape":
        sortOpen = false;
        e.stopPropagation();
        return true;
      default:
        return false;
    }
  }

  /** A click puts the cursor on what was clicked, so the keyboard carries on
      from there. */
  function onPointerdown(e: PointerEvent) {
    const row = (e.target as HTMLElement).closest<HTMLElement>("[data-row]");
    if (row?.dataset.row !== undefined) cursor = row.dataset.row;
  }

  // Read for every open project not yet read, in one request per machine.
  // The index is history on disk, so it changes when an agent writes, not
  // when this window does.
  $effect(() => {
    const wanted = workspace.open.map((project) => project.path);
    const dir = folderToRead();
    if (dir !== null) wanted.push(dir);
    void loadMissingHistories(wanted);
  });

  /** Folded to its narrow column: the rows keep their places, and the pane
      is one button that opens it. Peeked over the agent, it is open. In
      compact mode it is never folded: it is drawn open over the panes, or
      not at all. The keyboard follows it from the moment it changes. */
  let folded = $derived(!compact.on && !sessionsShown());

  /** Whether the pane is drawn folded: `folded`, except while a change of
      shape waits for its column to move, when the pane keeps the look of
      the width its column still has. */
  let drawnFolded = $derived(!compact.on && !sessionsDrawnOpen());

  /** Picking a project brings it forward and leaves the pane and the
      keyboard here, to pick one of its sessions from. A collapsed one stays
      collapsed: its arrow opens it. */
  async function pickProject(path: string) {
    cancelOpening();
    if (owner(path) && !isOpenHere(path)) {
      foldProjects([path], !projectFolded(path));
      return;
    }
    closeElsewhere();
    inPane(() => bringForward(path));
  }

  // A project coming forward with no session starts the cursor over on its
  // header, wherever the keyboard is by then.
  $effect(() => {
    void screenProject;
    untrack(() => {
      if (sessions.active === null) cursor = null;
    });
  });

  /** A press that began in the pane and is not yet let go: a click, or a
      drag of a scroll bar or a selection. */
  let pressHeld = $state(false);

  /** Every menu the pane can have open, put away. */
  function closeMenus() {
    menuOpen = false;
    sortOpen = false;
    projectMenu = null;
    sessionMenu = null;
  }

  // An open menu goes with a press anywhere in the window outside it and the
  // buttons that open it, Escape, the window losing focus or changing size,
  // and the keyboard moving to another pane or out of this one, as to a
  // palette, which the menu's top layer would paint over. The press is not
  // stopped, so it does what it would have done.
  $effect(() => {
    if (!(menuOpen || sortOpen || projectMenu !== null || sessionMenu !== null)) return;
    const left = (e: FocusEvent) => {
      if (!nav?.closest("section[data-pane]")?.contains(e.target as Node)) closeMenus();
    };
    window.addEventListener("focusin", left);
    const stop = putAway({
      inside: () => [
        ...(nav
          ?.closest("section[data-pane]")
          ?.querySelectorAll(
            '.menu, [data-testid="project-sort"], [data-testid="sessions-menu"], [data-testid="project-more"]',
          ) ?? []),
      ],
      close: closeMenus,
      control: () => nav,
      // Escape in an open submenu goes back to its menu, which the menu's
      // own keys do.
      takesEscape: () => !sessionSubOpen,
    });
    return () => {
      window.removeEventListener("focusin", left);
      stop();
    };
  });

  let heldFocus = layout.focus === "sessions";
  $effect(() => {
    const here = layout.focus === "sessions";
    if (here) heldFocus = true;
    else if (heldFocus) {
      heldFocus = false;
      closeMenus();
    }
  });
  // What holds the pane in compact mode while the pointer is away from it:
  // a menu, the new-session choice, a question in the pane, a press under
  // way, or the keyboard walking it.
  $effect(() => {
    compact.held =
      menuOpen ||
      sortOpen ||
      projectMenu !== null ||
      sessionMenu !== null ||
      reopenQuestion !== null ||
      editor.closing !== null ||
      pressHeld ||
      (keyed && layout.focus === "sessions");
  });
  /** Folded wide enough to show the start of each session's name, where
      the column holds the window's buttons. */
  let wide = $derived(foldedWidth() > FOLDED);

  /** Reviewing folds the pane, and so does editing in a window that keeps
      the editor's room, and the column peeks it over the pane beside it;
      a window too narrow for it otherwise has nothing to open it into. */
  let unfoldable = $derived(peekable() || !layout.sessionsForced);

  /** The column was clicked: where the pane peeks, so the viewer or the
      editor stays; otherwise it opens for real. */
  function unfold() {
    if (peekable()) peekSessions(true);
    else unfoldSessions();
    focusPane("sessions");
  }

  /** How long the pointer rests on the column before the pane peeks, so a
      pointer crossing it on the way to the agent does not flash it, and
      how long it is gone before the pane goes back. */
  const PEEK_AFTER = 200;
  const UNPEEK_AFTER = 300;

  // Outside compact mode, where the edge does this, a peeked pane goes back
  // once the keyboard leaves it with the pointer elsewhere: the pointer left
  // while the keyboard held the pane there, and no other leave follows. A
  // question in the pane holds it.
  let keyboardWas = layout.focus;
  $effect(() => {
    const focus = layout.focus;
    const left = keyboardWas === "sessions" && focus !== "sessions";
    keyboardWas = focus;
    untrack(() => {
      if (!left || compact.on || !layout.sessionsPeek || pointerIn) return;
      if (reopenQuestion !== null || editor.closing !== null) return;
      peekSessions(false);
    });
  });

  // The pointer resting on the folded column peeks the pane over the pane
  // beside it where it peeks, and leaving the pane puts it back, unless the keyboard
  // is in it: then it stays until Escape, Enter, the focus chord or the
  // keyboard leaving it. A wait for
  // either ends once the pane peeks or goes back some other way, a click or
  // a chord, so a peek put away is not brought back by a pointer that came
  // to the column before it. A press in the pane is noted while it lasts,
  // so the keyboard arriving with a click is not taken for the keyboard
  // walking the rows.
  $effect(() => {
    const pane = nav?.closest<HTMLElement>('[data-pane="sessions"]');
    if (!pane) return;
    void layout.sessionsPeek;
    let timer: ReturnType<typeof setTimeout> | null = null;
    const later = (what: () => void, after: number) => {
      if (timer !== null) clearTimeout(timer);
      timer = setTimeout(() => {
        timer = null;
        what();
      }, after);
    };
    const enter = () => {
      pointerIn = true;
      if (!peekable() || sessionsVisible() || layout.sessionsPeek) return;
      later(() => peekSessions(true), PEEK_AFTER);
    };
    const press = () => {
      pressing = true;
      pressHeld = true;
      walking = false;
      keyed = false;
    };
    const release = () => {
      pressHeld = false;
      setTimeout(() => (pressing = false));
    };
    // A press let go outside the window may never be reported: the pointer
    // moving with no button down is the press over.
    const moved = (e: PointerEvent) => {
      if (pressHeld && e.buttons === 0) pressHeld = false;
    };
    const leave = () => {
      pointerIn = false;
      pointed = null;
      if (timer !== null) {
        clearTimeout(timer);
        timer = null;
      }
      // In compact mode the edge decides when the pane goes.
      if (compact.on) return;
      if (!layout.sessionsPeek || layout.focus === "sessions") return;
      later(() => peekSessions(false), UNPEEK_AFTER);
    };
    pane.addEventListener("pointerenter", enter);
    pane.addEventListener("pointerleave", leave);
    pane.addEventListener("pointerdown", press, true);
    window.addEventListener("pointerup", release, true);
    window.addEventListener("pointercancel", release, true);
    window.addEventListener("pointermove", moved, true);
    return () => {
      if (timer !== null) clearTimeout(timer);
      pane.removeEventListener("pointerenter", enter);
      pane.removeEventListener("pointerleave", leave);
      pane.removeEventListener("pointerdown", press, true);
      window.removeEventListener("pointerup", release, true);
      window.removeEventListener("pointercancel", release, true);
      window.removeEventListener("pointermove", moved, true);
    };
  });

</script>

<!-- The one glyph for a row that opens: pointing at what it holds while
     closed, and down at what it let out once open. -->
{#snippet chevron(open: boolean)}
  <svg class={["chev", { open }]} viewBox="0 0 16 16" aria-hidden="true"><path d="m6 4 4 4-4 4" /></svg>
{/snippet}

<!-- A session's row. Its first line is its name and, at the end, when it
     was last active. A second line holds what the agent left for the row,
     with the model at its end, and for a session that started others what
     those are doing; a row with neither, and a row left from the last
     quit, takes the one line. The row's own buttons take the time's place
     on hover, and a session that started others has a chevron of its own
     at the end of its second line that folds them away. -->
{#snippet sessionRow(session: Session, tucked: boolean)}
  {const kids = $derived(childrenOf(session))}
  {const news = $derived(unheard(session))}
  <!-- The names of the secrets it holds, which its lock says. -->
  {const held = $derived(heldBy(session.token))}
  {const woken = $derived(wokenBy(session))}
  <!-- What it has and has not heard of the sessions it started, which is
       its to hear: the pointer alone tells it, resting on its line. -->
  {const heardSaid = $derived(news.length > 0 ? newsTitle(session, news) : woken !== null ? wokenTitle(session, woken) : null)}
  {const folded = $derived(kids.length > 0 && isCollapsed(session))}
  {const drawnSubs = $derived(subGroups.get(session.key) ?? [])}
  <!-- Said of the rows drawn, so the line and the rows agree while they
       hold still. -->
  {const subsSaid = $derived(folded || session.note !== null || kids.length > 0 || drawnSubs.length === 0
      ? null
      : subagentWords(drawnSubs))}
  <!-- A row its agent's setting would move and has not, and why, for a
       screen reader: the setting itself says it to the eye. -->
  {const stays = $derived(holdWords(session))}
  <!-- A row the usage limit cut short that goes on by itself: when, on
       its second line unless that says something of the agent's, and
       then where the model stands. -->
  {const resumes = $derived(resumesWords(session))}
  {const resumesSaid = $derived(resumes !== null && !folded && session.note === null && kids.length === 0)}
  <!-- A chat's sessions are drawn in their own projects: its row says
       how many run and where. -->
  {const chatSaid = $derived(isChat(session) && session.note === null ? chatLine(session) : null)}
  <!-- The chat that started a session drawn in its own project. -->
  {const byChat = $derived(chatOf(session))}
  <!-- A call of its that another computer carries out waits on the user
       there, which says so in place of its note. -->
  {const there = $derived(waitsThere(session.token))}
  {const trust = $derived(trustPending(session.key) || asksForTrust(session.token))}
  {const line = $derived(there !== null
    ? `Waiting for you on ${there}`
    : session.needsUser
    ? session.needsUser
    : folded
    ? startedWords(kids)
    : (session.note ??
      chatSaid ??
      (kids.length > 0
        ? startedWords(kids)
        : resumesSaid
          ? resumes
          : subsSaid)))}
  <!-- A team's running lead says the step its run is on, with the team at
       the line's end and marked where an approval waits for the user, unless
       it or a folded session of its asks, or it has a note unread or waits on
       a limit. -->
  {const run = $derived(leadRunOf(session))}
  {const on = $derived(run === null ? null : stepNow(run))}
  {const step = $derived(run === null ||
    on === null ||
    ((isAsking(session) || (session.unread && session.note !== null)) &&
      !(session.needsUser && waitingOnYou(run) !== null)) ||
    resumes !== null ||
    (folded && kids.some(isAsking))
      ? null
      : rowStep(run, on))}
  {const due = $derived(step !== null && run !== null && waitingOnYou(run) !== null)}
  {const owned = $derived(step === null && (!!session.needsUser || (session.note !== null && !folded)))}
  <!-- What plugins mark the session with, quietly on its second line
       before what stands at its end. -->
  {const marks = $derived(marksOf(session.token))}
  <!-- The source row also stands for the live attachment. -->
  {const moved = $derived(movedAwayOf(session.token))}
  {const went = $derived(wentThere(session))}
  {const listedThere = $derived(went && machines.find(m => m.machine === went.machineId)?.rows.find(r => r.token === went.token))}
  {const liveThere = $derived(moved === null ? null : liveOf(session.token))}
  <!-- Its move from here, while its line says anything. -->
  {const move = $derived(continuing.to[session.token] === undefined ? undefined : continuing.moves[session.token])}
  <!-- Its goal met, or stopped short of it, until the session is read,
       once for each change. -->
  {const goalSaid = $derived(rowGoalNote(session.key, goalOf(session.project, session.id), session.unread))}
  <!-- Its machine is out of reach: the row dims and says so in place of
       its own line, its dot as it last was. One that ended while the
       window was away says how. -->
  {const off = $derived(offFor(session.project))}
  {const absence = $derived(session.status === "exited" || session.status === "crashed" ? awayNote(session.key) : updateNote(session.key))}
  <!-- A review running, and what it reviews. -->
  {const reviewNow = $derived(reviewingOf(session.key))}
  {const tag = $derived(picked === ALL ? owner(session.project) : undefined)}
  {const reviewSaid = $derived(reviewNow === null || folded ? null : reviewingSaid(reviewNow))}
  {#if session.team !== null && switches.agents}<RunFollow sessionKey={session.key} />{/if}
  <div
    class={["session", {
      on: away.open === null && (sessions.active === session.key || (liveThere !== null && sessions.active === liveThere.key)) &&
        openThreadOf(session.key) === null,
      cursor: current === `session:${session.key}`,
      starter: kids.length > 0,
      off: off !== null,
    }]}
    data-row="session:{session.key}"
    data-ordinal={session.ordinal}
  >
    <button
      class={["row line", {
        two: !!tag || off !== null ||
          absence !== null ||
          moved !== null ||
          move !== undefined ||
          step !== null ||
          line !== null ||
          marks.length > 0 ||
          goalSaid !== null ||
          reviewSaid !== null,
      }]}
      tabindex="-1"
      onclick={(e) =>
        choose(byChat !== null && (e.target as Element).closest(".chat-tag") !== null ? byChat.key : session.key)}
      oncontextmenu={(e) => openSessionMenu(`session:${session.key}`, e)}
      title={shownName(session)}
      data-testid="session-row"
    >
      <span
        class={["dot", {
          away: went !== null,
          live: went === null && isLive(session),
          dormant: session.status === "dormant",
          recent: dotAge(session, now) === "recent",
          stale: dotAge(session, now) === "stale",
          working: went === null ? conducting(session) : went.turn === "running",
          cut: went?.turn === "cutOff",
          unread: went === null && session.unread,
          permission: trust || !!session.needsUser || session.needs === "permission" || secretWaits(session.token) || due,
          moved: moved !== null && went === null,
        }]}
        title={due ? "waits for you" : stays === null ? stateWord(session) : `${stateWord(session)}, ${stays.line}`}
      ></span>
      <span class={["first", { away: moved === null && hostOf(session.project) !== null }]}>
        {#if isFork(session)}
          <span class="fork-glyph" title={forkGlyphTitle(session)} data-testid="fork-glyph"><Icon name="fork" size={11} /></span>
        {/if}
        <span
          class={["label", {
            strong: went !== null || session.status !== "dormant",
            unread: liveThere === null ? session.unread || isAsking(session) : liveThere.unread || isAsking(liveThere),
            unnamed: rowName(session) === null,
            gone: moved !== null && went === null,
          }]}>{shownName(session)}</span
        >
        {#if moved === null && !owner(session.project)}{@render onMachine(session)}{/if}
        {#if byChat !== null}
          <span class="chat-tag" title="Started by the chat {shownName(byChat)}" data-testid="chat-tag"
            ><Icon name="chat" size={11} /></span
          >
        {/if}
        {#if held.length > 0}
          <span class="secrets" title={holdsWords(held)} data-testid="session-secrets"><Icon name="lock" size={12} /></span>
        {/if}
        {#if isStopping(session.key)}<span class="when stopping" data-testid="session-stopping">Stopping</span>
        {:else}<span class="when" data-testid="session-when">{went?.turn === "running" ? "now" : since(moved === null ? activeShown(session, now) : Math.max(moved.at, went === null ? 0 : (lastThere(went) ?? 0)), now)}</span>{/if}
      </span>
      {#if off !== null}
        <span class="second">
          {#if tag}<MachineTag name={machineLabel(tag)} />{/if}
          <span class="note" data-testid="session-off"
            ><OffWord turning={offTurns(off, session.project)} text={offWord(off, session.project)} /></span
          >
        </span>
      {:else if move !== undefined}
        {const part = $derived(movePart(session.token, move))}
        <span class="second">
          {#if tag}<MachineTag name={machineLabel(tag)} />{/if}
          <span class={["note", { asking: part.tone === "warm" }]} data-testid="session-move">{part.text}</span>
        </span>
      {:else if absence !== null}
        <span class="second">
          {#if tag}<MachineTag name={machineLabel(tag)} />{/if}
          <span class="note" data-testid="session-away">{absence}</span>
        </span>
      {:else if moved !== null && went !== null}
        <span class="second">
          <MachineTag name={went.machine ? apart(went.machine) : movedMachine(moved)} testid="session-moved" />
          <span class="note" data-testid="session-moved-note"
            >{#if moved.kept !== null}{movedNote(moved)}{:else}{#each partsThere(went, liveThere?.note ?? listedThere?.lastLine ?? (went.turn === "idle" ? session.note : null)) as part, at (part.text)}{#if at > 0}{" · "}{/if}<span
                  class={{ warm: part.tone === "warm", live: part.tone === "live" }}>{part.text}</span
                >{/each}{/if}</span
          >
        </span>
      {:else if moved !== null}
        <span class="second">
          <span class="tag moved" data-testid="session-moved">on {movedMachine(moved)}</span>
          <span class="note" data-testid="session-moved-note">{movedNote(moved)}</span>
        </span>
      {:else if trust}
        <span class="second">{#if tag}<MachineTag name={machineLabel(tag)} />{/if}<span class="note asking" data-testid="session-trust">{trustPending(session.key) ? "Waiting for folder trust" : "Asks to trust a folder"}</span></span>
      {:else if tag || step !== null || line !== null || marks.length > 0 || goalSaid !== null || reviewSaid !== null}
        <span class="second">
          {#if tag}<MachineTag name={machineLabel(tag)} />{/if}
          {#if goalSaid !== null}
            <span class="note goal {goalSaid.tone}" data-testid="session-goal-note">{goalSaid.text}</span>
          {:else if reviewSaid !== null}
            <span class="note" title={reviewSaid} data-testid="session-review">{reviewSaid}</span>
          {:else if step !== null}
            <span class={["note run-step", { asking: due }]} title={heardSaid} data-testid="session-step"
              >{due ? "Waits for you" : step.name}{#if !due && step.approvals !== null}{" · "}<Icon name="shield" size={11} />{` ${step.approvals}`}{/if}</span
            >
          {:else if line === null}
            <span class="note"></span>
          {:else}
          <span
            class={["note", {
              asking: there !== null ||
                (owned
                  ? !!session.needsUser || session.needs === "permission"
                  : chatSaid !== null
                    ? chatStarted(session).some(isAsking)
                    : subsSaid !== null
                    ? drawnSubs.some((one) => one.state === "asking")
                    : kids.some(isAsking)),
            }]}
            title={resumesSaid
              ? "Goes on by itself when the usage limit resets"
              : heardSaid === null
                ? line
                : `${line}\n${heardSaid}`}
            data-testid={there !== null
              ? "session-waits-there"
              : owned
              ? "session-note"
              : resumesSaid
                ? "session-resumes"
                : chatSaid !== null
                  ? "chat-started"
                  : subsSaid !== null
                  ? "subagent-summary"
                  : "orchestrator-summary"}>{line}</span
          >
          {/if}
          {#each shownMarks(marks) as mark (mark.plugin)}
            <span
              class="plugin-mark"
              data-state={mark.state ?? "none"}
              data-plugin={mark.plugin}
              title={markLabel(mark)}
              data-testid="plugin-mark"
              ><Icon name={mark.icon} size={12} />{#if mark.word !== null}<span class="plugin-mark-word"
                  data-testid="plugin-mark-word">{mark.word}</span
                >{:else if mark.count !== null}<span class="plugin-mark-count">{mark.count}</span>{/if}</span
            >
          {/each}
          {#if step !== null && !folded}
            <span class="meta" data-testid="session-team">{session.team}</span>
          {:else if folded}
            <!-- Folded, each session it started is a dot where the model
                 stands otherwise. -->
            <span class="meta" data-testid="started-dots">
              {#each kids as kid (kid.key)}<span
                  class={["dot mini", {
                    live: isLive(kid),
                    recent: dotAge(kid, now) === "recent",
                    stale: dotAge(kid, now) === "stale",
                    working: conducting(kid),
                    permission: isAsking(kid),
                  }]}
                ></span>{/each}
            </span>
          {:else if chatSaid !== null}
            <span class="meta" data-testid="started-dots">
              {#each chatStarted(session) as kid (kid.key)}<span
                  class={["dot mini", {
                    live: isLive(kid),
                    recent: dotAge(kid, now) === "recent",
                    stale: dotAge(kid, now) === "stale",
                    working: conducting(kid),
                    unread: kid.unread,
                    permission: isAsking(kid),
                  }]}
                ></span>{/each}
            </span>
          {:else if resumes !== null && !resumesSaid}
            <span
              class="meta"
              title="Goes on by itself when the usage limit resets"
              data-testid="session-resumes">{resumes}</span
            >
          {:else if rowModelLine(session) !== null}
            <span class="meta" data-testid="session-model">{rowModelLine(session)}</span>
          {/if}
        </span>
      {/if}
      <!-- The dot says what the agent is doing; the words are for a
           screen reader and for anything reading the row's text. -->
      <span class="state told"
        >{stateWord(session)}{#if stays !== null}, {stays.line}{/if}{#each marks as mark (mark.plugin)}, {markLabel(
            mark,
          )}{/each}</span
      >
    </button>
    {#if kids.length > 0}
      <button
        class="disclose"
        tabindex="-1"
        onclick={() => toggleKids(session)}
        aria-expanded={!folded}
        aria-label={folded ? "Show the sessions it started" : "Fold the sessions it started"}
        title={folded ? "Show the sessions it started" : "Fold the sessions it started"}
        data-testid="collapse-started">{@render chevron(!folded)}</button
      >
    {/if}
    {#if moved?.stage === "done" && !hostOf(session.project)}
      <span class="actions">
        <button class="icon" tabindex="-1" onclick={() => void closeSessionAsking(session)}
          aria-label={removeLabel()} title={removeLabel()} data-testid="close-session">×</button>
      </span>
    {:else if leavesTo(session, tucked) === "Earlier"}
      {@render leaveButton(shownName(session), "Earlier", () => leave(session, "Earlier"))}
    {/if}
    {@render sessionMenuFor(`session:${session.key}`)}
  </div>
{/snippet}

<!-- × on a session's row puts the session away and stops nothing. -->
{#snippet leaveButton(name: string, to: "Earlier" | "Done", run: () => void)}
  <span class="actions">
    <button class="icon" tabindex="-1" onclick={run} aria-label="Move {name} to {to}" title="Move to {to}"
      data-testid="close-session">×</button>
  </span>
{/snippet}

<!-- A session's own menu, under its row, or over it near the pane's foot. -->
{#snippet sessionMenuFor(id: string)}
  {#if sessionMenu?.id === id}
    <div
      class={["menu session-menu", { up: sessionMenu.up }]}
      data-card
      {@attach fromAction(hangMenu)}
      {@attach fromAction(coversBrowser)}
      role="menu"
      data-testid="session-menu"
    >
      {#each sessionItems as item, index (item.id)}
        {#if item.destructive && index > 0}<div class="separator" role="separator"></div>{/if}
        {const opened = $derived(item.children !== undefined && sessionSubOpen && sessionMenuAt === index)}
        <button
          role="menuitem"
          tabindex="-1"
          class={{
            at: sessionMenuAt === index && (item.children === undefined || !item.children.some((child) => child.id === sessionSubId)),
            open: opened,
            destructive: item.destructive,
            told: item.detail !== undefined,
          }}
          onclick={() => fromSessionMenu(item)}
          onpointerenter={() => pointSessionItem(item, index)}
          disabled={item.disabled}
          title={item.title}
          aria-label={item.detail === undefined ? undefined : item.label}
          aria-describedby={item.detail === undefined ? undefined : `${item.id}-detail`}
          aria-haspopup={item.children === undefined ? undefined : "menu"}
          aria-expanded={item.children === undefined ? undefined : opened}
          data-testid={item.id}
        >
          <span>{item.label}</span>
          {#if item.children !== undefined}<span class="sub-chev" aria-hidden="true"><Icon name="chev" size={11} /></span>{/if}
          {#if item.detail !== undefined}<small class="detail" id="{item.id}-detail" data-testid="{item.id}-detail">{item.detail}</small>{/if}
        </button>
        {#if opened && item.children !== undefined}
          <!-- Beside the item, the items it opens. -->
          <div
            class={["menu sub", { destinations: item.id === "session-menu-move-to", up: sessionMenu?.up === true }]}
            data-card
            {@attach fromAction(hangBeside)}
            {@attach fromAction(coversBrowser)}
            role="menu"
            aria-label={item.label}
            data-testid="session-submenu"
          >
            {#each item.children as child (child.id)}
              <button
                role="menuitem"
                tabindex="-1"
                class={{ at: sessionSubId === child.id, told: child.detail !== undefined }}
                aria-label={child.detail === undefined ? undefined : child.label}
                aria-describedby={child.detail === undefined ? undefined : `${child.id}-detail`}
                onclick={() => fromSessionMenu(child)}
                onpointerenter={() => (sessionSubId = child.id)}
                disabled={child.disabled}
                title={child.title}
                data-testid={child.id}
              >
                <span>{child.label}</span>
                {#if child.detail !== undefined}<small class="detail" id="{child.id}-detail" data-testid="{child.id}-detail">{child.detail}</small>{/if}
              </button>
            {/each}
          </div>
        {/if}
      {/each}
    </div>
  {/if}
{/snippet}

<!-- A session's subagents, hanging under it on a rail of their own while
     they run, one line each: the state, the agent's glyph, what it was
     asked, which is the agent's text and drawn as it is, its kind while it
     runs or its state in a word after, asking in the accent, and when that
     last changed. A started session's hang one step further in, under its
     own row. One done stays greyed until its session's turn ends. A
     subagent is a run inside its session, not a session: it has no × and
     cannot be typed into, and its row opens the session at the call that
     started it. Folded to the narrow column, the rows keep their height
     and show only a dot for each, packed together. -->
{#snippet subagents(owner: Session, deep: boolean, pass: boolean, more: boolean, done: boolean)}
  {const subs = $derived(subGroups.get(owner.key) ?? [])}
  {#if subs.length > 0}
    <div class={["subs", { deep }]} data-testid="subagent-rail">
      {#if pass}<span class={["rail-pass", { "into-done": done }]} aria-hidden="true"></span>{/if}
      {#if more}<span class="rail-through" aria-hidden="true"></span>{/if}
      <span class="sub-dots" aria-hidden="true" data-testid="subagent-dots"
        >{#each subs as one (one.call)}<span
            class={["dot mini", {
              live: one.state === "running" || one.state === "asking",
              working: one.state === "running",
              permission: one.state === "asking",
              over: one.state === "done" || one.state === "stopped",
              bad: one.state === "failed",
            }]}
          ></span>{/each}</span
      >
      {#each subs as one, index (one.call)}
        {const id = $derived(subId(owner.key, one.call))}
        {const note = $derived(subagentNote(one))}
        {const over = $derived(one.state !== "running" && one.state !== "asking")}
        <div
          class={["session sub", {
            on: subagentThread.open?.key === owner.key && subagentThread.open.call === one.call,
            first: index === 0,
            over,
            cursor: current === id,
          }]}
          data-row={id}
          in:rowFade|local
          out:rowFade|local
        >
          <span class="rail-in" aria-hidden="true"></span>
          {#if index < subs.length - 1 || more || (done && !deep)}<span class="rail-on" aria-hidden="true"></span>{/if}
          <button
            class="row sub-row"
            tabindex="-1"
            onclick={() => openSubagent(owner.key, one)}
            title={one.about === null ? undefined : shown(one.about)}
            aria-label={subagentSaid(one)}
            data-testid="subagent-row"
            data-state={one.state}
          >
            <span
              class={["dot", {
                live: !over,
                working: one.state === "running",
                permission: one.state === "asking",
                bad: one.state === "failed",
              }]}
            ></span>
            <span class="sub-glyph"><Icon name="agent" size={11} /></span>
            <span class="label sub-label" data-testid="subagent-about"
              >{#if one.about === null}Subagent{:else}<Plain text={one.about} />{/if}</span
            >
            {#if note !== null}
              <span
                class={["sub-note", { asking: one.state === "asking", bad: one.state === "failed" }]}
                data-testid="subagent-note">{#if one.state === "running"}<Plain text={note} />{:else}{note}{/if}</span
              >
            {/if}
            <span class="when">{since(one.at, now)}</span>
          </button>
        </div>
      {/each}
    </div>
  {/if}
{/snippet}

<!-- A session on another machine: a quiet laptop after its name, the
     machine's name in its hover. A session here has none. -->
{#snippet onMachine(session: Session)}
  {const host = $derived(hostOf(session.project))}
  {#if host !== null}
    <span class="on-machine" title="On {machineName(host)}" data-testid="session-machine"><Icon name="laptop" size={12} /></span>
  {/if}
{/snippet}

<!-- What stands where a row was, once its session was put away or stopped. -->
{#snippet leftLine(id: string, line: LeftLine)}
  <span class="left-line" style:min-height="{line.height}px" data-testid="left-line">
    <span>{line.said}</span>
    {#if line.run !== null}
      <button tabindex="-1" onclick={() => goBack(id)} data-testid="left-line-back"
        aria-label="{line.said === "Stopped" ? "Resume" : "Undo"} {line.name}"
        >{line.said === "Stopped" ? "Resume" : "Undo"}</button>
    {/if}
  </span>
{/snippet}

<!-- The sessions a session started, hanging under it on a rail from its
     dot, one line each: the state, the name, the account it runs under
     when that is not its project's, the project it runs in when that is
     another, the model, or its step and round, or, in the accent, that it
     is asking for a permission, and when it was last active. Short of room,
     the project is cut first, then the model goes whole and the project
     with it, then the account, and the name gives way last; the time, the
     step and round, and asking always stand. Delete and × put a
     finished one in Done, and one at work has no ×. -->
{#snippet rail(parent: Session)}
  {const kids = $derived(childrenOf(parent))}
  {const run = $derived(leadRunOf(parent))}
  {const runStep = $derived(run === null ? null : stepNow(run))}
  {const done = $derived(lineOf(`session:${parent.key}`) === null && doneUnder(parent).length > 0)}
  {#if kids.length > 0 && !isCollapsed(parent)}
    <div class={["kids", { "after-subs": subGroups.has(parent.key) }]} data-testid="started-rail">
      {#each kids as kid, index (kid.key)}
        <!-- A session started for a step of its starter's workflow shows
             its step and round where another shows its model, "Review, 2
             of 4": the step set the model, and the step is what tells the
             rows apart. -->
        {const role = $derived(placeTextOf(kid.key)?.short ?? null)}
        {const destination = $derived(movedAwayOf(kid.token))}
        {const attached = $derived(destination && liveOf(kid.token))}
        {const kidStays = $derived(holdWords(kid))}
        {const trust = $derived(trustPending(kid.key))}
        {const does = $derived(run === null || runStep === null
            ? null
            : memberWords(run, runStep, kid.token, isLive(kid) && kid.working))}
        {const kidLine = $derived(lineOf(`session:${kid.key}`))}
        {#if kidLine !== null}
        <div class={["session kid left", { first: index === 0, cursor: current === `session:${kid.key}` }]}
          data-row="session:{kid.key}">
          <span class="rail-in" aria-hidden="true"></span>
          {#if index < kids.length - 1 || done}<span class={["rail-on", { "into-done": index === kids.length - 1 }]} aria-hidden="true"></span>{/if}
          {@render leftLine(`session:${kid.key}`, kidLine)}
        </div>
        {:else}
        <div
          class={["session kid", {
            first: index === 0,
            on: sessions.active === kid.key || sessions.active === attached?.key,
            cursor: current === `session:${kid.key}`,
          }]}
          data-row="session:{kid.key}"
          data-ordinal={kid.ordinal}
          in:rowFade|local
          out:kidFade|local={kid.key}
        >
          <span class="rail-in" aria-hidden="true"></span>
          {#if index < kids.length - 1 || done}<span
              class={["rail-on", { "into-done": index === kids.length - 1 }]}
              aria-hidden="true"
            ></span>{/if}
          <button
            class="row kid-row"
            tabindex="-1"
            onclick={() => choose(kid.key)}
            oncontextmenu={(e) => openSessionMenu(`session:${kid.key}`, e)}
            data-testid="started-session"
          >
            <span
              class={["dot", {
                live: isLive(kid),
                dormant: kid.status === "dormant",
                recent: dotAge(kid, now) === "recent",
                stale: dotAge(kid, now) === "stale",
                working: conducting(kid),
                unread: kid.unread,
                permission: isAsking(kid),
              }]}
              title={kidStays === null ? stateWord(kid) : `${stateWord(kid)}, ${kidStays.line}`}
            ></span>
            <span class="fit">
              {#snippet kidLabel()}
                <span class={["label", { unread: kid.unread || isAsking(kid), unnamed: rowName(kid) === null }]}
                  >{rowName(kid) ?? "New session"}</span
                >
              {/snippet}
              {#if destination}
                <span class="named">{@render kidLabel()}<MachineTag name={movedMachine(destination)} testid="session-moved" /></span>
              {:else if hostOf(kid.project) === null}
                {@render kidLabel()}
              {:else}
                <!-- Its name and its machine's mark go as one, so the name
                     is cut before the mark. -->
                <span class="named">{@render kidLabel()}{@render onMachine(kid)}</span>
              {/if}
              {#if otherAccount(kid)}<span
                  class="account"
                  title="Started under the {accountLabel(kid.account)} account"
                  data-testid="started-account">login: {loginLabel(kid)}</span
                >{/if}
              {#if kid.project !== parent.project}<span class="where" data-testid="started-where"
                  >{projectLabel(kid.project)}</span
                >{/if}
              {#if !trust && !isAsking(kid) && role === null && does === null && (kid.runsOn ?? kid.model) !== null}
                <span class="model" data-testid="started-model">{sessionModelName(kid)}</span>
              {/if}
            </span>
            {#if trust}
              <span class="model asking" data-testid="started-trust">Waiting for trust</span>
            {:else if isAsking(kid)}
              <span class="model asking" data-testid="started-asking">asking</span>
            {:else if resumesWords(kid) !== null}
              <span
                class="model"
                title="Goes on by itself when the usage limit resets"
                data-testid="started-resumes">{resumesWords(kid)}</span
              >
            {:else if does !== null}
              <span class="model role" data-testid="started-doing">{does}</span>
            {:else if role !== null}
              <span class="model role" data-testid="started-role">{role}</span>
            {/if}
            {#if isStopping(kid.key)}<span class="when stopping" data-testid="session-stopping">Stopping</span>
            {:else}<span class="when">{since(activeShown(kid, now), now)}</span>{/if}
            <span class="state told"
              >{stateWord(kid)}{#if kidStays !== null}, {kidStays.line}{/if}</span
            >
          </button>
          {#if destination?.stage === "done" && !hostOf(kid.project)}
            <span class="actions">
              <button class="icon" tabindex="-1" onclick={() => void closeSessionAsking(kid)}
                aria-label={removeLabel()} title={removeLabel()} data-testid="close-session">×</button>
            </span>
          {:else if leavesTo(kid, false)}
            {@render leaveButton(shownName(kid), "Done", () => leave(kid, "Done"))}
          {/if}
          {@render sessionMenuFor(`session:${kid.key}`)}
        </div>
        {@render subagents(kid, true, index < kids.length - 1 || done, false, index === kids.length - 1 && done)}
        {/if}
      {/each}
    </div>
  {/if}
{/snippet}

<!-- A past session of the project on screen, to resume where it ran: one
     line, like a row left from the last quit, with its time. -->
{#snippet pastRow(path: string, transcript: HistoryEntry)}
  <div class={["session past-row", { cursor: current === `past:${transcript.id}` }]} data-row="past:{transcript.id}">
    <button
      class="row past"
      tabindex="-1"
      onclick={() => resume(path, transcript)}
      disabled={!isReady()}
      title={historyLabel(transcript)}
      data-testid="past-session"
    >
      <span class="dot"></span>
      <span class={["label", { unnamed: !hasName(transcript) }]}>{historyLabel(transcript)}</span>
      {#if transcript.cwd}<span class="tag where" title={transcript.cwd} data-testid="session-where"
          >{lastSegment(transcript.cwd)}</span
        >{/if}
      {#if hasAccounts() && loginLabel({ project: path, ...transcript }) !== "Default"}
        <span class="tag account" data-testid="past-account" title={transcript.account ?? "Default"}>login: {loginLabel({ project: path, ...transcript })}</span>
      {/if}
      <span class="when">{since(turnAt(transcript), now)}</span>
    </button>
  </div>
{/snippet}

<!-- A project's name, with the part of the path that tells it from
     another of the same name dimmed in front of it. -->
{#snippet projectName(path: string)}
  {const full = $derived(projectLabelIn(path, visibleProjects))}
  {const cut = $derived(full.lastIndexOf("/") + 1)}
  {#if cut > 0}<span class="prefix">{full.slice(0, cut)}</span>{/if}{full.slice(cut)}
{/snippet}

<!-- A project's own menu, under the button that opened it, or over it
     near the pane's foot. -->
{#snippet projectMenuFor(path: string)}
  {#if projectMenu?.path === path}
    <div
      class={["menu project-menu", { up: projectMenu.up }]}
      data-card
      {@attach fromAction(hangMenu)}
      {@attach fromAction(coversBrowser)}
      role="menu"
      data-testid="project-menu"
    >
      {#if alsoHereOn(path) !== null}
        {const alsoHere = $derived(alsoHereOn(path))}
        <!-- The one place that says another computer is connected. -->
        <p class="who-here" data-testid="project-menu-also"><span class="pc"></span>Also connected from {alsoHere}</p>
        <div class="separator" role="separator"></div>
      {/if}
      {#each projectItems as item, index (item.id)}
          {#if (item.apart || (item.destructive && !item.joined)) && index > 0}<div class="separator" role="separator"></div>{/if}
          <button
            role="menuitem"
            tabindex="-1"
            class={{
              at: projectMenuAt === index,
              destructive: item.destructive,
              told: item.detail !== undefined,
            }}
            onclick={() => fromProjectMenu(item)}
            disabled={item.disabled}
            aria-label={item.detail === undefined ? undefined : item.label}
            aria-describedby={item.detail === undefined ? undefined : `${item.id}-detail`}
            data-testid={item.id}
          >
            <span>{item.label}</span>
            {#if item.detail !== undefined}<small class="detail" id="{item.id}-detail" data-testid="{item.id}-detail">{item.detail}</small>{/if}
          </button>
      {/each}
    </div>
  {/if}
{/snippet}

<!-- The ⋯ that opens a project's menu, shown while the pointer is on its
     row. -->
{#snippet moreButton(path: string)}
  <button
    class={["add-here more", { open: projectMenu?.path === path }]}
    tabindex="-1"
    onclick={(e) => openProjectMenu(path, e)}
    aria-haspopup="menu"
    aria-expanded={projectMenu?.path === path}
    aria-label="More for {projectLabel(path)}"
    title={moreTitle(path)}
    data-testid="project-more"
    ><svg class="glyph" viewBox="0 0 16 16" aria-hidden="true"
      ><circle cx="3.5" cy="8" r=".9" /><circle cx="8" cy="8" r=".9" /><circle cx="12.5" cy="8" r=".9" /></svg
    ></button
  >
{/snippet}

<!-- A project's header: its name, with the part of the path that tells it
     from another of the same name dimmed, what else tells it apart, and a
     button for a new session in it. Its ⋯, or a right click, opens its
     menu, which is where closing it is. It stays in view while its rows
     scroll under it. -->
{#snippet projectRow(project: { path: string; isGit: boolean })}
  {const closed = $derived(projectFolded(project.path))}
  {const summary = $derived(closed ? summaryOf(project.path) : null)}
  <div
    class={["project", {
      on: screenProject !== null && pathsOf(project.path).includes(screenProject),
      marked: isMarked(project.path),
      cursor: current === `project:${project.path}`,
    }]}
    data-row="project:{project.path}"
    data-testid="project-head"
  >
    <button
      class="project-fold"
      tabindex="-1"
      aria-expanded={!closed}
      aria-label="{closed ? 'Expand' : 'Collapse'} {projectLabelIn(project.path, visibleProjects)}"
      title={closed ? "Expand" : "Collapse"}
      onclick={(event) => foldProjects(event.altKey ? split.active.map(item => item.path) : [project.path], !closed)}
      oncontextmenu={(event) => openProjectMenu(project.path, event)}
      data-testid="project-fold"
    >
      {@render chevron(!closed)}
    </button>
    <button
      class="row project-row"
      tabindex="-1"
      aria-current={isMarked(project.path) ? "true" : undefined}
      onclick={() => pickProject(project.path)}
      oncontextmenu={(e) => openProjectMenu(project.path, e)}
      title={project.path}
    >
      <span class="name">{@render projectName(project.path)}</span>
      <span class="project-marks">
        {#if accountOf(project.path) !== null}<span class="tag account" data-testid="project-account" title={accountHarnesses().map(agent => `${harnessLabel(agent)}: ${loginLabel({project:project.path, agent, account:accountOf(project.path)})} login`).join("; ")}
            >{accountOf(project.path)}</span
          >{/if}
        {#if !owner(project.path) && hostOf(project.path) !== null}<span class="host" data-testid="project-host">{machineName(hostOf(project.path)!)}</span>{/if}
        {#if !project.isGit}<span class="flag" title="Not a git repository">no git</span>{/if}
        {#if summary}
          <span class="project-summary" title={summary.title} aria-label={summary.title} data-testid="project-summary">
            <span class={["dot", {
              live: summary.dot === "working",
              working: !summary.offline && summary.dot === "working",
              offline: summary.offline,
              permission: summary.dot === "asking",
              unread: summary.dot === "unread",
              recent: summary.dot === "recent",
              stale: summary.dot === "stale",
            }]}></span>
            {#if summary.waiting}<span>{summary.waiting}</span>{/if}
          </span>
        {/if}
      </span>
    </button>
    {@render moreButton(project.path)}
    {#if startsIn(project.path)}
      <button
        class="add-here"
        tabindex="-1"
        onclick={() => offer(project.path)}
        disabled={!isReady()}
        aria-label="New session in {projectLabelIn(project.path, visibleProjects)}"
        title="New session"
        data-testid="project-new-session"><svg class="glyph" viewBox="0 0 16 16" aria-hidden="true"><path d="M8 3v10M3 8h10" /></svg></button
      >
    {/if}
    {@render projectMenuFor(project.path)}
  </div>
{/snippet}

<!-- Under a project on a machine out of reach: what is wrong, that its
     sessions run on, when the next try is, and the one thing to press. -->
{#snippet reachLine(path: string)}
  {const reach = $derived(reachOf(path))}
  {#if machineLists.ready && hostOf(path) && !owner(path)}
    <div class="reach" data-testid="machine-left">This machine is no longer in the account.</div>
  {:else if reach !== null}
    <div
      class={["reach", { closable: reach.closable, cursor: current === `reach:${path}` }]}
      data-row="reach:{path}"
      data-testid="reach-line"
    >
      {#if reach.closable}
        <button
          class="reach-close"
          tabindex="-1"
          onclick={() => closeReach(reach)}
          aria-label="Close"
          title="Close"
          data-testid="reach-close"><Icon name="x" size={10} /></button
        >
      {/if}
      <p class="reach-text">{reach.text}</p>
      <div class="reach-foot">
        {#if reach.status !== null}
          <span class="reach-status" data-testid="reach-status"
            ><OffWord turning={reach.turning} text={reach.status} /></span
          >
        {/if}
        <button
          class="reach-act"
          tabindex="-1"
          disabled={reach.resting}
          onclick={() => actOnReach(reach)}
          data-testid="reach-action">{REACH_ACTION[reach.action]}</button
        >
      </div>
    </div>
  {/if}
{/snippet}

<!-- A project kept from when Chord reached machines over ssh: its name and
     machine, what to do to have it back, and Remove. Nothing opens it. -->
{#snippet leftoverProject(path: string)}
  {const name = $derived(machineName(hostOf(path) ?? path))}
  <section class="proj" data-testid="leftover-project">
    <div class="project">
      <div class="row project-row leftover" title={path}>
        <span class="name">{lastSegment(pathOn(path))}</span>
        <span class="host" data-testid="project-host">{name}</span>
      </div>
    </div>
    <div class={["reach", { cursor: current === `leftover:${path}` }]} data-row="leftover:{path}">
      <p class="reach-text">
        Chord no longer uses ssh. Run <code>{SIGN_IN}</code> on {name}, or just <code>chord-remote sign-in</code> if Homebrew installed it, then pick its machine and open the project again.
      </p>
      <div class="reach-foot">
        <button
          class="reach-act"
          tabindex="-1"
          onclick={() => removeLeftover(path)}
          aria-label="Remove {lastSegment(pathOn(path))}"
          data-testid="leftover-remove">Remove</button
        >
      </div>
    </div>
  </section>
{/snippet}

<!-- What stands under a project's name, in the order the keyboard walks
     it. Each row is drawn in a slot of its own, which is what fades and
     what moves: a row that goes leaves the ones below it to close the gap
     rather than jump into it. The fold stays where it is while open, its
     chevron down, with the rows it holds under it. -->
{#snippet projectBody(path: string)}
  {const { entries, tail, held } = $derived(bodies.get(path) ?? NO_BODY)}
  {const open = $derived(showsEarlier(path))}
  {#each entries as entry (entry.slot)}
    <div class="row-slot" animate:rowMove={held} in:rowFade|local out:rowFade|local>
      {@render entryRows(path, entry, false)}
    </div>
  {/each}
  <!-- One quiet line at the end counts what the project keeps out of
       sight: its past sessions, the tail of its quiet rows, and the
       sessions this window does not list. Open, the tail stands under
       it, then one row that opens the dialog to resume the rest from. With
       no tail the line opens that dialog itself. -->
  {const outside = $derived(outsideOf(path))}
  {const calling = $derived(open ? null : foldCalls(tail))}
  {#if tail.length > 0 || outside > 0}
    <button
      class={["fold tail", { cursor: current === `more:${path}` }]}
      tabindex="-1"
      onclick={() => (tail.length > 0 ? toggleEarlier(path) : openResume(path))}
      aria-expanded={tail.length > 0 ? open : undefined}
      data-row="more:{path}"
      data-testid="earlier-fold"
    >
      {@render chevron(open && tail.length > 0)}
      <span class="fold-text">{earlierLabel(tail.length + outside)}</span>
      {#if calling !== null && calling.dot !== null}
        <span class="fold-calls" role="img" title={calling.title} aria-label={calling.title} data-testid="earlier-calls">
          <span class={["dot", { permission: calling.dot === "asking", unread: calling.dot === "unread" }]}></span>
          <span>{calling.waiting}</span>
        </span>
      {/if}
    </button>
    {#if open && tail.length > 0}
      {#each tail as entry (entry.slot)}
        <div class="row-slot" animate:rowMove={held} in:rowFade|local out:rowFade|local>
          {@render entryRows(path, entry, true)}
        </div>
      {/each}
      {#if outside > 0}
        <button
          class={["fold tail", { cursor: current === `earlier:${path}` }]}
          tabindex="-1"
          onclick={() => openResume(path)}
          data-row="earlier:{path}"
          data-testid="earlier-sessions"
        >
          <svg class="chev history" viewBox="0 0 16 16" aria-hidden="true"
            ><path d="M2.8 8a5.2 5.2 0 1 0 1.5-3.7" /><path d="M2.6 2.6v2.6h2.6" /><path d="M8 5.2V8l1.9 1.2" /></svg
          >
          <span class="fold-text">{outside} more from before…</span>
        </button>
      {/if}
    {/if}
  {/if}
  {#each waitingHere(path) as one (one.token)}
    {@render awayRow(path, one)}
  {/each}
{/snippet}

<!-- A session of another machine: an open circle for its dot, green while
     a turn runs there and warm when one was cut off, its machine as a tag
     on the second line, and how it stands there, or the last thing it said
     while it is open live. -->
{#snippet awayRow(path: string | null, one: ElsewhereSession)}
  {const last = $derived(lastThere(one))}
  {const liveOne = $derived(liveOf(one.token))}
  {const liveShown = $derived(sessions.active)}
  <div
    class={["session away-row", {
      on: away.open === one.token || (away.open === null && liveShown !== null && byKey(liveShown)?.token === one.token),
      cursor: current === `away:${one.token}`,
    }]}
    data-row="away:{one.token}"
  >
    <button
      class="row line two"
      tabindex="-1"
      onclick={() => pickAway(path, one)}
      oncontextmenu={path === null ? undefined : (e) => openSessionMenu(`away:${one.token}`, e)}
      title={elsewhereName(one)}
      data-testid="elsewhere-row"
    >
      <span
        class={["dot away", { working: one.turn === "running", cut: one.turn === "cutOff" }]}
        data-turn={one.turn}
      ></span>
      <span class="first">
        <span class={["label strong", { unread: liveOne !== null && (liveOne.unread || isAsking(liveOne)) }]}>{elsewhereName(one)}</span>
        {#if last !== null}<span class="when">{one.turn === "running" ? "now" : since(last, now)}</span>{/if}
      </span>
      <span class="second">
        {#if one.machine !== null}<MachineTag name={apart(one.machine)} testid="elsewhere-row-machine" />{/if}
        <span class="note" data-testid="elsewhere-row-state"
          >{#each rowParts(one, liveOne?.note ?? null) as part, at (part.text)}{#if at > 0}{" · "}{/if}<span
              class={{ warm: part.tone === "warm", live: part.tone === "live" }}>{part.text}</span
            >{/each}</span
        >
      </span>
    </button>
    {@render sessionMenuFor(`away:${one.token}`)}
  </div>
{/snippet}

{#snippet listedRow(item: Listed)}
  {const { machine: target, row, id } = $derived(item)}
  {const live = $derived(!showStatus(target))}
  {const attached = $derived(heldSession(item))}
  {const at = $derived(activeAt(row))}
  {const name = $derived(row.title || "New session")}
  {const request = $derived(row.waits === "unknown" ? "Needs you" : row.waitsFor || row.lastLine || (row.waits ? "Needs you" : ""))}
  {const line = $derived(machineView.pending?.id === id ? "Opening…" : request)}
  {const movingNow = $derived(continuing.moves[row.token])}
  {const second = $derived(picked === ALL || !!line || !!movingNow)}
  <div class={["session away-row", { on: isShown(item), off: !live && picked === ALL, cursor: current === id }]} data-row={id}>
    <button class={["row line", { two: second }]} tabindex="-1"
      onclick={() => inPane(() => openListed(item))} oncontextmenu={e => openSessionMenu(id, e)}
      title={name} data-testid="elsewhere-row">
      <span class={["dot", {
        away: !live,
        recent: live && recency(at, now) === "recent",
        stale: live && recency(at, now) === "stale",
        working: live && !!row.running,
        unread: live && needs(row),
        permission: live && !!row.waits,
      }]}></span>
      <span class="first">
        <span class={["label", { strong: runsThere(row), unread: live && needs(row) }]}>{name}</span>
        {#if attached && isStopping(attached.key)}<span class="when stopping" data-testid="session-stopping">Stopping</span>
        {:else if at}<span class="when">{live && row.running ? "now" : since(at, now)}</span>{/if}
      </span>
      {#if second}
        <span class="second">
          {#if picked === ALL}<MachineTag name={machineLabel(target)} testid="elsewhere-row-machine" />{/if}
          <span class={["note", { asking: live && !!row.waits }]} data-testid="elsewhere-row-state">{movingNow ? movePart(row.token, movingNow).text : line ?? ""}</span>
        </span>
      {/if}
    </button>
    {#if item.children.length}
      <button class="child-fold" tabindex="-1" aria-expanded={!opened[id]} aria-label="Started sessions"
        onclick={() => toggle(id)}>{@render chevron(!opened[id])}</button>
    {/if}
    {#if attached && listedLeavesTo(item)}
      {@render leaveButton(name, "Earlier", () => leave(attached, "Earlier", item))}
    {/if}
    {@render sessionMenuFor(id)}
  </div>
  {#if item.children.length && !opened[id]}
    <div class="children">
      {#each item.children as child (child.id)}{@render listedRow(child)}{/each}
    </div>
  {/if}
{/snippet}

<!-- One entry under a project: a session with its subagents and the
     sessions it started, or a past session. -->
{#snippet entryRows(path: string, entry: Entry, tucked: boolean)}
  {const done = $derived(finishedUnder(entry))}
  {const kids = $derived(entry.kind === "session" && !isCollapsed(entry.session) ? childrenOf(entry.session) : [])}
  {const subs = $derived(entry.kind === "session" ? (subGroups.get(entry.session.key) ?? []) : [])}
  {const line = $derived(lineOf(entry.id))}
  {#if line !== null}
    <div class={["session left", { cursor: current === entry.id }]} data-row={entry.id}>{@render leftLine(entry.id, line)}</div>
    {#if line.said === "Stopped" && kids.length > 0}{@render rail(line.session)}{/if}
  {:else if entry.kind === "listed"}
    {@render listedRow(entry.item)}
  {:else if entry.kind === "session"}
    {@render sessionRow(entry.session, tucked)}
    {@render subagents(entry.session, false, false, kids.length > 0, done.length > 0)}
    {@render rail(entry.session)}
  {:else}
    {@render pastRow(path, entry.transcript)}
  {/if}
  {#if done.length && line === null}
    {const fold = $derived(`done:${entry.id}`)}
    <!-- The line into these rows starts where what stands above them
         leaves off: the session's own dot, or the rail of its subagents
         or of the sessions it started. -->
    <div
      class={["finished", {
        "from-dot": kids.length === 0 && subs.length === 0,
        "after-subs": kids.length === 0 && subs.length > 0,
        "after-kids": kids.length > 0,
      }]}
    >
      <button class={["fold tail done-fold", { cursor: current === fold }]} tabindex="-1" data-row={fold}
        data-testid="finished-fold" aria-expanded={!!opened[fold]} onclick={() => toggle(fold)}>
        <span class="rail-in" aria-hidden="true"></span>
        {@render chevron(!!opened[fold])}
        <span class="fold-text">Done · {done.length}</span>
      </button>
      {#if opened[fold]}
        {#each done as child, index}
          {const id = $derived(`${fold}:${child.id}`)}
          <button class={["fold tail done-child", { on: "session" in child && sessions.active === child.session.key && away.open === null, cursor: current === id }]} tabindex="-1" data-row={id}
            data-testid="finished-session" onclick={() => openFinished(child)}>
            <span class="rail-in" aria-hidden="true"></span>
            {#if index < done.length - 1}<span class="rail-on" aria-hidden="true"></span>{/if}
            <span class="dot"></span>
            <span class="fold-text">{child.label}</span>
          </button>
        {/each}
      {/if}
    </div>
  {/if}
{/snippet}

<!-- On the pane's title row: the order the projects are listed in, and
     the menu with the ways to open a project and the settings. Both are on
     the cursor path, and the arrows walk a menu's items while it is open. -->
{#snippet titleTools()}
  <div class={["tools", { folded: drawnFolded }]} inert={folded}>
    <button
      class={["sort", { cursor: current === "sort", open: sortOpen }]}
      tabindex="-1"
      onclick={openSort}
      aria-haspopup="menu"
      aria-expanded={sortOpen}
      data-row="sort"
      data-testid="project-sort"
      aria-label="Sort projects: {sortLabel}"
      title="Sort projects: {sortLabel}"
      ><svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3 4.5h10M3 8h7M3 11.5h4" /></svg></button
    >
    {#if sortOpen}
      <div class="menu sort-menu" data-card {@attach fromAction(hangMenu)} {@attach fromAction(coversBrowser)} role="menu" data-testid="project-sort-menu">
        {#each SORTS as choice, index (choice.sort)}
          <button
            role="menuitemradio"
            tabindex="-1"
            aria-checked={layout.projectSort === choice.sort}
            class={{ at: sortAt === index }}
            onclick={() => pickSort(choice.sort)}
            data-testid="project-sort-{choice.sort}"
          >
            <span>{choice.label}</span>
            {#if layout.projectSort === choice.sort}<svg class="tick" viewBox="0 0 16 16" aria-hidden="true"
                ><path d="m3.5 8.5 3 3 6-7" /></svg
              >{/if}
          </button>
        {/each}
      </div>
    {/if}
    <button
      class={["tool", { cursor: current === "menu" }]}
      tabindex="-1"
      onclick={openMenu}
      aria-haspopup="menu"
      aria-expanded={menuOpen}
      aria-label="More"
      title="Open or create a project, or open settings"
      data-row="menu"
      data-testid="sessions-menu"
      ><svg class="glyph" viewBox="0 0 16 16" aria-hidden="true"
        ><circle cx="3.5" cy="8" r=".9" /><circle cx="8" cy="8" r=".9" /><circle cx="12.5" cy="8" r=".9" /></svg
      ></button
    >
    {#if menuOpen}
      <div
        class="menu more-menu"
        data-card
        {@attach fromAction(hangMenu, () => ({ gap: 4 }))}
        {@attach fromAction(coversBrowser)}
        role="menu"
        data-testid="sessions-menu-items"
      >
        {#each menuItems as item, index (item.id)}
          {#if item.apart}<div class="separator" role="separator"></div>{/if}
          <button
            role="menuitem"
            tabindex="-1"
            class={{ at: menuAt === index }}
            onclick={() => fromMenu(item)}
            disabled={item.disabled}
            title={item.title}
            data-testid={item.id}
          >
            <span>{item.label}</span>
            {#if item.chord}<kbd class="chord">{item.chord}</kbd>{/if}
          </button>
        {/each}
      </div>
    {/if}
  </div>
{/snippet}

<Pane id="sessions" title="Projects &amp; sessions" meta="" head={titleTools}>
  {#if folded}
    <button
      class="unfold"
      onpointerdown={(e) => e.preventDefault()}
      onclick={unfold}
      disabled={!unfoldable}
      aria-label="Show sessions"
      title="Show sessions ({describe(chordFor('toggle.sessions'))})"
      data-testid="unfold-sessions"></button>
  {/if}

  {#if editor.closing !== null || reopenQuestion !== null}
    <!-- Closing a session or a project whose tabs hold the only copy of
         unsaved edits, or whose shells are busy, asks first, here where it
         was closed; so does reopening a session the other way in the
         middle of a turn. -->
    <div class={["closing", { folded: drawnFolded }]} inert={folded} bind:this={closingStrip}>
      {#if reopenQuestion !== null}
        <ConfirmStrip
          question={reopenQuestion.question}
          detail={reopenQuestion.detail}
          action="Stop and reopen"
          alternative={reopenAsk?.held ? { label: "Write a message first", onClick: reopenWriteFirst } : null}
          safe={reopenAsk?.held ?? false}
          onConfirm={reopenConfirm}
          onCancel={reopenCancel}
          testid="reopen-session"
        />
      {:else if editor.closing !== null && editor.closing.keys.length > 0}
        <ConfirmStrip
          question="Close {editor.closing.what} with unsaved edits?"
          detail="{editor.closing.keys.length === 1 ? '1 file' : `${editor.closing.keys.length} files`} open beside it {editor.closing.keys.length === 1 ? 'has' : 'have'} edits not yet saved: {unsavedNames(editor.closing.keys).join(', ')}.{closingAside(editor.closing.kind, editor.closing.busy)}"
          action="Close without saving"
          alternative={{ label: "Save and close", onClick: () => void closingSave() }}
          safe
          onConfirm={closingDrop}
          onCancel={closingCancel}
          testid="close-owner"
        />
      {:else if busyAsk !== null}
        <ConfirmStrip
          question={busyAsk.question}
          detail={busyAsk.detail}
          action={busyAsk.action}
          onConfirm={closingDrop}
          onCancel={closingCancel}
          testid="close-owner"
        />
      {/if}
    </div>
  {/if}

  {#if reopenError !== null}
    <div class={["error-row", { folded: drawnFolded }]} inert={folded}>
      <p class="error" role="alert" data-testid="reopen-error">{reopenError}</p>
      <button
        class="dismiss"
        tabindex="-1"
        onclick={() => (reopenError = null)}
        aria-label="Dismiss"
        title="Dismiss"
        data-testid="reopen-error-dismiss">×</button
      >
    </div>
  {/if}

  {#if workspace.error}
    <div class={["error-row", { folded: drawnFolded }]} inert={folded}>
      <p class="error" data-testid="project-error">{workspace.error}</p>
      <button
        class="dismiss"
        tabindex="-1"
        onclick={() => (workspace.error = null)}
        aria-label="Dismiss"
        title="Dismiss"
        data-testid="project-error-dismiss">×</button
      >
    </div>
  {/if}

  <!-- What shows of the field in the folded column opens go to, as the
       field does. The column stays the one stop for Tab, and the keyboard
       stays with its pane until go to takes it. -->
  {#if folded}
    <div class="find">
      <button
        tabindex="-1"
        onpointerdown={(e) => {
          e.preventDefault();
          e.stopPropagation();
        }}
        onclick={openGoTo}
        aria-label="Go to a session or project"
        title="Go to a session or project ({describe(chordFor('goto'))})"
        data-testid="folded-go-to"
      ></button>
    </div>
  {/if}

  {#if machines.length && folded && wide}
    <div class="folded-machine"><MachinePicker folded here={hereCount} {now} /></div>
  {/if}

  <!-- One tab stop with a cursor inside, the tree's pattern. The rows stay
       buttons for the mouse; the keyboard goes through here. -->
  <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class={["nav", { folded: drawnFolded, wide }]}
    inert={folded}
    tabindex="0"
    aria-label="Projects and sessions"
    bind:this={nav}
    onclickcapture={onSecondClick}
    onkeydown={onKeydown}
    onpointerdown={onPointerdown}
    onpointerover={onPointerover}
    onfocusin={onFocusin}
    onfocusout={onFocusout}
    data-testid="sessions-nav"
  >
  <!-- The way to any session or project, which is the palette's go to, and
     a new session, asked for in the palette, on the same cursor as the
     rows. -->
  <div class="head">
    <button class={["go", { cursor: current === "go" }]} tabindex="-1" onclick={openGoTo} data-row="go" data-testid="go-to">
      <svg class="glyph" viewBox="0 0 16 16" aria-hidden="true"><circle cx="7" cy="7" r="4.2" /><path d="m10.2 10.2 3 3" /></svg>
      <span class="go-text">Go to a session or project</span>
      <kbd>{describe(chordFor("goto"))}</kbd>
    </button>
    <button
      class={["add", { cursor: current === "new" }]}
      tabindex="-1"
      onclick={newFromHead}
      disabled={!startPaths.length || !isReady()}
      aria-label="New session"
      title="New session"
      data-row="new"
      data-testid="new-session"><svg class="glyph" viewBox="0 0 16 16" aria-hidden="true"><path d="M8 3v10M3 8h10" /></svg></button
    >
  </div>
  {#if machines.length}
    {#if !folded}
      <MachinePicker bind:this={picker} here={hereCount} cursor={current === "machines"} {now} />
    {:else}
      <div class="machine-space"></div>
    {/if}
  {/if}
  <div class="tree no-select">
      {#if machine && showStatus(machine)}
        <div class="machine-status" role="status" data-testid="machine-status">
          {#if machine.state === "closed"}
            {machineLabel(machine)} is not open to your other machines.<br /><br />
            On {machineLabel(machine)}, turn on <strong>Use this machine from my others</strong> in Settings › Your machines.
          {:else}
            {machineStatus(machine, now)}
          {/if}
        </div>
      {/if}
      {#each projectSlots as { project, clone } (clone ? clone.job.id : project!.path)}
        {#if clone}
          {const job = $derived(clone.job)}
          {const host = $derived(hostOf(job.path))}
          {const action = $derived(cloneAction(clone))}
          {const connection = $derived(cloneConnection(job.path))}
          <section class="proj cloning" data-testid="clone-row">
            <div class="clone-title">
              <strong title={pathOn(job.project)}>{lastSegment(job.project)}</strong>
              <span>{host ? machineName(host) : `this ${thisKind()}`}</span>
            </div>
            {#if connection}<p>{connection}</p>{/if}
            {#if job.state === "failed" || clone.error}
              <p class="reason">{clone.error ?? diagnostic(job.message || "Could not clone this repository.")}</p>
            {:else}
              <div class="meter">
                {job.state === "cancelling" ? "Cancelling…" : job.state === "complete" ? "Opening…" : `Cloning ${job.percent}%`}
                <progress value={job.percent} max="100" aria-label="Cloning"></progress>
              </div>
            {/if}
            <div class="clone-actions">
              {#if action}
                <button tabindex="-1" class={{ cursor: current === `clone:${job.id}` }} data-row="clone:{job.id}"
                  onclick={action.run} data-testid="clone-action">{action.label}</button>
              {/if}
              {#if job.state === "failed" || (job.state === "complete" && clone.error)}
                <button tabindex="-1" class={{ cursor: current === `dismiss:${job.id}` }} data-row="dismiss:{job.id}"
                  onclick={() => dismissClone(job.id)} data-testid="clone-dismiss">Dismiss</button>
              {/if}
            </div>
          </section>
        {:else if project}
        <section class={["proj", { dimmed: machine && showStatus(machine) }]} data-testid="project-section">
          {@render projectRow(project)}
          {#if !projectFolded(project.path)}
            {@render reachLine(project.path)}
            {@render projectBody(project.path)}
          {/if}
        </section>
        {/if}
      {/each}

      {#each workspace.leftover as path (path)}
        {@render leftoverProject(path)}
      {/each}

      <!-- The projects nobody has used for a while, folded at the foot:
           each with when it was last used, and its menu on hover in that
           time's place. Picking one brings it forward, and it is in use
           again. -->
      {#if split.inactive.length > 0}
        <div class="inactive" data-testid="inactive">
          <button
            class={["inactive-head", { cursor: current === "inactive" }]}
            tabindex="-1"
            onclick={() => toggle("inactive")}
            aria-expanded={opened.inactive === true}
            data-row="inactive"
            data-testid="inactive-fold"
          >
            {@render chevron(opened.inactive === true)}
            <span class="inactive-title">Inactive</span>
            <span class="inactive-count"
              >{split.inactive.length} {split.inactive.length === 1 ? "project" : "projects"}</span
            >
          </button>
          {#if opened.inactive}
            {#each idle as project (project.path)}
              {const used = $derived(view.byPath.get(project.path)?.used || lastUsed(project.path))}
              <div
                class={["idle", { marked: isMarked(project.path), cursor: current === `idle:${project.path}` }]}
                data-row="idle:{project.path}"
                in:rowFade|local
                out:rowFade|local
              >
                <button
                  class="row idle-row"
                  tabindex="-1"
                  aria-current={isMarked(project.path) ? "true" : undefined}
                  onclick={(e) => void wake(project.path, e.detail > 0)}
                  oncontextmenu={(e) => openProjectMenu(project.path, e)}
                  title={project.path}
                  data-testid="inactive-project"
                >
                  <span class="name">{@render projectName(project.path)}</span>
                  {#if accountOf(project.path) !== null}<span class="tag account">{accountOf(project.path)}</span>{/if}
                  {#if !owner(project.path) && hostOf(project.path) !== null}<span class="host">{machineName(hostOf(project.path)!)}</span>{/if}
                  <span class="when" data-testid="inactive-when">{used === null ? "" : since(used, now)}</span>
                </button>
                <span class="actions">{@render moreButton(project.path)}</span>
                {@render projectMenuFor(project.path)}
              </div>
            {/each}
            {#if idle.length < split.inactive.length}
              <button
                class={["fold idle-more", { cursor: current === "idle-more" }]}
                tabindex="-1"
                onclick={() => toggle("idle-more")}
                data-row="idle-more"
                data-testid="inactive-more"
                >{@render chevron(false)}<span class="fold-text">{split.inactive.length - idle.length} more</span></button
              >
            {/if}
          {/if}
        </div>
      {/if}
  </div>
  <!-- The runs of continuing that wait on the user with no project in use
       to be shown under, in a fold of their own at the foot, drawn
       like a project's fold of its other machines' sessions. It is not
       there while none waits. -->
  {#if alone.length > 0}
    <div class="waits" data-testid="waits-on-you">
      <button
        class={["fold tail", { cursor: current === "waits" }]}
        tabindex="-1"
        onclick={() => (opened.waits = !waitsOpen)}
        aria-expanded={waitsOpen}
        data-row="waits"
        data-testid="waits-fold"
      >
        {@render chevron(waitsOpen)}
        <span class="fold-text">Waits on you · {alone.length}</span>
      </button>
      {#if waitsOpen}
        {#each alone as one (one.session.token)}
          <div class="row-slot" animate:rowMove in:rowFade|local out:rowFade|local>
            {@render awayRow(null, one.session)}
          </div>
        {/each}
      {/if}
    </div>
  {/if}
  </div>
  <!-- Subagents as they start, said once each, outside the rows, which
       are inert while the pane is folded. -->
  <p class="state told" aria-live="polite" data-testid="subagent-said">{subagentSaidNow}</p>
  <!-- What became of the row last put away or stopped. -->
  <p class="state told" aria-live="polite" data-testid="left-said">{leftSaid}</p>
</Pane>

<style>
  /* The button the folded pane is, laid over it so a click anywhere but
     on the go to field opens it. */
  :global([data-pane="sessions"] > .body) {
    position: relative;
  }

  .unfold {
    position: absolute;
    inset: 0;
    z-index: 3;
    padding: 0;
    border: 0;
    background: none;
    cursor: pointer;
  }

  .unfold:disabled {
    cursor: default;
  }

  /* Over the start of the go to field, wherever the strips above the list
     put it: the list under it is inert. */
  .find {
    position: relative;
    z-index: 4;
    height: 0;
    flex: none;
  }

  .find button {
    position: absolute;
    top: 10px;
    left: 10px;
    width: calc(var(--folded) - 10px);
    height: 30px;
    padding: 0;
    border: 0;
    background: none;
    cursor: pointer;
  }

  .find:hover + .nav .go {
    color: var(--ink-2);
  }

  /* Folded, every row keeps its place and its height and shows only what
     says whose sessions these are: a project's name, cut at the column's
     edge, and the dots of the sessions under it. The go to field above
     them is cut the same way. Nothing moves when the pane
     opens again. */
  .nav.folded {
    mask-image: linear-gradient(to right, #000 calc(var(--folded) - 9px), transparent calc(var(--folded) - 2px));
  }

  /* Folded wide, the start of each session's name shows beside its dot,
     and the start of each count, such as Done and Earlier, beside its
     chevron. They fade out over the last few pixels before the column's
     edge, so the rows read whole up to it rather than dimmed. */
  .nav.folded.wide {
    mask-image: linear-gradient(to right, #000 calc(var(--folded) - 10px), transparent calc(var(--folded) - 2px));
  }

  .nav.folded .project-row .name {
    text-overflow: clip;
  }

  /* The column is too narrow for the part of a path that tells two
     projects of one name apart: it shows the name. */
  .nav.folded .prefix {
    display: none;
  }

  .nav.folded .label,
  .nav.folded .when,
  .nav.folded .secrets,
  .nav.folded .on-machine,
  .nav.folded .second,
  .nav.folded .model,
  .nav.folded .where,
  .nav.folded .disclose,
  .nav.folded .tag,
  .nav.folded .state,
  .nav.folded .actions,
  .nav.folded .icon,
  .nav.folded .host,
  .nav.folded .flag,
  .nav.folded:not(.wide) .fold,
  .nav.folded .add-here,
  .nav.folded:not(.wide) .inactive,
  .nav.folded .cursor::before,
  .error-row.folded {
    visibility: hidden;
  }

  .nav.folded.wide .session:not(.sub) .label {
    visibility: visible;
  }

  /* The head: a field that opens go to, and beside it the accent button
     that asks for a new session. */
  .nav:has(.machine-space, :global(.machines)) .head { padding-bottom: 4px; }
  .machine-space { height: 35px; flex: none; }
  /* It says which machine is in view. A click goes to the column under it. */
  .folded-machine { position: relative; z-index: 4; height: 0; top: 44px; flex: none; pointer-events: none; }
  .machine-status { margin: 8px 12px; padding: 10px 11px; border-radius: var(--radius); background: var(--surface-2); color: var(--ink-2); font: 12px/1.45 var(--chrome); overflow-wrap: anywhere; }
  .machine-status strong { color: var(--ink); font-weight: 600; }
  .folded .machine-status { display: none; }
  .dimmed { opacity: .55; }
  .children { margin-left: var(--row-pad-x); border-left: 1px solid var(--rule); }
  .child-fold { padding: 4px; border: 0; background: none; color: var(--ink-3); }
  .head {
    flex: none;
    display: flex;
    gap: 6px;
    padding: 10px 10px 8px;
  }

  .glyph {
    width: 14px;
    height: 14px;
    flex: none;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.6;
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  .go {
    flex: 1;
    min-width: 0;
    height: 30px;
    display: flex;
    align-items: center;
    gap: 7px;
    padding: 0 9px;
    border: 1px solid var(--field-border);
    border-radius: var(--radius);
    background: var(--field-bg);
    font-family: var(--chrome);
    font-size: var(--field-size);
    color: var(--ink-3);
    text-align: left;
    cursor: pointer;
  }

  .go:hover {
    color: var(--ink-2);
  }

  .go-text {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  kbd {
    flex: none;
    padding: 0 4px;
    border: 1px solid var(--rule-strong);
    border-radius: var(--radius-tag);
    font: 11px/16px var(--chrome);
    color: var(--ink-3);
  }

  /* The terminal look's monospace words fill the field at the pane's
     default width, so they take the chord's room there; the palette and the
     keys list still show the chord. */
  :global(:root:not([data-look])) .go kbd {
    display: none;
  }

  .add {
    flex: none;
    width: 30px;
    height: 30px;
    display: grid;
    place-items: center;
    padding: 0;
    border: 0;
    border-radius: var(--radius);
    background: var(--accent);
    color: var(--on-accent, var(--bg));
    cursor: pointer;
  }

  .add:disabled {
    opacity: 0.5;
    cursor: default;
  }

  /* The head's controls show the cursor as a ring, while the keyboard is
     in the pane. */
  .nav:focus-within .go.cursor,
  .nav:focus-within .add.cursor,
  :global([data-pane="sessions"]:has(.nav:focus-within)) .tools .cursor {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }

  .nav:focus-within .head .cursor::before {
    content: none;
  }

  /* The sort and the menu, at the end of the pane's title row. */
  /* Taller than the title's line, they reach into the header's padding
     rather than make the row taller than the header beside it. */
  .tools {
    position: relative;
    margin: -4px 0 -4px auto;
    display: flex;
    align-items: center;
    gap: 2px;
    font-family: var(--chrome);
    font-size: var(--fold-size);
    color: var(--ink-3);
  }

  .tools.folded {
    visibility: hidden;
  }

  /* The title's row keeps room for its tools, and the title gives way
     first. */
  :global([data-pane="sessions"] > header > .head) {
    flex: none;
    align-self: center;
  }

  .sort,
  .tool {
    flex: none;
    width: 22px;
    height: 22px;
    padding: 0;
    display: grid;
    place-items: center;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    color: var(--ink-3);
    cursor: pointer;
  }

  .sort svg,
  .sort-menu .tick {
    width: 14px;
    height: 14px;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.6;
    stroke-linecap: round;
    stroke-linejoin: round;
    flex: none;
  }

  .sort:hover,
  .sort.open {
    background: var(--surface-2);
    color: var(--ink);
  }

  .sort-menu {
    min-width: 150px;
  }

  .sort-menu button {
    align-items: center;
  }

  .sort-menu button.at {
    background: var(--surface-2);
    color: var(--ink);
  }

  .sort-menu .tick {
    color: var(--accent);
  }

  .tool:hover,
  .tool[aria-expanded="true"] {
    background: var(--surface-2);
    color: var(--ink);
  }

  /* Every menu of the pane keeps its items' width, and hangMenu places it
     by the window, over the next pane where it is the wider. */
  .menu {
    position: fixed;
    inset: auto;
    width: max-content;
    height: fit-content;
    min-width: 184px;
    margin: 0;
    padding: 4px 0;
    overflow: visible;
    color: inherit;
    background: var(--paint-surface);
    border: 1px solid var(--rule-strong);
    border-radius: var(--radius);
    box-shadow: 0 8px 24px color-mix(in srgb, black 25%, transparent);
  }

  .menu > button {
    display: flex;
    width: 100%;
    align-items: baseline;
    justify-content: space-between;
    gap: 16px;
    padding: 5px var(--pane-pad);
    border: 0;
    background: none;
    font-size: 12.5px;
    color: var(--ink-2);
    text-align: left;
    white-space: nowrap;
    cursor: pointer;
  }

  .menu > button:hover:not(:disabled) {
    background: var(--surface-2);
    color: var(--ink);
  }

  .menu > button.at:not(:disabled) {
    background: var(--surface-2);
    color: var(--ink);
  }

  .menu .separator {
    height: 1px;
    margin: 4px 0;
    background: var(--rule);
  }

  .more-menu {
    width: min(270px, calc(100vw - 16px));
    padding: 5px;
    border: 0;
    border-radius: 9px;
    box-shadow: 0 0 0 1px var(--rule), 0 14px 34px -14px rgb(0 0 0 / 0.4);
  }

  .more-menu > button {
    padding: 6px 10px;
    border-radius: var(--radius-sm);
    font: 12.5px var(--chrome);
    color: var(--ink);
  }

  .more-menu > button.at:not(:disabled) {
    background: var(--accent-soft);
  }

  .more-menu .separator {
    margin: 5px;
  }

  .menu > button.destructive,
  .menu > button.destructive:hover:not(:disabled),
  .menu > button.destructive.at:not(:disabled) {
    color: var(--del);
  }

  /* The label is dimmed, not the reason under it, which stays readable. */
  .menu > button:disabled {
    cursor: default;
  }

  .menu > button:disabled > :not(.detail) {
    opacity: 0.45;
  }

  /* Where a project is, when it is not here. */
  .host {
    flex: none;
    margin-left: 6px;
    padding: 0 4px;
    border: 1px solid var(--rule);
    border-radius: var(--radius-tag);
    font-size: 9.5px;
    letter-spacing: var(--label-track-fine);
    color: var(--ink-3);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    max-width: 12ch;
  }

  .nav {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    outline: none;
  }

  .tree {
    flex: 1;
    overflow-y: auto;
    /* The last row scrolls clear of the quick chats bubble over the foot. */
    padding: 0 0 50px;
    min-height: 0;
    /* The rows and the pinned headers stack inside the list, so the
       scroll bar the list draws over them stays above every one. */
    isolation: isolate;
  }

  .cloning {
    padding: 0 max(var(--row-inset), 14px) 0 calc(var(--row-inset) + var(--row-pad-x));
    font-size: var(--meta-size);
    color: var(--ink-2);
  }
  .clone-title, .meter, .clone-actions {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .clone-title { justify-content: space-between; padding: 6px 0; }
  .clone-title strong, .clone-title span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .clone-title strong { color: var(--ink); font-size: 13px; }
  .clone-title span { flex-shrink: 0; max-width: 46%; }
  .cloning p { margin: 0; overflow-wrap: anywhere; }
  .reason { color: var(--del); white-space: pre-wrap; user-select: text; }
  .meter progress { flex: 1; min-width: 0; height: 4px; accent-color: var(--accent); }
  .clone-actions { flex-wrap: wrap; padding-top: 3px; }
  .clone-actions button {
    background: none;
    color: var(--ink-2);
    font: inherit;
    border: 0;
    padding: 3px;
    border-radius: var(--radius-sm);
    cursor: pointer;
  }
  .clone-actions button:hover, .clone-actions button.cursor {
    background: var(--accent-soft);
    color: var(--accent);
  }

  /* A project and what stands under it. A hairline separates it from the
     one above. */
  .proj + .proj {
    margin-top: 6px;
    padding-top: 2px;
    border-top: 1px solid var(--head-rule);
  }

  /* The project's header stays in view while its rows scroll under it,
     until the next project's pushes it out. It spans the pane's width so
     nothing shows past its edges as the rows go under it. */
  .proj > .project {
    position: sticky;
    top: 0;
    z-index: 2;
    margin: 0;
    /* The right side keeps its button clear of the overlay scroll bar,
       which takes the pointer over the list's last 19px. */
    padding: 0 max(var(--row-inset), 12px) 0 var(--row-inset);
    border-radius: 0;
    background: var(--pane-bg);
  }

  /* The project on screen while none of its rows drawn is. */
  .proj > .project.marked {
    background: linear-gradient(var(--accent-soft), var(--accent-soft)), var(--pane-bg);
  }

  /* With a background the header that stays in view carries the pane's
     tint, so the rows still pass under it and nothing shows a seam. */
  :global(:root[data-background][data-look="modern"]) .proj > .project {
    background: linear-gradient(var(--tint-side), var(--tint-side)), var(--tint-backdrop);
  }

  :global(:root[data-background][data-look="modern"]) .proj > .project.marked {
    background: linear-gradient(var(--accent-soft), var(--accent-soft)), linear-gradient(var(--tint-side), var(--tint-side)), var(--tint-backdrop);
  }

  .project-fold {
    flex: none;
    align-self: stretch;
    /* Keep the glyph and name on their columns even in the 12px gutter. */
    --extra: max(0px, 18px - var(--row-inset) - var(--row-pad-x));
    position: relative;
    width: calc(var(--row-inset) + var(--row-pad-x) + var(--extra));
    margin-left: calc(-1 * var(--row-inset));
    margin-right: calc(-1 * var(--extra));
    display: grid;
    place-content: center;
    border: 0;
    padding: 0 var(--extra) 0 0;
    background: none;
    color: var(--ink-3);
    cursor: pointer;
  }

  .project:hover .project-fold {
    color: var(--ink);
  }

  .project-fold + .project-row {
    padding-left: 0;
  }

  /* The name yields first. Once only its first few characters fit,
     the tags share the remaining space with the summary. */
  .project-marks {
    display: flex;
    align-items: center;
    gap: inherit;
    flex: none;
    max-width: calc(100% - 3ch - 7px);
  }

  .project-marks:empty {
    display: none;
  }

  .project-marks .host,
  .project-marks .tag.account {
    flex-shrink: 1;
    min-width: 0;
    max-width: none;
  }

  .project-row .flag {
    white-space: nowrap;
  }

  .project-summary {
    display: flex;
    align-items: center;
    flex: none;
    gap: 6px;
    min-width: calc(var(--dot) + 6px + 2ch);
    margin-left: 2px;
    font-size: var(--fold-size);
    font-variant-numeric: tabular-nums;
    color: var(--ink);
  }

  .nav.folded .project-fold[aria-expanded="false"] .chev {
    visibility: hidden;
  }

  .nav.folded .project-summary {
    position: absolute;
    left: 0;
    top: 0;
    bottom: 0;
    margin: 0;
    min-width: 0;
    width: calc(var(--row-inset) + var(--row-pad-x));
    justify-content: center;
  }

  .nav.folded .project-summary > :not(.dot) {
    display: none;
  }

  .project-row {
    padding-top: calc(var(--row-pad-y) + 2px);
    gap: 7px;
  }

  /* A project nothing reaches is told, not pressed. */
  .project-row.leftover,
  .project-row.leftover:hover {
    background: none;
    cursor: default;
  }

  /* The account a project runs under, in the header's quieter hand. */
  .project .tag.account {
    color: var(--ink-2);
    border-color: var(--rule-strong);
  }

  .add-here {
    flex: none;
    width: 22px;
    height: 22px;
    margin-right: calc(var(--row-pad-x) - 6px);
    display: grid;
    place-items: center;
    padding: 0;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    color: var(--ink-3);
    cursor: pointer;
  }

  .add-here:hover:not(:disabled) {
    background: var(--surface-2);
    color: var(--ink);
  }

  /* A project's ⋯: there while the pointer is on its row, or its menu is
      open. */
  .add-here.more {
    opacity: 0;
  }

  .project:hover .add-here.more,
  .idle:hover .add-here.more,
  .add-here.more.open {
    opacity: 1;
  }

  .add-here.more.open {
    background: var(--surface-2);
    color: var(--ink);
  }

  .project-menu {
    min-width: 150px;
  }

  .session-menu {
    min-width: 190px;
  }

  /* An item that opens a submenu ends in a chevron, and stays lit while
     its submenu is open. */
  .menu > button.open:not(:disabled) {
    background: var(--surface-2);
    color: var(--ink);
  }

  .sub-chev {
    flex: none;
    align-self: center;
    display: inline-flex;
    margin-left: auto;
    color: var(--ink-3);
  }

  .menu.sub {
    min-width: 160px;
  }

  .menu.sub.destinations {
    min-width: min(226px, 90vw);
  }

  /* The machine a session on another machine runs on, as a quiet laptop
     after its name. */
  .on-machine {
    flex: none;
    align-self: center;
    display: inline-flex;
    margin-left: 6px;
    color: var(--ink-3);
  }

  /* On a row of another machine's session the name takes only its own
     width, so the mark follows it; what comes after the mark, the lock
     and the time, keeps to the end as on every row. */
  .first.away .label {
    flex: 0 1 auto;
  }

  .first.away .on-machine {
    margin-right: auto;
  }

  .first.away .when {
    margin-left: 0;
  }

  /* A started session's name with its machine's mark, kept on one line
     so the name is cut before the mark. */
  .kid-row .named {
    flex: 0 1 auto;
    min-width: 0;
    display: flex;
    align-items: baseline;
  }

  /* The secrets a session holds: a quiet lock before its time. */
  .secrets {
    flex: none;
    align-self: center;
    display: inline-flex;
    margin-left: 6px;
    color: var(--ink-3);
  }

  .menu .chord {
    flex: none;
    margin-left: auto;
    font-size: 11px;
  }

  .add-here:disabled {
    opacity: 0.5;
    cursor: default;
  }

  /* The cursor is a bar at the pane's left edge, clear of any text: every
     row spans the pane's width, so the bar sits in the same place whatever
     the row's own indent. It shows while the keyboard is in the pane, and
     only then: a highlight that outlives the keyboard would look like a
     second selection. */
  .cursor {
    position: relative;
  }

  .nav:focus-within .project.cursor::before,
  .nav:focus-within .inactive-head.cursor::before {
    left: 0;
    width: 2px;
    pointer-events: none;
  }

  .nav:focus-within .cursor::before {
    content: "";
    position: absolute;
    left: 3px;
    top: 3px;
    bottom: 3px;
    width: 3px;
    border-radius: 2px;
    background: var(--accent);
  }

  .project,
  .session {
    --row-bg: var(--pane-bg);
    display: flex;
    align-items: center;
    margin: 0 var(--row-inset);
    border-radius: var(--radius);
    /* The fill moves from row to row rather than jumping between them. */
    transition: background-color 120ms ease;
  }

  .session {
    position: relative;
  }

  /* What stands in the place of a row put away or stopped: the words and
     the way back at the left, clear of where the row's × was. */
  .session.left,
  .session.left:hover {
    background: var(--surface-2);
  }

  .left-line {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    min-width: 0;
    padding: 0 10px 0 25px;
    font-family: var(--chrome);
    font-size: 11.5px;
    color: var(--ink-2);
    white-space: nowrap;
  }

  .kid .left-line {
    padding-left: 42px;
  }

  .left-line button {
    padding: 0 2px;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    font: inherit;
    color: var(--accent);
    cursor: pointer;
  }

  .left-line button:hover {
    text-decoration: underline;
  }

  /* A row of a machine out of reach. */
  .project-summary .dot.offline,
  .session.off > .row {
    opacity: 0.5;
  }

  .reach {
    position: relative;
    margin: 2px var(--row-inset) 6px;
    padding: 8px 10px;
    border-radius: var(--radius);
    background: var(--surface-2);
    font-size: var(--label-size);
    line-height: 1.4;
    color: var(--ink-2);
  }

  .reach-text {
    margin: 0;
  }

  /* The text keeps clear of the close button in the card's corner. */
  .reach.closable .reach-text {
    padding-right: 16px;
  }

  /* Its middle stands on the first line of the text. */
  .reach-close {
    position: absolute;
    top: 6px;
    right: 4px;
    display: grid;
    place-items: center;
    width: 20px;
    height: 20px;
    padding: 0;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    color: var(--ink-3);
    cursor: pointer;
  }

  .reach-close:hover {
    color: var(--ink);
  }

  .reach-foot {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: 4px;
    color: var(--ink-3);
  }

  .reach-status {
    flex: 1;
    min-width: 0;
  }

  .reach-act {
    margin-left: auto;
    padding: 2px 8px;
    border: 1px solid var(--rule-strong);
    border-radius: var(--radius);
    background: var(--pane-bg);
    color: var(--ink);
    font: inherit;
    cursor: pointer;
  }

  .reach-act:disabled {
    opacity: 0.45;
    cursor: default;
  }

  .project-menu button.told,
  .session-menu button.told {
    flex-direction: column;
    align-items: flex-start;
    gap: 1px;
  }

  /* Another computer on the project's machine, said quietly at the menu's
     top, with the dot a connected computer wears. */
  .project-menu .who-here {
    display: flex;
    align-items: center;
    gap: 7px;
    margin: 0;
    padding: 5px 12px 4px;
    font-size: var(--label-size);
    color: var(--ink-3);
  }

  .project-menu .who-here .pc {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--add);
  }

  .session-menu button.told {
    height: auto;
    padding-top: 4px;
    padding-bottom: 4px;
  }

  .session-menu .detail,
  .project-menu .detail {
    max-width: 260px;
    font-size: var(--label-size);
    line-height: 1.35;
    color: var(--ink-3);
    white-space: normal;
  }

  .session:hover {
    --row-bg: var(--surface-2);
    background: var(--row-bg);
  }

  /* The row's own button takes the time's place on its first line while
     the pointer is on the row, so it never covers a word. */
  .actions {
    position: absolute;
    top: var(--row-pad-y);
    right: calc(var(--row-pad-x) - 5px);
    height: calc(var(--row-size) * 1.5);
    display: flex;
    align-items: center;
    opacity: 0;
  }

  .session:hover .actions,
  .idle:hover .actions,
  .actions:focus-within {
    opacity: 1;
  }

  .session:not(.away-row):hover > .row .when,
  .idle:hover > .row .when {
    visibility: hidden;
  }

  .session:hover > .row .when.stopping {
    visibility: visible;
  }

  .kid .actions {
    top: 3px;
    height: calc(var(--fold-size) * 1.5);
  }

  .past-row .past {
    flex: 1;
  }

  .row {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 7px;
    line-height: 1.5;
    text-align: left;
    padding: var(--row-pad-y) var(--row-pad-x);
    border: 0;
    background: none;
    font-family: var(--chrome);
    font-size: var(--row-size);
    color: var(--ink-2);
    cursor: pointer;
  }

  .project-row .name {
    color: var(--ink);
    font-weight: var(--project-weight);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }


  .flag {
    font-size: 10px;
    color: var(--ink-3);
    flex: none;
  }

  /* A session's row: the dot in a column of its own beside the first
     line, and each line laid out on its own, so what the second carries
     at its end takes nothing from the name on the first. The dot sits
     under the project's name, so the folded column keeps it in view. */
  .row.line {
    display: grid;
    grid-template-columns: calc(var(--dot) + 10px) minmax(0, 1fr);
    row-gap: 1px;
    align-items: center;
  }

  .row.line .dot {
    grid-column: 1;
    grid-row: 1;
  }

  .first,
  .second {
    grid-column: 2;
    min-width: 0;
    display: flex;
    align-items: baseline;
  }

  .first {
    grid-row: 1;
  }

  .second {
    grid-row: 2;
    font-size: var(--label-size);
    line-height: 1.35;
    color: var(--ink-3);
  }

  .first .label,
  .second .note {
    flex: 1;
  }

  /* A fork's glyph, one icon's width before its name. */
  .fork-glyph {
    flex: none;
    align-self: center;
    display: inline-flex;
    align-items: center;
    margin-right: 4px;
    color: var(--ink-3);
  }

  /* The chat a session drawn in its project was started by: a small
     bubble after its name that goes to the chat. */
  .chat-tag {
    flex: none;
    align-self: center;
    display: inline-flex;
    align-items: center;
    height: 16px;
    margin-left: 6px;
    padding: 0 3px;
    border: 1px solid var(--accent-soft);
    border-radius: var(--radius-tag);
    color: var(--accent);
    cursor: pointer;
  }

  .chat-tag:hover {
    border-color: var(--accent);
  }

  /* The model, or a folded starter's dots, at the second line's end. */
  .meta {
    flex: none;
    display: inline-flex;
    align-items: center;
    gap: 3px;
    padding-left: 10px;
    white-space: nowrap;
    color: var(--ink-3);
  }

  /* A plugin's mark: its icon and count, as quiet as the model while all
     is well, and a step stronger in the colour of what needs the user when
     something failed or waits on them. Marks never shrink; the line beside
     them gives way first, and a row draws two at most. */
  .plugin-mark {
    flex: none;
    display: inline-flex;
    align-items: center;
    align-self: center;
    gap: 3px;
    padding-left: 8px;
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
    color: var(--ink-3);
  }

  .plugin-mark[data-state="busy"] {
    color: var(--ink-2);
  }

  .plugin-mark[data-state="waiting"] {
    color: var(--accent);
    font-weight: 600;
  }

  .plugin-mark[data-state="failed"] {
    color: var(--del);
    font-weight: 600;
  }

  /* A starter keeps the end of its second line for its chevron. */
  .starter .second {
    padding-right: 18px;
  }

  .disclose {
    position: absolute;
    right: calc(var(--row-pad-x) - 4px);
    top: calc(var(--row-pad-y) + var(--row-size) * 1.5 + 1px);
    width: 18px;
    height: calc(var(--label-size) * 1.35);
    padding: 0;
    display: grid;
    place-items: center;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    color: var(--ink-3);
    cursor: pointer;
  }

  .disclose:hover {
    color: var(--ink);
  }

  /* A live row's name in ink. One that needs the user, unread or asking,
     is a step stronger still, so what needs them reads at a glance. */
  .label.strong {
    color: var(--ink);
  }

  .note.asking {
    color: var(--accent);
  }

  .model {
    min-width: 0;
    padding-left: 8px;
    font-size: var(--label-size);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    color: var(--ink-3);
  }

  /* Past sessions are history until you open one, so they sit back from the
     live rows rather than competing with them. */
  .past {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 7px;
    border: 0;
    border-radius: var(--radius);
    background: none;
    font-family: var(--chrome);
    font-size: var(--row-size);
    color: var(--ink-3);
    cursor: pointer;
    text-align: left;
    padding-right: var(--row-pad-x);
  }

  .past:hover:not(:disabled) {
    background: var(--surface-2);
    color: var(--ink-2);
  }

  .past:disabled {
    cursor: default;
  }

  /* The name starts where a session's does: past the dot's column, which
     is 10px wider than the dot, and the row's gap after it. */
  .past .dot {
    margin-right: 10px;
  }

  .session.on {
    --row-bg: var(--accent-soft);
    background: var(--row-bg);
  }

  .session.on .label {
    color: var(--ink);
  }

  /* A row nothing names yet reads "New session", quietly, on or off. */
  .label.unnamed,
  .session.on .label.unnamed {
    color: var(--ink-3);
  }

  .label,
  .note {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  /* What the agent left for the row: a line under the name, in the same
     hand, quieter. */
  .note {
    font-size: var(--label-size);
    line-height: 1.35;
    color: var(--ink-3);
  }

  /* A goal met, in the colour of done work, or stopped short, warm. */
  .note.goal.ok {
    color: var(--add);
  }

  .note.goal.warm {
    color: var(--dormant);
  }

  .state {
    font-size: 10px;
    color: var(--ink-3);
    flex: 0 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .state.told {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip: rect(0 0 0 0);
    white-space: nowrap;
  }

  /* Where a past session ran, when not in the project itself. */
  .tag.where {
    color: var(--accent);
    border-color: var(--accent-soft);
    max-width: 10ch;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .tag {
    flex: none;
    font-size: 9.5px;
    letter-spacing: var(--label-track-fine);
    color: var(--ink-3);
    border: 1px solid var(--rule);
    border-radius: var(--radius-tag);
    padding: 0 4px;
    line-height: 1.4;
  }

  /* The account a project runs under, when it is not the agents' own. */
  .tag.account {
    color: var(--accent);
    border-color: var(--accent-soft);
    max-width: 10ch;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  /* The dot says how the session stands: green while it was active lately,
     yellow once it has been quiet for a while, the accent while it waits
     for you, and the quiet grey once it is done or ended. Only asking is a
     ring. */
  .dot {
    --done: color-mix(in srgb, var(--ink-3) 60%, transparent);
    width: var(--dot);
    height: var(--dot);
    flex: none;
    border: 1px solid var(--done);
    border-radius: 50%;
    background: var(--done);
  }

  /* Another machine's session: an open circle, green while a turn runs
     there, warm once one was cut off. */
  .dot.away {
    background: none;
    border-color: var(--ink-3);
    animation: none;
  }

  .dot.away.working {
    border-color: var(--add);
    box-shadow: 0 0 0 3px color-mix(in srgb, var(--add) 22%, transparent);
  }

  .dot.away.cut {
    border-color: var(--dormant);
  }

  .second :global(.machine-tag) {
    max-width: 55%;
    overflow: hidden;
    text-overflow: ellipsis;
    margin-right: 6px;
  }

  .second .note .warm {
    color: var(--dormant);
  }

  .second .note .live {
    color: var(--add);
  }

  .dot.live,
  .dot.recent {
    background: var(--add);
    border-color: var(--add);
  }

  /* Not active for a while, whether a process runs behind it or not. */
  .dot.stale {
    background: var(--dormant);
    border-color: var(--dormant);
  }

  /* At work: the dot breathes. Waiting for you: the accent, and the name
     stronger, until you look. */
  .dot.working {
    animation: breathe 1.2s ease-in-out infinite;
  }

  .dot.unread {
    background: var(--accent);
    border-color: var(--accent);
    box-shadow: 0 0 0 2px var(--accent-soft);
  }

  .label.unread {
    color: var(--ink);
    font-weight: 500;
  }


  /* Asking: a hollow accent ring, whatever else the dot was. */
  .dot.permission {
    background: var(--clear-surface);
    border-color: var(--accent);
    box-shadow: 0 0 0 2px var(--accent-soft);
    animation: none;
  }

  @keyframes breathe {
    0%,
    100% {
      opacity: 1;
    }
    50% {
      opacity: 0.35;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .dot.working {
      animation: none;
    }

    .project,
    .session {
      transition: none;
    }
  }

  .icon {
    flex: none;
    border: 0;
    background: none;
    color: var(--ink-3);
    font-size: 14px;
    line-height: 1;
    padding: 2px 8px;
    cursor: pointer;
    opacity: 0;
  }

  .session:hover .icon,
  .icon:focus-visible {
    opacity: 1;
  }

  .actions .icon {
    padding: 2px 5px;
  }

  .actions .icon:hover {
    color: var(--accent);
  }

  .fold {
    display: flex;
    align-items: center;
    gap: 5px;
    width: 100%;
    min-width: 0;
    margin: 0 0 4px;
    border: 0;
    background: none;
    font-family: var(--chrome);
    font-size: 11px;
    color: var(--ink-3);
    cursor: pointer;
    padding: 2px var(--row-pad-x) 2px var(--row-indent);
  }

  /* The rows that count what a project keeps out of sight, the tail of
     its quiet rows and its earlier sessions, in the quieter hand: laid
     out in a session row's columns, the glyph centred under the dots and
     the words where the names start. */
  /* The finished sessions a session started. The rail that leads into
     their count is the one into a started session, and the count's chevron
     and words stand in a started session's dot and name columns. Open,
     they hang on a rail of their own from the chevron, one step further
     in. The lengths here are from the pane's edge, less the indent of the
     rows' own box. */
  .finished {
    --indent: calc(var(--dot) + 17px);
    --into: calc(var(--row-inset) + var(--row-pad-x) + var(--dot) / 2 - 0.5px);
    --from: calc(var(--into) + var(--dot) / 2 + 14.5px);
    margin-left: var(--indent);
  }

  .finished .fold.tail {
    position: relative;
    align-items: center;
  }

  .finished .fold.tail.done-fold {
    --rail-x: calc(var(--into) - var(--indent));
    grid-template-columns: 14px minmax(0, 1fr);
    column-gap: calc(var(--dot) / 2 + 1px);
    padding-left: calc(var(--from) - 6.5px - var(--indent));
  }

  .finished .fold.tail.done-fold .chev {
    margin: 0;
  }

  .finished .fold.tail.done-child {
    --rail-x: calc(var(--from) - var(--indent));
    grid-template-columns: var(--dot) minmax(0, 1fr);
    column-gap: 8px;
    padding-left: calc(var(--from) + 15px - var(--indent));
  }

  /* The first of them reaches up to where a dot in the chevron's place
     would end. */
  .finished .fold.tail.done-child:nth-of-type(2) {
    --rail-reach: calc(var(--row-pad-y) + var(--fold-size) * 0.75 - var(--dot) / 2);
  }

  .finished .fold.tail.done-child:nth-of-type(2) .rail-on,
  .finished .fold.tail.done-child:nth-of-type(2) .rail-in {
    top: calc(-1 * var(--rail-reach));
  }

  .finished .fold.tail.done-child:nth-of-type(2) .rail-in {
    height: calc(50% + var(--rail-reach));
  }

  /* The rail into the count crosses the gap below what stands above it. */
  .finished.after-subs .done-fold .rail-in {
    top: -1px;
    height: calc(50% + 1px);
  }

  .finished.after-kids .done-fold .rail-in {
    top: -3px;
    height: calc(50% + 3px);
  }

  /* With nothing hanging in between, the rail starts in the session's own
     row, under its dot. */
  .session:has(+ :global(.finished.from-dot))::after {
    content: "";
    position: absolute;
    top: calc(50% + var(--dot) / 2);
    bottom: 0;
    left: calc(var(--row-pad-x) + var(--dot) / 2 - 0.5px);
    border-left: 1px solid var(--rule-strong);
    pointer-events: none;
  }

  .session:has(> .row.two):has(+ :global(.finished.from-dot))::after {
    top: calc(var(--row-pad-y) + var(--row-size) * 0.75 + var(--dot) / 2);
  }

  /* The keyboard's bar stands where it does on a session's row, clear of
     the rails. */
  .nav:focus-within .finished .fold.tail.cursor::before {
    left: calc(var(--row-inset) + 3px - var(--indent));
  }

  /* The narrowest column hides the count, so no rail leads to it. */
  .nav.folded:not(.wide) .into-done,
  .nav.folded:not(.wide) .session:has(+ :global(.finished.from-dot))::after {
    display: none;
  }

  .nav.folded:not(.wide) .rail-in:has(+ .into-done) {
    clip-path: none;
  }

  .fold.tail {
    display: grid;
    grid-template-columns: calc(var(--dot) + 10px) minmax(0, 1fr);
    column-gap: 7px;
    justify-items: start;
    margin: 0;
    padding: var(--row-pad-y) var(--row-pad-x) var(--row-pad-y) calc(var(--row-inset) + var(--row-pad-x));
    font-size: var(--fold-size);
  }

  .fold.tail:has(> .fold-calls) {
    grid-template-columns: calc(var(--dot) + 10px) minmax(0, max-content) auto;
  }

  .fold.tail .chev {
    margin: 0 0 0 calc(var(--dot) / 2 - 7px);
  }

  .fold.tail .chev.history {
    margin-left: calc(var(--dot) / 2 - 6.5px);
  }

  .fold-text {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .fold-calls {
    display: flex;
    align-items: center;
    flex: none;
    gap: 6px;
    margin-left: 2px;
    font-variant-numeric: tabular-nums;
    color: var(--ink);
  }

  /* Folded, the column has room for the dot alone: it stands in the
     chevron's place, under the dots of the sessions above it. It shows in
     the narrowest column too, where the rest of the line does not. */
  .nav.folded .fold.tail:has(> .fold-calls) {
    position: relative;
    grid-template-columns: calc(var(--dot) + 10px) minmax(0, 1fr);
  }

  .nav.folded .fold:has(> .fold-calls) .chev,
  .nav.folded .fold-calls > :not(.dot) {
    display: none;
  }

  .nav.folded .fold-calls {
    position: absolute;
    left: calc(var(--row-inset) + var(--row-pad-x));
    top: 0;
    bottom: 0;
    margin: 0;
    visibility: visible;
  }

  .nav.folded .fold:has(> .fold-calls) .fold-text {
    grid-column: 2;
  }

  .fold:hover {
    color: var(--ink-2);
  }

  /* The one glyph for a row that opens. */
  .chev {
    width: 14px;
    height: 14px;
    flex: none;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.6;
    stroke-linecap: round;
    stroke-linejoin: round;
    transition: transform 150ms ease;
  }

  .chev.open {
    transform: rotate(90deg);
  }

  @media (prefers-reduced-motion: reduce) {
    .chev {
      transition: none;
    }
  }

  /* The earlier sessions open a dialog: a clock turning back, drawn a
     little smaller so it weighs what the chevron does. */
  .chev.history {
    width: 13px;
    height: 13px;
    margin: 0 0.5px;
    stroke-width: 1.4;
  }

  /* The sessions a session started hang under it, a line each, joined to
     its dot by a rail: down the dot's column, then across to each one's
     own dot. The first reaches up past its starter's second line to the
     dot itself. */
  .kids {
    --rail-x: calc(var(--row-pad-x) + var(--dot) / 2 - 0.5px);
    --rail-reach: calc(var(--row-pad-y) + var(--label-size) * 1.35 + 1px + var(--row-size) * 0.75 - var(--dot) / 2);
    margin-bottom: 3px;
  }

  .rail-in,
  .rail-on {
    position: absolute;
    left: var(--rail-x);
    width: 9px;
    border-left: 1px solid var(--rule-strong);
    pointer-events: none;
  }

  .rail-in {
    top: 0;
    height: 50%;
    border-bottom: 1px solid var(--rule-strong);
    border-bottom-left-radius: var(--radius-sm);
  }

  .kid.first .rail-on,
  .kid.first .rail-in {
    top: calc(-1 * var(--rail-reach));
  }

  .kid.first .rail-in {
    height: calc(50% + var(--rail-reach));
  }

  /* A line that goes on past a row is straight through the whole of it.
     Its colour may be see-through, so the corner gives up the column they
     share. Its foot has room below, since a row may end between pixels. */
  .rail-on {
    top: 0;
    bottom: 0;
  }

  .rail-in:has(+ .rail-on) {
    clip-path: inset(0 0 -1px 1px);
  }

  /* Rows hang right under a session's subagents and carry on the rail
     theirs come down, across the gap below them. Under the line of a
     stopped starter there is no dot to reach up to. */
  .kids.after-subs .kid.first .rail-on,
  .kids.after-subs .kid.first .rail-in,
  .session.left + .kids .kid.first .rail-on,
  .session.left + .kids .kid.first .rail-in {
    top: -1px;
  }

  .kids.after-subs .kid.first .rail-in,
  .session.left + .kids .kid.first .rail-in {
    height: calc(50% + 1px);
  }

  /* A session's subagents hang under it on a rail of their own, a little
     smaller than the sessions it started; a started session's hang from
     its own dot, one step further in. */
  .subs {
    --rail-x: calc(var(--row-pad-x) + var(--dot) / 2 - 0.5px);
    --rail-reach: calc(var(--row-pad-y) + var(--label-size) * 1.35 + 1px + var(--row-size) * 0.75 - var(--dot) / 2);
    position: relative;
    margin-bottom: 1px;
  }

  .subs.deep {
    --rail-x: calc(var(--row-pad-x) + var(--dot) + 14px);
    --rail-reach: calc(3px + var(--fold-size) * 0.75 - var(--dot) / 2);
  }

  .sub.first .rail-on,
  .sub.first .rail-in {
    top: calc(-1 * var(--rail-reach));
  }

  .sub.first .rail-in {
    height: calc(50% + var(--rail-reach));
  }

  /* The rail of the sessions their starter started goes on past a
     started session's subagents to the next of them. */
  .rail-pass {
    position: absolute;
    top: 0;
    bottom: 0;
    left: calc(var(--row-inset) + var(--row-pad-x) + var(--dot) / 2 - 0.5px);
    border-left: 1px solid var(--rule-strong);
    pointer-events: none;
  }

  .sub-row {
    gap: 0;
    padding: 2px var(--row-pad-x) 2px calc(var(--rail-x) + 15px);
    font-size: calc(var(--fold-size) - 0.5px);
  }

  .sub-row .dot {
    width: calc(var(--dot) - 1px);
    height: calc(var(--dot) - 1px);
    margin-right: 8px;
  }

  /* A session that went on on another machine: the quiet dot, whatever
     state its row was left in here. */
  .session .dot.moved {
    border-color: var(--done);
    background: var(--done);
    box-shadow: none;
    animation: none;
  }

  .label.gone,
  .session.on .label.gone {
    color: var(--ink-3);
  }

  .tag.moved {
    margin-right: 6px;
    align-self: center;
    border-style: dashed;
    border-color: var(--rule-strong);
    white-space: nowrap;
  }

  .dot.bad {
    background: var(--del);
    border-color: var(--del);
  }

  .sub-glyph {
    flex: none;
    margin-right: 7px;
    color: var(--ink-3);
  }

  .sub-label {
    flex: 0 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--ink-2);
  }

  .sub.over .sub-label {
    color: var(--ink-3);
  }

  .sub-note {
    flex: none;
    max-width: 12ch;
    margin-left: auto;
    padding-left: 8px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--label-size);
    color: var(--ink-3);
  }

  .sub-note.asking {
    color: var(--accent);
  }

  .sub-note.bad {
    color: var(--del);
  }

  .sub-note + .when {
    margin-left: 0;
  }

  /* A subagent's row has no button of its own to give its time up to. */
  .session.sub:hover > .row .when {
    visibility: visible;
  }

  /* Folded to the narrow column, a session's subagents are a dot each,
     packed beside its rail to the column's edge, where their rows stand,
     and the rail runs straight past them to the sessions it started. */
  .sub-dots,
  .rail-through {
    display: none;
  }

  /* Never so far in that the column's fading edge takes the first. */
  .nav.folded .sub-dots {
    --dots-x: min(calc(var(--row-inset) + var(--rail-x) + 6px), calc(var(--folded) - 20px));
    position: absolute;
    top: 4px;
    left: var(--dots-x);
    width: max(var(--dot), calc(var(--folded) - 8px - var(--dots-x)));
    display: flex;
    flex-wrap: wrap;
    gap: 3px;
  }

  .nav.folded .rail-through {
    display: block;
    position: absolute;
    top: calc(-1 * var(--rail-reach));
    bottom: 0;
    left: calc(var(--row-inset) + var(--rail-x));
    border-left: 1px solid var(--rule-strong);
    pointer-events: none;
  }

  .nav.folded .sub {
    visibility: hidden;
  }

  /* With no words beside them, the dots differ in shape as well as
     colour: running is filled, asking a ring with a halo, done a plain
     hollow ring, failed a cross. */
  .sub-dots .dot.over {
    background: none;
  }

  .sub-dots .dot.bad {
    position: relative;
    border-color: transparent;
    background: none;
  }

  .sub-dots .dot.bad::before,
  .sub-dots .dot.bad::after {
    content: "";
    position: absolute;
    top: -1.5px;
    bottom: -1.5px;
    left: 50%;
    width: 1.5px;
    margin-left: -0.75px;
    border-radius: 1px;
    background: var(--del);
    transform: rotate(45deg);
  }

  .sub-dots .dot.bad::after {
    transform: rotate(-45deg);
  }

  /* A started session on one line. */
  .kid-row {
    display: flex;
    align-items: center;
    gap: 0;
    padding: 3px var(--row-pad-x) 3px calc(var(--rail-x) + 15px);
    font-size: var(--fold-size);
  }

  .kid-row .dot {
    margin-right: 8px;
  }

  /* The name, the account, the project and the model share one line that
     wraps what does not fit onto a second one out of sight, so what goes,
     goes whole: the project is cut down to a few letters first, then the
     model goes, then the project, then the account, and the name alone is
     cut last. */
  .kid-row .fit {
    flex: 1;
    min-width: 0;
    height: calc(var(--fold-size) * 1.5);
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    overflow: hidden;
  }

  .kid-row .label {
    flex: 0 1 auto;
  }

  .kid-row .where {
    flex: 1 1 4ch;
    max-width: max-content;
    min-width: 0;
    margin-left: 6px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--ink-3);
  }

  .kid-row .account {
    flex: none;
    max-width: 12ch;
    margin-left: 6px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--ink-3);
  }

  .kid-row .model {
    flex: none;
    margin-left: auto;
  }

  .kid-row .when,
  .model.asking,
  .model.role {
    flex: none;
  }

  .model.asking {
    color: var(--accent);
  }

  /* A starter folded: a small dot for each session it started. */
  .dot.mini {
    width: calc(var(--dot) - 2px);
    height: calc(var(--dot) - 2px);
  }

  /* The runs that wait with no project to be shown under: pinned under the
     scrolling projects and above the chats, behind the same hairline. */
  .waits {
    flex: none;
    max-height: 30%;
    overflow-y: auto;
    border-top: 1px solid var(--divider);
    /* Its last row stands clear of the quick chats bubble over the foot. */
    padding: 6px 0 50px;
    background: var(--pane-bg);
  }

  :global(:root[data-background][data-look="modern"]) .waits {
    background: linear-gradient(var(--tint-side), var(--tint-side)), var(--tint-backdrop);
  }

  .waits .fold {
    color: var(--ink-2);
  }

  /* The projects nobody has used for a while: one fold at the foot, behind
     a hairline, each project a single line with when it was last used. */
  .inactive {
    margin-top: 8px;
    padding-top: 6px;
    border-top: 1px solid var(--head-rule);
  }

  .inactive-head .chev {
    position: absolute;
    left: calc((var(--row-inset) + var(--row-pad-x) - 14px) / 2);
    color: var(--ink-3);
  }

  .inactive-head {
    position: relative;
    display: flex;
    align-items: center;
    gap: 6px;
    width: 100%;
    padding: var(--row-pad-y) calc(var(--row-inset) + var(--row-pad-x));
    border: 0;
    border-radius: var(--radius);
    background: none;
    font-family: var(--chrome);
    font-size: var(--row-size);
    text-align: left;
    color: var(--ink-2);
    cursor: pointer;
  }

  .inactive-head:hover {
    background: var(--surface-2);
  }

  .inactive-title {
    font-weight: var(--project-weight);
  }

  .inactive-count {
    color: var(--ink-3);
  }

  .idle {
    --row-bg: var(--pane-bg);
    position: relative;
    display: flex;
    align-items: center;
    margin: 0 var(--row-inset);
    border-radius: var(--radius);
  }

  .idle:hover {
    --row-bg: var(--surface-2);
    background: var(--row-bg);
  }

  .idle.marked,
  .done-child.on {
    --row-bg: var(--accent-soft);
    background: var(--row-bg);
    color: var(--ink);
  }

  .idle:hover .actions,
  .idle .actions:focus-within {
    opacity: 1;
  }


  .idle-row {
    padding-left: var(--row-indent);
  }

  .idle-row .name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .prefix {
    color: var(--ink-3);
    font-weight: normal;
  }

  .when {
    flex: none;
    min-width: 2.2em;
    margin-left: auto;
    padding-left: 10px;
    text-align: right;
    font-size: var(--label-size);
    font-variant-numeric: tabular-nums;
    color: var(--ink-3);
  }

  .idle-more {
    width: calc(100% - 2 * var(--row-inset));
    margin: 0 var(--row-inset);
    padding: var(--row-pad-y) var(--row-pad-x) var(--row-pad-y) var(--row-indent);
    font-size: var(--fold-size);
  }

  .error {
    margin: 0;
    padding: 12px var(--pane-pad);
    font-size: 12.5px;
    line-height: 1.5;
    color: var(--ink-3);
  }

  .error {
    color: var(--del);
  }

  .closing {
    flex: none;
    padding: 8px 10px 4px;
  }

  .closing.folded {
    visibility: hidden;
  }

  .error-row {
    display: flex;
    align-items: flex-start;
  }

  .error-row .error {
    flex: 1;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .dismiss {
    flex: none;
    margin: 10px var(--pane-pad) 0 0;
    border: 0;
    background: none;
    color: var(--ink-3);
    font-size: 14px;
    line-height: 1;
    cursor: pointer;
    padding: 2px 4px;
  }

  .dismiss:hover {
    color: var(--ink);
  }

  /* A session's name and its last line are the agent's or a caller's text:
     set apart, so nothing in them turns the row around. */
  .label,
  .note {
    unicode-bidi: isolate;
  }

  .run-step :global(svg) {
    display: inline-block;
    vertical-align: -2px;
  }
</style>
