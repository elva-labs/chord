<script lang="ts">
  import { onDestroy, tick, untrack } from "svelte";
  import type { Request } from "$lib/conversation.svelte";
  import type { IntegratedEventBody, PermissionOffer } from "$lib/core";
  import { askerOf, dockedFor, folderOf, type Docked } from "$lib/docked.svelte";
  import { answer, keepQuestionDraft, openPage, questionDraft, reply } from "$lib/integrated.svelte";
  import { focusPane } from "$lib/layout.svelte";
  import { showCall } from "$lib/callShown.svelte";
  import { aboutOf } from "$lib/subagents";
  import { goTo } from "$lib/workspace.svelte";
  import {
    address,
    asks,
    choiceLabel,
    choiceMeans,
    choiceMeansIn,
    place,
    requestCwd,
    requestPaths,
    shown as markers,
    type Piece,
  } from "$lib/thread";
  import AskCard from "$lib/components/AskCard.svelte";
  import AskChoices, { SETTLE, type AskChoice } from "$lib/components/AskChoices.svelte";
  import AskKey from "$lib/components/AskKey.svelte";
  import ConductCard from "$lib/components/ConductCard.svelte";
  import SecretCard from "$lib/components/SecretCard.svelte";
  import Icon from "./Icon.svelte";
  import Plain from "./Plain.svelte";

  /**
   * What waits on the user, docked over the composer rather than in the
   * thread: a permission, said in words, with the choices the core offers,
   * each saying what it keeps; or a question, with its options and, where
   * it takes them, room for the user's own words, a secret one typed
   * hidden. The session's own come first, then those of the sessions it
   * started, each named by its session and answered as it would be there,
   * with the way to it; a session that runs in a terminal is answered
   * there, so its request offers only the way. A question this session
   * put to the user, to start a session or for a round of review past the
   * workflow's limit, docks with its own. One at a time: while the user
   * is at the dock the one shown stays until it is answered or goes,
   * whatever comes in meanwhile, and one that takes the place of another
   * takes no answer for a moment, so nothing meant for the last one
   * answers it.
   *
   * Each is drawn as every ask is. The choices are one stop for the
   * keyboard: the arrows move between them, a digit picks one, and the
   * first is the one that remembers nothing. A permission's answers that
   * stand from now on, or stop the turn, wait behind More. The dock never
   * takes the keyboard by itself, so nothing typed for something else
   * answers it; Up from an empty composer reaches it.
   */
  interface Props {
    sessionKey: string;
    /** The session's agent, by the name it speaks under. */
    agent: string;
    /** The session is the one on screen. */
    active: boolean;
    /** Called once an answer is on its way, for the keyboard to go back. */
    onAnswered?: () => void;
    /** The session's machine is out of reach: what is shown takes no
        answer until it is back. */
    off?: boolean;
  }

  let { sessionKey, agent, active, onAnswered, off = false }: Props = $props();

  type Permission = Extract<IntegratedEventBody, { type: "permissionAsked" }>;
  type Question = Extract<IntegratedEventBody, { type: "questionAsked" }>;

  let entries = $derived(dockedFor(sessionKey));

  /** The pointer is over the dock, or the keyboard in it. */
  let hovering = $state(false);
  let focused = $state(false);
  let hold = $state<HTMLDivElement | null>(null);
  /** Where the pointer last was in the window, for telling whether it is
      over the dock once what is drawn there changed under it. */
  let point: { x: number; y: number } | null = null;

  /** The entry on screen. The order decides it, except while the user is
      at the dock: then it stays while it waits, and what arrives meanwhile
      waits behind it, so nothing changes under the pointer or the keys. */
  let kept = $state<string | null>(null);
  let entry = $derived<Docked | null>(entries.find((each) => each.id === kept) ?? entries[0] ?? null);
  $effect(() => {
    const id = entry?.id ?? null;
    kept = active && (hovering || focused) ? id : null;
  });

  function onFocus() {
    focused = hold !== null && hold.contains(document.activeElement);
  }

  function onPointerOut(e: PointerEvent) {
    if (!(e.relatedTarget instanceof Node) || !hold?.contains(e.relatedTarget)) hovering = false;
  }

  function onPointerMove(e: PointerEvent) {
    point = { x: e.clientX, y: e.clientY };
  }

  /** Whether the pointer is over the dock as it is drawn now: the entry
      under it may have gone, or a smaller one taken its place, with no
      event to say the pointer left. */
  function overNow() {
    if (point === null || hold === null || typeof document.elementFromPoint !== "function") return;
    const under = document.elementFromPoint(point.x, point.y);
    hovering = under !== null && hold.contains(under);
  }

  /** Escape gives the keyboard back to the composer, as it does from the
      thread. */
  function onKey(e: KeyboardEvent) {
    if (e.key !== "Escape" || e.metaKey || e.ctrlKey || e.altKey || e.defaultPrevented || e.isComposing) return;
    const field = hold?.closest("[data-session]")?.querySelector<HTMLElement>("[data-testid='composer-input']");
    if (!field) return;
    e.preventDefault();
    e.stopPropagation();
    field.focus();
  }

  let request = $derived<Request | null>(entry?.kind === "request" ? entry.request : null);
  let conversation = $derived(entry?.kind === "request" ? entry.conversation : null);
  /** The started session that asks, by name and step; null for this
      session's own. */
  let who = $derived(entry === null ? null : askerOf(entry));
  /** The folder the asking session works in. */
  let root = $derived(entry === null ? null : folderOf(entry));
  /** The asking session's name as the dock says it: cut like any long
      text an agent chose, since the starter's agent named it, with how
      much is cut said on the line. */
  let whoName = $derived(who === null ? null : cut(who.name));
  /** Who the choices speak of: the agent of this session, or the session
      that asks. */
  let named = $derived(whoName ?? agent);

  let others = $derived(entries.filter((each) => each.id !== entry?.id));
  /** Who waits after the one shown, when all of it is one session's and
      not only this session's own. */
  let next = $derived.by(() => {
    if (others.length === 0 || entries.every((each) => each.own)) return null;
    const keys = new Set(others.map((each) => each.key));
    if (keys.size > 1) return null;
    const first = askerOf(others[0]);
    return first === null ? agent : cut(first.name);
  });

  let dock = $state<HTMLDivElement | null>(null);

  /** Whether the entry shown takes an answer yet: one shown in place of
      another, or this soon after the last left the dock, waits out the
      settle first. */
  let armed = $state(true);
  let last: string | null = null;
  /** When the dock last emptied. */
  let leftAt = Number.NEGATIVE_INFINITY;
  let settling: ReturnType<typeof setTimeout> | null = null;
  $effect(() => {
    const id = entry?.id ?? null;
    untrack(() => {
      const now = Date.now();
      if (id !== null && id !== last && (last !== null || now - leftAt < SETTLE)) {
        armed = false;
        if (settling !== null) clearTimeout(settling);
        settling = setTimeout(() => {
          settling = null;
          armed = true;
        }, SETTLE);
      }
      if (id === null && last !== null) leftAt = now;
      last = id;
    });
  });
  onDestroy(() => {
    if (settling !== null) clearTimeout(settling);
  });

  /** Who asks: the agent, or a subagent of it, by what it was asked to do,
      which is the agent's text and drawn as it is. */
  function asker(parent: string | null): Piece[] {
    if (parent === null) return [agent];
    const description = askerDescription(parent) || null;
    if (who !== null)
      return description === null ? ["A subagent"] : ["The subagent for “", { name: cut(description) }, "”"];
    return description === null ? [`A subagent of ${agent}'s`] : ["The subagent for “", { name: cut(description) }, "”"];
  }

  /** What a subagent that asks was asked to do, as it wrote it, as its
      row on the sessions rail says it. */
  function askerDescription(parent: string | null): string {
    const call = parent === null ? null : (conversation?.call(parent) ?? null);
    return call === null ? "" : (aboutOf(call) ?? "");
  }

  /** Who asks, as a label, with what cannot be seen in it written out. */
  function askerLabel(parent: string | null): string {
    const lead = who === null || parent !== null ? asker(parent) : [];
    const said = lead.map((piece) => (typeof piece === "string" ? piece : markers(piece.name))).join("");
    if (whoName === null) return said;
    return parent === null ? whoName : `${said} in ${whoName}`;
  }

  /** Goes to the session that asks, with the keyboard, at the call that
      started the subagent when one asks. It answers nothing, so it waits
      on nothing. */
  function open() {
    if (entry === null) return;
    if (!goTo(entry.key)) return;
    const parent = request?.asked.parent ?? null;
    if (parent !== null) showCall(entry.key, parent);
    focusPane("agent");
  }

  // An entry going by itself, a question that settled itself or a request
  // the agent withdrew, moves the keyboard as an answer does when the dock
  // had it: to the choices of the ask that takes its place, else back to
  // the composer.
  let held = false;
  $effect.pre(() => {
    entry?.id;
    untrack(() => {
      held = dock !== null && dock.contains(document.activeElement);
    });
  });
  $effect(() => {
    const id = entry?.id ?? null;
    untrack(() => {
      // What was under the pointer or the keys may have gone with the
      // entry, and no event says so.
      onFocus();
      if (id === null) hovering = false;
      else void tick().then(overNow);
      if (!held) return;
      held = false;
      const owner = document.activeElement;
      if (owner === null || owner === document.body || !owner.isConnected) onAnswered?.();
    });
  });

  // ---- permissions ----

  /** The choice the help line speaks of: the one with the keyboard or the
      pointer, else the first. */
  let pointed = $state<string | null>(null);
  /** Deny was picked, and waits for the user's words to go with it. */
  let denying = $state<PermissionOffer | null>(null);
  let words = $state("");
  /** The answers behind More are shown. */
  let moreOpen = $state(false);

  /** The entry shown, by id: what is drawn for it starts afresh only when
      another takes its place, never when the dock is merely drawn again. */
  let shownId = $derived(entry?.id ?? null);

  $effect(() => {
    shownId;
    untrack(() => {
      const asked = request?.asked;
      // A command of several lines is shown whole from the start, so no
      // line of it is out of sight when the choice is made.
      const command = (asked?.type === "permissionAsked" ? (asked.input as Record<string, unknown> | null) : null)
        ?.command;
      shown = typeof command === "string" && command.includes("\n");
      showChange = false;
      showWhole = false;
      showLong = false;
      pointed = null;
      moreOpen = false;
      denying = null;
      words = "";
      // A question's picks and words are its session's while it waits, so
      // it comes back as the user left it.
      const draft =
        entry?.kind === "request" && asked?.type === "questionAsked" ? questionDraft(entry.key, entry.request.request) : null;
      picked = draft?.picked ?? [];
      own = draft?.own ?? [];
    });
  });

  /** Whether the request shown takes an answer now: not while one is on its
      way, nor while it settles in. Its controls say so without being
      disabled, so the keyboard stays on them until the request goes and
      can pass on to the next. */
  function takes(request: Request): boolean {
    return armed && !request.answering;
  }

  /** What a choice does, said of the session the request is in. */
  function means(offer: PermissionOffer): string {
    return who === null || whoName === null ? choiceMeans(offer) : choiceMeansIn(offer, whoName, who.where).join("");
  }

  function choose(offer: PermissionOffer) {
    if (entry === null || request === null || request.answering || !armed) return;
    if (offer.message && offer.choice === "deny" && denying === null) {
      denying = offer;
      void tick().then(() => dock?.querySelector<HTMLInputElement>("[data-testid='deny-words']")?.focus());
      return;
    }
    answer(entry.key, request.request, offer.choice, offer.choice === "deny" ? words : undefined);
    onAnswered?.();
  }

  /** A page's answers: open it, which lets the server go on, or skip it. */
  function pageOffered(asked: Permission, page: string): AskChoice[] {
    return asked.choices
      .filter((offer) => offer.choice === "allow" || offer.choice === "deny")
      .map((offer, at) => ({
        id: offer.choice,
        label: offer.choice === "allow" ? "Open page" : "Skip",
        testid: `choice-${offer.choice}`,
        key: at + 1,
        primary: offer.choice === "allow",
        title: pageMeans(offer.choice),
        run: () => {
          if (entry === null || request === null || request.answering || !armed) return;
          if (offer.choice === "allow") openPage(entry.key, request.request, page);
          else answer(entry.key, request.request, "deny");
          onAnswered?.();
        },
      }));
  }

  /** What a page's answer does. */
  function pageMeans(choice: string): string {
    return choice === "allow"
      ? `Opens the page in your browser. ${named} goes on once you finish there.`
      : `Leaves the page unopened. ${named} goes on without it.`;
  }

  /** The answers that stand from now on, or stop the turn: behind More,
      so the first row holds only what answers this one call. */
  const BEHIND = new Set<string>(["allowAlways", "cancel"]);

  /** A permission's answers as the dock shows them: those of this call
      first, keyed in the order shown, and the rest behind More, keyed on
      after them. */
  function offered(asked: Permission): AskChoice[] {
    const front = asked.choices.filter((offer) => !BEHIND.has(offer.choice));
    const hide = front.length > 0;
    const back = hide ? asked.choices.filter((offer) => BEHIND.has(offer.choice)) : [];
    return [...(hide ? front : asked.choices), ...back].map((offer, at) => ({
      id: offer.choice,
      label: choiceLabel(offer),
      testid: `choice-${offer.choice}`,
      key: at < 9 ? at + 1 : null,
      primary: at === 0,
      more: hide && BEHIND.has(offer.choice),
      title: means(offer),
      run: () => choose(offer),
    }));
  }

  /** The answer the deny words are sent with. */
  let denySend = $derived<AskChoice[]>([
    { id: "deny", label: "Don't allow", testid: "deny-send", run: () => denying && choose(denying) },
  ]);

  /** What More shows, or that it hides them again once open. */
  function behindSaid(choices: AskChoice[]): string {
    if (moreOpen) return "Hides the answers it shows again.";
    const back = choices.filter((choice) => choice.more).map((choice) => choice.label);
    return `Shows ${back.length === 1 ? "one more answer" : `${back.length} more answers`}: ${back.join("; ")}.`;
  }

  function onWordsKey(e: KeyboardEvent) {
    if (e.key === "Enter" && !e.isComposing) {
      e.preventDefault();
      if (denying !== null) choose(denying);
    } else if (e.key === "Escape") {
      // Back to the choices, rather than interrupting the turn.
      e.preventDefault();
      e.stopPropagation();
      denying = null;
      void tick().then(() => dock?.querySelector<HTMLButtonElement>("[data-choice]")?.focus());
    }
  }

  type Line = { kind: "add" | "del" | "ctx" | "head"; text: string };

  /** A long command whole, when the line holds only its first line or
      cuts it. */
  function wholeCommand(asked: Permission, shape: string | null): string | null {
    const command = (asked.input as Record<string, unknown> | null)?.command;
    if (shape !== "command" || typeof command !== "string") return null;
    return command.includes("\n") || command.length > 90 ? command : null;
  }

  /** A change the request makes, as the lines it takes out and puts in, by
      the shape of what it asks with; null when it lists none. */
  function change(asked: Permission): Line[] | null {
    const input = asked.input as Record<string, unknown> | null;
    if (input === null || typeof input !== "object") return null;
    if (typeof input.old_string === "string" && typeof input.new_string === "string")
      return [
        ...input.old_string.split("\n").map((text) => ({ kind: "del" as const, text })),
        ...input.new_string.split("\n").map((text) => ({ kind: "add" as const, text })),
      ];
    if (typeof input.content === "string")
      return input.content.split("\n").map((text) => ({ kind: "add" as const, text }));
    if (Array.isArray(input.changes)) {
      const lines: Line[] = [];
      for (const each of input.changes as Record<string, unknown>[]) {
        if (typeof each?.path === "string") lines.push({ kind: "head", text: each.path });
        const diff = typeof each?.diff === "string" ? each.diff : null;
        for (const line of diff?.split("\n") ?? []) {
          if (line.startsWith("+++") || line.startsWith("---")) continue;
          if (line.startsWith("@@")) lines.push({ kind: "head", text: line });
          else if (line.startsWith("+")) lines.push({ kind: "add", text: line.slice(1) });
          else if (line.startsWith("-")) lines.push({ kind: "del", text: line.slice(1) });
          else if (line !== "") lines.push({ kind: "ctx", text: line.replace(/^ /, "") });
        }
      }
      return lines.length > 0 ? lines : null;
    }
    return null;
  }

  /** The whole request as the agent made it: the tool it names and all
      of its input, so nothing the line leaves out goes unseen. Null when
      the line already says all of it. */
  function whole(asked: Permission, what: { lead: Piece[]; object: string | null; shape: string | null }): string | null {
    const input = asked.input;
    if (input === null || input === undefined) return null;
    // A request the core cut is never said whole on its line.
    if (typeof input === "object" && !Array.isArray(input) && !asked.truncated) {
      const keys = Object.keys(input);
      if (keys.length === 0) return null;
      // Left out only where the line shows the input whole: a command of
      // one line, of a call known to be a command, and nothing else.
      const command = (input as Record<string, unknown>).command;
      if (
        keys.length === 1 &&
        what.lead.length === 1 &&
        what.lead[0] === "run" &&
        typeof command === "string" &&
        what.shape === "command" &&
        what.object === command &&
        !command.includes("\n") &&
        command.length <= 90
      )
        return null;
    }
    return `Tool: ${asked.requested ?? asked.tool}\n${JSON.stringify(input, null, 2)}`;
  }

  /** The paths a request names that are not plainly in the project: those
      outside it, and those it cannot be told of. */
  function outside(asked: Permission): { path: string; where: "outside" | "unknown" }[] {
    const cwd = requestCwd(asked);
    const out: { path: string; where: "outside" | "unknown" }[] = [];
    for (const path of requestPaths(asked)) {
      const at = place(path, root, path === cwd ? null : cwd).where;
      if (at !== "inside") out.push({ path, where: at });
    }
    return out;
  }

  /** Which of a request's folds are open: the whole command, the change,
      the whole request. */
  let shown = $state(false);
  let showChange = $state(false);
  let showWhole = $state(false);
  let showLong = $state(false);

  /** A path a request names, as the user must read it to decide: from the
      project when it is plainly inside it, and whole otherwise, said to be
      outside or not known to be inside. Nothing is cut out of it. */
  function where(asked: Permission, path: string) {
    return place(path, root, requestCwd(asked));
  }

  /** Said before a path that is not plainly in the project, so the path
      can never push it out of sight. */
  const AWAY = { outside: "a path outside the project:", unknown: "a path not plainly in the project:" } as const;

  /** How much of a command, path or name the line shows; the rest is a
      fold away. */
  const LONG = 160;

  /** Text cut to what the line shows, by characters. */
  function cut(text: string): string {
    const chars = Array.from(text);
    return chars.length > LONG ? `${chars.slice(0, LONG).join("")}…` : text;
  }

  function long(text: string): boolean {
    return Array.from(text).length > LONG;
  }

  /** How many characters a cut leaves out, said on the line in the warning
      colour, so what is cut off can never pass unseen. */
  function leftOut(text: string): number {
    return Math.max(0, Array.from(text).length - LONG);
  }

  const KINDS = ["outside", "unknown"] as const;

  /** A command's first line, and how many lines follow it. */
  function lines(command: string): { first: string; rest: number } {
    const all = command.split("\n");
    return { first: all[0], rest: all.length - 1 };
  }

  // ---- questions ----

  /** Per question, the options picked or the user's own words, never both:
      those the question's session keeps for it while it waits. */
  let picked = $state<string[][]>([]);
  let own = $state<string[]>([]);

  /** One question with one option to pick, that must be answered, is
      answered by picking it; the rest are picked first and sent together. */
  function direct(questions: Question["questions"]): boolean {
    return (
      questions.length === 1 &&
      !questions[0].multiple &&
      !questions[0].optional &&
      questions[0].options.length > 0
    );
  }

  /** Picks an option, or takes it back: any of several, and the one of an
      optional question, which may be left with none. */
  function pick(at: number, label: string, questions: Question["questions"]) {
    if (entry === null || request === null || request.answering || !armed) return;
    if (direct(questions)) {
      reply(entry.key, request.request, [[label]]);
      onAnswered?.();
      return;
    }
    const { multiple, optional } = questions[at];
    const now = picked[at] ?? [];
    const again = now.includes(label);
    picked[at] = multiple
      ? again
        ? now.filter((known) => known !== label)
        : [...now, label]
      : again && optional
        ? []
        : [label];
    own[at] = "";
    keepQuestionDraft(entry.key, request.request, questions);
  }

  /** Words of the user's own answer in place of the options, so a field
      that holds any leaves none of its question's picked. */
  function typed(at: number, e: Event, questions: Question["questions"]) {
    const value = (e.currentTarget as HTMLInputElement).value;
    own[at] = value;
    if (value.trim() !== "") picked[at] = [];
    if (entry !== null && request !== null) keepQuestionDraft(entry.key, request.request, questions);
  }

  /** What the card says of a request a restart cut off, which no agent
      waits on: how its answer reaches the agent. */
  function restarted(asked: Permission | Question): string {
    if (asked.type === "permissionAsked")
      return `Chord restarted while this waited, so the call did not run. Allowing it asks ${named} to make the same call again, which then runs without asking.`;
    if (asked.questions.some((question) => question.secret))
      return `Chord restarted while this waited. A secret answer cannot go as a message: decline it, and ask ${named} to ask again.`;
    return `Chord restarted while this waited. Your answer goes to ${named} as a message that names the question.`;
  }

  /** Each question's answer, an optional one left blank as none, or null
      while a question that must be answered has none. */
  function answers(questions: Question["questions"]): string[][] | null {
    return unanswered(questions).length > 0 ? null : questions.map((_, at) => given(at));
  }

  function given(at: number): string[] {
    const words = (own[at] ?? "").trim();
    return words !== "" ? [words] : (picked[at] ?? []);
  }

  /** The questions that must be answered and are not yet. */
  function unanswered(questions: Question["questions"]): Question["questions"] {
    return questions.filter((question, at) => !question.optional && given(at).length === 0);
  }

  /** What Send says while it waits on answers: the questions by their
      chips where each has one. */
  function waitingOn(questions: Question["questions"]): string | undefined {
    const left = unanswered(questions);
    if (left.length === 0) return undefined;
    const chips = left.map((question) => question.header);
    if (chips.some((chip) => chip === null) || left.length > 3) {
      return questions.some((question) => question.optional)
        ? "Answer the questions not marked optional to send"
        : "Answer every question to send";
    }
    const names = chips as string[];
    const list = names.length === 1 ? names[0] : `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
    return `Answer ${list} to send`;
  }

  /** Whether Send is offered: always, but for a question answered by its
      one pick while no words of the user's own are typed. */
  function offersSend(questions: Question["questions"]): boolean {
    return !direct(questions) || (own[0] ?? "").trim() !== "";
  }

  /** A question's answers: sending what is picked or typed, where it is
      not answered by picking, and leaving it unanswered. */
  function replies(questions: Question["questions"]): AskChoice[] {
    return [
      ...(offersSend(questions)
        ? [
            {
              id: "send",
              label: "Send",
              testid: "question-send",
              primary: true,
              disabled: answers(questions) === null,
              title: waitingOn(questions),
              run: () => send(questions),
            },
          ]
        : []),
      { id: "skip", label: "Skip", testid: "question-decline", quiet: true, run: decline },
    ];
  }

  function send(questions: Question["questions"]) {
    if (entry === null || request === null || request.answering || !armed) return;
    const given = answers(questions);
    if (given === null) return;
    reply(entry.key, request.request, given);
    onAnswered?.();
  }

  function decline() {
    if (entry === null || request === null || request.answering || !armed) return;
    reply(entry.key, request.request, null);
    onAnswered?.();
  }

  function onQuestionKey(e: KeyboardEvent, questions: Question["questions"]) {
    if (e.key !== "Enter" || e.shiftKey || e.isComposing) return;
    const target = e.target as HTMLElement;
    if (target.tagName === "BUTTON") return;
    e.preventDefault();
    send(questions);
  }

  function onOptionsKey(e: KeyboardEvent) {
    const group = (e.currentTarget as HTMLElement).querySelectorAll<HTMLButtonElement>("[data-option]");
    const items = [...group];
    if (/^[1-9]$/.test(e.key) && !e.metaKey && !e.ctrlKey && !e.altKey) {
      const item = items[Number(e.key) - 1];
      if (item !== undefined) {
        e.preventDefault();
        // A held digit picks once.
        if (!e.repeat) item.click();
      }
      return;
    }
    if (!["ArrowDown", "ArrowUp", "ArrowLeft", "ArrowRight"].includes(e.key)) return;
    const at = items.indexOf(document.activeElement as HTMLButtonElement);
    const step = e.key === "ArrowDown" || e.key === "ArrowRight" ? 1 : -1;
    e.preventDefault();
    items[(at + step + items.length) % items.length]?.focus();
  }

  /** Puts the keyboard on the dock's first control. */
  export function focus() {
    dock?.querySelector<HTMLElement>("[data-choice], [data-option], input, textarea")?.focus();
  }
</script>

<svelte:window onfocusin={onFocus} onpointermove={onPointerMove} />

<!-- Holds whichever entry is shown, and says while the user is at it. -->
<div
  class="hold"
  class:off
  inert={off}
  data-off={off || undefined}
  bind:this={hold}
  onpointerover={() => (hovering = true)}
  onpointerout={onPointerOut}
  onfocusout={() => queueMicrotask(onFocus)}
  onkeydown={onKey}
  role="presentation"
>
{#if entry !== null}
  {#key entry.id}
  {#if entry.kind === "terminal"}
    <!-- A started session in a terminal: only its terminal answers it, so
         the dock offers the way there, and lets go once it stops asking. -->
    {#snippet terminalLine()}{@render asking(null)} wants a permission in its terminal{/snippet}
    {#snippet terminalWay()}
      <AskChoices
        choices={[{ id: "open", label: `Open ${markers(named)}`, testid: "dock-open-terminal", primary: true, run: open }]}
        describedby="means-{sessionKey}"
      />
    {/snippet}
    {#snippet terminalSaid()}It runs in a terminal, so it is answered there.{/snippet}
    <AskCard
      bind:element={dock}
      role="group"
      aria-label="{named} is waiting for you in its terminal"
      data-testid="terminal-dock"
      what={terminalLine}
      aside={waiting}
      actions={terminalWay}
      means={terminalSaid}
      meansId="means-{sessionKey}"
    />
  {:else if entry.kind === "conduct"}
    <!-- A question this session put to the user: to start a session, or a
         round of review past the workflow's limit, which its start waits
         on. -->
    <ConductCard
      ask={entry.ask}
      who={agent}
      {armed}
      id="dock-{sessionKey}"
      testid={entry.ask.round !== null ? "round-dock" : "conduct-ask"}
      aside={waiting}
      bind:element={dock}
      {onAnswered}
    />
  {:else if entry.kind === "secret"}
    <!-- This session's agent asks for a secret. -->
    <SecretCard
      ask={entry.ask}
      who={agent}
      {armed}
      id="secret-{sessionKey}"
      place="dock"
      aside={waiting}
      bind:element={dock}
      {onAnswered}
    />
  {:else}
  {@const asked = entry.request.asked}
  {@const conversation = entry.conversation}
  {@const asking_ = entry.request}
  {#if asked.type === "permissionAsked" && asked.page !== undefined}
    {@const page = asked.page}
    {@const server = asked.tool.trim()}
    {@const choices = pageOffered(asked, page)}
    {#snippet pageLine()}{@render asking(asked.parent)} asks you to open a page for {#if server === ""}an MCP server{:else}the <b
          ><Plain text={cut(server)} /></b
        >{@render cutOff(server)} MCP server{/if}{/snippet}
    {#snippet pageSaid()}{pageMeans(pointed ?? "allow")}{/snippet}
    {#snippet pageWords()}<Plain text={cut(asked.description ?? "")} />{@render cutOff(asked.description ?? "")}{/snippet}
    {#snippet pageAnswers()}
      <AskChoices {choices} armed={takes(asking_)} bind:pointed label="Answers" describedby="means-{sessionKey}" />
    {/snippet}
    <AskCard
      bind:element={dock}
      role="group"
      aria-label="{askerLabel(asked.parent)} is waiting for you"
      data-testid="permission-dock"
      data-page="true"
      data-asker={who === null ? "own" : "started"}
      what={pageLine}
      aside={waiting}
      thing={asked.description ? pageWords : undefined}
      thingTestid="page-words"
      actions={pageAnswers}
      means={pageSaid}
      meansId="means-{sessionKey}"
      error={asking_.error}
    >
      <div class="page-at">
        <p class="page-url exact" data-testid="page-url"><Plain text={page} /></p>
        <p class="page-host">{@render leadsTo(page)}</p>
      </div>
    </AskCard>
  {:else if asked.type === "permissionAsked"}
    {@const what = asks(asked, asked.call === null ? null : conversation.call(asked.call))}
    {@const command = wholeCommand(asked, what.shape)}
    {@const lines_ = change(asked)}
    {@const full = whole(asked, what)}
    {@const away = outside(asked)}
    {@const headAway = what.shape === "path" && what.object !== null && where(asked, what.object).where !== "inside"}
    {@const cutHead = what.object !== null && what.shape !== "command" && long(what.object)}
    {@const choices = offered(asked)}
    {@const pointedOffer = asked.choices.find((offer) => offer.choice === pointed) ?? asked.choices[0]}
    {#snippet permissionLine()}{@render asking(asked.parent)} wants to {@render pieces(what.lead)}{#if what.object === null}{#if what.tail}{" "}{what.tail}{/if}{@render awayCount(away, headAway)}{@render truncated()}{/if}{/snippet}
    {#snippet permissionObject()}{#if what.object !== null}{#if what.quoted}“<Plain text={cut(what.object)} />”{@render cutOff(what.object)}{:else if what.shape === "command"}{@const parts = lines(what.object)}<code
            class="exact"><Plain text={cut(parts.first)} /></code
          >{@render cutOff(parts.first)}{#if parts.rest > 0}<span class="also" data-testid="permission-more-lines"
              >{" "}and {parts.rest} more {parts.rest === 1 ? "line" : "lines"}</span
            >{/if}{:else if what.shape === "path"}{@const at = where(asked, what.object)}{#if at.where !== "inside"}<span
              class="warn"
              data-testid="permission-outside">{AWAY[at.where]}</span
            >{" "}{/if}<code class="exact"><Plain text={cut(at.text)} /></code>{@render cutOff(at.text)}{:else}<code
            class="exact"><Plain text={cut(what.object)} /></code
          >{@render cutOff(what.object)}{@render leadsTo(what.object)}{/if}{#if what.tail}<span class="tail">{" "}{what.tail}</span
          >{/if}{@render awayCount(away, headAway)}{@render truncated()}{/if}{/snippet}
    {#snippet permissionAnswers()}
      {#if denying !== null}
        <div class="deny">
          <input
            bind:value={words}
            onkeydown={onWordsKey}
            placeholder="Tell {named} why, or what to do instead (optional)"
            aria-label="Why the call is not allowed"
            data-testid="deny-words"
          />
          <AskChoices choices={denySend} />
        </div>
      {:else}
        <AskChoices
          {choices}
          armed={takes(asking_)}
          bind:pointed
          bind:open={moreOpen}
          label="Answers"
          describedby="means-{sessionKey}"
        />
      {/if}
    {/snippet}
    {#snippet permissionSaid()}{#if pointed === "more"}{behindSaid(choices)}{:else if pointedOffer !== undefined}{#if who === null || whoName === null}{choiceMeans(
            pointedOffer,
          )}{:else}{@const said = choiceMeansIn(pointedOffer, whoName, who.where)}{said[0]}<Plain text={said[1]} />{said[2]}{/if}{/if}{/snippet}
    <AskCard
      bind:element={dock}
      role="group"
      aria-label="{askerLabel(asked.parent)} is waiting for you"
      data-testid="permission-dock"
      data-asker={who === null ? "own" : "started"}
      data-restarted={asked.beforeRestart === true ? "" : undefined}
      what={permissionLine}
      aside={waiting}
      fact={asked.beforeRestart === true ? restartedLine : undefined}
      thing={what.object !== null ? permissionObject : undefined}
      code={!what.quoted}
      thingTestid="permission-object"
      actions={permissionAnswers}
      means={denying === null ? permissionSaid : undefined}
      meansId="means-{sessionKey}"
      error={asking_.error}
    >
      <!-- What the request holds scrolls under the thing asked; who asks and
           the choices stay in sight whatever it holds. The agent's own words
           stand after the paths outside the project, never before them. -->
      {#if asked.readsOnly || away.some((each) => !(headAway && each.path === what.object)) || asked.description || command !== null || cutHead || lines_ !== null || full !== null}
      <div class="body">
      {#if asked.readsOnly}
        <p class="reads-only" data-testid="permission-reads-only">
          <span class="lock"><Icon name="lock" size={12} /></span>This session reads only. Allowing this lets it change files.
        </p>
      {/if}
      {#each KINDS as kind (kind)}
        {@const these = away.filter((each) => each.where === kind && !(headAway && each.path === what.object))}
        {#if these.length > 0}
          <p class="away" data-testid="permission-outside-list">
            <span class="warn">{kind === "outside" ? "Outside the project:" : "Not plainly in the project:"}</span>
            {#each these as each, at (each.path)}{#if at > 0},{" "}{/if}<code class="exact"><Plain text={cut(each.path)} /></code
              >{/each}
          </p>
        {/if}
      {/each}
      {#if asked.description}
        <p class="description"><Plain text={cut(asked.description)} />{@render cutOff(asked.description)}</p>
      {/if}
      {#if command !== null || cutHead || lines_ !== null || full !== null}
        <div class="folds">
          {#if command !== null}
            <button class="reveal" tabindex="0" onclick={() => (shown = !shown)} aria-expanded={shown} data-testid="permission-command">
              <span class="chev" class:open={shown}><Icon name="chev" size={11} /></span>{asked.truncated
                ? "The command as far as it came"
                : "The whole command"}
            </button>
          {/if}
          {#if cutHead}
            <button class="reveal" tabindex="0" onclick={() => (showLong = !showLong)} aria-expanded={showLong} data-testid="permission-long">
              <span class="chev" class:open={showLong}><Icon name="chev" size={11} /></span>{asked.truncated
                ? "As far as it came"
                : what.shape === "path"
                  ? "The whole path"
                  : "All of it"}
            </button>
          {/if}
          {#if lines_ !== null}
            <button class="reveal" tabindex="0" onclick={() => (showChange = !showChange)} aria-expanded={showChange} data-testid="permission-details">
              <span class="chev" class:open={showChange}><Icon name="chev" size={11} /></span>The change
            </button>
          {/if}
          {#if full !== null}
            <button class="reveal" tabindex="0" onclick={() => (showWhole = !showWhole)} aria-expanded={showWhole} data-testid="permission-whole">
              <span class="chev" class:open={showWhole}><Icon name="chev" size={11} /></span>{asked.truncated
                ? "The request as far as it came"
                : "The whole request"}
            </button>
          {/if}
        </div>
        {#if command !== null && shown}
          <pre class="details exact"><Plain text={command} /></pre>
          {#if asked.truncated}<p class="warn flow cut-end">Cut short here: the rest did not reach the window.</p>{/if}
        {/if}
        {#if cutHead && showLong && what.object !== null}
          <pre class="details exact" data-testid="permission-long-text"><Plain text={what.object} /></pre>
          {#if asked.truncated}<p class="warn flow cut-end">Cut short here: the rest did not reach the window.</p>{/if}
        {/if}
        {#if lines_ !== null && showChange}
          <div class="details diff">
            {#each lines_ as line, at (at)}
              <div class="line {line.kind}"><span class="sign" aria-hidden="true"
                  >{line.kind === "add" ? "+" : line.kind === "del" ? "−" : ""}</span
                ><Plain text={line.text} /></div>
            {/each}
          </div>
        {/if}
        {#if full !== null && showWhole}
          <pre class="details exact" data-testid="permission-whole-text"><Plain text={full} /></pre>
          {#if asked.truncated}<p class="warn flow cut-end" data-testid="permission-whole-cut">Cut short here: the rest did not reach the window.</p>{/if}
        {/if}
      {/if}
      </div>
      {/if}
    </AskCard>
    {#snippet restartedLine()}<span data-testid="ask-restarted">{restarted(asked)}</span>{/snippet}
    {#snippet truncated()}{#if asked.truncated}<span class="warn flow" data-testid="permission-truncated"
          >. The request is longer than Chord can show, and its end is hidden</span
        >{/if}{/snippet}
  {:else}
    {@const questions = asked.questions}
    {#snippet questionLine()}{@render asking(asked.parent)} asks{/snippet}
    {#snippet questionRestarted()}<span data-testid="ask-restarted">{restarted(asked)}</span>{/snippet}
    {#snippet questionAnswers()}<AskChoices choices={replies(questions)} armed={takes(asking_)} />{/snippet}
    <AskCard
      bind:element={dock}
      role="group"
      aria-label="{askerLabel(asked.parent)} is waiting for you"
      data-testid="question-dock"
      data-asker={who === null ? "own" : "started"}
      data-restarted={asked.beforeRestart === true ? "" : undefined}
      what={questionLine}
      aside={waiting}
      fact={asked.beforeRestart === true ? questionRestarted : undefined}
      actions={questionAnswers}
      error={asking_.error}
    >
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div class="asked body" onkeydown={(e) => onQuestionKey(e, questions)}>
        <!-- Why Send is dim, for those who cannot reach it while it is. -->
        <span class="why" id="send-why-{sessionKey}" data-testid="question-send-why">{offersSend(questions) ? (waitingOn(questions) ?? "") : ""}</span>
        <div class="questions">
          {#each questions as question, at (at)}
            <div class="question" data-testid="question">
              <p class="ask">
                {#if question.header}<span class="chip"><Plain text={question.header} /></span>{/if}<Plain
                  text={question.question}
                />{#if question.optional}<span class="optional" data-testid="question-optional">Optional</span>{/if}
              </p>
              {#if question.options.length > 0}
                <!-- svelte-ignore a11y_interactive_supports_focus -->
                {@const now = direct(questions)}
                <div
                  class="options"
                  role={now ? "group" : question.multiple ? "group" : "radiogroup"}
                  aria-label={question.optional ? `${markers(question.question)}, optional` : markers(question.question)}
                  aria-describedby="send-why-{sessionKey}"
                  onkeydown={onOptionsKey}
                >
                  {#each question.options as option, index (option.label)}
                    {@const on = (picked[at] ?? []).includes(option.label)}
                    {#if now}
                      <button
                        class="option answer"
                        tabindex={index === 0 ? 0 : -1}
                        aria-disabled={takes(asking_) ? undefined : "true"}
                        aria-keyshortcuts={index < 9 ? String(index + 1) : undefined}
                        data-option
                        data-testid="question-option"
                        onclick={() => pick(at, option.label, questions)}
                      >
                        <AskKey n={index + 1} />
                        <span class="label"><Plain text={option.label} /></span>
                        {#if option.description}<span class="hint"><Plain text={option.description} /></span>{/if}
                      </button>
                    {:else}
                      <button
                        class="option"
                        class:on
                        role={question.multiple ? "checkbox" : "radio"}
                        aria-checked={on}
                        tabindex={index === 0 ? 0 : -1}
                        aria-disabled={takes(asking_) ? undefined : "true"}
                        data-option
                        data-testid="question-option"
                        onclick={() => pick(at, option.label, questions)}
                      >
                        <span class="box" class:round={!question.multiple}>{#if on}<Icon name="check" size={10} />{/if}</span>
                        <span class="label"><Plain text={option.label} /></span>
                        {#if option.description}<span class="hint"><Plain text={option.description} /></span>{/if}
                      </button>
                    {/if}
                  {/each}
                </div>
              {/if}
              {#if question.secret}
                <input
                  type="password"
                  autocomplete="off"
                  spellcheck="false"
                  bind:value={own[at]}
                  oninput={(e) => typed(at, e, questions)}
                  placeholder="Type the answer; it is not shown"
                  aria-label={question.optional ? `${markers(question.question)}, optional` : markers(question.question)}
                  aria-describedby="send-why-{sessionKey}"
                  data-testid="question-secret"
                />
              {:else if question.other}
                <input
                  bind:value={own[at]}
                  oninput={(e) => typed(at, e, questions)}
                  placeholder={question.options.length > 0 ? "Or answer in your own words" : "Your answer"}
                  aria-label={question.optional ? `${markers(question.question)}, optional` : markers(question.question)}
                  aria-describedby="send-why-{sessionKey}"
                  data-testid="question-words"
                />
              {/if}
            </div>
          {/each}
        </div>
      </div>
    </AskCard>
  {/if}
  {/if}
  {/key}
{/if}
</div>

<!-- Where an address leads: the host it goes to, said on its own since its
     start can look like another; the host another reader of it would go to
     when that is another; and what in it could mislead, in the warning
     colour. -->
{#snippet leadsTo(text: string)}{@const at = address(text)}{#if at !== null}<span data-testid="permission-host"
      >{" "}on <code class="exact"><Plain text={at.host} /></code></span
    >{#if at.other !== null}<span class="warn flow" data-testid="permission-host-other"
        >, or on <code class="exact"><Plain text={at.other} /></code> as some clients read it</span
      >{/if}{#if at.warnings.length > 0}<span class="warn flow" data-testid="permission-address-warn"
        >, and {at.warnings.join(" and ")}</span
      >{/if}{/if}{/snippet}

<!-- How many of a request's paths lie outside the project or not plainly
     in it, said on its line whenever the line itself does not already mark
     the one there is. -->
{#snippet awayCount(away: { where: "outside" | "unknown" }[], marked: boolean)}{@const out = away.filter((each) => each.where === "outside").length}{@const unsure = away.length - out}{#if away.length > (marked ? 1 : 0)}<span
      class="warn flow"
      data-testid="permission-away-count"
      >{#if out > 0}, with {out} {out === 1 ? "path" : "paths"} outside the project{/if}{#if unsure > 0}{out > 0 ? " and" : ", with"}
        {unsure} not plainly in it{/if}</span
    >{/if}{/snippet}

<!-- Who asks: this session's agent or a subagent of it, by its words; or a
     session it started, by its step and its name, and a subagent inside
     it by both. -->
{#snippet asking(parent: string | null)}{#if who === null}<b>{@render pieces(asker(parent))}</b>{@render cutOff(
      askerDescription(parent),
    )}{:else}{#if who.step !== null}<span class="steptag" data-testid="dock-step"><Plain text={who.step} /></span
      >{/if}{#if parent !== null}<b>{@render pieces(asker(parent))}</b>{@render cutOff(askerDescription(parent))}{" "}in{" "}{/if}<b
      data-testid="dock-session"><Plain text={whoName ?? ""} /></b
    >{@render cutOff(who.name)}{/if}{/snippet}

<!-- How many more wait, and from whom when it is one session; and, for a
     session this one started, the way to it. -->
{#snippet waiting()}{#if others.length > 0}<span
      class="more"
      title="{others.length} more waiting{next === null ? '' : `, from ${next}`}"
      data-testid="dock-more"
      >{others.length} more waiting{#if next !== null}, from <Plain text={next} />{/if}</span
    >{/if}{#if who !== null && entry?.kind !== "terminal"}<button class="go" tabindex="0" onclick={open} data-testid="dock-open"
      >Open</button
    >{/if}{/snippet}

<!-- What a cut leaves out, counted on the line. -->
{#snippet cutOff(text: string)}{#if leftOut(text) > 0}<span class="warn" data-testid="permission-cut"
      >{" "}and {leftOut(text)} more {leftOut(text) === 1 ? "character" : "characters"}</span
    >{/if}{/snippet}

<!-- Words the app says, and names the agent or a server gave, drawn as
     they are. -->
{#snippet pieces(lead: Piece[])}{#each lead as piece, at (at)}{#if typeof piece === "string"}{piece}{:else}<code
        class="exact name"><Plain text={piece.name} /></code
      >{/if}{/each}{/snippet}

<style>
  .hold {
    display: contents;
  }

  /* The card is drawn as every ask is, in the conversation's sizes and on
     its surface, and never taller than half the window or so. */
  .hold > :global(.ask-card) {
    --ask-surface: var(--clear-surface);
    --ask-size: var(--conv-small);
    --ask-what-size: var(--conv-small);
    --ask-fine: var(--conv-meta);
    margin: 0 0 8px;
    max-height: 55vh;
    overflow: hidden;
  }

  /* The page's address, whole, in a block as the thing asked is, with
     the host it goes to said under it. */
  .page-at {
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin-left: var(--indent);
    min-height: 0;
  }

  .page-url {
    margin: 0;
    max-height: 6lh;
    overflow: auto;
    padding: 7px 10px;
    border-radius: var(--radius);
    background: var(--surface-2);
    color: var(--ink);
    font-family: var(--mono);
    font-size: var(--conv-meta);
    overflow-wrap: anywhere;
  }

  .page-host {
    margin: 0;
    font-size: var(--conv-meta);
  }

  .body {
    flex: 0 1 auto;
    min-height: 0;
    overflow: auto;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .body:empty {
    display: none;
  }

  .more {
    flex: 0 1 auto;
    min-width: 0;
    max-width: 45%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--conv-fine);
    color: var(--accent);
  }

  /* The way to the session that asks, quiet beside what it asks. */
  .go {
    flex: none;
    margin: -1px 0;
    padding: 1px 7px;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    font: inherit;
    font-size: var(--conv-meta);
    color: var(--accent);
    white-space: nowrap;
    cursor: pointer;
  }

  .go:hover {
    background: var(--accent-soft);
  }

  .go:active {
    background: color-mix(in srgb, var(--accent) 22%, transparent);
  }

  /* The step a started session runs for, before its name. */
  .steptag {
    display: inline-block;
    margin-right: 7px;
    padding: 0 6px;
    border-radius: var(--radius-tag);
    background: var(--accent-soft);
    color: var(--accent);
    font-size: var(--label-size);
    line-height: 17px;
    vertical-align: 1px;
    letter-spacing: var(--label-track-fine);
    text-transform: var(--label-case);
  }

  /* A request that takes no answer yet, settling in or with an answer on
     its way, says so by its options fading. One that takes an answer
     shows them whole at once, so no control that answers is ever drawn
     faint. */
  .option[aria-disabled="true"] {
    opacity: 0.5;
    cursor: default;
    transition: opacity 0.2s;
  }

  code {
    font: var(--conv-fine) var(--mono);
    padding: 1px 5px;
    border-radius: var(--radius-sm);
    background: var(--surface-2);
    color: var(--ink);
  }

  /* In the block of the thing asked, its code is the block's own text. */
  :global(.thing) code {
    padding: 0;
    background: none;
    font-size: inherit;
  }

  .also {
    color: var(--ink-2);
    font-weight: 500;
    white-space: nowrap;
  }

  /* What the agent asks to run or touch reads left to right as one piece,
     whatever its characters would make of the text around it. */
  .exact {
    unicode-bidi: isolate;
    direction: ltr;
  }

  /* Said in the warning colour, so it reads as a caution and not a link. */
  .warn {
    color: var(--del);
    white-space: nowrap;
  }

  .cut-end {
    margin: -4px 0 0;
  }

  /* A warning of more than a few words flows with the line it ends. */
  .warn.flow {
    white-space: normal;
  }

  .away {
    margin: -4px 0 0 var(--indent);
    color: var(--ink-2);
    overflow-wrap: anywhere;
  }

  .folds {
    display: flex;
    flex-wrap: wrap;
    gap: 2px 10px;
    margin-left: calc(var(--indent) - 4px);
  }

  .folds .reveal {
    margin-left: 0;
  }

  .description {
    margin: -4px 0 0 var(--indent);
    color: var(--ink-2);
  }

  .reads-only {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: -4px 0 0 var(--indent);
    color: var(--ink-2);
  }

  .reads-only .lock {
    display: flex;
    color: var(--accent);
  }

  .reveal {
    align-self: flex-start;
    display: flex;
    align-items: center;
    gap: 4px;
    margin-left: calc(var(--indent) - 4px);
    padding: 1px 4px;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    font: inherit;
    font-size: var(--conv-meta);
    color: var(--ink-2);
    cursor: pointer;
  }

  .reveal:hover {
    color: var(--ink);
  }

  .chev {
    transition: transform 0.15s;
  }

  .chev.open {
    transform: rotate(90deg);
  }

  .details {
    margin: 0;
    max-height: 180px;
    overflow: auto;
    padding: 6px 10px;
    border: 1px solid var(--rule);
    border-radius: var(--radius);
    background: var(--surface-2);
    font: var(--conv-fine)/1.5 var(--mono);
    color: var(--ink);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  .details.diff {
    padding: 4px 0;
    white-space: pre;
  }

  .line {
    padding: 0 10px;
  }

  .sign {
    display: inline-block;
    width: 18px;
    text-align: center;
    user-select: none;
    -webkit-user-select: none;
  }

  /* The signs sit on their line's tint, so they lean toward the ink to
     stay readable on it in every palette. */
  .line.add .sign {
    color: color-mix(in srgb, var(--add) 80%, var(--ink));
  }

  .line.del .sign {
    color: color-mix(in srgb, var(--del) 80%, var(--ink));
  }

  .line.head {
    color: var(--ink-2);
    padding-left: 28px;
  }

  .line.add {
    background: color-mix(in srgb, var(--add) 14%, transparent);
  }

  .line.del {
    background: color-mix(in srgb, var(--del) 14%, transparent);
  }

  .deny {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .deny input {
    flex: 1;
    min-width: 180px;
  }

  .asked {
    container-type: inline-size;
    margin-left: var(--indent);
  }

  /* One set of columns for the whole card, so the options' marks, names
     and descriptions each line up from one question to the next. */
  .questions {
    display: grid;
    grid-template-columns: auto fit-content(34%) minmax(0, 1fr);
    column-gap: 9px;
    row-gap: 18px;
  }

  .question,
  .options,
  .option {
    display: grid;
    grid-column: 1 / -1;
    grid-template-columns: subgrid;
  }

  .question {
    row-gap: 6px;
  }

  .question > :not(.options) {
    grid-column: 1 / -1;
  }

  .ask {
    margin: 0;
    color: var(--ink);
    font-size: var(--conv-size);
  }

  .why {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }

  .optional {
    margin-left: 7px;
    font-family: var(--chrome);
    font-size: var(--label-size);
    letter-spacing: var(--label-track-fine);
    text-transform: var(--label-case);
    color: var(--ink-3);
    white-space: nowrap;
  }

  /* On a line of its own, so every line of the question starts where its
     first one does. */
  .chip {
    display: block;
    width: fit-content;
    margin-bottom: 3px;
    padding: 0 6px;
    border-radius: var(--radius-tag);
    background: var(--accent-soft);
    color: var(--accent);
    font-size: var(--label-size);
    line-height: 17px;
  }

  .options {
    row-gap: 2px;
  }

  .option {
    align-items: baseline;
    padding: 4px 8px;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    font: inherit;
    color: var(--ink);
    text-align: left;
    cursor: pointer;
  }

  .option:hover:not([aria-disabled="true"]),
  .option.on {
    background: var(--accent-soft);
  }

  .option.answer {
    padding: 5px 8px;
    box-shadow: inset 0 0 0 1px var(--divider, var(--rule));
  }

  .options:has(.answer) {
    row-gap: 4px;
  }

  /* An option with no description gives its name the whole row. */
  .label:last-child {
    grid-column: 2 / -1;
  }

  .label,
  .hint {
    min-width: 0;
    overflow-wrap: anywhere;
  }

  /* Beside the first line of the option's name. */
  .box {
    align-self: start;
    margin-top: calc((1lh - 14px) / 2);
    display: grid;
    place-items: center;
    width: 14px;
    height: 14px;
    border-radius: 4px;
    box-shadow: inset 0 0 0 1px var(--rule-strong);
    color: var(--surface);
  }

  .box.round {
    border-radius: 50%;
  }

  .on .box {
    background: var(--accent);
    box-shadow: none;
  }

  .hint {
    color: var(--ink-2);
    font-size: var(--conv-meta);
  }

  /* With no room for two columns, an option's description goes under its
     name. */
  @container (max-width: 560px) {
    .questions {
      grid-template-columns: auto minmax(0, 1fr);
    }

    .hint {
      grid-column: 2;
    }
  }

  input {
    height: 30px;
    padding: 0 10px;
    border: 0;
    border-radius: var(--radius);
    background: var(--surface-2);
    box-shadow: inset 0 0 0 1px var(--divider, var(--rule));
    font: inherit;
    font-size: var(--conv-small);
    color: var(--ink);
  }

  input:focus {
    outline: none;
    box-shadow: inset 0 0 0 1px var(--accent);
  }

  @media (prefers-reduced-motion: reduce) {
    .chev,
    .option[aria-disabled="true"] {
      transition: none;
    }
  }
  .hold.off {
    opacity: 0.5;
  }
</style>
