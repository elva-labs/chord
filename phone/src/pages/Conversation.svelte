<script lang="ts">
  /**
   * A session's conversation, pushed over the list: its top bar, with the
   * way back, the session's name, and its project, machine and agent; then
   * the conversation in a card that wears the accent along its top, drawn
   * by the desktop's own thread, and at its foot the composer, or what the
   * agent waits on in its place.
   *
   * A session on a machine that is away says it opens when the machine is
   * back; one that runs in a terminal is read on the desktop. What only a
   * window on the machine can settle says to answer it there.
   *
   * The conversation stays followed while the app is locked over it, and
   * catches up once the screen is back.
   */
  import Icon from "$lib/components/conversation/Icon.svelte";
  import RequestCard from "$lib/components/conversation/RequestCard.svelte";
  import Thread from "$lib/components/conversation/Thread.svelte";
  import type { Message } from "$lib/conversation.svelte";
  import type { RequestAnswers } from "$lib/requestAsk";
  import Composer from "../components/Composer.svelte";
  import { outboxOf } from "../outbox.svelte";
  import { phone } from "../phone";
  import { back } from "../route.svelte";
  import { following, machineName } from "../sessions.svelte";
  import { onlyOnTheMachine, talkFor, type Talk } from "../talk.svelte";

  let { machine, token }: { machine: string; token: string } = $props();

  const session = $derived(following.list?.sessions.find((s) => s.machine === machine && s.token === token));
  const where = $derived(following.list?.machines.find((m) => m.device === machine));
  const place = $derived(machineName(where));
  /** The machine tells this session over its connection. */
  const reachable = $derived(where?.follows === "held" && session?.held === true);
  const terminal = $derived(session?.terminal === true);

  /** What the agent is called, and the product it is, by its harness. */
  const HARNESSES: Record<string, { agent: string; product: string }> = {
    "claude-code": { agent: "Claude", product: "Claude Code" },
    codex: { agent: "Codex", product: "Codex" },
  };
  const harness = $derived(session?.harness == null ? null : (HARNESSES[session.harness] ?? { agent: session.harness, product: session.harness }));
  const agent = $derived(harness?.agent ?? "the agent");

  let talk = $state<Talk | null>(null);

  // The conversation is followed once its machine can tell it, and kept
  // through a drop of the connection.
  $effect(() => {
    if (talk === null && reachable && !terminal) talk = talkFor(phone(), machine, token);
  });

  const conversation = $derived(talk?.conversation ?? null);

  // Reading the session here marks it read on its machine, as far as its
  // last turn.
  $effect(() => {
    if (talk === null || talk.phase !== "open" || session === undefined || !session.unread) return;
    talk.markRead(session.lastTurn);
  });

  /** What is written to this session and not sent, kept apart from the
      screen so a lock or a way back to the list loses none of it. */
  const outbox = $derived(outboxOf(machine, token));

  const queued = $derived(conversation?.waiting.filter((message) => message.state === "queued") ?? []);
  const waiting = $derived({
    sendNow: () => void talk?.sendNow().catch(() => {}),
    // One the agent took already stays in the thread.
    takeBack: (message: Message) => void talk?.takeBack(message).catch(() => {}),
    line:
      conversation !== null && conversation.open.length > 0
        ? "Waits for the turn. Answer the request below to send it now"
        : "Waiting for the agent to finish what it is doing",
    canSend: queued.length > 0,
    canTake: true,
    title: `Adds ${queued.length > 1 ? `the ${queued.length} waiting messages` : "this"} to the running turn`,
    takeTitle: "Takes it back into the composer",
    takeChord: "",
  });

  /** What waits on the user, the first of it, shown in the composer's place. */
  const asked = $derived(conversation?.open[0] ?? null);
  const onlyThere = $derived(conversation !== null && onlyOnTheMachine(conversation));

  /** Answering is not the phone's yet: the card is shown for what it asks. */
  const unanswered: RequestAnswers = {
    answer() {},
    openPage() {},
    reply() {},
    draft: () => ({ picked: [], own: [] }),
    keepDraft() {},
  };

  /** Why nothing can be sent now, where nothing can. */
  const off = $derived(talk?.starting ? "Starting the session again" : null);
</script>

