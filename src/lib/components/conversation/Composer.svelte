<script module lang="ts">
  import { canQueueOpening, queueOpening, type OpeningDraft } from "$lib/openOn.svelte";
  import OpeningIcon from "./Icon.svelte";
  export { openingComposer };
</script>

{#snippet openingComposer(entry: OpeningDraft, name: string)}
  <div class="composer">
    <div class="write">
      <textarea rows="1" bind:value={entry.draft} aria-label="Message to {name}" placeholder="Message {name}"
        data-testid="opening-input"
        onkeydown={(event) => {
          if (event.key !== "Enter" || event.shiftKey || event.altKey || event.metaKey || event.ctrlKey || event.isComposing) return;
          event.preventDefault();
          queueOpening(entry);
        }}></textarea>
    </div>
    <div class="bar">
      <span class="hint" data-testid="opening-queued">{entry.messages.length ? `${entry.messages.length} waiting to send` : ""}</span>
      <span class="end">
        <button class="round send" aria-label="Send" data-testid="opening-send"
          disabled={!canQueueOpening(entry.draft)}
          onclick={() => queueOpening(entry)}><OpeningIcon name="up" size={14} /></button>
      </span>
    </div>
  </div>
{/snippet}

<script lang="ts">
  import { fromAction } from "svelte/attachments";
  import { holdSend, transfers } from "$lib/draftTransfer.svelte";
  import ImageOf from "./ImageOf.svelte";
  import { runs } from "$lib/runs.svelte";
  import { tick, untrack } from "svelte";
  import { core, type IntegratedImage } from "$lib/core";
  import type { Attached } from "$lib/integrated.svelte";
  import type { Conversation } from "$lib/conversation.svelte";
  import { drops, quickDropId, register, unregister } from "$lib/drops.svelte";
  import {
    agentEffort,
    compact,
    review,
    configure,
    follow,
    goOnIfCold,
    interrupt,
    lead,
    leadFromHere,
    linkFor,
    questionsAMessageAnswers,
    run,
    send,
    teamTakesNow,
    waitingRequest,
    workAs,
    turnReadsOnly,
  } from "$lib/integrated.svelte";
  import { pickNotes, switchAsks, uncommittedIn, endAskWords } from "$lib/teamSwitch.svelte";
  import { agentByKey, agents, allAgents, loadInstalled } from "$lib/agents.svelte";
  import { loadProjectTeams, teamByName, teamMatches, teams, teamsFor, teamSummary } from "$lib/teams.svelte";
  import TeamFlow from "../TeamFlow.svelte";
  import { switches } from "$lib/switches.svelte";
  import { agentOfRow } from "$lib/sessionAgents.svelte";
  import { readsOnlyByHand } from "$lib/readsOnly.svelte";
  import { openNewAgent } from "$lib/settings.svelte";
  import { bangLine } from "$lib/bang";
  import { offeredLast } from "$lib/markdown";
  import { layout, overlayHoldsKeyboard } from "$lib/layout.svelte";
  import {
    choose,
    effortChoices,
    effortInUse,
    effortName,
    heldModel,
    modeChoices,
    modeIcon,
    modeName,
    modeWord,
    readsOnlyMode,
    readsOnlySwitch,
    readsOnlyWord,
    modelChoices,
    modelInUse,
    chooseOwn,
    ownChoices,
    ownValueName,
    workflowChoices,
  } from "$lib/settingChoices";
  import { asksFirst } from "$lib/lastChosen.svelte";
  import { modeAbout } from "$lib/modeFit";
  import ChatStartChip from "../ChatStartChip.svelte";
  import { isChat } from "$lib/chats.svelte";
  import { accountLabel } from "$lib/accounts.svelte";
  import { fitRow } from "$lib/chipRow";
  import type { Choice } from "$lib/settingChoices";
  import type { AgentSetting, HarnessId, IntegratedCommand, Workflow } from "$lib/core";
  import { clock, modelName, offeredModel, tokens } from "$lib/thread";
  import { capsOf, harnessAt, harnessLabel, profileFile } from "$lib/harness.svelte";
  import {
    allNamed,
    backCostOf,
    backOf,
    backSaidOf,
    choicesOf,
    closeBack,
    markBack,
    moveBack,
    NAMED,
    nameAll,
    openBack,
    pickBack,
    previewFiles,
    toChoices,
    toList,
  } from "$lib/rewind.svelte";
  import { pieces } from "$lib/completion";
  import {
    asksToCompact,
    asksToReview,
    complete,
    goesAsCommand,
    named,
    slashGroups,
    slashWord,
    sourceOf,
    waitingHint,
  } from "$lib/slash";
  import {
    forAgent,
    mentionSpans,
    mentionWord,
    outgoing,
    parts,
    size,
    split,
    typedWords,
    unsafe,
    type Found,
  } from "$lib/mention";
  import { finder, find, isListed, LIMIT, list } from "$lib/mentionFiles.svelte";
  import { isWindows, lastSegment } from "$lib/paths";
  import { isRemote } from "$lib/remote.svelte";
  import {
    choose as chooseResume,
    followed,
    isOn as resumeIsOn,
    offered as resumeOffered,
    resumesWords,
  } from "$lib/autoResume.svelte";
  import { movedAwayOf } from "$lib/movedAway.svelte";
  import { byKey, isStopping } from "$lib/sessions.svelte";
  import { heldBy, swapSecrets, type Swapped } from "$lib/secrets.svelte";
  import { cutLeft, hasPlaceholder, keptWhole, placeholderPieces, placeholderSpans, swappedWords } from "$lib/secretText";
  import { profileOf } from "$lib/codexProfiles.svelte";
  import ChoiceMenu from "../ChoiceMenu.svelte";
  import CompletionMenu, { rowId } from "./CompletionMenu.svelte";
  import ReviewPicker from "./ReviewPicker.svelte";
  import { customTarget } from "$lib/review";
  import type { ReviewTarget } from "$lib/core";
  import Icon from "./Icon.svelte";
  import Plain from "./Plain.svelte";
  import { shown } from "$lib/unseen";
  import { actionOf, chordFromEvent } from "$lib/keys.svelte";
  import { hostOf, machineName } from "$lib/remote.svelte";
  import { reviewerOutages } from "$lib/reviewers.svelte";
  import { isMac } from "$lib/platform";
  import { byName, closedName, emojiWord, find as findEmoji, LEAST, type Found as EmojiFound } from "$lib/emoji";
  import { emojis, loadEmojis } from "$lib/emojiList.svelte";
  import { textSize } from "$lib/textSize.svelte";

  /**
   * Where the user writes to the agent. It takes several lines, files and
   * images dropped, pasted or picked, shows the model the session runs on,
   * the effort it thinks at where the model takes one, and the mode, and
   * lets each be changed, and turns Send into Stop while the agent works.
   * Where the session's account has a five-hour usage window, a chip
   * beside them says whether the session goes on by itself when that
   * limit resets, and while it waits to, when.
   * A message sent meanwhile waits for the turn, and the thread says so.
   *
   * Enter sends and Shift+Enter breaks the line. Escape stops a running
   * turn; with none running it is the app's. Up from an empty composer
   * reaches what the agent waits on, when it waits on something, and
   * otherwise takes the newest of the user's own waiting messages back;
   * Up again, while the composer holds only what Up took back with the
   * caret at its start, takes the one before.
   *
   * Two Escapes in a row, each within a moment of the last, in an empty
   * composer of a session at rest, open the list of the user's own
   * messages over the composer, to go back to before one: the first says
   * what a second does. For an agent that cannot go back, the second says
   * for a moment that going back is not available for it, until another
   * key. A burst in which an Escape did anything else, such as stopping a
   * turn or closing a menu, opens nothing. While the list is open the
   * arrows mark a message, Enter turns it into the choices for
   * that message, which the digits and Enter take, and Escape goes back a
   * step. Typing closes the list and types.
   *
   * A slash typed as the first thing in a message opens the agent's
   * commands and skills over the composer, for an agent that lists them:
   * typing narrows them, the arrows mark one, and Tab or Enter puts it in
   * the field, its argument hint waiting after it until something is
   * typed. Escape puts the menu away and stops nothing. A message that is
   * the compact command asks the agent to compact, for an agent Chord can
   * ask; another agent's own compact command goes to it as any command.
   * For an agent Chord can ask to review code, the review command, taken
   * from the menu or sent alone, opens the picker of what to review in the
   * menu's place, and Escape there goes back to the commands; sent with
   * words after it, it reviews by those words. The plus offers the same
   * picker.
   *
   * An `@` typed at the start or after a space opens the project's files in
   * the same menu: what changed first, then the top of the project, and,
   * once something follows the `@`, the files and folders it names. A file
   * picked goes in as its path, drawn in the accent, and Backspace right
   * after it takes it out whole. It goes to the agent as the path, for the
   * agent to read itself. A file attached that is not an image goes the
   * same way, shown as a card above the field until it is sent.
   *
   * A new conversation nothing has been said in yet offers the workflows
   * beside the model and the mode: picking one makes the session its
   * orchestrator, picking none makes it the agent alone. While agents and
   * teams are on, none is offered: a session that follows one shows it in
   * the chip, whose menu leaves it for the agent alone. Once a message
   * is sent the choice is kept, and the chip goes. While the session
   * follows a workflow the model chip shows the orchestrator's model and
   * holds it, saying the workflow sets it.
   *
   * The agent chip, first after Attach, names the agent the session works
   * as, and sits behind the plus while it works as none. Its list names
   * each agent, with a lock on those that only read, and typing narrows
   * it. Picking one applies its model where it runs on the session's
   * harness, its effort and reads only, and its description goes ahead of
   * the next message. Before the first message the list starts with No
   * agent and ends with New agent, which opens the settings on a new one;
   * after it, the agents are offered from the next message, with No agent
   * first while a team leads. The teams follow the agents throughout. A team
   * in the list shows its flow beside it while it is marked, or while it
   * is the one picked and nothing is marked. Partway through a session,
   * picking a team leads it from there at once, at rest, and its preview
   * says where its run begins and what the work not committed becomes;
   * while a run is on and not handed over, a pick that leaves it is asked
   * in the run's line first. While
   * the session reads only, the mode chip says so with a lock, and picking
   * a mode ends it.
   */
  interface Props {
    floating?: boolean;
    sessionKey: string;
    conversation: Conversation;
    /** The agent's name, for the placeholder. */
    agent: string;
    /** Whether the session can take a message now. */
    ready: boolean;
    /** Whether the session is the one on screen in the pane. */
    active: boolean;
    /** Puts the keyboard on the dock, when something waits there. */
    onDock?: () => boolean;
    /** Whether the dock holds something the user answers there. */
    answers?: boolean;
    /** Whether the session runs on the agent's default model, the user
        having chosen none. */
    defaultModel?: boolean;
    /** Whether the agent lists slash commands once ready. */
    slash?: boolean;
    /** The folder the project's files are listed from, for `@`; null for
        a folder git lists nothing in. */
    root?: string | null;
    /** Where the agent works, which a path it is told of is written from. */
    dir?: string;
    /** The project's name, as the menu says it. */
    project?: string;
    /** The harness the session runs on. */
    harness: HarnessId;
    /** The name of the agent it runs on under no workflow. */
    alone?: string;
    /** The workflow the session follows, which holds its model; null for
        none. */
    workflow?: Workflow | null;
    /** Whether the workflow can still be chosen: nothing has been said in
        the session yet. */
    choosable?: boolean;
    /** Whether nothing has been said in the session yet. */
    fresh?: boolean;
    /** Sends the messages that wait now, or with `written` makes what is
        about to be sent go now with them; false when they cannot go now. */
    onSendNow?: (written: boolean) => boolean;
    /** Takes the newest of the user's waiting messages back into the
        composer; false when there is none to take. */
    onTakeBack?: () => boolean;
    /** Up from an empty composer, or one holding only what Up took back:
        takes the next of the user's waiting messages back; false when
        there is none to take, and Up does what it does in a field. */
    onUp?: () => boolean;
    /** What the composer says of the messages that wait, or null. */
    nowHint?: string | null;
    /** Whether the session can go back to an earlier message now: it is
        at rest and its thread holds a message of the user's own. */
    backable?: boolean;
    /** The conversation's goal, where its harness runs one: whether it has
        one, opening the goal form with what to write in it, and clearing
        it. `+ → Goal` and `/goal` open the form; `/goal clear` clears. */
    goal?: { has: boolean; open: (draft: string) => void; clear: () => void } | null;
    /** Its machine is out of reach: why it takes no message, in place of
        its prompt. */
    offLine?: string | null;
    /** The session is on its way to another machine or from one. */
    onWay?: boolean;
    /** The session is a fork on its way: it takes nothing until it is. */
    forking?: boolean;
  }

  let {
    floating = false,
    sessionKey,
    conversation,
    agent,
    ready: agentReady,
    active,
    onDock,
    answers = false,
    defaultModel = false,
    slash = false,
    root = null,
    dir = "",
    project = "the project",
    harness,
    alone = agent,
    workflow = null,
    choosable = false,
    fresh = false,
    onSendNow,
    onTakeBack,
    onUp,
    nowHint = null,
    backable = false,
    goal = null,
    offLine = null,
    onWay = false,
    forking = false,
  }: Props = $props();

  // ---- going back to an earlier message ----

  /** Whether the session leads a team's run that is read to be on. */
  let leads = $derived(runs.of[sessionKey] != null && runs.of[sessionKey]?.run.lead === byKey(sessionKey)?.token);
  let back = $derived(backOf(sessionKey));
  let backChoices = $derived(back.phase === "choices" ? choicesOf(sessionKey) : []);
  /** One of the choices forks a new session from before the message. */
  let backForks = $derived(backChoices.some((choice) => choice.way === "fork"));
  let backId = $derived(`back-${sessionKey.replace(/[^\w-]/g, "_")}`);
  let backRow = $derived(back.rows[back.marked]);
  /** How long a second Escape has to come to make a pair with the first. */
  const PAIR_MS = 600;
  /** The Escapes pressed in a row, each within a moment of the last: when
      the last came, how many asked for nothing else, and whether any did. */
  let burst = { at: 0, plain: 0, spent: false };
  /** The first Escape of a pair was pressed: the hint says what a second
      does, while it counts. */
  let pairing = $state(false);
  let pairTimer: ReturnType<typeof setTimeout> | null = null;
  /** How long the hint that the agent cannot go back stays. */
  const NO_BACK_MS = 4000;
  /** A pair of Escapes asked an agent that cannot go back to: the hint
      says so for a moment, or until another key. */
  let noBack = $state(false);
  let noBackTimer: ReturnType<typeof setTimeout> | null = null;

  /** An Escape: `did` when it did something else, which spends the burst
      it is in. A second plain one within the moment opens the list, or,
      for an agent that cannot go back, says so. */
  function escaped(did: boolean) {
    const now = Date.now();
    if (now - burst.at > PAIR_MS) burst = { at: now, plain: 0, spent: false };
    burst.at = now;
    const empty = link.draft === "" && link.images.length === 0 && link.files.length === 0;
    const never = !capsOf(harness).goesBack;
    if (did || !empty || !(backable || never) || layout.mode !== "working") {
      burst.spent = true;
      unpair();
      return;
    }
    burst.plain += 1;
    if (burst.plain >= 2 && !burst.spent) {
      unpair();
      burst = { at: 0, plain: 0, spent: false };
      if (never) sayNoBack();
      else void openBack(sessionKey);
      return;
    }
    if (never) return;
    pairing = true;
    if (pairTimer !== null) clearTimeout(pairTimer);
    pairTimer = setTimeout(unpair, PAIR_MS);
  }

  function unpair() {
    pairing = false;
    if (pairTimer !== null) clearTimeout(pairTimer);
    pairTimer = null;
  }

  function sayNoBack() {
    noBack = true;
    if (noBackTimer !== null) clearTimeout(noBackTimer);
    noBackTimer = setTimeout(unsayNoBack, NO_BACK_MS);
  }

  function unsayNoBack() {
    noBack = false;
    if (noBackTimer !== null) clearTimeout(noBackTimer);
    noBackTimer = null;
  }

  $effect(() => () => {
    if (pairTimer !== null) clearTimeout(pairTimer);
    if (noBackTimer !== null) clearTimeout(noBackTimer);
  });

  /** What the list holds, for a screen reader, as it opens and turns. */
  let backAnnounced = $derived.by(() => {
    if (back.phase === "choices")
      return `${backChoices.length === 1 ? "One way" : `${backChoices.length} ways`} to go back${backForks ? " or fork" : ""}`;
    if (back.reading) return "Reading where the conversation can go back to";
    if (back.rows.length === 0) return back.why ?? "";
    return `${back.rows.length === 1 ? "One message" : `${back.rows.length} messages`} to go back to before`;
  });

  /** Takes a choice for the marked message: the list shuts and the
      session goes back. A choice whose files wait behind "n more" is
      marked and names them all first, so none goes back unnamed. */
  function pickChoice(index: number) {
    if (!allNamed(sessionKey, index)) {
      markBack(sessionKey, index);
      nameAll(sessionKey, index);
      return;
    }
    void pickBack(sessionKey, index);
  }

  /** The keys the list takes while it is open; true when one was taken.
      A key it does not take closes it, and does what it does. */
  function backKey(e: KeyboardEvent): boolean {
    if (back.phase === null || e.isComposing || e.keyCode === 229) return false;
    const plain = !e.shiftKey && !e.altKey && !e.metaKey && !e.ctrlKey;
    const take = () => {
      e.preventDefault();
      e.stopPropagation();
      return true;
    };
    if (e.key === "Escape") {
      if (back.phase === "choices") toList(sessionKey);
      else closeBack(sessionKey);
      return take();
    }
    if (!plain) {
      if (["Shift", "Alt", "Meta", "Control"].includes(e.key)) return false;
      closeBack(sessionKey);
      return false;
    }
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      moveBack(sessionKey, e.key === "ArrowDown" ? 1 : -1);
      return take();
    }
    if (e.key === "Home" || e.key === "End") {
      moveBack(sessionKey, e.key === "Home" ? "first" : "last");
      return take();
    }
    if (e.key === "Enter") {
      if (back.phase === "choices") pickChoice(back.choice);
      else toChoices(sessionKey);
      return take();
    }
    if (back.phase === "choices" && /^[1-9]$/.test(e.key)) {
      // A digit takes a choice that can be undone; one that cannot it only
      // marks, with all its files named, for Enter to take.
      const at = Number(e.key) - 1;
      const choice = backChoices[at];
      if (choice?.undoable) pickChoice(at);
      else if (choice !== undefined) {
        markBack(sessionKey, at);
        nameAll(sessionKey, at);
      }
      return take();
    }
    // Anything else is typing: the list goes, and the key types.
    closeBack(sessionKey);
    return false;
  }

  let ready = $derived(agentReady || !!transfers[sessionKey]);
  /** While its stop is on its way the words stay in the field, to come
      back with the conversation. */
  let stopping = $derived(isStopping(sessionKey));
  let link = $derived(linkFor(sessionKey));
  /** The command the message runs in the shell, when it begins with `!`;
      null for a message to the agent. */
  let shell = $derived(bangLine(link.draft));
  let field = $state<HTMLTextAreaElement | null>(null);
  let box = $state<HTMLDivElement | null>(null);
  /** The menu open over the composer's bar, if one is. A setting of the
      agent's own goes by its key. */
  type Setting = "agent" | "mode" | "effort" | "workflow" | "resume" | (string & {});
  let menu = $state<"model" | Setting | "more" | null>(null);
  /** It was opened with the pointer rather than a key. */
  let byPointer = $state(false);
  let reading = $state(0);

  // ---- slash commands ----

  /** Where the caret is in the field, as last seen. */
  let caret = $state(0);
  let focused = $state(false);
  /** The message as it stood when Escape put the menu away: the menu stays
      away until the message changes. */
  let dismissed = $state<string | null>(null);

  $effect(() => {
    if (dismissed !== null && link.draft !== dismissed) dismissed = null;
  });
  /** The row marked by a key or the pointer, for the word it was marked in;
      a new word marks its best match. */
  let marked = $state({ query: "", index: 0 });

  /** The picker of what to review, while it is open, and what opened it:
      the review command, or the plus. */
  let reviewing = $state<"slash" | "plus" | null>(null);

  /** Chord's own `/goal`, in place of any the agent lists. */
  const GOAL_COMMAND: IntegratedCommand = {
    name: "goal",
    description: "Set a goal it keeps working on across turns",
    hint: "<objective>",
    skill: false,
    builtin: false,
    source: "Chord",
  };
  /** The agent's own commands, once it lists them. */
  let listed = $derived(slash ? (conversation.ready?.commands ?? []) : []);
  let commands = $derived(
    goal === null ? listed : [GOAL_COMMAND, ...listed.filter((command) => command.name !== "goal")],
  );
  /** A slash opens the menu: the agent lists commands, or Chord's `/goal`
      is offered. */
  let menus = $derived(slash || goal !== null);
  let word = $derived(
    menus && focused && reviewing === null && dismissed !== link.draft ? slashWord(link.draft, caret) : null,
  );
  let groups = $derived(
    word === null || (slash && conversation.ready === null) ? [] : slashGroups(commands, word.query),
  );
  let matches = $derived(groups.flatMap((group) => group.matches));
  /** What the menu shows, when it is open: the agent's list, a word that
      nothing matches, or the agent not ready to list anything yet. An agent
      that lists no commands shows the menu only for a word `/goal` matches,
      and a slash is text otherwise. */
  let slashMenu = $derived<"list" | "none" | "starting" | null>(
    word === null
      ? null
      : slash && conversation.ready === null
        ? "starting"
        : matches.length > 0
          ? "list"
          : listed.length > 0
            ? "none"
            : null,
  );
  let marking = $derived(
    word !== null && marked.query === word.query ? Math.min(marked.index, Math.max(0, matches.length - 1)) : 0,
  );
  /** The argument hint after a command just put in the field. */
  let ghost = $derived(menus && slashMenu === null ? waitingHint(link.draft, commands) : null);
  /** A message that begins with a slash waits for the agent's list, so
      nothing it would take as a command goes as text before it can. */
  let unlisted = $derived(slash && conversation.ready === null && link.draft.startsWith("/"));
  /** What the menu holds, for a screen reader, said as it opens and
      changes. */
  let announced = $derived.by(() => {
    if (slashMenu === "starting") return `${agent} is still starting. Its commands show here once it is ready.`;
    if (slashMenu === "none")
      return `No command or skill is called ${link.draft.slice(0, word?.end ?? 0)}. Enter sends it as a message.`;
    if (slashMenu !== "list") return "";
    const count = matches.length;
    if (word?.query === "") return `${count} ${count === 1 ? "command or skill" : "commands and skills"}`;
    return `${count} ${count === 1 ? "match" : "matches"}`;
  });
  let menuId = $derived(`slash-${sessionKey.replace(/[^\w-]/g, "_")}`);

  // ---- files mentioned with @ ----

  /** An input method is putting a character together in the field. */
  let composing = $state(false);
  /** The folder the agent works in, from the project's root, with a slash
      after it; empty when it works at the root. */
  let under = $derived.by(() => {
    if (root === null) return "";
    const base = root.replaceAll("\\", "/").replace(/\/+$/, "");
    const own = (dir || root).replaceAll("\\", "/").replace(/\/+$/, "");
    return own.startsWith(`${base}/`) ? `${own.slice(base.length + 1)}/` : "";
  });
  /** The paths typed whole after an `@`, the word done, that are files in
      the listing: mentions as much as picked ones. */
  function typedPaths(skip: ReturnType<typeof mentionWord>): string[] {
    if (root === null || finder.root !== root || !finder.listed) return [];
    return typedWords(link.draft, skip).filter((path) => isListed(`${under}${path}`) && unsafe(path) === null);
  }
  /** The `@` word the caret is in, whatever the menu does. */
  let typing = $derived(focused && dismissed !== link.draft ? mentionWord(link.draft, caret) : null);
  let typed = $derived(typedPaths(typing));
  /** Where the mentions stand in the message: those picked, and those
      typed whole. */
  let spans = $derived(shell !== null ? [] : mentionSpans(link.draft, [...link.mentions, ...typed]));
  /** Something about a file that did not go in: said under the field until
      the message is sent or something else is said. */
  let notice = $state<string | null>(null);

  /** The session holds secrets: a value of one pasted or written here is
      swapped for its name before it goes. */
  let holdsSecrets = $derived(heldBy(byKey(sessionKey)?.token ?? null).length > 0);
  /** The names whose values were swapped out of the message, said under
      it while it holds their placeholders. */
  let swapped = $state<string[] | null>(null);
  /** The message as last checked for held values, which goes as it is. */
  let checked: string | null = null;
  /** A check of the message is out to the core: Enter waits on it. */
  let checking = $state<{ after?: (went: boolean) => void } | null>(null);
  /** The check has been out long enough to say so under the field. */
  let checkingSlow = $state(false);
  /** How long a check is out before the field says it is checking. */
  const CHECKING_SAID_AFTER = 300;
  $effect(() => {
    if (swapped !== null && !hasPlaceholder(link.draft)) swapped = null;
  });

  /** Asks the core for the text with every value the session holds put
      as its name. */
  async function swapOut(text: string): Promise<Swapped> {
    const row = byKey(sessionKey);
    if (row === null) return { text, names: [] };
    return swapSecrets(row, text);
  }

  function sawSwapped(names: string[]) {
    if (names.length > 0) swapped = [...new Set([...(swapped ?? []), ...names])].sort();
  }

  /** Text pasted while the session holds secrets goes in as the core gives
      it back: any value it holds as its name. */
  async function pasteChecked(text: string, from: number, to: number, before: string) {
    const result = await swapOut(text);
    if (typeof result === "string") {
      notice = "Chord could not check what you pasted for a secret it holds, so it was not pasted.";
      return;
    }
    if (link.draft === before) edit(from, to, result.text);
    else if (field !== null) edit(field.selectionStart, field.selectionEnd, result.text);
    else link.draft += result.text;
    sawSwapped(result.names);
  }

  /**
   * The message is checked for held values before it goes. Gives the
   * message to send, as the core gave it back, and what was written after
   * it while the core checked, which stays as the next message; null where
   * nothing goes, with the reason said under the field. A message whose
   * core does not have the check goes unchecked only to a session the
   * window knows holds no secret, as one on a machine older than secrets.
   */
  async function checkDraft(draft: string): Promise<{ text: string; rest: string } | null> {
    const result = await swapOut(draft);
    if (result === "failed" || (result === "unknown" && holdsSecrets)) {
      notice = "Chord could not check the message for secrets, so it was not sent.";
      return null;
    }
    if (!link.draft.startsWith(draft)) {
      notice = "The message changed while Chord checked it for a secret, so it was not sent.";
      return null;
    }
    const rest = link.draft.slice(draft.length);
    if (result === "unknown") return { text: draft, rest };
    sawSwapped(result.names);
    return { text: result.text, rest };
  }

  let mword = $derived.by(() => {
    if (root === null || !focused || composing || word !== null || dismissed === link.draft || shell !== null)
      return null;
    const found = mentionWord(link.draft, caret);
    if (found === null || spans.some((span) => caret > span.start && caret <= span.end)) return null;
    return found;
  });
  let opened = $derived(mword !== null);
  let query = $derived(mword?.query ?? null);

  // The files are read again each time the menu opens, never on a key.
  $effect(() => {
    if (!opened || root === null) return;
    const from = root;
    untrack(() => void list(from));
  });

  $effect(() => {
    const wanted = query;
    if (wanted !== null && wanted !== "") untrack(() => find(wanted));
  });

  let changedBy = $derived(new Map(finder.changed.map((file) => [file.path, file])));
  let fileGroups = $derived.by((): { label: string; items: Found[] }[] => {
    if (mword === null || finder.root !== root) return [];
    if (mword.query === "") {
      const changed = finder.changed.slice(0, LIMIT).map((file) => ({ path: file.path, marks: [] }));
      const top = finder.top
        .filter((path) => !changedBy.has(path))
        .slice(0, LIMIT)
        .map((path) => ({ path, marks: [] }));
      return [
        { label: "Changed", items: changed },
        { label: "Files", items: top },
      ].filter((group) => group.items.length > 0);
    }
    if (finder.found.query === null || finder.found.paths.length === 0) return [];
    return [{ label: "", items: finder.found.paths }];
  });
  let fileItems = $derived(fileGroups.flatMap((group) => group.items));
  /** What the menu shows for `@`: the files, none that match, the files
      still being read, or why they could not be. */
  let fileMenu = $derived.by((): "list" | "none" | "reading" | "error" | null => {
    if (mword === null) return null;
    if (fileItems.length > 0) return "list";
    if (finder.root === root && finder.error !== null) return "error";
    if (finder.root !== root || !finder.listed) return "reading";
    if (mword.query !== "" && finder.found.query !== mword.query) return "reading";
    return "none";
  });
  let fileMarking = $derived(
    mword !== null && marked.query === `@${mword.query}` ? Math.min(marked.index, Math.max(0, fileItems.length - 1)) : 0,
  );
  let fileMenuId = $derived(`files-${sessionKey.replace(/[^\w-]/g, "_")}`);
  let fileAnnounced = $derived.by(() => {
    if (fileMenu === "reading") return `Reading the files of ${project}.`;
    if (fileMenu === "error") return `The files of ${project} could not be read.`;
    if (fileMenu === "none")
      return mword?.query === "" ? `No files in ${project}.` : `No file in ${project} matches ${mword?.query}.`;
    if (fileMenu !== "list") return "";
    const count = mword?.query === "" ? fileItems.length : finder.found.total;
    return `${count} ${count === 1 ? "file" : "files"}`;
  });

  // ---- emojis named after a colon ----

  /** Only macOS has a palette of emojis an app can open. */
  const palette = isMac();
  /** The message and the caret as typing last left them. A name that was
      pasted, recalled or only passed with the caret opens nothing, so the
      arrows and Enter keep doing what they do in a message. */
  let typedTo = $state<{ draft: string; caret: number } | null>(null);
  /** The name being typed, from its colon alone on. */
  let naming = $derived(
    !focused ||
      composing ||
      shell !== null ||
      reviewing !== null ||
      back.phase !== null ||
      typedTo === null ||
      typedTo.draft !== link.draft ||
      typedTo.caret !== caret
      ? null
      : emojiWord(link.draft, caret, 0),
  );
  let eword = $derived(naming === null || naming.query.length < LEAST || dismissed === link.draft ? null : naming);
  // The list is read as the first colon that can start a name is typed, so
  // a window where none is never reads it.
  $effect(() => {
    if (naming !== null) untrack(() => void loadEmojis());
  });
  /** A row of the emoji menu: an emoji, or the system's palette. */
  type EmojiRow = { kind: "emoji"; found: EmojiFound } | { kind: "palette" };
  let emojiRows = $derived.by((): EmojiRow[] => {
    if (eword === null || emojis.list === null) return [];
    const found = findEmoji(emojis.list, eword.query);
    if (found.length === 0) return [];
    return [...found.map((one): EmojiRow => ({ kind: "emoji", found: one })), ...(palette ? [{ kind: "palette" } as const] : [])];
  });
  let emojiMenu = $derived(emojiRows.length > 0);
  let emojiGroups = $derived([{ label: "", items: emojiRows }]);
  let emojiMarking = $derived(
    eword !== null && marked.query === `:${eword.query}`
      ? Math.min(marked.index, Math.max(0, emojiRows.length - 1))
      : 0,
  );
  let emojiMenuId = $derived(`emojis-${sessionKey.replace(/[^\w-]/g, "_")}`);
  let emojiAnnounced = $derived(
    emojiMenu ? `${emojiRows.length - (palette ? 1 : 0)} ${emojiRows.length - (palette ? 1 : 0) === 1 ? "emoji" : "emojis"}` : "",
  );

  /** Puts the emoji at that place in the menu in the field in place of the
      name typed, or opens the system's palette in its place. The menu leaves
      the keyboard in the field, where the palette puts what is chosen. */
  function emojiAt(index: number) {
    const row = emojiRows[index];
    if (row === undefined || eword === null) return;
    if (row.kind === "palette") {
      edit(eword.at, eword.end, "");
      void core().emojiPalette();
      return;
    }
    edit(eword.at, eword.end, row.found.item.emoji);
  }

  /** A colon that closes a name typed in full makes the emoji of it. The
      emoji goes in from a task of its own: WebKit undoes what one key did
      together with the typing it belongs to, so put in from the colon's own
      event, one undo would take out the whole message. */
  async function closeName() {
    if (field === null || shell !== null || field.selectionStart !== field.selectionEnd) return;
    const head = field.value.slice(0, field.selectionStart);
    const closed = closedName(head, head.length);
    if (closed === null) return;
    await Promise.all([loadEmojis(), new Promise((done) => setTimeout(done, 0))]);
    const one = emojis.list === null ? undefined : byName(emojis.list, closed.name);
    // What was typed since stays, after the emoji; anything else that
    // happened to the message leaves the name as it is.
    if (one === undefined || composing || field === null || document.activeElement !== field) return;
    const at = field.selectionStart;
    if (at !== field.selectionEnd || at < head.length || !field.value.startsWith(head)) return;
    edit(closed.at, head.length, one.emoji);
    if (at > head.length) {
      const back = at - head.length + closed.at + one.emoji.length;
      field.setSelectionRange(back, back);
      caret = back;
      // A name begun meanwhile is still being typed.
      typedTo = { draft: field.value, caret };
    }
  }

  /** Puts the file at that place in the menu in the field as a mention, a
      space after it, with the caret there. */
  function mentionAt(index: number) {
    const item = fileItems[index];
    if (item === undefined || mword === null || root === null) return;
    const path = forAgent(item.path, root, dir || root);
    const why = unsafe(path);
    if (why !== null) {
      notice = `Not mentioned: ${shown(path)}, since ${why}.`;
      return;
    }
    // The word, and the space or tab after it that the mention's own
    // space stands for.
    const end = /^[ \t]/.test(link.draft.slice(mword.end)) ? mword.end + 1 : mword.end;
    link.mentions = [...link.mentions.filter((known) => known !== path), path];
    edit(mword.at, end, `@${path} `);
  }

  /** The message before the last edit made here and where the caret was in
      it, for undo to put it back: the browser selects the letters that went
      instead, and the next letter typed would replace them. */
  let edited: { text: string; caret: number } | null = null;

  /** Puts `text` in place of the field's letters from `from` to `to` as
      typing would, so undo and redo take it back and bring it again. A
      field that cannot is given the new message. */
  function edit(from: number, to: number, text: string) {
    if (field !== null) {
      field.focus();
      edited =
        field.selectionStart === field.selectionEnd ? { text: field.value, caret: field.selectionStart } : null;
      field.setSelectionRange(from, to);
      let done = false;
      try {
        done = text === "" ? document.execCommand("delete") : document.execCommand("insertText", false, text);
      } catch {
        done = false;
      }
      if (done && field.value !== link.draft) link.draft = field.value;
      if (done) {
        caret = field.selectionStart;
        return;
      }
    }
    link.draft = link.draft.slice(0, from) + text + link.draft.slice(to);
    caret = from + text.length;
    const at = caret;
    void tick().then(() => {
      field?.focus();
      field?.setSelectionRange(at, at);
    });
  }

  /** Backspace right after a secret's placeholder, or Delete right before
      it, takes all of it out, as does the word-wise key: it is one thing. */
  function takeSecret(e: KeyboardEvent): boolean {
    const back = e.key === "Backspace";
    if ((!back && e.key !== "Delete") || e.isComposing || e.shiftKey || e.metaKey || e.ctrlKey) return false;
    if (field === null || field.selectionStart !== field.selectionEnd) return false;
    const at = field.selectionStart;
    const span = placeholderSpans(link.draft).find((known) => (back ? known.end : known.start) === at);
    if (span === undefined) return false;
    e.preventDefault();
    edit(span.start, span.end, "");
    return true;
  }

  /** The selection as last kept out of a placeholder, and whether the
      pointer rather than a key moved it last. */
  let selected = { start: 0, end: 0 };
  let selectedByPointer = false;
  /** A button is down on the field, so a caret may still become a drag. */
  let pressing = false;

  /** Keeps the field's caret and selection out of the inside of a secret's
      placeholder, which is one thing however many letters it has. A caret
      the pointer put inside one stays until the button is let go: moved
      while the button is down, it would become where a drag starts. */
  function keepWhole() {
    if (field === null || composing || document.activeElement !== field) return;
    const now = { start: field.selectionStart, end: field.selectionEnd };
    if (pressing && now.start === now.end) return;
    const kept = keptWhole(field.value, selected, now, selectedByPointer);
    selected = kept;
    if (kept.start !== now.start || kept.end !== now.end)
      field.setSelectionRange(kept.start, kept.end, field.selectionDirection);
  }

  $effect(() => {
    const changed = () => keepWhole();
    document.addEventListener("selectionchange", changed);
    return () => document.removeEventListener("selectionchange", changed);
  });

  /** The message before a deletion the browser makes itself, so what it
      cut of a placeholder goes too. */
  let beforeCut: string | null = null;

  function onbeforeinput(e: InputEvent) {
    beforeCut = e.inputType.startsWith("delete") && field !== null ? field.value : null;
  }

  function oninput(e: Event) {
    const before = beforeCut;
    beforeCut = null;
    if (before !== null && field !== null) {
      const left = cutLeft(before, field.value);
      if (left !== null) edit(left.start, left.end, "");
    }
    const { inputType = "", data } = e as InputEvent;
    if (inputType === "historyUndo" && field !== null && edited !== null && field.value === edited.text)
      field.setSelectionRange(edited.caret, edited.caret);
    seen();
    typedTo =
      field !== null && TYPING.test(inputType) && (inputType !== "insertText" || [...(data ?? "")].length <= 1)
        ? { draft: field.value, caret: field.selectionStart }
        : null;
    if (inputType === "insertText" && data === ":") void closeName();
  }

  /** The kinds of input that are typing, as against a paste, a drop, an
      undo or a recalled message. */
  const TYPING = /^(insertText|insertCompositionText|insertFromComposition|deleteContent|deleteWord)/;

  /** Backspace right after a mention takes all of it out. */
  function takeOut(e: KeyboardEvent): boolean {
    if (e.key !== "Backspace" || e.isComposing || e.shiftKey || e.altKey || e.metaKey || e.ctrlKey) return false;
    if (field === null || field.selectionStart !== field.selectionEnd) return false;
    const at = field.selectionStart;
    const span = spans.find((known) => known.end === at);
    if (span === undefined) return false;
    e.preventDefault();
    edit(span.start, span.end, "");
    return true;
  }

  /** The field draws its text itself unless a mention is in it, or it is a
      command: then the text is drawn behind it, the mentions or the
      command's `!` in the accent, and the field's own is clear. While an
      input method composes, the field draws. */
  let drawn = $derived(
    (spans.length > 0 || mword !== null || shell !== null || hasPlaceholder(link.draft)) && !composing,
  );
  /** What the text behind the field draws in the accent: the picked
      mentions, and the `@` word being typed. */
  let accented = $derived(
    mword === null ? spans : [...spans, { start: mword.at, end: mword.end, path: "" }].sort((a, b) => a.start - b.start),
  );
  let backdrop = $state<HTMLDivElement | null>(null);
  /** The room a scroll bar takes in the field, which the text behind it
      leaves too. */
  let gutter = $state(0);

  function scrolled() {
    if (backdrop !== null && field !== null) backdrop.scrollTop = field.scrollTop;
  }

  /** The button goes up wherever the pointer is by then, on the field or
      off it, and the selection is settled once it has. */
  function pressed() {
    selectedByPointer = true;
    pressing = true;
    const released = () => {
      window.removeEventListener("pointerup", released, true);
      window.removeEventListener("pointercancel", released, true);
      pressing = false;
      seen();
    };
    window.addEventListener("pointerup", released, true);
    window.addEventListener("pointercancel", released, true);
  }

  function seen() {
    keepWhole();
    if (field !== null) caret = field.selectionStart;
  }

  function mark(index: number) {
    marked = {
      query: word !== null ? word.query : mword !== null ? `@${mword.query}` : eword !== null ? `:${eword.query}` : "",
      index,
    };
  }

  /** Puts the command at that place in the menu in the field, a space
      after it, with the caret there. */
  function completeAt(index: number) {
    const command = matches[index]?.item;
    if (command === undefined || word === null) return;
    if (asksToReview(command.name, harness)) {
      openReview("slash");
      return;
    }
    const done = complete(link.draft, word, command.name);
    link.draft = done.text;
    caret = done.caret;
    void tick().then(() => {
      field?.focus();
      field?.setSelectionRange(done.caret, done.caret);
    });
  }

  /** Opens the picker of what to review. From the review command, the
      message is the command alone while it is open. */
  function openReview(from: "slash" | "plus") {
    menu = null;
    link.reviewError = null;
    if (from === "slash") link.draft = "/review";
    reviewing = from;
  }

  /** Puts the picker away and gives the keyboard back to the field: from
      the review command, on Escape, back to the commands with the command
      still written. */
  function closeReview(back: boolean) {
    const from = reviewing;
    reviewing = null;
    const at = from === "slash" && back ? link.draft.length : null;
    if (at !== null) dismissed = null;
    void tick().then(() => {
      field?.focus();
      if (at !== null) {
        field?.setSelectionRange(at, at);
        caret = at;
      }
    });
  }

  /** Asks the agent to review the target picked. The review command goes
      from the field, and comes back if the review could not be asked for. */
  function startReview(target: ReviewTarget) {
    const from = reviewing;
    reviewing = null;
    const typed = link.draft;
    const held = link;
    if (from === "slash") link.draft = "";
    void tick().then(() => {
      grow();
      field?.focus();
    });
    void review(sessionKey, target).then((done) => {
      if (!done && from === "slash" && held.draft === "") held.draft = typed;
    });
  }

  /** The keys the menu takes while it is open; true when one was taken. */
  function menuKey(e: KeyboardEvent): boolean {
    if (slashMenu === null) return fileKey(e);
    if (e.isComposing || e.keyCode === 229) return false;
    const plain = !e.shiftKey && !e.altKey && !e.metaKey && !e.ctrlKey;
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      dismissed = link.draft;
      return true;
    }
    // Nothing is sent as text that the agent, once ready, may take as a
    // command.
    if (slashMenu === "starting" && e.key === "Enter" && plain) {
      e.preventDefault();
      return true;
    }
    if (slashMenu !== "list" || !plain) return false;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const step = e.key === "ArrowDown" ? 1 : -1;
      mark((marking + step + matches.length) % matches.length);
      return true;
    }
    if (e.key === "Enter" || e.key === "Tab") {
      e.preventDefault();
      completeAt(marking);
      return true;
    }
    return false;
  }

  /** The keys the `@` menu takes while it is open, as the slash menu's. */
  function fileKey(e: KeyboardEvent): boolean {
    if (fileMenu === null) return emojiKey(e);
    if (e.isComposing || e.keyCode === 229) return false;
    const plain = !e.shiftKey && !e.altKey && !e.metaKey && !e.ctrlKey;
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      dismissed = link.draft;
      return true;
    }
    if (!plain) return false;
    // Tab or Enter before the files for what is typed are in picks the
    // best of them once they are, rather than sending the word as text.
    if ((e.key === "Enter" || e.key === "Tab") && (fileMenu === "reading" || (fileMenu === "list" && !answered))) {
      e.preventDefault();
      awaited = { draft: link.draft, key: e.key };
      return true;
    }
    if (fileMenu !== "list") return false;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const step = e.key === "ArrowDown" ? 1 : -1;
      mark((fileMarking + step + fileItems.length) % fileItems.length);
      return true;
    }
    if (e.key === "Enter" || e.key === "Tab") {
      e.preventDefault();
      mentionAt(fileMarking);
      return true;
    }
    return false;
  }

  /** The keys the `:` menu takes while it is open, as the slash menu's. */
  function emojiKey(e: KeyboardEvent): boolean {
    if (!emojiMenu || e.isComposing || e.keyCode === 229) return false;
    const plain = !e.shiftKey && !e.altKey && !e.metaKey && !e.ctrlKey;
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      dismissed = link.draft;
      return true;
    }
    if (!plain) return false;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const step = e.key === "ArrowDown" ? 1 : -1;
      mark((emojiMarking + step + emojiRows.length) % emojiRows.length);
      return true;
    }
    if (e.key === "Enter" || e.key === "Tab") {
      e.preventDefault();
      emojiAt(emojiMarking);
      return true;
    }
    return false;
  }

  /** Whether the menu's rows are for what is typed now. */
  let answered = $derived(mword !== null && (mword.query === "" || finder.found.query === mword.query));
  /** The message as it stood when Tab or Enter came before the files for
      it: the best of them is picked once they are in, unless it changed. */
  let awaited = $state<{ draft: string; key: string } | null>(null);

  $effect(() => {
    if (awaited === null) return;
    if (link.draft !== awaited.draft || fileMenu === null) {
      awaited = null;
      return;
    }
    // With nothing to pick, a held Enter sends as it would have, and a
    // held Tab does nothing.
    if (fileMenu === "none" || fileMenu === "error") {
      const key = awaited.key;
      awaited = null;
      if (key === "Enter") untrack(submit);
      return;
    }
    if (fileMenu === "list" && answered)
      untrack(() => {
        awaited = null;
        mentionAt(0);
      });
  });

  let running = $derived(conversation.current !== null || conversation.working);
  let hasWords = $derived(link.draft.trim() !== "" || link.images.length > 0 || link.files.length > 0);
  /** The kinds of image the agent takes. */
  const IMAGES = ["image/png", "image/jpeg", "image/gif", "image/webp"];
  const IMAGE_FILE = /\.(png|jpe?g|gif|webp)$/i;

  /** A send asked for while images were still being read, or while the
      session starts again or goes back, made once it can be, so no image
      goes with the wrong message. */
  let held = $state(false);
  /** How many times going back had missed when the send was held: one
      held for going back that then missed does not go. */
  let heldMissed = 0;
  /** Whether the send held now was judged for going on from its notes, by
      its own asking or by a judging or restart already under way: it then
      goes once it can without asking again. */
  let heldJudged = false;
  /** A lone digit was about to go as a message while the agent waits on an
      answer: said, and sent only on a second Enter. */
  let digit = $state<string | null>(null);
  /** A message sent now would settle a question the agent waits on, as
      the core decides: no command of the user's waits or runs, and a
      harness that steers messages into a running turn takes one so only
      while a turn runs that waits on nothing but those questions, an
      answer on its way aside, and no compaction runs. */
  let closesQuestion = $derived.by(() => {
    const caps = capsOf(harness);
    const conversation = link.conversation;
    const answers = questionsAMessageAnswers(link).length;
    if (!caps.messageClosesQuestions || answers === 0 || conversation.commanding) return false;
    if (caps.sendNow !== "steers") return true;
    const waiting = conversation.open.filter((request) => !request.answering).length;
    return answers === waiting && conversation.current !== null && !conversation.compacting;
  });

  $effect(() => {
    if (reading === 0 && held && !link.opening && !link.restarting && link.goingBack === null) {
      held = false;
      if (link.backMissed === heldMissed) untrack(() => submit(true));
    }
  });

  $effect(() => {
    // The words changed: a warning about the last ones no longer holds.
    if (digit !== null && link.draft.trim() !== digit) digit = null;
  });

  /**
   * Sends what is written, or holds it to send once the session can take
   * it, as while it starts again or goes back; says whether a message
   * goes. A command, such as compact, is no message. `after` hears
   * whether one went once that is known.
   *
   * The core checks every message for a value the session holds before it
   * goes, whatever the window knows the session holds, since that can be
   * behind the core: a value never goes as it is, typed or pasted.
   */
  $effect(() => {
    if (link.sendOnArrival && ready && !checking) {
      link.sendOnArrival = false;
      untrack(() => submit());
    }
  });

  // Check one message at a time, independently of edits to the next
  // draft. A new run or question needs the user to confirm the words.
  $effect(() => {
    const pending = link.opening;
    if (!pending || pending.busy || checking) return;
    if (ready && !conversation.ready && link.handle === pending.handle) return;
    untrack(() => {
      const restore = () => {
        held = false;
        link.draft = [...pending.messages, link.draft].filter(Boolean).join("\n\n");
        link.opening = null;
      };
      const canSend = () => ready && !answers && !questionsAMessageAnswers(link).length && !stopping &&
        !link.restarting && !link.goingBack && link.handle === pending.handle && !holdSend(sessionKey);
      if (!canSend()) return restore();
      pending.busy = true;
      const slow = setTimeout(() => (checkingSlow = true), CHECKING_SAID_AFTER);
      void swapOut(pending.messages[0]).then(async result => {
        clearTimeout(slow);
        checkingSlow = false;
        if (link.opening !== pending) return;
        if (result === "failed" || (result === "unknown" && holdsSecrets)) {
          notice = "Chord could not check the message for secrets, so it was not sent.";
          return restore();
        }
        const text = result === "unknown" ? pending.messages[0] : result.text;
        if (!canSend()) return restore();
        const id = send(sessionKey, text, [], null, [], { words: text });
        if (id === null) return restore();
        pending.messages.shift();
        await link.pendingSends.get(id);
        if (link.opening !== pending) return;
        if (link.conversation.messages[id]?.state === "failed") return restore();
        if (!pending.messages.length) link.opening = null;
        else pending.busy = false;
      });
    });
  });

  function submit(again = false, after?: (went: boolean) => void): boolean {
    const deferred = (accepted = false) => {
      after?.(false);
      return accepted;
    };
    if (checking) {
      // Send now can join the check started by an ordinary Enter.
      checking.after ??= after;
      return true;
    }
    // A new submission supersedes any deferred Enter on this field.
    held = false;
    if (stopping) return deferred();
    const rich = link.images.length || link.files.length || link.mentions.length || reading;
    if (link.opening && rich) {
      held = true;
      heldMissed = link.backMissed;
      heldJudged = false;
      return deferred(true);
    }
    if (link.opening || (!rich && ready && row?.fromMachineList && !conversation.ready && link.handle)) {
      if (!canQueueOpening(link.draft) || !link.handle) return deferred();
      link.opening ??= { handle: link.handle, messages: [], busy: false };
      link.opening.messages.push(link.draft);
      link.draft = "";
      return deferred(true);
    }
    if (hasWords && holdSend(sessionKey)) return deferred();
    if (ready && hasWords && !unlisted && checked !== link.draft) {
      checking = { after };
      const slow = setTimeout(() => (checkingSlow = true), CHECKING_SAID_AFTER);
      void checkDraft(link.draft).then((ok) => {
        const finish = checking?.after;
        checking = null;
        clearTimeout(slow);
        checkingSlow = false;
        if (ok === null) {
          finish?.(false);
          return;
        }
        link.draft = ok.text;
        checked = ok.text;
        const went = sendWritten(again);
        // What was written meanwhile stays: alone where the message went,
        // after it where the message is still in the field.
        if (ok.rest !== "") {
          link.draft += ok.rest;
          void tick().then(grow);
        }
        finish?.(went);
      });
      return true;
    }
    const went = sendWritten(again);
    after?.(went);
    return went;
  }

  /** The team waiting with the message is being taken up. */
  let takingUp = false;

  /** Takes up the team that waits with the message, with what is not
      committed now as its change, and then sends the message. A session
      that could not take it up keeps both, unsent. */
  async function takeUpAndSend(team: string) {
    takingUp = true;
    try {
      const folder = row?.startIn ?? row?.project ?? root;
      const count = folder === null ? null : await uncommittedIn(folder);
      if (link.teamWaiting !== team) return;
      // A start that failed leaves the row leading it already.
      if (row?.team !== team && !(await leadFromHere(sessionKey, team, count))) {
        notice = `Could not take up ${team}. The message is not sent.`;
        return;
      }
      link.teamWaiting = null;
    } finally {
      takingUp = false;
    }
    submit(true);
  }

  function sendWritten(again: boolean): boolean {
    if (takingUp) return true;
    if (hasWords && holdSend(sessionKey)) return false;
    const judged = again && heldJudged;
    heldJudged = false;
    if (!ready || !hasWords || unlisted) return false;
    if (shell !== null) return runLine(shell);
    // `/goal` is Chord's: it never goes to the agent, and what is attached
    // stays for the next message.
    const goalAsked = goal !== null ? /^\/goal(?:\s+([\s\S]*))?$/.exec(link.draft.trim()) : null;
    if (goalAsked !== null && goal !== null) {
      const rest = (goalAsked[1] ?? "").trim();
      if (rest === "clear") {
        if (goal.has) goal.clear();
        else goal.open("");
      } else goal.open(rest);
      link.draft = "";
      void tick().then(grow);
      return false;
    }
    // After a rest, a cold and large conversation goes on from its notes
    // before the message goes: it counts as starting again meanwhile, so
    // the message is held below and goes to whichever run is left, once.
    // A command goes to the run as it is, which goes on at the next message.
    const order = slash && goesAsCommand(link.draft, link.images.length, commands);
    if (!judged && !order && reading === 0 && !link.restarting && link.goingBack === null)
      void goOnIfCold(sessionKey, Date.now(), true);
    if (reading > 0 || link.restarting || link.goingBack !== null) {
      held = true;
      heldMissed = link.backMissed;
      heldJudged = judged || link.restarting;
      return true;
    }
    const lone = link.draft.trim();
    if (answers && link.images.length === 0 && /^[0-9]$/.test(lone) && digit !== lone) {
      digit = lone;
      return false;
    }
    digit = null;
    const asked =
      slash && link.images.length === 0 && link.files.length === 0 ? named(link.draft, commands) : null;
    if (asked !== null && asksToReview(asked.command.name, harness)) {
      const target = customTarget(asked.rest);
      if (target === null) openReview("slash");
      else {
        reviewing = "slash";
        startReview(target);
      }
      return false;
    }
    if (asked !== null && asksToCompact(asked.command.name, harness)) {
      // The words come back if the compaction could not be asked for.
      const typed = link.draft;
      const held = link;
      link.draft = "";
      void tick().then(grow);
      void compact(sessionKey, asked.rest).then((done) => {
        if (!done && held.draft === "") held.draft = typed;
      });
      return false;
    }
    if (link.teamWaiting !== null) {
      void takeUpAndSend(link.teamWaiting);
      return true;
    }
    const sent = outgoing(
      link.draft,
      [...link.mentions, ...typedPaths(null)],
      link.files.map((file) => file.path),
    );
    const id = send(sessionKey, sent.text, link.images, null, sent.mentions, { words: link.mixedDraft ? "" : sent.words });
    if (id === null) return false;
    notice = null;
    link.draft = "";
    link.images = [];
    link.mentions = [];
    link.files = [];
    void tick().then(grow);
    return true;
  }

  /** Runs the command written after the `!`, held while the session
      starts again or goes back. What is attached stays for the next
      message, since a command takes no files. */
  function runLine(line: string): boolean {
    if (line === "") return false;
    if (link.restarting || link.goingBack !== null) {
      held = true;
      heldMissed = link.backMissed;
      heldJudged = false;
      return true;
    }
    if (run(sessionKey, line, offeredLast(link.conversation.entries, line)) === null) return false;
    notice = null;
    link.draft = "";
    link.mentions = [];
    void tick().then(grow);
    return true;
  }

  function stop() {
    interrupt(sessionKey);
  }

  /** Cmd+Enter sends now: what is written, with the messages that wait,
      or those alone. Cmd+Shift+Enter takes the newest of the user's own
      back. Ctrl off macOS. Taken only while no action holds the chord. */
  function nowKey(e: KeyboardEvent): boolean {
    if (e.key !== "Enter" || e.altKey || e.isComposing) return false;
    const mac = isMac();
    if (mac ? !e.metaKey || e.ctrlKey : !e.ctrlKey || e.metaKey) return false;
    const chord = chordFromEvent(e, mac);
    if (chord === null || actionOf(chord) !== null) return false;
    e.preventDefault();
    if (e.shiftKey) onTakeBack?.();
    else if (shell !== null) submit();
    else if (hasWords) {
      // Sent as Enter sends it, to go now as soon as it waits. What sends
      // no message, such as a command, leaves nothing to go now.
      const now = onSendNow?.(true) ?? false;
      submit(false, (went) => {
        if (!went && now) link.nowOnQueue = false;
      });
    } else onSendNow?.(false);
    return true;
  }

  function onkeydown(e: KeyboardEvent) {
    if (backKey(e)) return;
    const pressed = e.key === "Escape" && !e.isComposing && !e.repeat;
    keydown(e);
    if (pressed) escaped(e.defaultPrevented);
    else if (e.key !== "Shift") {
      unpair();
      unsayNoBack();
    }
  }

  function keydown(e: KeyboardEvent) {
    selectedByPointer = false;
    if (menuKey(e)) return;
    if (takeOut(e)) return;
    if (takeSecret(e)) return;
    if (nowKey(e)) return;
    if (e.key === "Enter" && !e.shiftKey && !e.altKey && !e.metaKey && !e.ctrlKey && !e.isComposing) {
      e.preventDefault();
      submit();
    } else if (e.key === "Escape" && !e.isComposing) {
      if (menu !== null) {
        e.preventDefault();
        e.stopPropagation();
        menu = null;
      } else if (running && offLine === null) {
        e.preventDefault();
        e.stopPropagation();
        stop();
      }
    } else if (e.key === "ArrowUp" && !e.isComposing) {
      const plain = !e.shiftKey && !e.altKey && !e.metaKey && !e.ctrlKey;
      const atStart = field !== null && field.selectionStart === 0 && field.selectionEnd === 0;
      if (link.draft === "" && onDock?.()) e.preventDefault();
      else if (plain && !e.repeat && atStart && onUp?.()) e.preventDefault();
    }
  }

  /** The field grows with what is written, up to a share of the pane. */
  function grow() {
    // Out of view the field has no size to grow to; it grows when back.
    if (field === null || field.getClientRects().length === 0) return;
    // The composer keeps its height while the field is measured, so the
    // thread above it is never taller for that moment: a browser pulls a
    // thread at its foot up to fit, and nothing after puts it back.
    if (box !== null) box.style.minHeight = `${box.offsetHeight}px`;
    field.style.height = "auto";
    field.style.height = `${field.scrollHeight}px`;
    if (box !== null) box.style.minHeight = "";
    gutter = field.offsetWidth - field.clientWidth;
    scrolled();
  }

  /** What an empty field says, which can take more than one line in a
      narrow pane or at a large size. */
  let placeholder = $derived(
    offLine !== null
      ? offLine
      : forking
        ? "Forking…"
        : answers
          ? "↑ to answer, or write a message"
          : leads
            ? "Reply to the lead"
            : `Message ${agent}`,
  );

  $effect(() => {
    void link.draft;
    void textSize.percent;
    void placeholder;
    untrack(grow);
  });

  // A pane made narrower can wrap the message again, and give the field a
  // scroll bar, with no key typed.
  $effect(() => {
    if (field === null) return;
    const watch = new ResizeObserver(() => grow());
    watch.observe(field.parentElement ?? field);
    return () => watch.disconnect();
  });

  async function attach(files: File[]) {
    for (const file of files) {
      if (!IMAGES.includes(file.type)) continue;
      reading += 1;
      try {
        const data = await new Promise<string>((resolve, reject) => {
          const reader = new FileReader();
          reader.onload = () => resolve(String(reader.result).replace(/^data:[^,]*,/, ""));
          reader.onerror = () => reject(reader.error);
          reader.readAsDataURL(file);
        });
        link.images = [...link.images, { mediaType: file.type, data }];
      } catch {
        // An image that cannot be read is left out.
      } finally {
        reading -= 1;
      }
    }
  }

  function onpaste(e: ClipboardEvent) {
    const files = [...(e.clipboardData?.files ?? [])];
    const images = files.filter((file) => IMAGES.includes(file.type));
    const paths: string[] = [];
    // A clipboard File has no directory. Some file managers also supply
    // local file URLs for the copied files.
    if (files.length > images.length) {
      for (const line of (e.clipboardData?.getData("text/uri-list") ?? "").split(/\r?\n/)) {
        if (!line.startsWith("file:///")) continue;
        try {
          const url = new URL(line);
          const path = decodeURIComponent(url.pathname);
          if (url.host || !files.some(file => !IMAGES.includes(file.type) && file.name === lastSegment(path))) continue;
          paths.push(isWindows() ? path.replace(/^\/([a-z]:)/i, "$1").replaceAll("/", "\\") : path);
        } catch {
          // Ignore malformed clipboard URLs.
        }
      }
    }
    if (images.length || paths.length) {
      e.preventDefault();
      if (images.length) void attach(images);
      if (paths.length) void take(paths);
      return;
    }
    // While the session holds secrets, text goes in only once checked, so
    // a value it holds never stands in the field.
    if (!holdsSecrets || field === null) return;
    const text = e.clipboardData?.getData("text/plain") ?? "";
    if (text === "") return;
    e.preventDefault();
    void pasteChecked(text, field.selectionStart, field.selectionEnd, link.draft);
  }

  /** Files from this machine that an agent on another cannot read: said
      under the field until the message changes. */
  /** Files dropped on the conversation or picked with the paper clip: an
      image goes with the message as a picture, anything else as a card,
      for the agent to read by its path. A file outside the project goes
      by its full path, and the card says which folder it is from. An
      agent on another machine is given only pictures: the files are on
      this one. */
  async function take(paths: string[]) {
    const away: string[] = [];
    const refused: string[] = [];
    for (const path of paths) {
      if (IMAGE_FILE.test(path)) {
        reading += 1;
        try {
          const found = await core().readMedia(path);
          if (IMAGES.includes(found.mime)) {
            link.images = [...link.images, { mediaType: found.mime, data: found.data }];
            continue;
          }
        } catch {
          // Read as a file instead.
        } finally {
          reading -= 1;
        }
      }
      if (isRemote(dir || (root ?? ""))) {
        away.push(lastSegment(path));
        continue;
      }
      const why = card(path);
      if (why !== null) refused.push(`Not attached: ${shown(path)}, since ${why}.`);
    }
    const said = [
      away.length === 0
        ? null
        : `Not attached: ${away.join(", ")}. ${agent} runs on another machine and cannot read files from this one; only pictures go with the message.`,
      ...refused,
    ].filter((line) => line !== null);
    notice = said.length === 0 ? null : said.join(" ");
  }

  /** A card for a file that is not an image, its size filled in once
      read. */
  function card(local: string): string | null {
    const why = unsafe(local);
    if (why !== null) return why;
    const base = dir || root || "";
    const told = base === "" ? local : forAgent(local, base, base);
    if (link.files.some((file) => file.path === told)) return null;
    const inside = told !== local || (root !== null && forAgent(local, root, root) !== local);
    const parent = local.replace(/[\\/]+$/, "").replace(/[\\/][^\\/]*$/, "");
    const attached: Attached = {
      path: told,
      name: lastSegment(local),
      size: null,
      dir: false,
      from: inside ? null : lastSegment(parent) || parent,
    };
    link.files = [...link.files, attached];
    void sized(local, told);
    return null;
  }

  /** Fills in a card's size, or says it is a folder. */
  async function sized(local: string, told: string) {
    try {
      const info = await core().fileInfo(local);
      link.files = link.files.map((file) =>
        file.path === told ? { ...file, size: info.dir ? null : info.size, dir: info.dir } : file,
      );
    } catch {
      // The card goes without its size.
    }
  }

  async function pickFiles() {
    const paths = await core().pickFiles();
    if (paths.length > 0) await take(paths);
    field?.focus();
  }

  function insert(text: string) {
    const at = field?.selectionStart ?? link.draft.length;
    const end = field?.selectionEnd ?? at;
    const before = link.draft.slice(0, at);
    const space = before === "" || /\s$/.test(before) ? "" : " ";
    link.mixedDraft = true;
    link.draft = `${before}${space}${text} ${link.draft.slice(end)}`;
  }

  function remove(image: IntegratedImage) {
    link.images = link.images.filter((known) => known !== image);
  }

  function unattach(file: Attached) {
    link.files = link.files.filter((known) => known !== file);
    field?.focus();
  }

  let dropId = $derived(floating ? quickDropId(sessionKey) : sessionKey);

  $effect(() => {
    if (box === null || (floating && (offLine !== null || forking || shell !== null))) return;
    const key = dropId;
    register(key, box, {
      paste: (text) => insert(text),
      focus: () => field?.focus(),
      take: (paths) => void take(paths),
    });
    return () => unregister(key);
  });

  // Focusing the agent pane, or this session coming on screen in it, puts
  // the keyboard here, unless another control of this same session has it,
  // a control of the pane's own does, such as the workflow tag in its
  // header, or a dialog holds it. A control of a session now hidden does
  // not count.
  $effect(() => {
    layout.focusRequest;
    const focused = layout.focus === "agent";
    if (floating || !focused || !active || field === null) return;
    untrack(() => {
      if (overlayHoldsKeyboard()) return;
      const owner = document.activeElement;
      if (owner !== null && owner !== document.body && owner !== field) {
        const own = field!.closest("[data-session]");
        const pane = field!.closest("section[data-pane]");
        if (own?.contains(owner)) return;
        if (pane?.contains(owner) && owner.closest("[data-session]") === null) return;
      }
      field!.focus();
    });
  });

  // A session going off screen lets the keyboard go, so nothing typed
  // lands in it unseen.
  $effect(() => {
    if (active || field === null) return;
    untrack(() => {
      const own = field!.closest("[data-session]");
      const owner = document.activeElement as HTMLElement | null;
      if (owner !== null && own?.contains(owner)) owner.blur();
    });
  });

  // ---- the model, the effort and the mode ----

  let models = $derived(conversation.ready?.models ?? []);
  /** The model as the agent names it, or as the workbench does where the
      agent offers no model by that name. */
  let name = $derived(modelInUse(conversation, harness));
  /** The model as the chip says it: which one a default is, once known. */
  let modelLabel = $derived(name === null ? "Default model" : name);
  /** A model chosen during a turn, which the next turn runs on. */
  let after = $derived(conversation.modelAfterTurn);
  let afterWords = $derived(after === null ? null : `${modelName(conversation, after) ?? after} from the next turn`);
  /** The Codex profile the session runs under, and the model its file
      sets, which the menu says the session started on. */
  let profile = $derived(byKey(sessionKey)?.profile ?? null);
  let profileModel = $derived.by(() => {
    const session = byKey(sessionKey);
    return session === null || profile === null ? null : (profileOf(session.project, session.account, profile, session.agent)?.model ?? null);
  });
  /** The entry that stands for the model the profile's file sets. */
  const PROFILE_DEFAULT = "profile-default";
  /** Under a profile whose file sets a model, the menu leads with that
      model as the session's default, above a rule and the provider's list. */
  let modelMenu = $derived.by(() => {
    const listed = modelChoices(conversation);
    if (profile === null || profileModel === null) return listed;
    const current = conversation.settings.model;
    const standing = current === null || (offeredModel(conversation, current)?.value ?? current) === profileModel;
    const agent = byKey(sessionKey)?.agent ?? "";
    return [
      {
        value: PROFILE_DEFAULT,
        name: `${harnessLabel(agent)} default`,
        about: `${modelName(conversation, profileModel) ?? profileModel}, as ${profileFile(agent, profile)} sets it`,
        on: standing,
      },
      ...listed.map((choice, at) => ({ ...choice, on: standing ? false : choice.on, rule: at === 0 })),
    ];
  });

  /** The effort as the status bar has it too: none for a model that takes
      none. */
  let effort = $derived(effortInUse(conversation));

  let modes = $derived(conversation.ready?.modes ?? []);
  let mode = $derived(conversation.settings.mode);
  let modeLabel = $derived(mode === null ? "Mode" : modeName(conversation, mode));
  /** Whether the session only reads, as the user, its agent or its team's
      run set it. It stands beside the mode: neither changes the other. */
  let readsOnly = $derived(conversation.readsOnly);
  /** The mode named beside Reads only, where it is not the one that asks. */
  let besideWord = $derived(readsOnly && mode !== null ? readsOnlyWord(conversation, harness, mode) : null);

  function pick(setting: "model" | "effort" | "mode", value: string) {
    menu = null;
    choose(sessionKey, conversation, setting, value);
    field?.focus();
  }

  // ---- going on by itself after a usage limit ----

  let row = $derived(byKey(sessionKey));
  const editingDraft = $derived(row && !onWay && hostOf(row.project) && movedAwayOf(row.token));
  /** Offered only where the session's account has a session window. */
  let resumable = $derived(row !== null && resumeOffered(row));
  let resumeOn = $derived(row !== null && resumeIsOn(row));
  /** The session that started this one, whose choice it goes by. */
  let resumeFollows = $derived(row === null ? null : followed(row));
  /** While it waits to go on, the chip says when. */
  let resumes = $derived(resumesWords(row));
  let resumeLabel = $derived(
    resumes !== null ? `Resumes ${resumes.slice("resumes ".length)}` : resumeOn ? "Resume" : "Resume off",
  );
  const RESUME_CHOICES = [
    {
      value: "off",
      name: "Off",
      about: "A turn the usage limit stops waits for you.",
    },
    {
      value: "on",
      name: "On",
      about: "A turn the 5-hour usage limit stops goes on by itself when the limit resets, as a new conversation from its notes.",
    },
  ];

  // ---- the agent's own settings, such as Codex's speed ----

  /** The agent's own settings, each a chip of its own once away from its
      default. */
  let own = $derived(conversation.agentSettings);
  const ownOf = (key: string): AgentSetting | undefined => own.find((setting) => setting.key === key);
  /** The icon that says which setting a chip is. */
  const OWN_ICONS: Record<string, string> = { speed: "bolt", summary: "thought", search: "globe" };

  /** Why, or from when, what a setting is set to does not apply now. */
  const ownNote = (setting: AgentSetting): string | null =>
    [setting.held, setting.later].filter((line) => line !== undefined).join(". ") || null;

  function pickOwn(setting: AgentSetting, value: string) {
    menu = null;
    chooseOwn(sessionKey, setting, value);
    field?.focus();
  }

  function pickResume(value: string) {
    menu = null;
    chooseResume(sessionKey, value === "on");
    field?.focus();
  }

  // The choice goes with the chip where the account has no such window.
  $effect(() => {
    if ((!resumable || resumeFollows !== null) && untrack(() => menu) === "resume") menu = null;
  });

  // ---- the workflow ----

  /** The model a workflow holds the session to, as the chip says it. */
  let heldName = $derived(workflow === null ? null : heldModel(conversation, workflow));

  function pickWorkflow(value: string) {
    menu = null;
    follow(sessionKey, value === "" ? null : value);
    field?.focus();
  }

  // The choice goes with the chip once something is said.
  $effect(() => {
    if (!choosable && untrack(() => menu) === "workflow") menu = null;
  });

  // ---- the agent ----

  /** The agent the session works as, or null for none. */
  let working = $derived(row === null ? null : agentOfRow(sessionKey, row.id));
  let projectPath = $derived(row?.project ?? null);
  let workingAgent = $derived(working === null ? undefined : agentByKey(working.key, projectPath));
  /** The agent whose effort the session runs at, while it still does. */
  let effortSetBy = $derived(
    switches.agents &&
      workingAgent !== undefined &&
      effort !== null &&
      agentEffort(conversation, workingAgent, harness) === effort
      ? workingAgent.title
      : null,
  );
  /** The team the session leads, by name, or null for none. */
  let leading = $derived(row?.team ?? null);
  /** The team the chip names: the one the session leads, or the one that
      waits for the message. */
  let chipTeam = $derived(leading ?? link.teamWaiting);
  /** New agent's value, which no agent's key is. */
  const NEW_AGENT = "new";
  /** What a team's value starts with, which no agent's key does. */
  const TEAM = "team:";
  /** The run of the team the session leads, while it is read to be on. */
  let leadRun = $derived(leads && leading !== null ? (runs.of[sessionKey] ?? null) : null);
  /** The run of the team the session leads holds it to reading only. */
  let leadHeld = $derived(readsOnly && leads && runs.of[sessionKey]?.leadReadsOnly === true);
  /** Who set reading only, where the user did not turn it on by hand. */
  let readsOnlyBy = $derived.by(() => {
    if (!readsOnly || row === null) return null;
    if (leadHeld) return { icon: "team", text: `Set by the team ${runs.of[sessionKey]?.run.team.name ?? leading}, while its run holds` };
    if (readsOnlyByHand(sessionKey, row.id) !== null) return null;
    if (leading !== null) return { icon: "team", text: `Set by the team ${leading}` };
    return switches.agents && working?.readsOnly ? { icon: "agent", text: `Set by ${working.title}` } : null;
  });
  /** The switch was turned in the open menu, which keeps the keyboard on
      it where its chip comes into the row and the menu moves to it. */
  let turned = $state(false);
  $effect(() => {
    if (menu !== "mode") turned = false;
  });
  /** The switch at the foot of the mode menu. */
  let readsOnlyFoot = $derived.by(() => {
    if (mode === null) return null;
    const face = readsOnlySwitch(conversation, harness, mode, readsOnly);
    return {
      name: "Reads only",
      about: face.about,
      on: readsOnly,
      off: leadHeld || face.off,
      warns: face.warns,
      by: readsOnlyBy,
      first: turned,
      onturn: (on: boolean) => {
        turned = true;
        void turnReadsOnly(sessionKey, on);
      },
    };
  });
  let descriptor = $derived(row && harnessAt(row.project, harness));
  let catalogue = $derived(descriptor?.conversationPolicies);
  let policy = $derived(conversation.settings.policy);
  let activePolicy = $derived(catalogue?.find(m => m.id === policy?.effective));
  let limit = $derived(policy?.readsOnly ? (readsOnlyBy?.text ?? "Read-only role") :
    policy?.parentStanding != null ? "Limited by the parent session" : null);
  let policyHelp = $derived(`Chord can review only what ${descriptor?.product} asks about. Subagents can act without asking Chord, even in Plan. In OpenCode, set permission.task to "deny" to block them. Auto can run builds, tests and commits only in projects opened in Chord.`);
  function selectMode(value: string) {
    const picked = catalogue?.find(m => m.id === value);
    if (!picked) return pick("mode", value);
    menu = null;
    void configure(sessionKey, { policy: picked.id });
    field?.focus();
  }
  /** The mode menu's choices: where the harness reads only by a mode of
      its own, that one says it is what runs now. */
  let modeMenu = $derived.by(() => {
    if (catalogue) return catalogue.map(m => ({
      value: m.id, name: m.label, about: m.description, on: m.id === policy?.effective,
      off: policy?.readsOnly || m.standing > (policy?.parentStanding ?? Infinity),
    }));
    const runsNow = readsOnly ? readsOnlyMode(harness) : null;
    return modeChoices(conversation, harness).map((choice) =>
      choice.value === runsNow && choice.value !== mode ? { ...choice, end: "runs now" } : choice,
    );
  });
  /** How many files are not committed where the session works, read as
      the list opens partway through a session. */
  let uncommitted = $state<number | null>(null);
  /** Whether a team can be taken up, left or switched to now: before the
      first message always, after it only at rest. */
  let teamsNow = $derived(fresh || (menu === "agent" && ready && teamTakesNow(sessionKey)));
  /** The agent waits on an answer, which a team change would leave
      unanswered with the run it lets go. */
  let waits = $derived(!fresh && row !== null && waitingRequest(row) !== null);
  let agentChoices = $derived.by(() => {
    if (menu !== "agent") return [];
    const listed = allAgents(projectPath).map((role) => ({
      value: role.key,
      name: role.title,
      about: role.runsAs !== undefined && role.harness === harness ? "Runs as itself" : role.firstLine || null,
      lock: role.readsOnly,
      on: leading === null && link.teamWaiting === null && role.key === working?.key,
    }));
    const later = waits ? "Answer the agent first" : "Once this turn ends";
    const led = teamsFor(projectPath).map((team) => ({
      value: TEAM + team.name,
      name: team.name,
      about: teamsNow || team.name === leading ? teamSummary(team) : later,
      icon: "team",
      on: team.name === (leading ?? link.teamWaiting),
      off: !teamsNow && team.name !== leading,
      section: "Teams",
    }));
    const none = { value: "", name: "No agent", about: null, on: working === null && leading === null && link.teamWaiting === null };
    if (fresh || link.teamWaiting !== null) return [none, ...listed, ...led];
    if (leading === null) return [...listed, ...led];
    // A team that leads is left for no agent as well as for an agent.
    const leaving = (choice: { value: string; name: string; about: string | null }) =>
      teamsNow ? choice : { ...choice, about: later, off: true };
    return [leaving(none), ...listed.map(leaving), ...led];
  });

  // The agents installed for the project, and the teams it has in use, are
  // read once its list opens, and partway through a session, how much is
  // not committed where it works.
  $effect(() => {
    if (menu !== "agent" || projectPath === null) return;
    if (untrack(() => agents.installed[projectPath!]) === undefined) void loadInstalled(projectPath);
    if (untrack(() => teams.byProject[projectPath!]) === undefined) void loadProjectTeams(projectPath);
    if (!fresh) {
      const folder = untrack(() => row?.startIn ?? projectPath!);
      void uncommittedIn(folder).then((count) => (uncommitted = count));
    }
  });

  /** What a team's preview says picking it does, partway through a
      session, or while a turn runs, when it can be picked. */
  function notesFor(value: string): string[] {
    const team = teamByName(value.slice(TEAM.length), teamsFor(projectPath));
    if (fresh || team === undefined || team.name === leading) return [];
    if (!teamsNow) return [waits ? "Can be picked once you answer the agent." : "Can be picked once this turn ends."];
    return pickNotes(team, uncommitted, leadRun);
  }

  function pickRole(value: string) {
    menu = null;
    if (value === NEW_AGENT) {
      openNewAgent();
      return;
    }
    const team = value.startsWith(TEAM) ? value.slice(TEAM.length) : null;
    const agent = team !== null || value === "" ? null : (allAgents(projectPath).find((role) => role.key === value) ?? null);
    const waited = link.teamWaiting;
    if (team === null || team !== waited) link.teamWaiting = null;
    if (waited !== null && (value === "" || team === waited)) {
      field?.focus();
      return;
    }
    if (fresh) {
      if (team !== null) {
        if (working !== null) workAs(sessionKey, null);
        lead(sessionKey, team);
      } else {
        if (leading !== null) lead(sessionKey, null);
        workAs(sessionKey, agent);
      }
      field?.focus();
      return;
    }
    if (team === leading && team !== null) {
      field?.focus();
      return;
    }
    const key = sessionKey;
    const from = leading;
    // One picked on leaving a team is set on the run that starts then. A
    // change of team waits for the session to be at rest, and nothing of
    // the pick is made where it is not.
    const go = () => {
      if (team === null && from === null) {
        workAs(key, agent);
        return;
      }
      if (!teamTakesNow(key)) return;
      void leadFromHere(key, team, uncommitted);
      if (team === null) workAs(key, agent);
    };
    // A run on and not handed over is ended only once the user says so.
    if (leading !== null && leadRun !== null && leadRun.handedOver == null) {
      const begins =
        team !== null
          ? `${team} begins here.`
          : agent !== null
            ? `This session works as ${agent.title} from your next message.`
            : "This session works as no agent from your next message.";
      switchAsks.of[key] = { begins: endAskWords(leadRun, begins), button: team !== null ? "End and switch" : "End run", go };
      return;
    }
    go();
    field?.focus();
  }

  // ---- what shows, and what waits behind the plus ----

  /** One rule for every chip: it shows while its value is away from its
      default. The mode's default is the one that asks before anything
      changes, and reading only is away from it; an agent's, a workflow's
      and going on's are none, none and off. The harness names no default
      effort, so a model's effort always shows. One of the agent's own
      settings that waits for the next start shows at its default too, since
      the session does not run on it yet. An agent and a workflow are
      not both chosen: either one leaves the other off the plus. */
  let away = $derived<Record<string, boolean>>({
    agent: (working !== null || chipTeam !== null) && workflow === null,
    mode: mode !== null && (readsOnly || !asksFirst(harness, mode)),
    effort: effort !== null,
    workflow: choosable && workflow !== null,
    resume: resumable && (resumeOn || resumes !== null),
    ...Object.fromEntries(own.map((setting) => [setting.key, setting.value !== setting.default || setting.later !== undefined])),
  });

  /** Chips kept while the pointer or the keyboard is in the row or a menu
      of it is open, so nothing moves under the pointer; they go once the
      row is left. While agents and teams are on, a workflow left has
      nothing to pick, so its chip goes at once. */
  let kept = $state<Record<string, boolean>>({ agent: false, mode: false, effort: false, workflow: false, resume: false });
  let pointerIn = $state(false);
  let focusIn = $state(false);
  let inRow = $derived(pointerIn || focusIn);
  $effect(() => {
    const busy = inRow || menu !== null;
    for (const which of ["agent", "mode", "effort", "workflow", "resume", ...own.map((setting) => setting.key)]) {
      const keep = busy && (away[which] || untrack(() => kept[which] ?? false));
      if (untrack(() => kept[which]) !== keep) kept[which] = keep;
    }
  });
  /** Where the keyboard has gone once a focus change has settled, as when
      a menu is removed with the focus in it and the owner puts it back. */
  const settleFocus = (row: HTMLElement) =>
    setTimeout(() => (focusIn = row.contains(document.activeElement)), 0);

  /** A chip of the row: a setting of the session, what it stands at, and
      how it is drawn. A harness's own switch is one more of these. */
  interface Chip {
    key: "model" | Setting;
    /** The setting, as the plus's menu names it. */
    name: string;
    /** What it stands at, as the plus's menu says it. */
    value: string;
    /** The chip's own words, and the icon ahead of them. */
    text: string;
    /** For a chip that never leaves the row, its words where there is less
        room. */
    brief?: string;
    icon?: string;
    tone?: "accent" | "warn";
    label?: string;
    title: string;
    /** It shows, for its value or while the row is in use. */
    shows: boolean;
    /** Its value is away from its default. */
    set: boolean;
    /** The plus offers it while it does not show. */
    offered: boolean;
    /** It cannot be changed yet. */
    disabled?: boolean;
    /** It says why it cannot be changed here, and opens nothing. */
    held?: string;
    /** Why what it is set to does not apply now: it is drawn greyed. */
    idle?: string;
    /** Something is under way that it tells of. */
    lit?: boolean;
    data?: Record<string, string | undefined>;
  }

  let modelChip = $derived<Chip>(
    workflow !== null && heldName !== null
      ? {
          // The workflow sets the orchestrator's model, so it is not a
          // choice here: it is reached like the others and says why.
          key: "model",
          name: "Model",
          value: heldName,
          text: heldName,
          label: `Model ${heldName}, set by ${workflow.name}`,
          title: `Set by ${workflow.name}`,
          shows: true,
          set: true,
          offered: false,
          held: `Set by ${workflow.name}`,
        }
      : {
          key: "model",
          name: "Model",
          value: modelLabel,
          text: modelLabel,
          title: `${modelLabel}. ${defaultModel ? `${harnessLabel(harness)}'s default model, which the session runs on` : "The model the session runs on"}${afterWords === null ? "" : `. ${afterWords}`}`,
          shows: true,
          set: true,
          offered: false,
          disabled: models.length === 0 || !ready,
        },
  );

  /** Every chip the session has but the model's, in the order they stand
      in the row, whether or not they show. */
  let chips = $derived.by((): Chip[] => {
    const list: Chip[] = [];
    if (switches.agents && (workflow === null || kept.agent))
      list.push({
        key: "agent",
        name: "Agent or team",
        value: chipTeam ?? working?.title ?? "None",
        text: chipTeam ?? working?.title ?? "No agent",
        icon: chipTeam === null ? "agent" : "team",
        label: chipTeam === null ? `Agent or team: ${working?.title ?? "none"}` : `Team: ${chipTeam}`,
        title:
          chipTeam === null
            ? (workingAgent?.firstLine ?? "Who the session works as")
            : leading === null
              ? "The team this session takes up as the message is sent"
              : "The team this session leads",
        shows: away.agent || kept.agent,
        set: away.agent,
        offered: workflow === null,
        disabled: !ready,
        data: { "data-team": chipTeam ?? undefined },
      });
    if (effort !== null)
      list.push({
        key: "effort",
        name: "Effort",
        value: effortName(effort),
        text: effortName(effort),
        label: `Effort: ${effortName(effort)}`,
        title: `${effortSetBy === null ? "" : `Set by ${effortSetBy}. `}How hard the model thinks before it answers`,
        shows: true,
        set: true,
        offered: false,
        disabled: conversation.efforts.length === 0 || !ready,
      });
    if (catalogue) {
      const label = activePolicy?.label ?? "Mode";
      const host = hostOf(row?.project ?? "");
      const fallback = activePolicy?.id === "auto" && reviewerOutages.has(host)
        ? "Ask me · " + (host ? machineName(host) : isMac() ? "This Mac" : "This machine")
        : null;
      const text = [label, limit ?? fallback].filter(Boolean).join(" · ");
      list.push({ key: "mode", name: "Mode", value: label, text, label: `Mode: ${text}`,
        title: policyHelp, shows: true, set: true, data: { "data-policy": "" }, offered: true, disabled: !ready || !activePolicy,
        icon: limit ? "lock" : undefined, tone: "accent",
      });
    } else if (descriptor?.added && mode === null) {
      const text = "Native mode";
      list.push({ key: "mode", name: "Mode", value: text, text, label: text, title: text,
        shows: true, set: false, offered: false, disabled: true });
    } else if (mode !== null) {
      const word = modeWord(conversation, mode);
      const icon = readsOnly ? "lock" : modeIcon(harness, mode);
      const both = besideWord === null ? "Reads only" : `Reads only · ${besideWord}`;
      list.push({
        key: "mode",
        name: "Mode",
        value: readsOnly ? both : modeLabel,
        text: readsOnly ? both : descriptor?.added ? `${word} · Native mode` : word,
        brief: readsOnly ? (besideWord ?? both) : undefined,
        icon,
        tone: icon === "warn" ? "warn" : "accent",
        label: `Mode: ${readsOnly ? `Reads only, ${modeLabel}` : word === modeLabel ? word : `${word}, ${modeLabel}`}`,
        title: readsOnly
          ? `${readsOnlyBy === null ? "" : `${readsOnlyBy.text}. `}Reads only, in ${modeLabel}. ${readsOnlySwitch(conversation, harness, mode, true).about}`
          : `${modeLabel}. ${modeAbout(harness, mode) ?? "What the session may do without asking"}`,
        shows: !!descriptor?.added || away.mode || kept.mode,
        set: away.mode,
        offered: modes.length > 0,
        disabled: modes.length === 0 || !ready,
        data: { "data-reads-only": readsOnly ? "" : undefined },
      });
    }
    for (const setting of own) {
      const word = ownValueName(setting);
      const about = setting.choices.find((choice) => choice.value === setting.value)?.description ?? null;
      list.push({
        key: setting.key,
        name: setting.name,
        value: word,
        text: word,
        icon: OWN_ICONS[setting.key],
        label: `${setting.name}: ${word}`,
        title: [
          `${setting.name}: ${word}`,
          ...(about === null ? [] : [about.replace(/\.$/, "")]),
          ...(ownNote(setting) === null ? [] : [ownNote(setting)]),
        ].join(". "),
        shows: away[setting.key] || (kept[setting.key] ?? false),
        set: away[setting.key],
        offered: true,
        disabled: !ready,
        idle: ownNote(setting) ?? undefined,
        data: { "data-value": setting.value },
      });
    }
    if (resumable || kept.resume)
      list.push({
        key: "resume",
        name: "Auto-resume",
        value: resumes !== null ? resumeLabel : resumeOn ? "On" : "Off",
        text: resumeLabel,
        icon: "again",
        label: `Auto-resume: ${resumes ?? (resumeOn ? "on" : "off")}${resumeFollows === null ? "" : ", set on the session that started this one"}`,
        title:
          resumeFollows === null
            ? "Whether the session goes on by itself when the 5-hour usage limit resets"
            : "Set on the session that started this one",
        shows: away.resume || kept.resume,
        set: away.resume,
        offered: resumable && resumeFollows === null,
        held: resumeFollows === null ? undefined : "Set on the session that started this one",
        lit: resumes !== null,
        data: { "data-on": resumeOn ? "" : undefined },
      });
    // While agents and teams are on, a workflow left has nothing to pick.
    const followable = choosable && working === null && !switches.agents;
    if (away.workflow || followable)
      list.push({
        key: "workflow",
        name: "Workflow",
        value: workflow?.name ?? "None",
        text: workflow?.name ?? "No workflow",
        icon: "flow",
        label: `Workflow: ${workflow?.name ?? "none"}`,
        title: "The workflow this session follows, chosen before its first message",
        shows: away.workflow || kept.workflow,
        set: away.workflow,
        offered: followable,
      });
    return list;
  });

  // ---- what the context takes ----

  let context = $derived.by(() => {
    const used = conversation.context?.used ?? null;
    const size = conversation.context?.size ?? null;
    if (used === null) return null;
    if (size === null || size === 0)
      return { text: `${tokens(used)} tokens`, title: `${used} tokens of context`, label: `${tokens(used)} tokens of context` };
    const share = `${Math.round((used / size) * 100)}%`;
    const title = `${tokens(used)} of ${tokens(size)} tokens`;
    return { text: share, title, label: `${share} of context, ${title}` };
  });
  /** The folder a command runs in, by its last name. */
  let whereName = $derived(lastSegment(dir || root || "") || project);

  // ---- what there is room for ----

  /** How wide each thing in the row is whole, by its key, measured out of
      sight so that what is behind the plus has a width too. */
  let widths = $state<Record<string, number>>({});
  const sizes = new ResizeObserver((entries) => {
    for (const entry of entries) {
      const width = entry.borderBoxSize[0]?.inlineSize ?? 0;
      const key = (entry.target as HTMLElement).dataset.width;
      // A conversation out of sight measures nothing, and keeps what it had.
      if (key !== undefined && width > 0 && widths[key] !== width) widths[key] = width;
    }
  });
  $effect(() => () => sizes.disconnect());
  function measured(node: HTMLElement) {
    if (!node.dataset.width) return;
    sizes.observe(node);
    return { destroy: () => sizes.unobserve(node) };
  }
  const wide = (key: string) => widths[key] ?? 0;
  /** The space between two things in the row. */
  const GAP = 6;

  /** What stands at the row's end ahead of Send: the folder a command runs
      in, or what the context takes. */
  let aside = $derived(shell !== null ? "where" : context !== null ? "context" : null);
  let actions = $derived((goal !== null && !goal.has) || capsOf(harness).reviews);
  /** Which of Stop and Send the row ends with: both, once something is
      written while a turn runs. */
  let stops = $derived(running && offLine === null);
  let sends = $derived(!stops || hasWords);
  let chat = $derived(fresh && row !== null && isChat(row) ? row : null);
  let fitted = $derived(
    fitRow({
      room: wide("row"),
      account: chat ? wide("account") : null,
      gap: GAP,
      always: [wide("attach"), ...(stops ? [wide("round")] : []), ...(sends ? [wide("round")] : [])],
      chips: chips
        .filter((chip) => chip.shows)
        .map((chip) => ({
          key: chip.key,
          width: wide(chip.key),
          set: chip.set,
          ...(chip.brief === undefined ? {} : { stays: { brief: wide("brief") } }),
        })),
      model: { width: wide("model"), least: wide("least") },
      plus: { bare: wide("plus"), counting: wide("counting"), digit: wide("digit") },
      offers: actions || (palette && shell === null) || chips.some((chip) => !chip.shows && chip.offered),
      context: aside === null ? null : wide(aside),
      after: afterWords === null ? null : wide("after"),
    }),
  );
  /** What the context takes, where the row has no room for it: the plus
      says it. */
  let contextBehind = $derived(context !== null && shell === null && !fitted.context ? context.label : null);
  let inTheRow = $derived(chips.filter((chip) => chip.shows && !fitted.behind.includes(chip.key)));
  /** The settings set that are behind the plus for want of room. */
  let tucked = $derived(chips.filter((chip) => chip.shows && chip.set && fitted.behind.includes(chip.key)));
  /** The setting whose menu opens from the plus, its chip not being in the
      row. */
  let fromPlus = $derived(
    menu === null || menu === "model" || menu === "more" || inTheRow.some((chip) => chip.key === menu) ? null : menu,
  );

  /** What the plus holds: the settings with no room in the row, each with
      what it stands at, those that can be added to it, by name alone, and
      the actions. */
  let more = $derived.by((): Choice[] => {
    const entry = (chip: Chip, section: string) => ({ value: chip.key, name: chip.name, about: null, section });
    const list: Choice[] = [
      ...tucked.map((chip) => ({
        ...entry(chip, "Set, no room in the row"),
        end: chip.value,
        about: chip.held ?? chip.idle ?? null,
        ...(chip.held !== undefined || chip.disabled ? { off: true } : {}),
      })),
      ...chips
        .filter((chip) => chip.offered && !tucked.includes(chip) && !inTheRow.includes(chip))
        .map((chip) => entry(chip, "Add")),
    ];
    const acts: Choice[] = [];
    if (goal !== null && !goal.has) acts.push({ value: "goal", name: "Goal…", about: "Keeps working until it is met" });
    if (capsOf(harness).reviews) acts.push({ value: "review", name: "Review…", about: null });
    return [...list, ...acts.map((act, at) => ({ ...act, rule: at === 0 }))];
  });
  let moreTitle = $derived(
    [
      tucked.length === 0 ? "More settings" : `No room in the row: ${tucked.map((chip) => `${chip.name} ${chip.value}`).join(", ")}`,
      ...(contextBehind === null ? [] : [contextBehind]),
    ].join(". "),
  );

  function pickMore(value: string) {
    if (value === "goal") {
      menu = null;
      goal?.open("");
      return;
    }
    if (value === "review") {
      openReview("plus");
      return;
    }
    const which = value as Setting;
    kept[which] = true;
    menu = which;
    byPointer = false;
  }

  function closeMenu(how: "escape" | "tab" | "away") {
    const which = menu;
    menu = null;
    if (how === "escape") {
      focusIn = true;
      // A setting whose menu opened from the plus goes back to the plus.
      void tick().then(() =>
        (
          box?.querySelector<HTMLButtonElement>(`[data-testid='${which}-chip']`) ??
          box?.querySelector<HTMLButtonElement>("[data-testid='more-chip']")
        )?.focus(),
      );
    }
  }

  function openMenu(which: "model" | "more" | Setting, e: MouseEvent) {
    byPointer = e.detail > 0;
    menu = menu === which ? null : which;
  }

  // A press anywhere outside the open menu and its chip puts it away.
  $effect(() => {
    if (menu === null) return;
    const away = (e: PointerEvent) => {
      const target = e.target as Element | null;
      if (target?.closest(".picker") === null || target === null) menu = null;
    };
    window.addEventListener("pointerdown", away, true);
    return () => window.removeEventListener("pointerdown", away, true);
  });
