<script lang="ts">
  import { shownRequest } from "$lib/presence.svelte";
  import { byKey } from "$lib/sessions.svelte";
  import { onDestroy, tick, untrack } from "svelte";
  import type { Request } from "$lib/conversation.svelte";
  import { askerOf, dockedFor, folderOf, type Docked } from "$lib/docked.svelte";
  import { answer, keepQuestionDraft, openPage, questionDraft, reply } from "$lib/integrated.svelte";
  import { focusPane } from "$lib/layout.svelte";
  import { showCall } from "$lib/callShown.svelte";
  import { cut, leftOut, type RequestAnswers } from "$lib/requestAsk";
  import { goTo } from "$lib/workspace.svelte";
  import { shown as markers } from "$lib/thread";
  import AskCard from "$lib/components/AskCard.svelte";
  import AskChoices, { SETTLE } from "$lib/components/AskChoices.svelte";
  import ConductCard from "$lib/components/ConductCard.svelte";
  import SecretCard from "$lib/components/SecretCard.svelte";
  import Plain from "./Plain.svelte";
  import RequestCard from "./RequestCard.svelte";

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
   * whatever comes in meanwhile, and each takes no answer for a moment
   * after it comes on screen, so no key or click meant for what was there
   * before answers it.
   *
   * Each is drawn as every ask is. The choices are one stop for the
   * keyboard: the arrows move between them, each kind of answer has its own
   * digit, and the first is the one that remembers nothing. A permission's answers that
   * stand from now on, or stop the turn, wait behind More. The dock never
   * takes the keyboard by itself, so nothing typed for something else
   * answers it; Up from an empty composer reaches its first answer. The
   * keyboard is on an answer only where the arrows or Tab took it: a click,
   * an answer given and a request that goes by itself all leave it on the
   * card.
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

  $effect(() => {
    if (!active || off || !entry || (entry.kind !== "request" && entry.kind !== "terminal" && entry.kind !== "conduct")) return;
    if (entry.kind === "conduct" && !entry.ask.questionId) return;
    const owner = byKey(entry.key);
    if (!owner) return;
    const key = sessionKey;
    shownRequest.set(key, { token: owner.token, id: entry.kind === "request" ? entry.request.request : entry.kind === "conduct" ? entry.ask.questionId! : null });
    return () => { shownRequest.delete(key); };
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

  /** Whether the entry shown takes an answer yet: each one waits out the
      settle first once it comes on screen, by itself or with its session. */
  let armed = $state(false);
  let last: string | null = null;
  let settling: ReturnType<typeof setTimeout> | null = null;
  $effect(() => {
    const id = active ? (entry?.id ?? null) : null;
    untrack(() => {
      if (id !== null && id !== last) {
        armed = false;
        if (settling !== null) clearTimeout(settling);
        settling = setTimeout(() => {
          settling = null;
          armed = true;
        }, SETTLE);
      }
      last = id;
    });
  });
  onDestroy(() => {
    if (settling !== null) clearTimeout(settling);
  });

  /** Where the answers of a request on the dock go: to the session whose
      request it is. */
  function answersOf(key: string): RequestAnswers {
    return {
      answer: (request, choice, words) => answer(key, request, choice, words),
      openPage: (request, page) => openPage(key, request, page),
      reply: (request, given) => reply(key, request, given),
      draft: (request) => questionDraft(key, request),
      keepDraft: (request, questions, draft) => {
        const kept = questionDraft(key, request);
        kept.picked = draft.picked;
        kept.own = draft.own;
        keepQuestionDraft(key, request, questions);
      },
    };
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
  // had it: to the card of the ask that takes its place, else back to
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

  /** Puts the keyboard on the dock's first control. */
  export function focus() {
    dock?.querySelector<HTMLElement>("[data-choice], [data-option], input, textarea")?.focus();
  }

  /** Keeps the keyboard at the dock once an ask is answered or gone: on the
      card, so Space and Enter answer nothing the user did not go to. */
  export function stay() {
    dock?.focus({ preventScroll: true });
  }
</script>

<svelte:window onfocusin={onFocus} onpointermove={onPointerMove} />

<!-- Holds whichever entry is shown, and says while the user is at it. -->
<div
  class={["hold", { off }]}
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
    {#snippet terminalLine()}{@render asking()} wants a permission in its terminal{/snippet}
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
      testid={entry.ask.round !== null || entry.ask.remote?.kind === "round" || entry.ask.remote?.kind === "gate" ? "round-dock" : "conduct-ask"}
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
    <RequestCard
      request={entry.request}
      conversation={entry.conversation}
      {agent}
      {who}
      {root}
      {armed}
      id={sessionKey}
      answers={answersOf(entry.key)}
      aside={waiting}
      {onAnswered}
      bind:element={dock}
    />
  {/if}
  {/key}
{/if}
</div>

<!-- Who asks from a terminal: a session this one started, by its step and
     its name. -->
{#snippet asking()}{#if who === null}<b>{agent}</b>{:else}{#if who.step !== null}<span class="steptag" data-testid="dock-step"><Plain text={who.step} /></span
    >{/if}<b data-testid="dock-session"><Plain text={whoName ?? ""} /></b>{@render cutOff(who.name)}{/if}{/snippet}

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


<style>
  .hold {
    display: contents;
  }

  /* The card is drawn as every ask is, in the conversation's sizes and on
     its surface, and never taller than half the window or so, nor than the
     conversation has room for. A long command scrolls in its own block, so
     the answers stand in view under it; where they have no room even then,
     as with large text in a small window, the card scrolls to them. */
  .hold > :global(.ask-card) {
    --ask-surface: var(--clear-surface);
    --ask-size: var(--conv-small);
    --ask-what-size: var(--conv-small);
    --ask-fine: var(--conv-meta);
    --ask-scale: var(--text-scale, 1);
    flex: 0 1 auto;
    min-height: 90px;
    margin: 0 0 8px;
    max-height: 55vh;
    overflow: hidden auto;
  }

  .hold > :global(.ask-card > .thing) {
    max-height: min(9lh, 22vh);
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
    font-size: calc(var(--label-size) * var(--text-scale, 1));
    line-height: calc(17px * var(--text-scale, 1));
    vertical-align: 1px;
    letter-spacing: var(--label-track-fine);
    text-transform: var(--label-case);
  }

  /* Said in the warning colour, so it reads as a caution and not a link. */
  .warn {
    color: var(--del);
    white-space: nowrap;
  }

  .hold.off {
    opacity: 0.5;
  }
</style>
