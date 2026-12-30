<script lang="ts">
  /**
   * A subagent's own conversation, in its session's conversation's place:
   * what its agent asked it, then its work and its answer, read from the
   * agent's records and read again while it runs. It takes no messages:
   * its agent directs it, and the user writes to the session that started
   * it, which the line in the composer's place leads back to, as Esc does.
   */
  import { tick, untrack } from "svelte";
  import { loginUnread, readLoginStore, sessionDir } from "$lib/logins.svelte";
  import Thread from "$lib/components/conversation/Thread.svelte";
  import { Conversation } from "$lib/conversation.svelte";
  import { core } from "$lib/core";
  import { harnessLabel } from "$lib/harness.svelte";
  import { linkOf } from "$lib/integrated.svelte";
  import { agentVisible, layout, overlayHoldsKeyboard } from "$lib/layout.svelte";
  import { shownName, type Session } from "$lib/sessions.svelte";
  import { subagentsOf } from "$lib/subagents";
  import { closeSubagentThread, threadReader, type OpenThread } from "$lib/subagentThread.svelte";
  import Plain from "$lib/components/conversation/Plain.svelte";

  let { session, open }: { session: Session; open: OpenThread } = $props();

  /** How often the conversation is read again while the subagent runs. */
  const READ_AGAIN_MS = 4000;

  let conversation = $state(new Conversation());
  /** The last read failed, with why where the read said. */
  let failed = $state<string | null>(null);
  let read = $state(false);

  /** The runs the session's conversation has for this subagent's thread
      now, the one that started it and the later ones that set it working
      again; none once they have left the rows. */
  let runs = $derived.by(() => {
    const link = linkOf(session.key);
    return link === null
      ? []
      : subagentsOf(link.conversation).filter((one) => one.thread === open.thread || one.call === open.call);
  });
  let running = $derived(runs.some((one) => one.state === "running" || one.state === "asking"));
  let parent = $derived(shownName(session));

  const reader = threadReader(
    async (thread) => {
      if (loginUnread(session)) await readLoginStore(session.project);
      return core().integratedHistory({
        agent: session.agent,
        project: session.project,
        cwd: session.startIn ?? undefined,
        session: thread,
        configDir: sessionDir(session),
      });
    },
    (outcome) => {
      if (outcome.ok) {
        const next = new Conversation();
        next.lay(outcome.value ?? { items: [], cut: false }, null);
        conversation = next;
        failed = null;
      } else {
        const error = outcome.error;
        failed = typeof error === "string" ? error : error instanceof Error ? error.message : "";
      }
      read = true;
    },
  );
  $effect(() => () => reader.dispose());

  // Read when it opens, and again while the subagent runs and once more
  // as it stops, that read waiting for any out now so no older snapshot
  // lands after it.
  let wasRunning = false;
  $effect(() => {
    const thread = open.thread;
    const again = running;
    const stopped = wasRunning && !again;
    wasRunning = again;
    untrack(() => reader.request(thread, stopped || !again));
    if (!again) return;
    const timer = setInterval(() => reader.request(thread), READ_AGAIN_MS);
    return () => clearInterval(timer);
  });

  let root = $state<HTMLDivElement | null>(null);

  // The keyboard is in the conversation from the moment it opens, and
  // goes back to the session's composer when it closes with the keyboard
  // still in it.
  $effect(() => {
    const view = root;
    if (view === null) return;
    untrack(() => view.focus({ preventScroll: true }));
    return () => {
      const owner = document.activeElement;
      if (owner !== null && owner !== document.body && !view.contains(owner)) return;
      const key = session.key;
      void tick().then(() =>
        document
          .querySelector<HTMLElement>(`[data-session="${CSS.escape(key)}"] [data-testid='composer-input']`)
          ?.focus(),
      );
    };
  });

  // Esc goes back to the session, from anywhere in the agent pane but a
  // field or an overlay that holds the keyboard.
  $effect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented || layout.focus !== "agent" || overlayHoldsKeyboard()) return;
      const target = e.target as HTMLElement | null;
      if (target?.closest("input, textarea, [contenteditable='true']")) return;
      e.preventDefault();
      closeSubagentThread();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  let intro = $derived(
    !read
      ? "Reading its conversation…"
      : failed !== null
        ? `Its conversation could not be read.${failed ? ` ${failed}.` : ""}`
        : "Nothing of its conversation is kept yet.",
  );
