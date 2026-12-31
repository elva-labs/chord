<script lang="ts">
  import { fromAction } from "svelte/attachments";
  import HostingOffer from "$lib/components/HostingOffer.svelte";
  import { followScreen, followPresence, shownRequest } from "$lib/presence.svelte";
  import { attention } from "$lib/attention.svelte";

  import { quickChats, floatChat } from "$lib/quickChats.svelte";
  import OffWord from "$lib/components/OffWord.svelte";
  import { offFor, offTurns, offWord } from "$lib/reconnect.svelte";
  import HooksNotice from "$lib/components/HooksNotice.svelte";
  import AccountOffer from "$lib/components/AccountOffer.svelte";
  import WorkflowTagButton from "$lib/components/WorkflowTagButton.svelte";
  import RunChip from "$lib/components/RunChip.svelte";
  import { onMount, tick, untrack } from "svelte";
  import "@xterm/xterm/css/xterm.css";

  import Pane from "$lib/components/Pane.svelte";
  import TerminalView from "$lib/components/TerminalView.svelte";
  import { openingComposer } from "$lib/components/conversation/Composer.svelte";
  import ConversationView from "$lib/components/conversation/ConversationView.svelte";
  import { core } from "$lib/core";
  import { manifests, readManifests } from "$lib/manifests.svelte";
  import { checkSetup, setup } from "$lib/setup.svelte";
  import { unsure } from "$lib/setupRows";
  import SetupChecks from "$lib/components/SetupChecks.svelte";
  import {
    HARNESSES,
    refreshHarnesses,
    harnesses,
    harnessLabel,
    capsOf,
    applyDetect,
    detectFailed,
    unavailableReason,
    lookingFor,
    whereLooked,
    harnessAt,
  } from "$lib/harness.svelte";
  import { shownGroup, terminals } from "$lib/terminals.svelte";
  import { terminalVisible, agentVisible, focusPane, layout, overlayHoldsKeyboard } from "$lib/layout.svelte";
  import {
    activeSession,
    byKey,
    rowName,
    launch,
    belled,
    refusedAsHeld,
    reopenOtherWay,
    reopeningRow,
    sessionModelName,
    sessions,
    resumeWithout,
    resumeWithoutProfile,
    profileGone,
    agentMissing,
    dismissKept,
    statusMessage,
    titled,
    waitingForMachine,
    restsUndecided,
    canStartHere,
    startHere,
    wake,
  } from "$lib/sessions.svelte";
  import { referenced } from "$lib/show.svelte";
  import { dropWaiting, reachable, sendWaitingNow, waitingLine } from "$lib/terminalWork.svelte";
  import type { Session } from "$lib/sessions.svelte";
  import {
    goOnIfCold,
    handleOf,
    runIdOf,
    launch as launchIntegrated,
    linkOf,
    reviewingOf,
    unspoken,
  } from "$lib/integrated.svelte";
  import { conductor, dismissRefusal, runStanding, workflowTag } from "$lib/conductor.svelte";
  import { goTo, pick, projectLabel, workspace } from "$lib/workspace.svelte";
  import { startsIn } from "$lib/orchestratorFolder.svelte";
  import { openChat, openNew } from "$lib/palette.svelte";
  import { openSetup } from "$lib/settings.svelte";
  import { sizeOf } from "$lib/zoom.svelte";
  import { chats, isChat, isChatsFolder } from "$lib/chats.svelte";
  import Icon from "$lib/components/conversation/Icon.svelte";
  import AwayView from "$lib/components/AwayView.svelte";
  import MoveLine from "$lib/components/MoveLine.svelte";
  import { hostOf } from "$lib/remotePath";
  import { canPick } from "$lib/startMachine.svelte";
  import { machineLists } from "$lib/machineLists.svelte";
  import { hostFor } from "$lib/machineGroups";
  import { machineLabel } from "$lib/machineView.svelte";
  import { thisKind } from "$lib/hosting.svelte";
  import { continuing, rowHere, thereOf } from "$lib/continuing.svelte";
  import MoveTag from "$lib/components/MoveTag.svelte";
  import { apart, lookAgain } from "$lib/relay.svelte";
  import { actionFor, arrivalListed, machineAway, OPEN_WAIT, openingFailed, openOn, openOnMachine } from "$lib/openOn.svelte";
  import { openOnOf } from "$lib/openable";
  import { opensThere, sendingAway } from "$lib/sending.svelte";
  import {
    closeElsewhere,
    closeElsewhereIfMoved,
    elsewhere,
    elsewhereName,
    machineName,
    openElsewhere,
    showElsewhere,
  } from "$lib/elsewhere.svelte";
  import MovedAwayView from "$lib/components/MovedAwayView.svelte";
  import SubagentThreadView from "$lib/components/SubagentThreadView.svelte";
  import Plain from "$lib/components/conversation/Plain.svelte";
  import { closeSubagentThread, openThreadOf, subagentThread } from "$lib/subagentThread.svelte";
  import { asked } from "$lib/subagents";
  import { heldAway, movedAwayOf, movedHost, movedMachine, movedAway, movingHere, takeBack } from "$lib/movedAway.svelte";

  let current = $derived(activeSession());
  /** Another machine's session picked in the sessions pane, shown in the
      conversation's place until a session or project of this machine is. */
  let away = $derived(openElsewhere());
  const moved = $derived(current && movedAwayOf(current.token));
  const source = $derived(moved ? rowHere(moved.token) : undefined);
  /** The session in front is another machine's, open live on it, as the
      account lists it. */
  let picking = $derived(current && machineLists.machines.length && canPick(current) ? current : null);
  let pickedMachine = $derived(machineLists.machines.find(m => current && hostFor(m) === hostOf(current.project)));
  let live = $derived.by(() => {
    if (current === null || hostOf(current.project) === null) return null;
    return thereOf(current.token);
  });
  const access = $derived(live ? openOnOf(live)?.kind ?? null : null);
  const attached = $derived(current && moved && source && current !== source ? current : null);
  const reconnecting = $derived(attached && moved && !moved.deleted && hostOf(attached.project) === movedHost(moved) &&
    (access === "looking" || access === null || offFor(attached.project) === "reconnecting") ? attached.key : null);
  let prolonged = $state<string | null>(null);
  $effect(() => {
    const key = reconnecting;
    if (!key) return;
    const timer = setTimeout(() => { prolonged = key; }, 3000);
    return () => { clearTimeout(timer); prolonged = null; };
  });
  const lostHome = $derived(attached && moved && (moved.deleted || hostOf(attached.project) !== movedHost(moved) ||
    access === "off" || access === "closed" || attached.key === prolonged || offFor(attached.project) === "disconnected"));
  // The attachment keeps its draft while the source shows a copy.
  $effect(() => {
    const row = source;
    if (!current || !row || current === row || away || continuing.moves[current.token]) return;
    if ((lostHome && !reconnecting) || current.status === "dormant") untrack(() => goTo(row.key));
  });
  const selectedMove = $derived(current === source && moved && !moved.deleted ? moved.at : null);
  $effect(() => {
    if (selectedMove !== null) void lookAgain();
  });
  /** A source being sent stays on screen with its progress until it leaves. */
  const goneFrom = (session: Session) =>
    hostOf(session.project) === null
      ? heldAway(session.token) && !sendingAway(session.token)
      : session === current && !!lostHome;
  /** The read-only view stands in its place. */
  let covered = $derived(current !== null && goneFrom(current));
  /** The session whose opening on its machine the user gave up: it reads
      as it was here until another comes in front. */
  let stayedWith = $state<string | null>(null);
  $effect(() => {
    if (current?.token !== stayedWith) stayedWith = null;
  });
  // One that went on there opens live there, in its row's place.
  $effect(() => {
    if (current === null || away !== null || sendingAway(current.token) || stayedWith === current.token) return;
    const { token } = current;
    if (continuing.moves[token] === undefined && opensThere(current) !== null) untrack(() => showElsewhere(token));
  });
  $effect(() => {
    void sessions.active;
    void workspace.active;
    untrack(closeElsewhereIfMoved);
  });
  // A fresh pick follows discovery, and one that could not be opened turns
  // live once its machine is back, past a wait where it keeps going away.
  // An opening that failed with its machine there waits to be asked again,
  // and one whose move stands on its line stays with it.
  $effect(() => {
    if (away === null || elsewhere.at?.mode === "opening") return;
    const { session } = away;
    const action = actionFor(session);
    const stays =
      elsewhere.at?.mode === "still" &&
      ((openOn.failed[session.token] !== undefined && !arrivalListed(session)) ||
        openOn.lost[session.token]?.waits === true ||
        continuing.moves[session.token] !== undefined);
    untrack(() => {
      if (action === "still" && elsewhere.at?.mode === "pick") showElsewhere(session.token, "still");
      if (action !== "open" && openOnOf(session)?.kind !== "open") machineAway(session.token);
      if (action === "open" && !stays) void openOnMachine(session);
    });
  });
  // The pick stays the same while the relay discovers the machine,
  // opens its project and reads the conversation.
  let pending = $derived(elsewhere.at?.mode === "still" ? null : elsewhere.at);
  let showOpening = $state(false);
  $effect(() => {
    const pick = pending;
    const token = elsewhere.open;
    if (!pick || !token) return;
    showOpening = false;
    const reveal = setTimeout(() => { showOpening = true; }, 300);
    const deadline = setTimeout(() => {
      if (elsewhere.at !== pick) return;
      openingFailed(token, "Opening the session timed out.", true);
    }, OPEN_WAIT);
    return () => {
      clearTimeout(reveal);
      clearTimeout(deadline);
    };
  });

  // A move follows the selected row even while another pane has focus.
  $effect(() => {
    if (pending && !pending.over && moved?.token !== elsewhere.open && layout.focus !== "agent") untrack(closeElsewhere);
  });

  function focusDraft(node: HTMLDivElement) {
    if (node.parentElement === document.activeElement) node.querySelector("textarea")?.focus();
  }

  function focusOpening(node: HTMLDivElement) {
    if (!overlayHoldsKeyboard()) node.focus({ preventScroll: true });
    const key = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.isComposing) return;
      event.preventDefault();
      event.stopPropagation();
      cancelOpen();
    };
    const left = (event: FocusEvent) => {
      const next = event.relatedTarget;
      if (next instanceof Node && !node.contains(next) && pending && moved?.token !== elsewhere.open) closeElsewhere();
    };
    node.addEventListener("keydown", key);
    node.addEventListener("focusout", left);
    return {
      destroy() {
        node.removeEventListener("keydown", key);
        node.removeEventListener("focusout", left);
      },
    };
  }

  function cancelOpen() {
    if (current !== null && current.token === elsewhere.open) stayedWith = current.token;
    closeElsewhere();
    focusPane("agent");
  }

  let blocked = $derived(unavailableReason());
  /** No harness was found, and no session is open for the list of them to
      cover. */
  let lost = $derived(harnesses.availability === "missing" && blocked !== null && current === null && away === null);
  /** The list has its commands, or they could not be read. */
  let lostReady = $derived(lost && (setup.found !== null || setup.error !== null));
  $effect(() => {
    if (lost && setup.found === null) untrack(() => void checkSetup());
  });
  /** The machine could not be checked, so that no harness was found does
      not say there is none. */
  let unchecked = $derived(harnesses.availability === "missing" ? unsure(null, setup.error) : null);

  /** Check again was pressed and the answer is on its way. */
  let checking = $state(false);
  /** Reads the machine and its login shell again. */
  async function checkAgain() {
    if (checking) return;
    checking = true;
    try {
      await checkSetup(true);
      await detect();
    } finally {
      checking = false;
    }
    await passKeyboard();
  }

  /** Check again goes once a harness is found. The keyboard it had goes on
      to the session on screen, or to the first button of the empty pane. */
  async function passKeyboard() {
    if (blocked !== null) return;
    const on = document.activeElement;
    const had = on?.matches("[data-testid='retry-detect']") ?? false;
    if (!had && (on !== document.body || layout.focus !== "agent")) return;
    await tick();
    if (overlayHoldsKeyboard()) return;
    if (current !== null) focusPane("agent");
    else wrap?.querySelector<HTMLElement>(".empty button")?.focus({ preventScroll: true });
  }

  // While no harness is found, the machine is asked again as the window is
  // shown or comes forward: one may have been found in the welcome, or
  // installed in another app.
  $effect(() => {
    if (harnesses.availability !== "missing") return;
    let asking = false;
    const look = async () => {
      if (asking || checking || document.visibilityState !== "visible") return;
      asking = true;
      try {
        await detect();
      } finally {
        asking = false;
      }
      await passKeyboard();
    };
    const back = () => void look();
    window.addEventListener("focus", back);
    document.addEventListener("visibilitychange", back);
    return () => {
      window.removeEventListener("focus", back);
      document.removeEventListener("visibilitychange", back);
    };
  });

  /** A subagent's own conversation open over the session on screen. */
  let subThread = $derived(
    current !== null && current.kind === "integrated" && away === null && !covered ? openThreadOf(current.key) : null,
  );
  /** Why nothing can be started, for the foot of a session on screen. While
      the harnesses are still looked for it takes no room there. */
  let footed = $derived(
    current !== null &&
      away === null &&
      subThread === null &&
      !covered &&
      (harnesses.availability !== "unknown" || HARNESSES.length === 0)
      ? blocked
      : null,
  );
  /** What that subagent was asked, and its kind, as its step says them. */
  let subAsked = $derived.by(() => {
    if (subThread === null) return null;
    const call = linkOf(subThread.key)?.conversation.call(subThread.call) ?? null;
    return call === null ? { about: null, kind: null } : asked(call);
  });
  /** The name the subagent's agent gave it, which the title's tooltip
      adds. */
  let subNickname = $derived.by(() => {
    if (subThread === null) return null;
    const call = linkOf(subThread.key)?.conversation.call(subThread.call) ?? null;
    return call?.tasks.find((task) => task.kind === "agent" && task.nickname !== null)?.nickname ?? null;
  });
  // The subagent's conversation is left once another session or project
  // is on screen.
  $effect(() => {
    const open = subagentThread.open;
    if (open !== null && (current?.key ?? null) !== open.key) untrack(closeSubagentThread);
  });
  /** What the empty state of a project with no session says, for the line
      a screen reader hears. */
  let emptySaid = $derived(
    blocked === null && workspace.active !== null && current === null
      ? `No session open in ${projectLabel(workspace.active)}.`
      : lostReady && !checking
        ? `Chord needs a coding agent. ${unchecked ?? whereLooked()}`
        : "",
  );

  onMount(() => void detect());
  onMount(() => {
    let stopped = false;
    let unlisten: (() => void) | null = null;
    void core().onHarnessesChanged?.(() => {
      if (manifests.list !== null) void readManifests();
      else void refreshHarnesses().then(() => checkSetup());
    }).then(off => { if (stopped) off(); else unlisten = off; });
    return () => { stopped = true; unlisten?.(); };
  });

  /** Asks the machine which agents there are to run. Asked once on open,
      and again on request: installing one should not need a restart. */
  async function detect() {
    const hasCore = Boolean(window.__CHORD_CORE__ || window.__TAURI_INTERNALS__);
    await Promise.all(
      HARNESSES.map((id) =>
        core()
          .detect(id)
          .then((report) => applyDetect(report, hasCore))
          .catch((error) => detectFailed(String(error))),
      ),
    );
  }

  let integrated = $derived(current?.kind === "integrated");

  /** A terminal session on its way to being a conversation: its agent is
      being quit, which the window does not show, and the conversation
      takes its place once it has. */
  const leaving = (session: Session) =>
    session.kind === "terminal" && session.status === "running" && reopeningRow(session.key);

  $effect(() => followScreen(() => {
    const runs: (string | null)[] = [];
    if (agentVisible() && !away && current && current.status !== "dormant" && !leaving(current) && !goneFrom(current))
      runs.push(runIdOf(current));
    if (quickChats.open && quickChats.key) runs.push(handleOf(quickChats.key));
    if (terminalVisible()) {
      const shown = shownGroup();
      for (const shell of terminals.all) if (shell.group === shown) runs.push(shell.ptyId);
    }
    return runs;
  }));

  followPresence(() => {
    if (!attention.focused) return null;
    const quick = quickChats.open ? quickChats.key : null;
    const row = quick !== null ? byKey(quick) : current;
    if (!row || row.status === "dormant" || leaving(row) || (hostOf(row.project) === null && heldAway(row.token))) return null;
    if (!quick && (!agentVisible() || away || subThread || blocked)) return null;
    const request = row.kind === "terminal"
      ? row.needs === "permission" ? { token: row.token, id: null } : null
      : shownRequest.get(row.key) ?? null;
    return { project: row.project, token: row.token, finished: !row.working, request };
  });

  /** Whether the session on screen is a chat, whose header is its mark and
      its name, whatever way it runs. */
  let chat = $derived(current !== null && isChat(current));

  // An integrated session's header names it, as a chat's does.
  let title = $derived(
    away !== null
      ? elsewhereName(away.session)
      : subThread !== null
      ? (subAsked?.about ?? "Subagent")
      : current === null
      ? "Agent"
      : chat
        ? (rowName(current) ?? "New chat")
        : integrated
          ? (rowName(current) ?? "New session")
          : `Agent · ${harnessLabel(current.agent)}`,
  );

  /** The model a terminal session runs on, by its full display name: the
      header is the only place a terminal session says it, a chat's aside.
      A conversation says its model on the composer, and says here that it
      reviews while a review runs. */
  let model = $derived(
    subThread !== null && current !== null
      ? `${harnessLabel(current.agent)} subagent`
      : away !== null
      ? away.session.harness === null
        ? null
        : harnessLabel(away.session.harness)
      : current !== null && integrated && reviewingOf(current.key) !== null
        ? `${harnessLabel(current.agent)} · Reviewing`
      : current === null || integrated || chat
        ? null
        : harnessAt(current.project, current.agent)?.added
          ? [sessionModelName(current), "Handled by the agent"].filter(Boolean).join(" · ")
          : sessionModelName(current),
  );

  /** The workflow the session on screen is part of, and its place in it. */
  let tag = $derived(current === null ? null : workflowTag(current));
  /** Where the run stands, for a session that follows a workflow: the chip
      takes the tag's place. Before anything is said in a conversation its
      composer says the workflow, which can still be chosen there, and the
      chip comes once the first message is sent. */
  let run = $derived(current === null || unspoken(current) ? null : runStanding(current));
  let refusal = $derived(current === null ? null : (conductor.refusals[current.key] ?? null));

  // A session that was open when the app quit starts once it is the one
  // this pane shows, and once a run of it the core may still have is known
  // to be there or not.
  $effect(() => {
    if (
      current?.status === "dormant" &&
      !sendingAway(current.token) &&
      !source &&
      !movingHere(current.token) &&
      linkOf(current.key)?.busy !== true &&
      !waitingForMachine(current.key) &&
      !restsUndecided(current.key)
    )
      wake(current.key);
  });

  // A conversation that went cold and large while its row ran at rest goes
  // on from its notes once the user comes back to it: the row on screen,
  // or the window brought forward or shown again. The composer looks too
  // as the user sends after a rest.
  $effect(() => {
    const key = !covered && current?.status === "running" && current.kind === "integrated" ? current.key : null;
    if (key === null) return;
    void goOnIfCold(key);
    const back = () => {
      if (document.visibilityState === "visible") void goOnIfCold(key);
    };
    window.addEventListener("focus", back);
    document.addEventListener("visibilitychange", back);
    return () => {
      window.removeEventListener("focus", back);
      document.removeEventListener("visibilitychange", back);
    };
  });

  // An integrated session starts as soon as its row is starting, as a
  // terminal session starts when its terminal mounts.
  $effect(() => {
    for (const session of sessions.all) {
      if (session.kind !== "integrated" || session.status !== "starting") continue;
      if (hostOf(session.project) === null && heldAway(session.token)) continue;
      const key = session.key;
      untrack(() => {
        if (handleOf(key) === null) void launchIntegrated(key);
      });
    }
  });

  let wrap = $state<HTMLDivElement | null>(null);

  // A project with no session has no terminal to take the keyboard, so a
  // request for the agent pane gives it to the New session button, unless it
  // is already on a control inside this pane. It is taken from the page body,
  // from a terminal that is out of sight and from a control in another pane.
  $effect(() => {
    layout.focusRequest;
    untrack(() => {
      if (layout.focus !== "agent" || !agentVisible() || wrap === null) return;
      if (!lostReady && (away !== null || current !== null || blocked !== null || workspace.active === null)) return;
      if (overlayHoldsKeyboard()) return;
      const owner = document.activeElement;
      const pane = wrap.closest("section");
      if (
        owner !== null &&
        pane?.contains(owner) &&
        owner !== document.body &&
        owner.closest("[data-terminal]") === null
      )
        return;
      void tick().then(() => {
        (owner as HTMLElement | null)?.blur?.();
        wrap?.querySelector<HTMLElement>(lostReady ? "[data-testid='retry-detect']" : "[data-testid='start-agent']")?.focus();
      });
    });
  });

  // A session that goes while its composer or terminal has the keyboard
  // leaves it on the empty pane, where what is still being typed presses
  // nothing.
  let hadSession = false;
  $effect(() => {
    const went = hadSession && current === null;
    hadSession = current !== null;
    if (!went) return;
    untrack(() => {
      if (layout.focus !== "agent" || !agentVisible() || overlayHoldsKeyboard()) return;
      if (document.activeElement === null || document.activeElement === document.body) wrap?.focus({ preventScroll: true });
    });
  });

  /** New session opens the palette on its step for the project on screen,
      where its defaults wait for Enter. */
  function startAnother() {
    if (workspace.active !== null) openNew(workspace.active);
  }
  /** The session's machine is out of reach. */
  let off = $derived(current === null ? null : offFor(current.project));
