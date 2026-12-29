<script lang="ts">
  import { onDestroy, tick, type Snippet } from "svelte";
  import type { Conversation, Request } from "$lib/conversation.svelte";
  import type { IntegratedEventBody, PermissionOffer } from "$lib/core";
  import { cut, leftOut, long, type Asker, type RequestAnswers } from "$lib/requestAsk";
  import { effect, reviewerModel } from "$lib/permissionRules";
  import { aboutOf } from "$lib/subagents";
  import {
    ANSWER_KEY,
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
  import AskChoices, { type AskChoice, type AskNote } from "$lib/components/AskChoices.svelte";
  import AskKey from "$lib/components/AskKey.svelte";
  import Icon from "./Icon.svelte";
  import Plain from "./Plain.svelte";

  /**
   * A permission or a question an agent waits on, drawn as every ask is:
   * a permission said in words, with the choices the core offers, each
   * saying what it keeps; a page a server asks the user to open; or a
   * question, with its options and, where it takes them, room for the
   * user's own words, a secret one typed hidden. The choices are one stop
   * for the keyboard: the arrows move between them, each kind of answer has
   * its own digit, and the first is the one that remembers nothing. A permission's
   * answers that stand from now on, or stop the turn, wait behind More.
   *
   * What it holds is read from the request once, when it is made: the
   * card around it makes it again for each request. Where an answer goes
   * is the window's, given in `answers`.
   */
  interface Props {
    request: Request;
    /** The conversation the request is in, which names its calls. */
    conversation: Conversation;
    /** The agent of the session on screen, by the name it speaks under. */
    agent: string;
    /** The session that asks, where it is not the one on screen. */
    who: Asker | null;
    /** The folder the asking session works in, which paths are read
        against. */
    root: string | null;
    /** Whether the request takes an answer yet, or still settles in. */
    armed: boolean;
    /** Unique to the card's place, for the ids its parts are named by. */
    id: string;
    answers: RequestAnswers;
    /** What stands beside the line that says who asks. */
    aside?: Snippet;
    questionNote?: string;
    /** Drawn for a thumb: the whole command and change stand open and
        scroll in the card, a pick waits for Send, what each answer on
        screen keeps is said, and the words of a deny have a way back. */
    touch?: boolean;
    /** Where the session runs, said first in a permission's line of
        fact. */
    place?: string | null;
    /** Called once an answer is on its way, for the keyboard to go back. */
    onAnswered?: () => void;
    element?: HTMLDivElement | null;
  }

  let {
    request,
    conversation,
    agent,
    who,
    root,
    armed,
    id,
    answers,
    aside,
    questionNote,
    touch = false,
    place: runsIn = null,
    onAnswered,
    element = $bindable(null),
  }: Props = $props();

  type Permission = Extract<IntegratedEventBody, { type: "permissionAsked" }>;
  type Question = Extract<IntegratedEventBody, { type: "questionAsked" }>;

  /** The asking session's name as the card says it: cut like any long
      text an agent chose, since the starter's agent named it, with how
      much is cut said on the line. */
  let whoName = $derived(who === null ? null : cut(who.name));
  /** Who the choices speak of: the agent of this session, or the session
      that asks. */
  let named = $derived(whoName ?? agent);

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
    const call = parent === null ? null : (conversation.call(parent) ?? null);
    return call === null ? "" : (aboutOf(call) ?? "");
  }

  /** Who asks, as a label, with what cannot be seen in it written out. */
  function askerLabel(parent: string | null): string {
    const lead = who === null || parent !== null ? asker(parent) : [];
    const said = lead.map((piece) => (typeof piece === "string" ? piece : markers(piece.name))).join("");
    if (whoName === null) return said;
    return parent === null ? whoName : `${said} in ${whoName}`;
  }

  // ---- permissions ----

  /** The choice the help line speaks of: the one with the keyboard or the
      pointer, else the first. */
  let pointed = $state<string | null>(null);
  /** What the choices say of the digit last pressed. */
  let note = $state<AskNote | null>(null);
  /** Deny was picked, and waits for the user's words to go with it. */
  let denying = $state<PermissionOffer | null>(keptDeny());
  let words = $state(keptWords());
  /** The answers behind More are shown. */
  let moreOpen = $state(false);

  /** The words kept to go with a deny, where any are. */
  function keptWords(): string {
    return answers.denyWords?.(request.request) ?? "";
  }

  /** The deny those words are for. */
  function keptDeny(): PermissionOffer | null {
    if (request.asked.type !== "permissionAsked" || keptWords() === "") return null;
    return request.asked.choices.find((offer) => offer.choice === "deny" && offer.message) ?? null;
  }

  /** The request's own draft, for a question. */
  function draftOf() {
    return request.asked.type === "questionAsked" ? answers.draft(request.request) : null;
  }

  /** A command of several lines is shown whole from the start, so no line
      of it is out of sight when the choice is made. */
  function opensWhole(): boolean {
    const asked = request.asked;
    const command = (asked.type === "permissionAsked" ? (asked.input as Record<string, unknown> | null) : null)?.command;
    return typeof command === "string" && command.includes("\n");
  }

  /** Whether a change stands open from the start. */
  function drawnOpen(): boolean {
    return touch;
  }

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
    if (request.answering || !armed) return;
    if (offer.message && offer.choice === "deny" && denying === null) {
      denying = offer;
      void tick().then(() => element?.querySelector<HTMLInputElement>("[data-testid='deny-words']")?.focus());
      return;
    }
    answers.answer(request.request, offer.choice, offer.choice === "deny" ? words : undefined);
    onAnswered?.();
  }

  /** A page's answers: open it, which lets the server go on, or skip it. */
  function pageOffered(asked: Permission, page: string): AskChoice[] {
    return asked.choices
      .filter((offer) => offer.choice === "allow" || offer.choice === "deny")
      .map((offer) => ({
        id: offer.choice,
        label: offer.choice === "allow" ? "Open page" : "Skip",
        testid: `choice-${offer.choice}`,
        key: ANSWER_KEY[offer.choice],
        primary: offer.choice === "allow",
        title: pageMeans(offer.choice),
        run: () => {
          if (request.answering || !armed) return;
          if (offer.choice === "allow") answers.openPage(request.request, page);
          else answers.answer(request.request, "deny");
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

  function proposedCommand(asked: Permission): string | null {
    if (!asked.review || !asked.input || typeof asked.input !== "object") return null;
    const fields = asked.input as Record<string, unknown>;
    for (const key of ["command", "CommandLine", "commandLine", "cmd"]) {
      const value = fields[key];
      if (typeof value === "string") return value;
      if (Array.isArray(value) && value.every(arg => typeof arg === "string")) {
        return value.map(arg => /^[a-zA-Z0-9_@%+=:,./-]+$/.test(arg) ? arg : "'" + arg.replaceAll("'", "'\\''") + "'").join(" ");
      }
    }
    return null;
  }

  /** A permission's answers as the card shows them, in the order of their
      digits: those of this call first, and the rest behind More. */
  function offered(asked: Permission): AskChoice[] {
    const hide = !asked.conduct && asked.choices.some((offer) => !BEHIND.has(offer.choice));
    const inOrder = [...asked.choices].sort((one, other) => ANSWER_KEY[one.choice] - ANSWER_KEY[other.choice]);
    return inOrder.map((offer, at) => ({
      id: offer.choice,
      label: offer.label ?? choiceLabel(offer),
      testid: `choice-${offer.choice}`,
      key: ANSWER_KEY[offer.choice],
      primary: at === 0,
      more: hide && BEHIND.has(offer.choice),
      title: asked.conduct ? undefined : means(offer),
      scope: asked.conduct ? offer.remembers ?? undefined : undefined,
      run: () => choose(offer),
    }));
  }

  /** The answer the deny words are sent with. */
  let denySend = $derived<AskChoice[]>([
    { id: "deny", label: "Don't allow", testid: "deny-send", run: () => denying && choose(denying) },
    ...(touch ? [{ id: "back", label: "Back", testid: "deny-back", quiet: true, run: undeny }] : []),
  ]);

  /** Back from a deny's words to the choices, with the keyboard on the
      card, so no key allows the call that was being refused. */
  function undeny() {
    denying = null;
    if (touch) {
      words = "";
      answers.keepDenyWords?.(request.request, null);
    }
    element?.focus({ preventScroll: true });
  }

  /** What the answers on screen keep, one line each, for a screen with
      nothing to point at them with. */
  function kept(asked: Permission): { label: string; means: string }[] {
    return asked.choices
      .filter((offer) => offer.remembers !== null || offer.choice === "cancel")
      .filter((offer) => moreOpen || !BEHIND.has(offer.choice))
      .map((offer) => ({ label: choiceLabel(offer), means: means(offer) }));
  }

  /** What More shows, or that it hides them again once open. */
  function behindSaid(choices: AskChoice[]): string {
    if (moreOpen) return "Hides the answers More showed.";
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
      undeny();
    }
  }

  type Line = { kind: "add" | "del" | "ctx" | "head"; text: string };

  /** A long command whole, when the line holds only its first line or
      cuts it. */
  function wholeCommand(asked: Permission, shape: string | null): string | null {
    const command = (asked.input as Record<string, unknown> | null)?.command;
    if (touch || shape !== "command" || typeof command !== "string") return null;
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
      // The command stands whole on a phone's card, with what the agent
      // says of it under it.
      const about = (input as Record<string, unknown>).description;
      if (
        touch &&
        what.shape === "command" &&
        what.lead.length === 1 &&
        keys.every((key) => key === "command" || (key === "description" && about === asked.description && !long(String(about))))
      )
        return null;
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
  let shown = $state(opensWhole());
  let showChange = $state(drawnOpen());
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

  const KINDS = ["outside", "unknown"] as const;

  /** A command's first line, and how many lines follow it. */
  function lines(command: string): { first: string; rest: number } {
    const all = command.split("\n");
    return { first: all[0], rest: all.length - 1 };
  }
  // ---- questions ----

  /** Per question, the options picked or the user's own words, never both:
      those the question's session keeps for it while it waits. */
  const draft = draftOf();
  let picked = $state<string[][]>(draft?.picked ?? []);
  let own = $state<string[]>(draft?.own ?? []);
  // svelte-ignore state_referenced_locally
  const made = request.asked;
  onDestroy(() => {
    // The request may be another by now, so its secrets are told by the one
    // the card was made for.
    if (touch && made.type === "questionAsked") {
      made.questions.forEach((question, at) => { if (question.secret) { own[at] = ""; picked[at] = []; } });
    }
  });

  /** One question with one option to pick, that must be answered, is
      answered by picking it; the rest are picked first and sent together. */
  function direct(questions: Question["questions"]): boolean {
    return (
      !touch &&
      questions.length === 1 &&
      !questions[0].multiple &&
      !questions[0].optional &&
      questions[0].options.length > 0
    );
  }

  /** Picks an option, or takes it back: any of several, and the one of an
      optional question, which may be left with none. */
  function pick(at: number, label: string, questions: Question["questions"]) {
    if (request.answering || !armed) return;
    if (direct(questions)) {
      answers.reply(request.request, [[label]]);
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
    answers.keepDraft(request.request, questions, { picked, own });
  }

  /** Words of the user's own answer in place of the options, so a field
      that holds any leaves none of its question's picked. */
  function typed(at: number, e: Event, questions: Question["questions"]) {
    const value = (e.currentTarget as HTMLInputElement).value;
    own[at] = value;
    if (value.trim() !== "") picked[at] = [];
    answers.keepDraft(request.request, questions, { picked, own });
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
  function gathered(questions: Question["questions"]): string[][] | null {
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
              disabled: gathered(questions) === null,
              title: waitingOn(questions),
              run: () => send(questions),
            },
          ]
        : []),
      { id: "skip", label: "Skip", testid: "question-decline", quiet: true, run: decline },
    ];
  }

  function send(questions: Question["questions"]) {
    if (request.answering || !armed) return;
    const given = gathered(questions);
    if (given === null) return;
    answers.reply(request.request, given);
    onAnswered?.();
  }

  function decline() {
    if (request.answering || !armed) return;
    answers.reply(request.request, null);
    onAnswered?.();
  }

  function onQuestionKey(e: KeyboardEvent, questions: Question["questions"]) {
    if (e.key !== "Enter" || e.shiftKey || e.isComposing) return;
    const target = e.target as HTMLElement;
    if (target.tagName === "BUTTON") return;
    e.preventDefault();
    send(questions);
  }

  /** A digit picks the option it counts to. */
  function onOptionDigit(e: KeyboardEvent, items: HTMLButtonElement[]): boolean {
    if (!/^[1-9]$/.test(e.key) || e.metaKey || e.ctrlKey || e.altKey) return false;
    const item = items[Number(e.key) - 1];
    if (item !== undefined) {
      e.preventDefault();
      // A held digit picks once.
      if (!e.repeat) item.click();
    }
    return true;
  }

  /** While the card itself has the keyboard a digit picks an option where
      one question is asked; of several it would not say which it answers.
      A key pressed further in may have sent the answer and taken the
      request away, so the request is read only for the card's own keys. */
  function onQuestionCardKey(e: KeyboardEvent) {
    if (e.target !== element || e.isComposing) return;
    if (request.asked.type !== "questionAsked" || request.asked.questions.length !== 1) return;
    onOptionDigit(e, [...(element?.querySelectorAll<HTMLButtonElement>("[data-option]") ?? [])]);
  }

  function onOptionsKey(e: KeyboardEvent) {
    const group = (e.currentTarget as HTMLElement).querySelectorAll<HTMLButtonElement>("[data-option]");
    const items = [...group];
    if (onOptionDigit(e, items)) return;
    if (!["ArrowDown", "ArrowUp", "ArrowLeft", "ArrowRight"].includes(e.key)) return;
    const at = items.indexOf(document.activeElement as HTMLButtonElement);
    const step = e.key === "ArrowDown" || e.key === "ArrowRight" ? 1 : -1;
    e.preventDefault();
    items[(at + step + items.length) % items.length]?.focus();
  }

</script>

{#if request.asked.type === "permissionAsked" && request.asked.page !== undefined}
  {const asked = $derived(request.asked)}
  {const page = $derived(request.asked.page)}
  {const server = $derived(asked.tool.trim())}
  {const choices = $derived(pageOffered(asked, page))}
  {#snippet pageLine()}{@render asking(asked.parent)} asks you to open a page for {#if server === ""}an MCP server{:else}the <b
        ><Plain text={cut(server)} /></b
      >{@render cutOff(server)} MCP server{/if}{/snippet}
  {#snippet pageSaid()}{#if note?.instead}<Plain text={note.text} />{:else}{pageMeans(pointed ?? "allow")}{/if}{/snippet}
  {#snippet pageWords()}<Plain text={cut(asked.description ?? "")} />{@render cutOff(asked.description ?? "")}{/snippet}
  {#snippet pageAnswers()}
    <AskChoices {choices} armed={takes(request)} bind:pointed bind:note label="Answers" describedby="means-{id}" />
  {/snippet}
  <AskCard
    bind:element
    role="group"
    aria-label="{askerLabel(asked.parent)} is waiting for you"
    scroll={touch}
    data-testid="permission-dock"
    data-page="true"
    data-asker={who === null ? "own" : "started"}
    what={pageLine}
    {aside}
    thing={asked.description ? pageWords : undefined}
    thingTestid="page-words"
    actions={pageAnswers}
    means={pageSaid}
    meansId="means-{id}"
    error={request.error}
  >
    <div class="page-at">
      <p class="page-url exact" data-testid="page-url"><Plain text={page} /></p>
      <p class="page-host">{@render leadsTo(page)}</p>
    </div>
  </AskCard>
{:else if request.asked.type === "permissionAsked" && request.asked.conduct}
  {const asked = $derived(request.asked)}
  {const question = $derived(request.asked.conduct)}
  {const caller = $derived(question.caller ?? "")}
  {#snippet prompt()}<Plain text={question.prompt} />{/snippet}
  {#snippet noted()}<Plain text={note?.text ?? ""} />{/snippet}
  <AskCard bind:element role="group" aria-label={question.title}
    class="conduct" data-testid="conduct-dock" {aside} error={request.error}
    thing={question.prompt ? prompt : undefined} thingTestid="conduct-prompt" means={note === null ? undefined : noted}>
    {#snippet what()}{#if caller}<b title={caller}><Plain text={caller} /></b>{/if}<Plain text={question.title.slice(caller.length)} />{/snippet}
    {#snippet fact()}<Plain text={question.fact} />{/snippet}
    {#snippet actions()}<AskChoices choices={offered(asked)} armed={takes(request)} bind:note label="Answers" />{/snippet}
  </AskCard>
{:else if request.asked.type === "permissionAsked"}
  {const asked = $derived(request.asked)}
  {const what = $derived(asks(asked, asked.call === null ? null : conversation.call(asked.call)))}
  {const proposal = $derived(proposedCommand(asked))}
  {const command = $derived(proposal === null ? wholeCommand(asked, what.shape) : null)}
  {const lines_ = $derived(change(asked))}
  {const full = $derived(whole(asked, what))}
  {const away = $derived(outside(asked))}
  {const headAway = $derived(what.shape === "path" && what.object !== null && where(asked, what.object).where !== "inside")}
  {const cutHead = $derived(what.object !== null && what.shape !== "command" && !touch && long(what.object))}
  {const choices = $derived(offered(asked))}
  {const pointedOffer = $derived(asked.choices.find((offer) => offer.choice === pointed) ?? asked.choices.find((offer) => offer.choice === choices[0]?.id))}
  {#snippet policyLine()}{#if asked.review}
    <span class="policy-label" data-testid="policy-label">{asked.review.modeLabel}{asked.review.mode === "askFirst" ? "" : " asks"} · {effect[asked.review.rule]}</span>
    {#if proposal !== null}Allow {asked.review.harness} to run this command?{:else}{@render permissionLine()}{/if}
  {/if}{/snippet}
  {#snippet proposed()}<span class="exact" data-testid="policy-command"><Plain text={proposal ?? ""} /></span>{/snippet}
  {#snippet permissionLine()}{@render asking(asked.parent)} wants to {@render pieces(what.lead)}{#if what.object === null}{#if what.tail}{" "}{what.tail}{/if}{@render awayCount(away, headAway)}{@render truncated()}{/if}{/snippet}
  {#snippet permissionObject()}{#if what.object !== null && touch}{#if headAway}<span class="warn" data-testid="permission-outside"
            >{AWAY[where(asked, what.object).where as "outside" | "unknown"]}</span
          >{" "}{/if}{#if what.quoted}“<Plain text={what.object} />”{:else}<code class="exact"
            ><Plain text={what.shape === "path" ? where(asked, what.object).text : what.object} /></code
          >{/if}{#if what.shape !== "command" && what.shape !== "path" && !what.quoted}{@render leadsTo(what.object)}{/if}{#if what.tail}<span class="tail"
            >{" "}{what.tail}</span
          >{/if}{@render awayCount(away, headAway)}{@render truncated()}{:else if what.object !== null}{#if what.quoted}“<Plain text={cut(what.object)} />”{@render cutOff(what.object)}{:else if what.shape === "command"}{const parts = $derived(lines(what.object))}<code
          class="exact"><Plain text={cut(parts.first)} /></code
        >{@render cutOff(parts.first)}{#if parts.rest > 0}<span class="also" data-testid="permission-more-lines"
            >{" "}and {parts.rest} more {parts.rest === 1 ? "line" : "lines"}</span
          >{/if}{:else if what.shape === "path"}{const at = $derived(where(asked, what.object))}{#if at.where !== "inside"}<span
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
          oninput={() => answers.keepDenyWords?.(request.request, words)}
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
        armed={takes(request)}
        bind:pointed
        bind:open={moreOpen}
        bind:note
        label="Answers"
        describedby="means-{id}"
      />
    {/if}
  {/snippet}
  {#snippet permissionSaid()}{#if note?.instead}<Plain text={note.text} />{:else}{#if touch}{#each kept(asked) as each (each.label)}<span class="keeps" data-testid="choice-keeps"
          ><b>{each.label}</b>: <Plain text={each.means} /></span
        >{/each}{:else if pointed === "more"}{behindSaid(choices)}{:else if pointedOffer !== undefined}{#if who === null || whoName === null}<Plain text={choiceMeans(pointedOffer)} />{:else}{const said = $derived(choiceMeansIn(pointedOffer, whoName, who.where))}<Plain text={said.join("")} />{/if}{/if}{#if note !== null}{" "}{note.text}{/if}{/if}{/snippet}
  <AskCard
    bind:element
    role="group"
    aria-label="{askerLabel(asked.parent)} is waiting for you"
    scroll={touch}
    data-testid="permission-dock"
    data-asker={who === null ? "own" : "started"}
    data-restarted={asked.beforeRestart === true ? "" : undefined}
    what={asked.review ? policyLine : permissionLine}
    {aside}
    fact={asked.beforeRestart === true ? restartedLine : undefined}
    thing={proposal !== null ? proposed : what.object !== null ? permissionObject : undefined}
    code={proposal !== null || !what.quoted}
    thingTestid="permission-object"
    actions={permissionAnswers}
    means={denying === null && (!touch || note !== null || kept(asked).length > 0) ? permissionSaid : undefined}
    meansId="means-{id}"
    error={request.error}
  >
    <!-- What the request holds scrolls under the thing asked; who asks and
         the choices stay in sight whatever it holds. The agent's own words
         stand after the paths outside the project, never before them. -->
    {#if asked.review || asked.readsOnly || away.some((each) => !(headAway && each.path === what.object)) || runsIn || asked.description || command !== null || cutHead || lines_ !== null || full !== null}
    <div class="body">
    {#if asked.review}
      <p class="policy-reason" data-testid="policy-reason"><Plain text={asked.review.reason} /></p>
      <p class="policy-context" data-testid="policy-context"><Plain
          text={[asked.review.project, asked.review.branch, asked.review.reviewed ? `Reviewer: ${reviewerModel(asked.review.reviewed)}` : "No model call"].filter(Boolean).join(" · ")}
        /></p>
    {:else if asked.readsOnly}
      <p class="reads-only" data-testid="permission-reads-only">
        <span class="lock"><Icon name="lock" size={12} /></span>This session reads only. Allowing this lets it change files.
      </p>
    {/if}
    {#each KINDS as kind (kind)}
      {const these = $derived(away.filter((each) => each.where === kind && !(headAway && each.path === what.object)))}
      {#if these.length > 0}
        <p class="away" data-testid="permission-outside-list">
          <span class="warn">{kind === "outside" ? "Outside the project:" : "Not plainly in the project:"}</span>
          {#each these as each, at (each.path)}{#if at > 0},{" "}{/if}<code class="exact"><Plain text={cut(each.path)} /></code
            >{/each}
        </p>
      {/if}
    {/each}
    {#if runsIn || (asked.description && (!asked.review || proposal === null))}
      <p class="description">{#if runsIn}<Plain text={runsIn} />{/if}{#if runsIn && asked.description}{" "}{/if}{#if asked.description}<Plain
            text={cut(asked.description)}
          />{@render cutOff(asked.description)}{/if}</p>
    {/if}
    {#if command !== null || cutHead || lines_ !== null || full !== null}
      <div class="folds">
        {#if command !== null}
          <button class="reveal" tabindex="0" onclick={() => (shown = !shown)} aria-expanded={shown} data-testid="permission-command">
            <span class={["chev", { open: shown }]}><Icon name="chev" size={11} /></span>{asked.truncated
              ? "The command as far as it came"
              : "The whole command"}
          </button>
        {/if}
        {#if cutHead}
          <button class="reveal" tabindex="0" onclick={() => (showLong = !showLong)} aria-expanded={showLong} data-testid="permission-long">
            <span class={["chev", { open: showLong }]}><Icon name="chev" size={11} /></span>{asked.truncated
              ? "As far as it came"
              : what.shape === "path"
                ? "The whole path"
                : "All of it"}
          </button>
        {/if}
        {#if lines_ !== null}
          <button class="reveal" tabindex="0" onclick={() => (showChange = !showChange)} aria-expanded={showChange} data-testid="permission-details">
            <span class={["chev", { open: showChange }]}><Icon name="chev" size={11} /></span>The change
          </button>
        {/if}
        {#if full !== null}
          <button class="reveal" tabindex="0" onclick={() => (showWhole = !showWhole)} aria-expanded={showWhole} data-testid="permission-whole">
            <span class={["chev", { open: showWhole }]}><Icon name="chev" size={11} /></span>{asked.truncated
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
  {const asked = $derived(request.asked)}
  {const questions = $derived(asked.questions)}
  {#snippet questionLine()}{@render asking(asked.parent)} asks{/snippet}
  {#snippet questionRestarted()}<span data-testid="ask-restarted">{restarted(asked)}</span>{/snippet}
  {#snippet questionAnswers()}
    {#if questionNote}<p class="question-note">{questionNote}</p>{/if}
    <AskChoices choices={replies(questions)} armed={takes(request)} />
  {/snippet}
  <AskCard
    bind:element
    role="group"
    aria-label="{askerLabel(asked.parent)} is waiting for you"
    onkeydown={onQuestionCardKey}
    data-testid="question-dock"
    data-asker={who === null ? "own" : "started"}
    data-restarted={asked.beforeRestart === true ? "" : undefined}
    what={questionLine}
    {aside}
    fact={asked.beforeRestart === true ? questionRestarted : undefined}
    actions={questionAnswers}
    error={request.error}
  >
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="asked body" onkeydown={(e) => onQuestionKey(e, questions)}>
      <!-- Why Send is dim, for those who cannot reach it while it is. -->
      <span class="why" id="send-why-{id}" data-testid="question-send-why">{offersSend(questions) ? (waitingOn(questions) ?? "") : ""}</span>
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
              {const now = $derived(direct(questions))}
              <div
                class="options"
                role={now ? "group" : question.multiple ? "group" : "radiogroup"}
                aria-label={question.optional ? `${markers(question.question)}, optional` : markers(question.question)}
                aria-describedby="send-why-{id}"
                onkeydown={onOptionsKey}
              >
                {#each question.options as option, index (option.label)}
                  {const on = $derived((picked[at] ?? []).includes(option.label))}
                  {#if now}
                    <button
                      class="option answer"
                      tabindex={index === 0 ? 0 : -1}
                      aria-disabled={takes(request) ? undefined : "true"}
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
                      class={["option", { on }]}
                      role={question.multiple ? "checkbox" : "radio"}
                      aria-checked={on}
                      tabindex={index === 0 ? 0 : -1}
                      aria-disabled={takes(request) ? undefined : "true"}
                      data-option
                      data-testid="question-option"
                      onclick={() => pick(at, option.label, questions)}
                    >
                      <span class={["box", { round: !question.multiple }]}>{#if on}<Icon name="check" size={10} />{/if}</span>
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
                aria-describedby="send-why-{id}"
                data-testid="question-secret"
              />
            {:else if question.other}
              <input
                bind:value={own[at]}
                oninput={(e) => typed(at, e, questions)}
                placeholder={question.options.length > 0 ? "Or answer in your own words" : "Your answer"}
                aria-label={question.optional ? `${markers(question.question)}, optional` : markers(question.question)}
                aria-describedby="send-why-{id}"
                data-testid="question-words"
              />
            {/if}
          </div>
        {/each}
      </div>
    </div>
  </AskCard>
{/if}

<!-- Where an address leads: the host it goes to, said on its own since its
     start can look like another; the host another reader of it would go to
     when that is another; and what in it could mislead, in the warning
     colour. -->
{#snippet leadsTo(text: string)}{const at = $derived(address(text))}{#if at !== null}<span data-testid="permission-host"
      >{" "}on <code class="exact"><Plain text={at.host} /></code></span
    >{#if at.other !== null}<span class="warn flow" data-testid="permission-host-other"
        >, or on <code class="exact"><Plain text={at.other} /></code> as some clients read it</span
      >{/if}{#if at.warnings.length > 0}<span class="warn flow" data-testid="permission-address-warn"
        >, and {at.warnings.join(" and ")}</span
      >{/if}{/if}{/snippet}

<!-- How many of a request's paths lie outside the project or not plainly
     in it, said on its line whenever the line itself does not already mark
     the one there is. -->
{#snippet awayCount(away: { where: "outside" | "unknown" }[], marked: boolean)}{const out = $derived(away.filter((each) => each.where === "outside").length)}{const unsure = $derived(away.length - out)}{#if away.length > (marked ? 1 : 0)}<span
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
  .policy-label { display: block; color: var(--accent); font-size: var(--conv-meta); margin-bottom: 4px; }
  .policy-reason, .policy-context { margin: 0 0 0 var(--indent); color: var(--ink-2); }
  .policy-context { font-size: var(--conv-meta); }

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

  /* It gives way to the answers, down to a line of it, or a few where there
     is more to read or to answer in it. */
  .body {
    flex: 0 1 auto;
    min-height: calc(1lh - 4px);
    overflow: auto;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .body.asked,
  .body:has(> .details) {
    min-height: 3lh;
  }

  .body:empty {
    display: none;
  }

  /* The step a started session runs for, before its name. */
  .steptag {
    display: inline-block;
    margin-right: 7px;
    padding: 0 6px;
    border-radius: var(--radius-tag);
    background: var(--accent-soft);
    color: var(--accent);
    font-size: calc(var(--label-size) * var(--text-scale, 1));
    line-height: calc(17px * var(--text-scale, 1));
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

  .keeps {
    display: block;
  }

  .keeps b {
    font-weight: 500;
    color: var(--ink);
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

  .question-note { margin: 0 0 8px; font-size: calc(13px * var(--text-scale, 1)); color: var(--ink-2); }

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
    font-size: calc(var(--label-size) * var(--text-scale, 1));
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
    font-size: calc(var(--label-size) * var(--text-scale, 1));
    line-height: calc(17px * var(--text-scale, 1));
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
    height: calc(30px * max(1, var(--text-scale, 1)));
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
</style>