<main class="conversation" data-testid="conversation" data-token={token}>
  <header class="top">
    <button class="ib" aria-label="Back" data-testid="back" onclick={back}><Icon name="up" size={20} /></button>
    <span class="tt">
      <b dir="auto" data-testid="conversation-title">{session?.title ?? harness?.product ?? "Session"}</b>
      <small>{[session?.projectName, place, harness?.product].filter(Boolean).join(" · ")}</small>
    </span>
  </header>

  {#if session === undefined}
    <div class="card plain"><p class="line" data-testid="conversation-gone">This session is no longer on {place}.</p></div>
  {:else if terminal}
    <div class="card plain"><p class="line" data-testid="conversation-terminal">Runs in a terminal on {place}. Read it on the desktop.</p></div>
  {:else if talk === null}
    <div class="card plain"><p class="line" data-testid="conversation-away">Opens when {place} is back.</p></div>
  {:else if talk.phase === "failed"}
    <div class="card plain">
      <p class="line" data-testid="conversation-failed">{talk.why}</p>
      <button class="again" data-testid="conversation-again" onclick={() => void talk?.retry()}>Try again</button>
    </div>
  {:else if conversation !== null}
    <div class="card" data-testid="conversation-card" data-phase={talk.phase}>
      {#if talk.phase === "reading"}
        <p class="line quiet" data-testid="conversation-reading">Reading the conversation…</p>
      {:else}
        <Thread
          {conversation}
          stalled={!reachable}
          root={session.project}
          intro={null}
          {agent}
          onPutBack={(message) => talk?.putBack(message)}
          {waiting}
        />
      {/if}
      {#if !reachable}
        <p class="note" data-testid="conversation-stalled">{place} is away. The conversation goes on when it is back.</p>
      {:else if asked !== null && onlyThere}
        <div class="dock">
          <div class="ask" data-testid="answer-there">
            <span class="ring"></span>
            <p><b>{agent}</b> waits on something only a window on {place} can settle. Answer on {place}.</p>
          </div>
        </div>
      {:else if asked !== null}
        <div class="dock" data-testid="conversation-ask">
          <RequestCard request={asked} {conversation} {agent} who={null} root={session.project} armed={false} id="phone-ask" answers={unanswered} />
          <p class="there" data-testid="answer-on-desktop">Answer this on {place}.</p>
        </div>
      {:else}
        <Composer
          {conversation}
          {agent}
          running={talk.running === true}
          {off}
          bind:text={outbox.text}
          bind:images={outbox.images}
          onSend={(said, attached) => void talk?.send(said, attached)}
          onConfigure={(change) => void talk?.configure(change)}
        />
      {/if}
      {#if talk.configureError !== null}
        <p class="note error" role="alert" data-testid="configure-error">{talk.configureError}</p>
      {/if}
    </div>
  {/if}
</main>

<style>
  .conversation {
    height: 100vh;
    height: 100dvh;
    display: flex;
    flex-direction: column;
    padding: var(--inset-top) var(--inset-right) calc(max(var(--inset-bottom), var(--inset-keyboard)) + 6px) var(--inset-left);
    background: var(--deep);
    color: var(--ink);
  }

  .top {
    flex: none;
    display: flex;
    align-items: center;
    gap: 4px;
    min-height: 60px;
    padding: 0 8px 0 6px;
  }

  .ib {
    flex: none;
    width: 40px;
    height: 40px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border: 0;
    border-radius: 50%;
    background: none;
    color: var(--ink);
  }

  .ib,
  .again,
  .card :global(.state .link) {
    position: relative;
  }

  /* Each takes presses over 48 pixels each way, however small it is
     drawn. */
  .ib::after,
  .again::after,
  .card :global(.state .link)::after {
    content: "";
    position: absolute;
    top: 50%;
    left: 50%;
    width: max(100%, 48px);
    height: 48px;
    translate: -50% -50%;
  }

  .card :global(.state .link) {
    display: inline-block;
  }

  .card :global(.state .acts) {
    margin-right: 0;
  }

  .card :global(.state .acts .link + .link) {
    margin-left: 12px;
  }

  /* What is written right to left reads so, each paragraph by its own
     first letters. */
  .card :global(.bubble p),
  .card :global(.md :is(p, li, h1, h2, h3, h4, h5, h6)) {
    unicode-bidi: plaintext;
    text-align: start;
  }

  .ib :global(svg) {
    transform: rotate(-90deg);
  }

  .tt {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }

  .tt b,
  .tt small {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .tt b {
    font-size: 17px;
    font-weight: 600;
    color: var(--accent);
  }

  .tt small {
    font-size: 12.5px;
    color: var(--ground-quiet);
  }

  .card {
    --conv-gutter: 16px;
    --conv-wide: 16px;
    --conv-measure: 140ch;
    flex: 1;
    min-height: 0;
    margin: 0 6px;
    display: flex;
    flex-direction: column;
    position: relative;
    overflow: hidden;
    border-radius: var(--card-radius);
    background: var(--card-bg);
    box-shadow: var(--card-cast), inset 0 2px 0 var(--accent);
  }

  .card.plain {
    box-shadow: var(--card-cast);
    justify-content: center;
    align-items: center;
    gap: 12px;
  }

  .line {
    margin: 0;
    padding: 0 24px;
    text-align: center;
    font-size: 15px;
    color: var(--ink-2);
  }

  .line.quiet {
    flex: 1;
    display: flex;
    align-items: center;
    justify-content: center;
    color: var(--quiet-ink);
  }

  .again {
    height: 38px;
    padding: 0 16px;
    border: 0;
    border-radius: var(--radius);
    background: var(--surface-2);
    color: var(--ink);
    font: inherit;
  }

  .note {
    flex: none;
    margin: 0 10px 10px;
    font-size: 13.5px;
    color: var(--ink-2);
  }

  .note.error {
    color: var(--del);
  }

  .dock {
    flex: none;
    max-height: 62%;
    margin: 0 10px 10px;
    overflow-y: auto;
  }

  .there {
    margin: 8px 4px 0;
    font-size: 13.5px;
    color: var(--ink-2);
  }

  .ask {
    display: flex;
    gap: 10px;
    align-items: baseline;
    padding: 14px 14px 12px;
    border-radius: 12px;
    background: var(--surface);
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--accent) 55%, var(--rule));
    color: var(--ink);
    font-size: 15px;
  }

  .ask p {
    margin: 0;
  }

  .ask b {
    font-weight: 600;
  }

  .ring {
    flex: none;
    align-self: flex-start;
    width: 9px;
    height: 9px;
    margin-top: 6px;
    border-radius: 50%;
    box-shadow: inset 0 0 0 1.75px var(--accent);
  }
</style>