</script>

<!-- The way to a session from here: the palette's new session. -->
{#snippet starters()}
  <button onclick={startAnother} data-testid="start-agent">New session</button>
{/snippet}

<!-- Keeps the keyboard while it checks, so it is never disabled. -->
{#snippet again()}
  <button class="again" tabindex="0" aria-disabled={checking} onclick={checkAgain} data-testid="retry-detect"
    >{checking ? "Checking" : "Check again"}</button
  >
{/snippet}

{#snippet head()}
  {#if picking}
    <MoveTag name={pickedMachine ? machineLabel(pickedMachine) : "This " + thisKind()} start={picking} token={picking.token} testid="start-machine" />
  {:else if live !== null && live.machine !== null}<MoveTag name={apart(live.machine)} token={live.token} testid="elsewhere-machine" />{/if}
  {#if chat && current?.kind === "integrated"}<button class="float-chat" onclick={() => current && floatChat(current.key)} data-testid="float-chat"><Icon name="float" size={13}/>Float</button>{/if}
  {#if run !== null && tag !== null}
    <RunChip {run} rules={tag.rules} />
  {:else if tag !== null && current?.workflow === null}
    <WorkflowTagButton {tag} />
  {/if}
  {#if off !== null}
    <!-- Its machine is out of reach: said beside the title, not over the
         conversation. -->
    <span class="off-head" data-keep
      ><OffWord turning={offTurns(off, current?.project)} text={offWord(off, current?.project)} testid="pane-off" /></span
    >
  {/if}
{/snippet}

<!-- The machine another machine's session is on, beside its name, with
     Move here behind it. -->
{#snippet awayTag()}
  {#if away !== null && away.session.machine !== null}<MoveTag name={apart(away.session.machine)} token={away.session.token} testid="elsewhere-machine" />{/if}
{/snippet}

<!-- The machine a session of this machine went on on, dashed. -->
{#snippet movedTag()}
  {#if moved !== null}<MoveTag name={movedMachine(moved)} token={moved.token} testid="moved-machine" />{/if}
{/snippet}

<!-- The way back from a subagent's conversation to its session, ahead of
     what the subagent was asked. -->
{#snippet subMark()}
  {#if current !== null}<button class="crumb-back" onclick={closeSubagentThread} title="Back to {rowName(current) ?? 'the session'} (Esc)" data-testid="subagent-thread-crumb"
      ><Icon name="chev" size={12} /><span class="crumb-name"><Plain text={rowName(current) ?? "Session"} /></span></button
    ><span class="crumb-sep">/</span>{/if}
{/snippet}

<!-- The subagent's kind beside what it was asked. -->
{#snippet subTag()}
  {#if subAsked?.kind}<span class="sub-kind" data-testid="subagent-thread-kind"><Plain text={subAsked.kind} /></span>{/if}
{/snippet}

{#snippet chatMark()}
  <span data-testid="chat-mark"><Icon name="chat" size={13} /></span>
{/snippet}

<Pane
  id="agent"
  {title}
  tip={subNickname === null ? undefined : `${title}, called ${subNickname}`}
  meta={model ?? undefined}
  mark={subThread !== null ? subMark : chat ? chatMark : undefined}
  head={away !== null
    ? awayTag
    : covered
      ? movedTag
      : subThread !== null
        ? subTag
        : picking || chat || live !== null || tag !== null || off !== null
          ? head
          : undefined}
>
  <div class="wrap" bind:this={wrap} tabindex="-1" data-agent-rest>
    <!-- Stands ahead of the empty state, so a screen reader hears it come. -->
    <p class="sr" role="status" data-testid="empty-said">{emptySaid}</p>
    {#if refusal !== null && current !== null}
      <!-- What the workflow refused the agent, said to the user too. -->
      <p class="refused" data-testid="workflow-refused">
        <span class="refused-lead">Start refused</span>
        <span class="refused-text">{refusal}</span>
        <button
          class="refused-close"
          onclick={() => dismissRefusal(current!.key)}
          aria-label="Dismiss"
          data-testid="workflow-refused-dismiss">×</button
        >
      </p>
    {:else if current !== null && current.keptFromStart !== null}
      <!-- What the harness kept from the session's start, which this
           start could not change. -->
      <p class="refused" data-testid="session-kept">
        <span class="refused-lead">Resumed as it began</span>
        <span class="refused-text">{current.keptFromStart}</span>
        <button
          class="refused-close"
          onclick={() => dismissKept(current!.key)}
          aria-label="Dismiss"
          data-testid="session-kept-dismiss">×</button
        >
      </p>
    {:else if current !== null && waitingLine(current.key) !== null}
      <!-- Words for the session that its terminal has not been sent yet. -->
      <p class="refused" data-testid="session-waiting">
        <span class="refused-lead">Not sent yet</span>
        <span class="refused-text">{waitingLine(current.key)}</span>
        {#if reachable(current)}
          <button
            class="refused-close"
            onclick={() => void sendWaitingNow(current!.key)}
            data-testid="session-waiting-send">Send now</button
          >
        {/if}
        <button
          class="refused-close"
          onclick={() => dropWaiting(current!.key)}
          aria-label="Do not send"
          data-testid="session-waiting-drop">×</button
        >
      </p>
    {/if}
    <HooksNotice />
    <AccountOffer />
    <!-- Every session that has started stays mounted. Only the active one
         is visible: a terminal stays laid out, so its PTY keeps its size
         and coming back to it costs no reflow, and a conversation is out
         of layout until it is in front again. -->
    {#each sessions.all as session (session.key)}
      {#if session.status !== "dormant" && session.kind === "terminal"}
        <TerminalView
          id={session.key}
          ptyId={session.ptyId}
          active={away === null && session.key === sessions.active && !leaving(session) && !goneFrom(session)}
          shown={agentVisible()}
          focused={layout.focus === "agent"}
          start={(cols, rows, onOutput) => hostOf(session.project) === null && heldAway(session.token)
            ? Promise.resolve(false) : launch(session.key, cols, rows, onOutput)}
          onTitle={capsOf(session.agent).titleFromTerminal ? (raw) => titled(session.key, raw) : undefined}
          onAttention={() => belled(session.key)}
          onFileRef={(path, line) => referenced(session.key, path, line)}
          fontSize={sizeOf(session.key, session.id)}
          newlineOnShiftEnter
        />
      {:else if session.status !== "dormant" && !(quickChats.open && quickChats.key === session.key)}
        <ConversationView
          {session}
          active={away === null && session.key === sessions.active && !goneFrom(session)}
          covered={subThread !== null && subThread.key === session.key}
        />
      {/if}
    {/each}

    {#if away !== null}
      {#if elsewhere.at?.mode === "still" || elsewhere.at?.over}
        {#if source && moved && moved.token === away.session.token}
          {#key source.key}<MovedAwayView session={source} {moved} />{/key}
        {:else}
          {#key away.session.token}<AwayView session={away.session} />{/key}
        {/if}
      {:else}
        <div class="opening" tabindex="-1" {@attach fromAction(focusOpening)} data-testid="elsewhere-opening">
          {#if showOpening}
            <p class="message" role="status">{elsewhere.at?.mode === "opening" ? openOn.step : `Opening on ${openOnOf(away.session)?.name ?? machineName(away.session)}…`}</p>
            <button class="quiet" onclick={cancelOpen} data-testid="elsewhere-cancel">Cancel</button>
            {#if elsewhere.at?.mode === "opening" && openOn.composer?.token === away.session.token}
              <div class="opening-draft" {@attach focusDraft}>
                {@render openingComposer(openOn.composer, harnessLabel(away.session.harness ?? ""))}
              </div>
            {/if}
          {/if}
        </div>
      {/if}
    {:else if current !== null && moved === null && movingHere(current.token) && !sendingAway(current.token)}
      {const token = $derived(current.token)}
      <div class="opening" data-testid="move-held">
        <p class="message" role="status">{movedAway.failed[token] ?? "This session is moving to another machine."}</p>
        <button class="quiet" disabled={movedAway.reclaiming !== null} onclick={() => void takeBack(token)}
          data-testid="move-take-back">Take back</button>
      </div>
    {:else if current !== null && subThread !== null}
      {#key subThread.thread}<SubagentThreadView session={current} open={subThread} />{/key}
    {:else if source && moved && covered}
      {#key source.key}<MovedAwayView session={source} {moved} />{/key}
    {:else if current !== null && (current.kind === "terminal" || current.status === "dormant") && continuing.moves[current.token] !== undefined}
      <!-- A terminal or a sleeping session has no composer. -->
      <div class="over-line"><MoveLine token={current.token} /></div>
    {:else if lostReady}
      <div class="lost" data-testid="agent-status">
        <h2>Chord needs a coding agent</h2>
        <p class="path">{unchecked ?? whereLooked()}</p>
        {#if setup.found !== null}<SetupChecks lost />{/if}
        <p>Installed it? {@render again()}</p>
      </div>
    {:else if footed !== null}
      <!-- Said under the session, below. -->
    {:else if blocked !== null}
      <div class="overlay" data-testid="agent-status">
        <p class="message">{lost ? lookingFor() : blocked}</p>
      </div>
    {:else if workspace.active === null}
      <div class="empty" data-testid="agent-status">
        <p class="message">{workspace.open.length === 0 ? "Open a project to start." : "Pick a project to start."}</p>
        <button class="primary" onclick={() => void pick()} disabled={workspace.opening} data-testid="empty-open"
          >Open project</button
        >
      </div>
    {:else if current === null && !startsIn(workspace.active)}
      <!-- The orchestrator folder: its sessions are there to read and
           resume, and nothing new starts in it. -->
      <div class="empty" data-testid="agent-status">
        <p class="message">No session open in {projectLabel(workspace.active)}.</p>
      </div>
    {:else if current === null && isChatsFolder(workspace.active)}
      <!-- The chats in front with none picked: a chat comes on screen only
           when the user picks one or starts one here. -->
      <div class="empty" data-testid="agent-status">
        <p class="message">No chat open.</p>
        <button class="primary" onclick={startAnother} data-testid="start-agent">New chat</button>
      </div>
    {:else if current === null}
      <!-- A project with no session offers a chat too, quietly. -->
      <div class="empty" data-testid="agent-status">
        <p class="message">No session open in {projectLabel(workspace.active)}.</p>
        <div class="starts">
          <button class="primary" onclick={startAnother} data-testid="start-agent">New session</button>
          {#if chats.dir !== null}
            <button class="quiet" onclick={openChat} data-testid="start-chat"
              >New chat</button
            >
          {/if}
        </div>
      </div>
    {:else if leaving(current)}
      <div class="overlay" data-testid="agent-status">
        <p class="message">Reopening as a conversation…</p>
      </div>
    {:else if restsUndecided(current.key)}
      <div class="overlay" data-testid="agent-status">
        <p class="message">{statusMessage(current)}</p>
        <div class="starts">
          <button onclick={() => wake(current!.key)} data-testid="start-undecided">Try again</button>
          {#if canStartHere(current)}
            <button onclick={() => startHere(current!.key)} data-testid="start-here">Resume this conversation</button>
          {/if}
        </div>
      </div>
    {:else if current.kind === "integrated"}
      <!-- The conversation says itself how it stands. -->
    {:else if current.status !== "running"}
      <div class="overlay" data-testid="agent-status">
        <p class="message">{statusMessage(current)}</p>
        {#if current.status === "failed" && refusedAsHeld(current.key)}
          <!-- Its conversation went back to an earlier message, which the
               terminal would bring back: it goes on from there as a
               conversation, and its menu reopens it in a terminal anyway. -->
          <button class="without" onclick={() => void reopenOtherWay(current!.key)} data-testid="open-held-as-conversation"
            >Open as a conversation</button
          >
        {/if}
        {#if current.workflowLost !== null}
          <!-- The workflow this session followed is gone with its copy:
               going on without one is the user's to say. -->
          <button class="without" onclick={() => resumeWithout(current!.key)} data-testid="resume-without-workflow"
            >Resume without a workflow</button
          >
        {/if}
        {#if profileGone(current)}
          <!-- Its Codex profile is no longer among the account's files:
               going on without one is the user's to say. -->
          <button class="without" onclick={() => resumeWithoutProfile(current!.key)} data-testid="resume-without-profile"
            >Resume without the profile</button
          >
        {/if}
        {#if agentMissing(current)}
          <button class="without" onclick={openSetup} data-testid="open-setup">Open Setup</button>
        {/if}
        {#if current.status !== "starting" && startsIn(current.project)}
          {@render starters()}
        {/if}
      </div>
    {/if}
  </div>
  {#if footed !== null}
    <div class="overlay under" data-testid="agent-status">
      <p class="message">{unchecked ?? footed}</p>
      {#if harnesses.availability === "missing"}{@render again()}{/if}
    </div>
  {/if}
  {#if away !== null || !current || !integrated || current.status === "dormant" || covered || (quickChats.open && quickChats.key === current.key)}
    <HostingOffer />
  {/if}
</Pane>

<style>
  .float-chat { display: flex; align-items: center; gap: 6px; height: 24px; padding: 0 9px; border: 1px solid var(--rule-strong); border-radius: var(--radius); background: none; color: var(--ink-2); font: inherit; font-size: var(--btn-size); cursor: pointer; }
  .float-chat:hover { color: var(--ink); background: var(--surface-2); }
  /* A subagent's conversation names its session first, as the way back. */
  .crumb-back {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    max-width: 22ch;
    margin: -2px 0 -2px -5px;
    padding: 2px 6px 2px 3px;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    font: inherit;
    font-size: 12.5px;
    font-weight: 400;
    color: var(--ink-3);
    cursor: pointer;
  }
  .crumb-back :global(svg) {
    flex: none;
    transform: rotate(180deg);
  }
  .crumb-back:hover,
  .crumb-back:focus-visible {
    background: var(--surface-2);
    color: var(--ink);
  }
  .crumb-name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .crumb-sep {
    margin-left: 6px;
    color: var(--ink-3);
    font-weight: 400;
  }
  .sub-kind {
    flex: none;
    font-size: 10px;
    line-height: 1.4;
    color: var(--ink-3);
    border: 1px solid var(--rule-strong);
    border-radius: var(--radius-tag, 4px);
    padding: 0 5px;
    white-space: nowrap;
  }
  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    margin: 0;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }

  .wrap:focus {
    outline: none;
  }

  .wrap {
    position: relative;
    flex: 1;
    min-height: 0;
    padding: var(--term-air);
    background: var(--clear-surface);
  }

  /* Sits over the terminal rather than replacing it: the buffer of a stopped
     session is still worth reading. */
  .overlay {
    position: absolute;
    inset: auto 0 0 0;
    z-index: 1;
    display: flex;
    align-items: baseline;
    gap: 12px;
    flex-wrap: wrap;
    padding: 10px var(--pane-pad);
    border-top: 1px solid var(--rule);
    background: var(--surface-2);
  }

  /* With a session on screen it has room of its own under it, so it lies
     over neither the composer nor the terminal. */
  .overlay.under {
    position: static;
    flex: none;
  }

  /* One line over the top of the terminal, cut short. */
  .refused {
    position: absolute;
    inset: 0 0 auto 0;
    z-index: 1;
    display: flex;
    align-items: baseline;
    gap: 8px;
    margin: 0;
    padding: 6px var(--pane-pad);
    border-bottom: 1px solid var(--rule);
    background: var(--surface-2);
    font-family: var(--chrome);
    font-size: var(--row-size);
    color: var(--ink-2);
  }

  /* Where the cards let a background through, the second surface is a
     fill let through, laid over the card's paint so this still covers
     what is under it. */
  :global(:root[data-cards]) :is(.overlay, .refused) {
    background: linear-gradient(var(--surface-2), var(--surface-2)), var(--paint-surface);
  }

  .refused-lead {
    flex: none;
    font-size: var(--meta-size);
    letter-spacing: var(--label-track-tight);
    text-transform: var(--label-case);
    color: var(--accent);
  }
  .refused-text {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  /* The whole of it while the pointer or the keyboard is on it. */
  .refused:hover .refused-text,
  .refused:focus-within .refused-text {
    white-space: normal;
  }
  .refused-close {
    border: 0;
    background: none;
    color: var(--ink-3);
    cursor: pointer;
  }

  .opening-draft {
    position: absolute;
    inset: auto 12px 12px;
  }

  .opening {
    position: absolute;
    inset: 0;
    z-index: 2;
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 12px;
    background: var(--surface);
    font-family: var(--chrome);
  }

  .message {
    margin: 0;
    font-size: 12.5px;
    color: var(--ink-2);
    max-width: 64ch;
  }

  .overlay > button,
  .overlay > .starts {
    margin-left: auto;
  }

  /* An empty pane says one thing, with its one button under it, in the
     middle. */
  .empty {
    position: absolute;
    inset: 0;
    z-index: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 14px;
    padding: 30px 20px;
    text-align: center;
  }

  .empty .message {
    font-family: var(--chrome);
    font-size: 13.5px;
  }

  button {
    font-family: var(--chrome);
    font-size: var(--btn-size);
    font-weight: var(--btn-weight);
    letter-spacing: var(--label-track-tight);
    text-transform: var(--label-case);
    padding: 4px 12px;
    border: 1px solid var(--accent);
    border-radius: var(--radius);
    background: var(--accent-soft);
    color: var(--accent);
    cursor: pointer;
  }

  button.primary {
    padding: 7px 16px;
    border-color: var(--accent);
    background: var(--accent);
    color: var(--surface);
  }

  .starts {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }

  /* Beside the way to a session, the way to a chat stays quiet. */
  button.quiet {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    padding: 7px 12px;
    border-color: transparent;
    background: none;
    color: var(--ink-2);
  }

  button.quiet:hover {
    background: var(--surface-2);
    color: var(--ink);
  }

  /* No harness is found and nothing is open: what to install, in the
     middle, from the top where it is taller than the pane. */
  .lost {
    position: absolute;
    inset: 0;
    z-index: 1;
    display: grid;
    align-content: safe center;
    justify-items: center;
    gap: 12px;
    padding: 16px;
    overflow: auto;
    font-family: var(--chrome);
    font-size: 12.5px;
    text-align: center;
    color: var(--ink-2);
  }

  .lost h2 {
    margin: 0;
    font-size: 15px;
    font-weight: 600;
    color: var(--ink);
  }

  .lost p {
    margin: 0;
  }

  .lost .path {
    max-width: 44ch;
    font-size: 12px;
    color: var(--ink-3);
    text-wrap: balance;
  }

  .lost > :global(.group) {
    width: min(400px, 100%);
    text-align: left;
  }

  .lost .again {
    padding: 0;
    border: 0;
    background: none;
    font: inherit;
    letter-spacing: normal;
    text-transform: none;
    color: var(--accent);
  }

  .lost .again:hover {
    text-decoration: underline;
    text-underline-offset: 3px;
  }

  .again[aria-disabled="true"],
  .lost .again[aria-disabled="true"] {
    color: var(--ink-3);
    text-decoration: none;
    cursor: default;
  }

  button:disabled {
    opacity: 0.5;
    cursor: default;
  }

  button:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }

  /* Kept beside the title while there is room, and cut short at the
     header's end rather than drawn over the next pane's. */
  .over-line {
    position: absolute;
    inset: auto 14px 6px;
    z-index: 2;
  }

  .off-head {
    min-width: 0;
    overflow: hidden;
    font-size: var(--label-size);
    color: var(--ink-3);
  }
</style>