</script>

<div class="sub-thread" bind:this={root} tabindex="-1" data-testid="subagent-thread" data-thread={open.thread}>
  <Thread
    {conversation}
    root={session.cwd ?? session.project}
    {intro}
    agent={harnessLabel(session.agent)}
    inView={agentVisible()}
    sender={() => ({ id: null, name: parent, key: null, asked: true })}
  />
  <div class="foot">
    <div class="held" data-testid="subagent-thread-held">
      <p>
        Runs for <b class="name" title={parent} data-testid="subagent-thread-parent"><Plain text={parent} /></b>, which
        {harnessLabel(session.agent)} directs. Write to it there.
      </p>
      <button class="btn" onclick={closeSubagentThread} title="Back to {parent}" data-testid="subagent-thread-back"
        ><span class="lead">Back to</span><span class="name"><Plain text={parent} /></span></button
      >
    </div>
  </div>
</div>

<style>
  .sub-thread {
    position: absolute;
    inset: 0;
    z-index: 1;
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    background: var(--clear-surface);
    font-family: var(--chrome);
    color: var(--ink);
    --conv-size: calc(13.5px * var(--text-scale, 1));
    --conv-small: calc(var(--row-size) * var(--text-scale, 1));
    --conv-meta: calc(var(--meta-size) * var(--text-scale, 1));
    --conv-fine: calc((var(--meta-size) - 0.5px) * var(--text-scale, 1));
    --conv-measure: 140ch;
  }
  .sub-thread:focus {
    outline: none;
  }
  .sub-thread > :global(*) {
    --conv-gutter: clamp(24px, 2.5%, 48px);
    --conv-wide: calc((100% - 520px) * 1000);
  }
  :global(:root:not([data-look="modern"])) .sub-thread {
    --conv-size: calc(12.5px * var(--text-scale, 1));
  }
  .foot {
    flex: none;
    padding: 0 max(14px, min(var(--conv-gutter), var(--conv-wide))) 14px;
  }
  .held {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 9px 10px 9px 14px;
    border-radius: calc(var(--radius) * 2);
    background: var(--surface-2);
    box-shadow: inset 0 0 0 1px var(--divider, var(--rule));
    font-size: var(--conv-small);
    color: var(--ink-2);
  }
  .held p {
    flex: 1;
    min-width: 0;
    margin: 0;
  }
  .held b {
    font-weight: 500;
    color: var(--ink);
  }
  .btn {
    flex: none;
    display: inline-flex;
    align-items: center;
    height: calc(26px * max(1, var(--text-scale, 1)));
    padding: 0 11px;
    border: 0;
    border-radius: var(--radius);
    background: var(--surface);
    box-shadow: inset 0 0 0 1px var(--rule-strong);
    font: 500 calc(12px * var(--text-scale, 1)) var(--chrome);
    letter-spacing: var(--label-track-tight);
    text-transform: var(--label-case);
    color: var(--ink);
    cursor: pointer;
    white-space: nowrap;
    max-width: 50%;
  }
  .btn {
    gap: 0.3em;
  }
  .lead {
    flex: none;
  }
  .name {
    min-width: 0;
    max-width: 22ch;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .held b.name {
    display: inline-block;
    vertical-align: bottom;
  }
  .btn:hover {
    background: color-mix(in srgb, var(--ink) 6%, transparent);
  }
</style>