</script>

{#snippet face(chip: Chip, brief = false)}
  {#if chip.icon !== undefined}<span class="ic {chip.tone ?? ''}"><Icon name={chip.icon} size={13} /></span>{/if}<span
    class="text"><Plain text={brief && chip.brief !== undefined ? chip.brief : chip.text} /></span
  >{#if chip.held === undefined && (chip.key !== "agent" || leading === null || fresh)}<Icon name="down" size={12} />{/if}
{/snippet}

{#snippet accountFace(label: string)}
  <Icon name="agent" size={13} /><span class="text">{label}</span><Icon name="down" size={12} />
{/snippet}

{#snippet plusFace(count: number, measure = false)}
  <Icon name="plus" size={13} />
  {#if count > 0}<span class="num" data-width={measure ? "digit" : undefined} {@attach fromAction(measured)}>{count}</span>{/if}
{/snippet}

{#snippet whereFace()}<Icon name="folder" size={12} />{whereName}{/snippet}

{#snippet picker(chip: Chip)}
  <div class={["picker", {
    short: (chip.key === "model" && fitted.short) || (chip.brief !== undefined && fitted.cut),
  }]}
    style:min-width={chip.key === "model" && fitted.cut ? `${wide("least")}px` : undefined}>
    {#if chip.held !== undefined}
      <button
        class={["chip", { lit: chip.lit }]}
        tabindex="0"
        aria-disabled="true"
        aria-label={chip.label}
        title={chip.title}
        data-testid="{chip.key}-chip"
        data-held=""
        {...chip.data}>{@render face(chip, fitted.brief)}</button
      >
    {:else}
      <button
        class={["chip", { lit: chip.lit, dim: chip.idle !== undefined }]}
        tabindex="0"
        onclick={(e) => openMenu(chip.key, e)}
        disabled={chip.disabled}
        aria-haspopup="menu"
        aria-expanded={menu === chip.key}
        aria-label={chip.label}
        title={chip.title}
        data-testid="{chip.key}-chip"
        {...chip.data}>{@render face(chip, fitted.brief)}</button
      >
      {#if menu === chip.key}{@render menuOf(chip.key, false)}{/if}
    {/if}
  </div>
{/snippet}

<!-- The choices of one setting, over its chip, or over the plus where the
     chip has no room in the row. -->
{#snippet menuOf(which: "model" | Setting, end: boolean)}
  {const setting = $derived(ownOf(which))}
  {#if setting !== undefined}
    <ChoiceMenu
      label={setting.name}
      heading={setting.name}
      choices={ownChoices(setting)}
      note={ownNote(setting)}
      onpick={(value) => pickOwn(setting, value)}
      onclose={closeMenu}
      pointer={byPointer}
      {end}
      within={box}
      testid="{setting.key}-menu"
      optionTestid="{setting.key}-option"
    />
  {:else if which === "agent"}
    <ChoiceMenu
      label="Agent or team"
      heading={fresh ? "Agents" : "Agent, from your next message"}
      choices={agentChoices}
      extra={fresh ? [{ value: NEW_AGENT, name: "New agent…", about: null, icon: "plus" }] : []}
      onpick={pickRole}
      onclose={closeMenu}
      pointer={byPointer}
      {end}
      within={box}
      filter
      finds={(choice, typed) =>
        choice.value.startsWith(TEAM) ? teamMatches(choice.name, typed) : choice.name.toLowerCase().includes(typed)}
      most={fresh || leading !== null ? 9 : 8}
      testid="agent-menu"
      optionTestid="agent-option"
      asides={(value) => value.startsWith(TEAM)}
    >
      {#snippet aside(value)}
        {const team = $derived(teamByName(value.slice(TEAM.length), teamsFor(projectPath)))}
        {#if team !== undefined}<TeamFlow {team} notes={notesFor(value)} testid="team-preview" />{/if}
      {/snippet}
    </ChoiceMenu>
  {:else if which === "model"}
    <ChoiceMenu
      label="Model"
      heading={profile === null ? `Model · ${harnessLabel(harness)}` : `Models of the ${profile} profile's provider`}
      choices={modelMenu}
      note={conversation.current !== null ? "A model chosen now is used from the next turn." : null}
      onpick={(value) => pick("model", value === PROFILE_DEFAULT && profileModel !== null ? profileModel : value)}
      onclose={closeMenu}
      pointer={byPointer}
      {end}
      within={box}
      testid="model-menu"
      optionTestid="model-option"
    />
  {:else if which === "effort"}
    <ChoiceMenu
      label="Effort"
      heading="Effort"
      choices={effortChoices(conversation)}
      onpick={(value) => pick("effort", value)}
      onclose={closeMenu}
      pointer={byPointer}
      {end}
      within={box}
      testid="effort-menu"
      optionTestid="effort-option"
    />
  {:else if which === "mode"}
    <ChoiceMenu
      label="Mode"
      heading={catalogue ? limit ?? `Chord remembers your choice for ${descriptor?.product} except Plan, which lasts for this session.` : `Mode · ${harnessLabel(harness)}`}
      highlightSelection={!!catalogue}
      choices={modeMenu}
      foot={catalogue ? null : readsOnlyFoot}
      note={catalogue ? policyHelp : descriptor?.added ? "Native mode" : null}
      onpick={selectMode}
      onclose={closeMenu}
      pointer={byPointer}
      {end}
      within={box}
      testid="mode-menu"
      optionTestid="mode-option"
    />
  {:else if which === "resume"}
    <ChoiceMenu
      label="Auto-resume"
      heading="Auto-resume"
      choices={RESUME_CHOICES.map((choice) => ({ ...choice, on: (choice.value === "on") === resumeOn }))}
      note="New sessions start with what is chosen here. Stopping the session or quitting the app ends a wait."
      onpick={pickResume}
      onclose={closeMenu}
      pointer={byPointer}
      {end}
      within={box}
      testid="resume-menu"
      optionTestid="resume-option"
    />
  {:else}
    <ChoiceMenu
      label="Workflow"
      heading="Workflow"
      choices={workflowChoices(harness, alone, workflow)}
      note="Chosen before the first message, then kept."
      onpick={pickWorkflow}
      onclose={closeMenu}
      pointer={byPointer}
      {end}
      within={box}
      testid="workflow-menu"
      optionTestid="workflow-option"
    />
  {/if}
{/snippet}

<div class={["composer", { sh: shell !== null, forking, away: onWay, target: drops.over === dropId }]} bind:this={box} data-drop={dropId} data-testid="composer">
  {#if reviewing !== null}
    <ReviewPicker
      id="review-{sessionKey.replace(/[^\w-]/g, '_')}"
      {agent}
      {root}
      backTo={reviewing === "slash" ? "back to the commands" : "close"}
      onstart={startReview}
      onback={() => closeReview(true)}
      onclose={() => closeReview(false)}
    />
  {:else if back.phase === "list"}
    <CompletionMenu
      id={backId}
      label="Go back to before"
      groups={[{ label: "", items: back.rows }]}
      active={back.marked}
      key={(row) => row.message}
      action="go back"
      onpick={(index) => {
        markBack(sessionKey, index);
        toChoices(sessionKey);
      }}
      onpoint={(index) => markBack(sessionKey, index)}
      testid="back-menu"
    >
      {#snippet head()}<p class="back-head">Go back to before</p>{/snippet}
      {#snippet row(row)}
        {const files = $derived(previewFiles(back.previews[row.message]))}
        {const preview = $derived(back.previews[row.message])}
        <span class="back-time num">{row.at === null ? "" : clock(row.at)}<span class="sep">,</span></span>
        <span class={["back-line", { off: !row.conversation }]}><Plain text={row.line} /></span>
        <span class="back-files" data-testid="back-files"
          >{#if capsOf(harness).filesBack}{#if preview === "reading"}…{:else if files.length > 0}<span class="sep">,</span>{files.length === 1
                ? "1 file"
                : `${files.length} files`}{/if}{/if}</span
        >
      {/snippet}
      {#snippet foot()}<p class="back-said" data-testid="back-said"><Plain text={backSaidOf(sessionKey, agent)} /></p>{/snippet}
      {#snippet keys()}
        <span><kbd>↑</kbd> <kbd>↓</kbd> choose</span>
        <span><kbd>↵</kbd> go back</span>
        <span><kbd>esc</kbd> close</span>
      {/snippet}
      {#snippet empty()}
        {#if back.reading}Reading where the conversation can go back to…{:else}<Plain text={back.why ?? ""} />{/if}
      {/snippet}
    </CompletionMenu>
  {:else if back.phase === "choices" && backRow !== undefined}
    <CompletionMenu
      id={backId}
      label="Go back to before {backRow.at === null ? 'this message' : clock(backRow.at)}"
      groups={[{ label: "", items: backChoices }]}
      active={back.choice}
      key={(choice) => choice.way}
      action="go back"
      onpick={pickChoice}
      onpoint={(index) => markBack(sessionKey, index)}
      testid="back-choices"
    >
      {#snippet head()}
        <p class="back-head">
          {backForks ? "Go back or fork, before" : "Go back to before"}
          {backRow.at === null ? "this message" : clock(backRow.at)}
        </p>
        <p class="back-quote">“<Plain text={backRow.line} />”</p>
      {/snippet}
      {#snippet row(choice)}
        {const at = $derived(backChoices.indexOf(choice))}
        <span class="back-n" aria-hidden="true">{at + 1}</span>
        <span class="back-choice"
          ><b>{choice.label}</b><span class="sep">,</span>
          <small
            >{#if choice.files === null || choice.files.names.length <= NAMED || back.named.includes(choice.way)}<Plain
                text={choice.detail}
              />{:else}<Plain text={`${choice.files.before}${choice.files.names.slice(0, NAMED - 1).join(", ")} and `} /><span
                class="back-more"
                data-testid="back-more">{choice.files.names.length - NAMED + 1} more</span
              ><Plain text={choice.files.after} />{/if}</small
          ></span
        >
      {/snippet}
      {#snippet foot()}
        {#if backCostOf(sessionKey) !== ""}
          <p class={["back-said", { warn: capsOf(harness).filesBack }]} data-testid="back-cost"><Plain text={backCostOf(sessionKey)} /></p>
        {/if}
      {/snippet}
      {#snippet keys()}
        {#if backForks && backChoices.every((choice) => choice.undoable)}
          <span
            >{#each backChoices as choice, at (choice.way)}<kbd>{at + 1}</kbd>{` ${choice.way === "fork" ? "fork" : "go back"} `}{/each}</span
          >
        {:else if backChoices.every((choice) => choice.undoable)}
          <span
            >{#each backChoices as choice, at (choice.way)}<kbd>{at + 1}</kbd>{" "}{/each}or <kbd>↵</kbd> go back</span
          >
        {:else}
          <span
            ><kbd>↑</kbd> <kbd>↓</kbd> or {#each backChoices as choice, at (choice.way)}<kbd>{at + 1}</kbd>{" "}{/each}choose</span
          >
          <span><kbd>↵</kbd> go back</span>
        {/if}
        <span><kbd>esc</kbd> back to the list</span>
      {/snippet}
    </CompletionMenu>
  {:else if slashMenu !== null}
    <CompletionMenu
      id={menuId}
      label="Commands and skills"
      groups={groups.map((group) => ({ label: group.label, items: group.matches }))}
      active={marking}
      key={(match) => match.item.name}
      action="complete"
      onpick={completeAt}
      onpoint={mark}
      testid="slash-menu"
    >
      {#snippet row(match)}
        {const source = $derived(sourceOf(match.item))}
        <!-- A screen reader hears the parts apart, by commas drawn at no
             size at the end of each. -->
        <span class="cmd-name" data-testid="slash-name"
          >/{#each pieces(match.item.name, match.marks) as piece, at (at)}{#if piece.hit}<b><Plain text={piece.text} /></b
              >{:else}<Plain text={piece.text} />{/if}{/each}{#if match.item.hint !== null}<span class="sep">,</span> <span
                class="cmd-hint"><Plain text={match.item.hint} /></span
              >{/if}{#if match.item.description !== null || source !== ""}<span class="sep">,</span>{/if}</span
        >
        <span class="cmd-about"
          >{#if match.item.description !== null}<Plain text={match.item.description} />{#if source !== ""}<span class="sep"
                >,</span
              >{/if}{/if}</span
        >
        <span class="cmd-source"><Plain text={source} /></span>
      {/snippet}
      {#snippet empty()}
        {#if slashMenu === "starting"}
          {agent} is still starting. Its commands show here once it is ready.
        {:else}
          No command or skill is called <code><Plain text={link.draft.slice(0, word?.end ?? 0)} /></code>.
          <kbd>↵</kbd> sends it as a message.
        {/if}
      {/snippet}
    </CompletionMenu>
  {:else if fileMenu !== null}
    <CompletionMenu
      id={fileMenuId}
      label="Files"
      groups={fileGroups}
      active={fileMarking}
      key={(found) => found.path}
      action="mention"
      onpick={mentionAt}
      onpoint={mark}
      testid="file-menu"
    >
      {#snippet row(found)}
        {const cut = $derived(split(found))}
        {const changed = $derived(changedBy.get(found.path))}
        <!-- A screen reader hears the parts apart, by commas drawn at no
             size at the end of each. -->
        <span class="file-name" data-testid="file-name"
          ><Icon name={found.path.endsWith("/") ? "folder" : "file"} size={13} /><span
            >{#each pieces(cut.name, cut.nameMarks) as piece, at (at)}{#if piece.hit}<b><Plain text={piece.text} /></b
                >{:else}<Plain text={piece.text} />{/if}{/each}</span
          >{#if cut.dir !== "" || changed !== undefined}<span class="sep">,</span>{/if}</span
        >
        <span class="file-dir" data-testid="file-dir"
          ><span dir="ltr"
            >{#each pieces(cut.dir, cut.dirMarks) as piece, at (at)}{#if piece.hit}<b><Plain text={piece.text} /></b
                >{:else}<Plain text={piece.text} />{/if}{/each}</span
          >{#if cut.dir !== "" && changed !== undefined}<span class="sep">,</span>{/if}</span
        >
        <span class="file-change"
          >{#if changed !== undefined}{#if changed.binary}<span class="file-bin">binary</span>{:else}<span class="plus"
                >+{changed.add}</span
              >
              <span class="minus">−{changed.del}</span>{/if}{/if}</span
        >
      {/snippet}
      {#snippet empty()}
        {#if fileMenu === "reading"}
          Reading the files of <Plain text={project} />…
        {:else if fileMenu === "error"}
          The files of <Plain text={project} /> could not be read.
        {:else if mword?.query === ""}
          No files in <Plain text={project} />.
        {:else}
          No file in <Plain text={project} /> matches <code><Plain text={mword?.query ?? ""} /></code>.
        {/if}
      {/snippet}
    </CompletionMenu>
  {:else if emojiMenu}
    <CompletionMenu
      id={emojiMenuId}
      label="Emojis"
      groups={emojiGroups}
      active={emojiMarking}
      key={(row) => (row.kind === "palette" ? "palette" : row.found.name)}
      action="insert"
      onpick={emojiAt}
      onpoint={mark}
      testid="emoji-menu"
    >
      {#snippet row(one)}
        {#if one.kind === "palette"}
          <span class="emoji-name emoji-more" data-testid="emoji-palette">More emojis…</span>
        {:else}
          <span class="emoji-name" data-testid="emoji-name"
            ><span class="glyph" aria-hidden="true">{one.found.item.emoji}</span
            >{#each pieces(one.found.name, one.found.marks) as piece, at (at)}{#if piece.hit}<b><Plain text={piece.text} /></b
                >{:else}<Plain text={piece.text} />{/if}{/each}</span
          >
        {/if}
      {/snippet}
    </CompletionMenu>
  {/if}
  <p class="sr" role="status" data-testid="slash-announce">
    {back.phase !== null
      ? backAnnounced
      : slashMenu !== null
        ? announced
        : emojiMenu
          ? emojiAnnounced
          : fileAnnounced}
  </p>
  {#if link.images.length > 0 || link.files.length > 0 || reading > 0}
    <div class="attached" data-testid="attachments">
      {#each link.images as image, at (at)}
        <span class="thumb">
          <ImageOf {image} alt="Attached image {at + 1}" />
          <button class="remove" tabindex="0" onclick={() => remove(image)} aria-label="Remove image {at + 1}" data-testid="remove-attachment"
            ><Icon name="x" size={10} /></button
          >
        </span>
      {/each}
      {#each link.files as file (file.path)}
        {const about = $derived([
          file.dir ? "Folder" : file.size === null ? null : size(file.size),
          file.from === null ? null : `from ${file.from}`,
        ]
          .filter((part) => part !== null)
          .join(", "))}
        <span class="card" title={file.path} data-testid="attached-file">
          <Icon name={file.dir ? "folder" : "file"} />
          <span class="card-text"
            ><span class="card-name"><Plain text={file.name} />{#if about !== ""}<span class="sep">, </span>{/if}</span
            >{#if about !== ""}<small data-testid="attached-file-about">{about}</small>{/if}</span
          >
          <button
            class="remove"
            tabindex="0"
            onclick={() => unattach(file)}
            aria-label="Remove {file.name}"
            data-testid="remove-attached-file"><Icon name="x" size={10} /></button
          >
        </span>
      {/each}
      {#if reading > 0}<span class="reading">Reading…</span>{/if}
    </div>
  {/if}
  <div class="write">
    {#if drawn}
      <div class="backdrop" style:right="{gutter}px" aria-hidden="true" bind:this={backdrop} data-testid="composer-drawn"
        >{#if shell !== null}<span class="bang" data-testid="composer-bang">!</span>{link.draft.slice(1)}{:else}{#each parts(link.draft, accented) as part, at (at)}{#if part.path !== undefined}<span
              class="mention"
              data-testid={part.path === "" ? "composer-typing" : "composer-mention"}>{part.text}</span
            >{:else}{#each placeholderPieces(part.text) as piece, n (n)}{#if piece.secret !== undefined}<span
                  class="secret"
                  data-testid="composer-secret"
                  ><span class="brace open">{"{{"}<Icon name="lock" size={11} /></span><span class="kind">secret:</span
                  ><span class="name">{piece.secret}</span><span class="brace">{"}}"}</span></span
                >{:else}{piece.text}{/if}{/each}{/if}{/each}{/if}{#if link.draft.endsWith("\n")}{"\u200b"}{/if}</div
      >
    {/if}
    <textarea
      bind:this={field}
      bind:value={link.draft}
      class={{ drawn }}
      {onkeydown}
      {onpaste}
      onscroll={scrolled}
      oncompositionstart={() => (composing = true)}
      oncompositionend={() => {
        composing = false;
        seen();
      }}
      {onbeforeinput}
      {oninput}
      onkeyup={seen}
      onpointerdown={pressed}
      onselect={seen}
      onfocus={() => {
        focused = true;
        seen();
      }}
      onblur={() => (focused = false)}
      rows="1"
      readonly={(offLine !== null && !editingDraft) || forking}
      {placeholder}
      aria-label="Message to {agent}"
      aria-autocomplete={menus || root !== null ? "list" : undefined}
      aria-controls={back.phase !== null
        ? backId
        : slashMenu === "list"
          ? menuId
          : fileMenu === "list"
            ? fileMenuId
            : emojiMenu
              ? emojiMenuId
              : undefined}
      aria-activedescendant={back.phase === "list" && back.rows.length > 0
        ? rowId(backId, back.marked)
        : back.phase === "choices"
          ? rowId(backId, back.choice)
          : slashMenu === "list"
            ? rowId(menuId, marking)
            : fileMenu === "list"
              ? rowId(fileMenuId, fileMarking)
              : emojiMenu
                ? rowId(emojiMenuId, emojiMarking)
                : undefined}
      data-menu={back.phase !== null || slashMenu !== null || fileMenu !== null || emojiMenu || menu !== null ? "" : undefined}
      data-testid="composer-input"
    ></textarea>
    {#if ghost !== null}
      <div class="ghost" aria-hidden="true" data-testid="slash-hint">
        <span class="typed">{link.draft}</span><Plain text={ghost} />
      </div>
    {/if}
  </div>
  {#if pairing}
    <p class="hint" data-testid="composer-esc"><kbd>esc</kbd> again to go back to an earlier message.</p>
  {:else if noBack}
    <p class="hint" data-testid="composer-no-back">
      Going back to an earlier message is not available for {harnessLabel(harness)}.
    </p>
  {:else if link.goingBack !== null && link.goingBack.way !== "files" && capsOf(harness).restartsOnGoingBack}
    <p class="hint" data-testid="composer-going-back">
      {harnessLabel(harness)} is starting again from here. What you send waits for it.
    </p>
  {:else if link.backSaid !== null}
    <p class="hint" data-testid="composer-back"><Plain text={link.backSaid} /></p>
  {:else if digit !== null}
    <p class="hint" data-testid="composer-digit">
      “{digit}” would go to {agent} as a message, not as an answer{closesQuestion ? ", and close the question" : ""}.
      Press ↑ to answer, or Enter again to send it.
    </p>
  {:else if link.opening}
    {#each link.opening.messages as words}
      <p class="hint" data-testid="opening-message"><Plain text={words} /></p>
    {/each}
    <p class="hint" data-testid="composer-held">
      {#if held}This message will send after the waiting messages.{/if}
      {conversation.ready ? "Sending the waiting messages…" : `Waiting for ${agent} to start…`}
    </p>
  {:else if held}
    <p class="hint" data-testid="composer-held">
      {shell !== null
        ? `Runs once ${agent} is ready.`
        : reading > 0
          ? "Sends once the images are read."
          : `Sends once ${agent} is ready.`}
    </p>
  {:else if checkingSlow}
    <p class="hint" data-testid="composer-checking">Checking the message for secrets before it goes.</p>
  {:else if notice !== null}
    <p class="hint" data-testid="composer-notice"><Plain text={notice} /></p>
  {:else if swapped !== null}
    <p class="hint swapped" data-testid="composer-secret-swapped">
      <Icon name="lock" size={11} /><span>{swappedWords(swapped, agent)}</span>
    </p>
  {:else if link.compactAsked && running && !conversation.compacting}
    <p class="hint" data-testid="composer-compact">Compacts once {agent} is done with this turn.</p>
  {:else if nowHint !== null}
    <p class={["hint", { bad: link.nowError !== null }]} data-testid="composer-now"><Plain text={nowHint} /></p>
  {/if}
  <!-- Why a message could not be sent now, or taken back, said aloud. -->
  <p class="sr" aria-live="polite" data-testid="composer-now-said">{link.nowError ?? ""}</p>
  {#if link.configureError !== null}
    <p class="hint bad" data-testid="configure-error">Not changed: <Plain text={link.configureError} /></p>
  {/if}
  {#if link.reviewError !== null}
    <p class="hint bad" data-testid="review-error">Not reviewed: <Plain text={link.reviewError} /></p>
  {/if}
  {#if link.compactError !== null}
    <p class="hint bad" data-testid="compact-error">Not compacted: <Plain text={link.compactError} /></p>
  {/if}
  {#if afterWords !== null && !fitted.after}
    <p class="hint" data-testid="model-after-turn"><Plain text={afterWords} /></p>
  {/if}
  {#if shell !== null && !fitted.context}
    <p class="hint" title="Runs in {dir || root || project}" data-testid="composer-where">Runs in <Plain text={whereName} /></p>
  {/if}
  <div
    class="bar"
    role="group"
    data-width="row"
    {@attach fromAction(measured)}
    onpointerenter={() => (pointerIn = true)}
    onpointerleave={() => (pointerIn = false)}
    onfocusin={() => (focusIn = true)}
    onfocusout={(e) => settleFocus(e.currentTarget)}
  >
    <button
      class="chip bare"
      tabindex="0"
      onclick={() => void pickFiles()}
      disabled={shell !== null}
      aria-label="Attach files"
      title={shell !== null ? "A command takes no files" : "Attach files"}
      data-width="attach"
      {@attach fromAction(measured)}
      data-testid="attach"><Icon name="clip" /></button
    >
    {#each inTheRow.filter((chip) => chip.key === "agent") as chip (chip.key)}{@render picker(chip)}{/each}
    {@render picker(modelChip)}
    {#if chat}
      <!-- A long account can shrink immediately on resize, before the row
           is measured. Once fitted, the model gives up its room first. -->
      <div class={["picker chat-start", { short: !fitted.short || fitted.cut }]}>
        <ChatStartChip session={chat} within={box}>{@render accountFace(accountLabel(chat.account))}</ChatStartChip>
      </div>
    {/if}
    {#if afterWords !== null && fitted.after}
      <span class="after" data-testid="model-after-turn"><Plain text={afterWords} /></span>
    {/if}
    {#each inTheRow.filter((chip) => chip.key !== "agent") as chip (chip.key)}{@render picker(chip)}{/each}
    {#if more.length > 0}
      <div class="picker">
        <button
          class="chip {tucked.length > 0 ? 'counting' : 'bare'}"
          tabindex="0"
          onclick={(e) => openMenu(fromPlus ?? "more", e)}
          aria-haspopup="menu"
          aria-expanded={menu === "more" || fromPlus !== null}
          aria-label={tucked.length > 0 ? `More settings, ${tucked.length} set` : "More settings"}
          title={moreTitle}
          data-testid="more-chip">{@render plusFace(tucked.length)}</button
        >
        {#if menu === "more"}
          <ChoiceMenu
            label="More settings"
            choices={more}
            note={contextBehind}
            onpick={pickMore}
            onclose={closeMenu}
            pointer={byPointer}
            end
            actions
            within={box}
            testid="more-menu"
            optionTestid="more-option"
          />
        {:else if fromPlus !== null}
          {@render menuOf(fromPlus, true)}
        {/if}
      </div>
    {/if}
    <span class="end">
      {#if aside === "where" && fitted.context}
        <span class="ctx where" title="Runs in {dir || root || project}" data-testid="composer-where">{@render whereFace()}</span>
      {:else if aside === "context" && fitted.context && context !== null}
        <span class="ctx" role="img" aria-label={context.label} title={context.title} data-testid="composer-context">{context.text}</span>
      {/if}
      {#if stops}
        <button class="round stop" tabindex="0" onclick={stop} aria-label="Stop" title="Stop the turn (Esc)" data-testid="stop"
          ><Icon name="stop" size={12} /></button
        >
      {/if}
      {#if sends}
        <button
          class="round send"
          tabindex="0"
          onclick={() => {
            if (submit()) field?.focus();
          }}
          disabled={stopping || (shell !== null ? !ready || shell === "" : !ready || !hasWords || reading > 0 || unlisted)}
          aria-label={shell !== null ? "Run" : running ? "Send, to wait for the agent" : "Send"}
          title={shell !== null
            ? "Run in the shell (Enter)"
            : unlisted
              ? `Sends once ${agent} has listed its commands`
              : running
                ? "Send; it waits until the agent is done (Enter)"
                : "Send (Enter)"}
          data-testid="send"><Icon name="up" size={14} /></button
        >
      {/if}
    </span>
  </div>
  <!-- Everything the row may hold, whole and out of sight, for its widths. -->
  <div class="widths" aria-hidden="true" inert>
    {#each [modelChip, ...chips] as chip (chip.key)}
      <span class="chip" data-width={chip.key} {@attach fromAction(measured)}>{@render face(chip)}</span>
      {#if chip.brief !== undefined}<span class="chip" data-width="brief" {@attach fromAction(measured)}>{@render face(chip, true)}</span>{/if}
    {/each}
    {#if chat}
      <span class="chip" data-width="account" {@attach fromAction(measured)}>{@render accountFace(accountLabel(chat.account))}</span>
    {/if}
    <span class="chip" data-width="least" {@attach fromAction(measured)}><span>A…</span><Icon name="down" size={12} /></span>
    <span class="chip bare" data-width="plus" {@attach fromAction(measured)}>{@render plusFace(0)}</span>
    <span class="chip counting" data-width="counting" {@attach fromAction(measured)}>{@render plusFace(8, true)}</span>
    <span class="round" data-width="round" {@attach fromAction(measured)}></span>
    {#if afterWords !== null}<span class="after" data-width="after" {@attach fromAction(measured)}><Plain text={afterWords} /></span>{/if}
    {#if context !== null}<span class="ctx" data-width="context" {@attach fromAction(measured)}>{context.text}</span>{/if}
    {#if shell !== null}<span class="ctx where" data-width="where" {@attach fromAction(measured)}>{@render whereFace()}</span>{/if}
  </div>
</div>

<style>
  .composer {
    position: relative;
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 11px 12px 9px;
    border-radius: calc(var(--radius) * 2);
    background: var(--surface-2);
    box-shadow: inset 0 0 0 1px var(--divider, var(--rule));
  }

  /* A fork, or a session, on its way takes nothing yet. */
  .composer.forking,
  .composer.away {
    opacity: 0.6;
  }

  .composer:focus-within {
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--accent) 60%, var(--divider, var(--rule)));
  }

  /* A command: the ring whole in the accent, the line in the shell's
     type, and its `!` in the accent. */
  .composer.sh,
  .composer.sh:focus-within {
    box-shadow: inset 0 0 0 1px var(--accent);
  }

  .sh textarea,
  .sh .backdrop {
    font-family: var(--mono);
    font-size: calc(var(--conv-size) - 1px);
  }

  .bang {
    color: var(--accent);
    font-weight: 600;
  }

  :global([data-drop].target) .composer,
  .composer:global(.target) {
    box-shadow: inset 0 0 0 2px var(--accent);
  }

  /* WebKit draws the caret as tall as the line it is on, so each line of
     the field is as tall as its text, and the caret no taller than the
     letters. One line keeps the field 22px tall, the line in its middle.
     What is drawn over the field lays out its lines alike. */
  textarea {
    width: 100%;
    min-height: 22px;
    max-height: 38vh;
    padding: calc((22px - 1lh) / 2) 2px;
    border: 0;
    outline: none;
    resize: none;
    background: none;
    font: inherit;
    font-size: var(--conv-size);
    color: var(--ink);
    overflow-y: auto;
  }

  textarea::placeholder {
    color: var(--ink-2);
  }

  /* The argument hint of a command just put in the field, drawn after what
     is written as if typed there, in grey. */
  .write {
    position: relative;
    display: flex;
  }

  .ghost {
    position: absolute;
    inset: 0;
    padding: calc((22px - 1lh) / 2) 2px;
    font-size: var(--conv-size);
    line-height: normal;
    color: var(--ink-3);
    white-space: pre-wrap;
    overflow-wrap: break-word;
    overflow: hidden;
    pointer-events: none;
  }

  .ghost .typed {
    visibility: hidden;
  }

  /* The message drawn behind a field whose own text is clear, so a
     mention in it can be in the accent. It wraps and scrolls as the field
     does. */
  .backdrop {
    position: absolute;
    inset: 0;
    padding: calc((22px - 1lh) / 2) 2px;
    font-size: var(--conv-size);
    line-height: normal;
    color: var(--ink);
    white-space: pre-wrap;
    overflow-wrap: break-word;
    overflow: hidden;
    pointer-events: none;
  }

  .mention {
    color: var(--accent);
  }

  /* A secret's placeholder, drawn as a pill in the letters the field has,
     so the caret stays where the text is: the lock over its opening
     braces, which with the closing ones are not drawn. The pill's tint
     ends with the name, leaving the closing braces bare. */
  .backdrop .secret {
    color: var(--accent);
  }

  .backdrop .open,
  .backdrop .kind,
  .backdrop .name {
    background: var(--accent-soft);
  }

  .backdrop .open {
    border-radius: 3px 0 0 3px;
  }

  .backdrop .name {
    border-radius: 0 3px 3px 0;
  }

  .backdrop .brace {
    position: relative;
    color: transparent;
  }

  .backdrop .brace :global(svg) {
    position: absolute;
    left: 50%;
    top: 50%;
    transform: translate(-50%, -50%);
    color: var(--accent);
  }

  .backdrop .kind {
    color: color-mix(in srgb, var(--accent) 72%, var(--ink-3));
  }

  .hint.swapped {
    display: flex;
    align-items: center;
    gap: 5px;
    color: var(--ink-3);
  }

  .hint.swapped :global(svg) {
    flex: none;
    color: var(--accent);
  }

  textarea {
    position: relative;
  }

  textarea.drawn {
    color: transparent;
    caret-color: var(--ink);
  }

  textarea.drawn::selection {
    color: transparent;
    background: color-mix(in srgb, var(--accent) 26%, transparent);
  }

  /* A file in the menu: its name with the letters typed marked, the folder
     it is in, cut at the start when long, and its counts when changed. */
  .file-name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    color: var(--ink);
    white-space: nowrap;
  }

  .file-name :global(svg) {
    display: inline-block;
    margin-right: 8px;
    vertical-align: -2px;
    color: var(--ink-3);
  }

  .file-name b,
  .file-dir b {
    font-weight: 700;
    color: var(--accent);
  }

  .file-dir {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    direction: rtl;
    text-align: left;
    font-size: calc(var(--meta-size) - 0.5px);
    color: var(--ink-3);
  }

  .file-dir > span {
    unicode-bidi: isolate;
  }

  .file-change {
    font-size: calc(var(--meta-size) - 0.5px);
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
  }

  .plus {
    color: var(--add);
  }

  .minus {
    color: var(--del);
  }

  .file-bin {
    color: var(--ink-3);
  }

  /* An emoji in the menu: the emoji, then its name with the letters typed
     marked. */
  .emoji-name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    font-family: var(--mono);
    font-size: calc(var(--row-size) - 0.5px);
    color: var(--ink);
    white-space: nowrap;
  }

  .emoji-name b {
    font-weight: 700;
    color: var(--accent);
  }

  .emoji-name .glyph {
    display: inline-block;
    width: 1.6em;
    font-family: var(--chrome);
    font-size: calc(var(--row-size) + 2px);
    line-height: 1;
    text-align: center;
    margin-right: 6px;
  }

  .emoji-more {
    font-family: var(--chrome);
    color: var(--ink-2);
  }

  /* A command in the menu: its name with the letters typed marked and its
     argument hint, what it does, and where it comes from. */
  .cmd-name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    font-family: var(--mono);
    font-size: calc(var(--row-size) - 0.5px);
    color: var(--ink);
    white-space: nowrap;
  }

  .cmd-name b {
    font-weight: 700;
    color: var(--accent);
  }

  /* Set apart from the name by a space. */
  .cmd-hint {
    color: var(--ink-3);
  }

  .cmd-about {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .cmd-source {
    max-width: 14em;
    overflow: hidden;
    text-overflow: ellipsis;
    font-size: calc(var(--meta-size) - 0.5px);
    color: var(--ink-3);
    white-space: nowrap;
  }

  .sep {
    font-size: 0;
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

  /* In a narrow pane the name and what it does keep the room. */
  :global(.conv.tight) .cmd-source {
    display: none;
  }

  code {
    font-family: var(--mono);
    font-size: calc(var(--row-size) - 0.5px);
    color: var(--ink);
  }

  .hint {
    margin: 0;
    padding: 0 2px;
    font-size: var(--conv-meta);
    color: var(--ink-2);
  }

  .hint kbd {
    font: inherit;
    font-size: calc(var(--meta-size) - 1px);
    padding: 0 4px;
    border-radius: 4px;
    box-shadow: inset 0 0 0 1px var(--rule-strong);
    color: var(--ink-2);
  }

  /* The list of the user's own messages to go back to before, and the
     choices for one, over the composer. */
  .back-head {
    margin: 0;
    font-size: calc(var(--meta-size) - 0.5px);
    font-weight: 600;
    letter-spacing: var(--label-track-fine, 0);
    text-transform: var(--label-case, none);
    color: var(--ink-3);
  }

  .back-quote {
    margin: 4px 0 2px;
    overflow: hidden;
    font-size: var(--row-size);
    color: var(--ink-2);
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .back-time {
    color: var(--ink-3);
    font-size: calc(var(--row-size) - 0.5px);
  }

  .back-line {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--ink);
  }

  .back-line.off {
    color: var(--ink-3);
  }

  .back-files {
    color: var(--ink-3);
    font-size: calc(var(--row-size) - 0.5px);
    white-space: nowrap;
  }

  .back-n {
    display: inline-grid;
    place-items: center;
    min-width: 16px;
    height: 16px;
    border-radius: 4px;
    box-shadow: inset 0 0 0 1px var(--rule-strong);
    font-size: calc(var(--meta-size) - 1px);
    color: var(--ink-2);
  }

  .back-choice {
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 1px;
    color: var(--ink);
  }

  .back-choice small {
    font-size: calc(var(--row-size) - 0.5px);
    color: var(--ink-2);
    white-space: normal;
  }

  /* The files past the first few: a click on the choice names them. */
  .back-more {
    color: var(--accent);
    text-decoration: underline;
    text-underline-offset: 2px;
  }

  .back-said {
    margin: 0;
    font-size: calc(var(--meta-size) - 0.5px);
    color: var(--ink-2);
  }

  .back-said.warn {
    color: var(--warn, var(--ink-2));
  }

  .hint.bad {
    color: var(--del);
  }

  .attached {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }

  .thumb {
    --image-frame-width: 56px;
    --image-frame-height: 56px;
    position: relative;
    display: block;
  }

  .thumb :global(img) {
    display: block;
    width: 56px;
    height: 56px;
    object-fit: cover;
    border-radius: var(--radius);
    box-shadow: inset 0 0 0 1px var(--rule);
  }

  .remove {
    position: absolute;
    top: -6px;
    right: -6px;
    display: grid;
    place-items: center;
    width: 18px;
    height: 18px;
    padding: 0;
    border: 0;
    border-radius: calc(var(--radius) * 4);
    background: var(--ink);
    color: var(--surface);
    cursor: pointer;
  }

  .reading {
    font-size: var(--conv-meta);
    color: var(--ink-2);
  }

  /* A file that is not an image: its name and size, and the folder it is
     from when that is outside the project. */
  .card {
    position: relative;
    display: flex;
    align-items: center;
    gap: 8px;
    max-width: calc(280px * max(1, var(--text-scale, 1)));
    height: calc(40px * max(1, var(--text-scale, 1)));
    padding: 0 14px 0 10px;
    border-radius: var(--radius);
    background: var(--clear-surface);
    box-shadow: inset 0 0 0 1px var(--rule);
    font-size: var(--conv-small);
    color: var(--ink);
  }

  .card > :global(svg) {
    flex: none;
    color: var(--ink-3);
  }

  .card-text {
    min-width: 0;
    line-height: 1.3;
  }

  .card-name {
    display: block;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .card small {
    display: block;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--conv-fine);
    color: var(--ink-2);
  }

  /* One line. What it has no room for is behind the plus. */
  .bar {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }

  /* The controls under the field, and the copies their widths are read
     from, keep their size whatever the conversation's text is drawn at. */
  .bar,
  .widths {
    --text-scale: 1;
    --conv-meta: var(--meta-size);
    --conv-fine: calc(var(--meta-size) - 0.5px);
  }

  /* The row's parts whole, for their widths alone. */
  .widths {
    position: absolute;
    inset: 0 0 auto;
    display: grid;
    grid-template-columns: max-content;
    justify-items: start;
    height: 0;
    overflow: hidden;
    visibility: hidden;
    pointer-events: none;
  }

  /* One on another, so that none lies past the composer's edge. */
  .widths > * {
    grid-area: 1 / 1;
  }

  .chip, .chat-start :global(.chip) {
    display: flex;
    flex: none;
    align-items: center;
    gap: 5px;
    height: calc(26px * max(1, var(--text-scale, 1)));
    padding: 0 9px;
    border: 0;
    border-radius: calc(var(--radius) * 4);
    background: none;
    box-shadow: inset 0 0 0 1px var(--rule-strong);
    font: inherit;
    font-size: var(--conv-meta);
    color: var(--ink-2);
    white-space: nowrap;
    cursor: pointer;
  }

  .chip:hover:not(:disabled, [aria-disabled="true"]), .chat-start :global(.chip:hover) {
    color: var(--ink);
    background: var(--paint-surface);
  }

  .chip[data-policy] {
    background: var(--accent-soft);
    color: var(--accent);
    box-shadow: none;
    border-radius: var(--radius);
  }

  .chip:disabled,
  .chip[aria-disabled="true"] {
    opacity: 0.6;
    cursor: default;
  }

  /* A chip that says something is under way: the wait to go on. */
  .chip.lit {
    color: var(--ink);
  }

  /* A setting whose value does not apply now, as Fast on a model without
     it or a web search from the next start: greyed, its tooltip says why. */
  .chip.dim:not(:hover) {
    color: var(--ink-3);
  }

  .chip .ic {
    display: flex;
    flex: none;
  }

  /* The mode's icon, which alone in the row says how far the session may
     go unasked. */
  .chip .ic.accent {
    color: var(--accent);
  }

  .chip .ic.warn {
    color: var(--dormant);
  }

  .chip.bare {
    box-shadow: none;
    padding: 0 6px;
    color: var(--ink-3);
  }

  /* The plus with the number of settings behind it. */
  .chip.counting {
    gap: 2px;
    padding: 0 8px 0 6px;
  }

  .chip .num {
    font-variant-numeric: tabular-nums;
  }

  .picker {
    position: relative;
    flex: none;
  }

  /* The model, account and locked mode can give up space for the controls. */
  .picker.short {
    flex: 0 1 auto;
    min-width: 0;
  }

  .short .chip, .short.chat-start :global(.chip) {
    max-width: 100%;
  }

  .short .text {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .after {
    font-size: var(--conv-meta);
    color: var(--ink-2);
    white-space: nowrap;
  }

  /* What the context takes, and Send or Stop, keep to the right end
     together. */
  .end {
    margin-left: auto;
    display: flex;
    flex: none;
    align-items: center;
    gap: 6px;
  }

  .ctx {
    padding-right: 4px;
    font-size: var(--conv-meta);
    color: var(--ink-2);
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
  }

  /* The folder a command runs in, where the context share stands. */
  .ctx.where {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    min-width: 0;
    font-family: var(--mono);
    font-size: var(--conv-fine);
  }

  .ctx.where :global(.icon) {
    color: var(--ink-3);
  }

  .round {
    flex: none;
    display: grid;
    place-items: center;
    width: 28px;
    height: 28px;
    padding: 0;
    border: 0;
    border-radius: calc(var(--radius) * 4);
    cursor: pointer;
  }

  .send {
    background: var(--accent);
    color: var(--surface);
  }

  .send:hover:not(:disabled) {
    background: color-mix(in srgb, var(--accent) 86%, var(--ink));
  }

  .send:active:not(:disabled),
  .stop:active {
    transform: scale(0.94);
  }

  .stop:hover {
    background: color-mix(in srgb, var(--ink) 82%, var(--surface));
  }

  /* The ring sits clear of a filled button, where an inset one would not
     show against the fill. */
  .round:focus-visible,
  .remove:focus-visible {
    outline-offset: 2px;
  }

  .remove:hover {
    background: var(--del);
  }

  .remove:active {
    transform: scale(0.9);
  }

  .chip:active:not(:disabled, [aria-disabled="true"]) {
    background: var(--surface-2);
    box-shadow: inset 0 0 0 1px var(--ink-3);
  }

  .send:disabled {
    background: var(--rule-strong);
    color: var(--surface);
    cursor: default;
  }

  .stop {
    background: var(--ink);
    color: var(--surface);
  }
</style>
