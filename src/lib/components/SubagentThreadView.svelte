<script lang="ts">
  /**
   * A subagent's own conversation, in its session's conversation's place:
   * what its agent asked it, then its work and its answer, read from the
   * agent's records and read again while it runs. It takes no messages:
   * its agent directs it, and the user writes to the session that started
   * it, which the line in the composer's place leads back to, as Esc does.
   */
  import { untrack } from "svelte";
  import { dirFor } from "$lib/accounts.svelte";
  import Thread from "$lib/components/conversation/Thread.svelte";
  import { Conversation } from "$lib/conversation.svelte";
  import { core } from "$lib/core";
  import { harnessLabel } from "$lib/harness.svelte";
  import { linkOf } from "$lib/integrated.svelte";
  import { layout, overlayHoldsKeyboard } from "$lib/layout.svelte";
  import { shownName, type Session } from "$lib/sessions.svelte";
  import { subagentsOf } from "$lib/subagents";
  import { closeSubagentThread, type OpenThread } from "$lib/subagentThread.svelte";
  import Plain from "$lib/components/conversation/Plain.svelte";

  let { session, open }: { session: Session; open: OpenThread } = $props();

  /** How often the conversation is read again while the subagent runs. */
  const READ_AGAIN_MS = 4000;

  let conversation = $state(new Conversation());
  /** The last read failed, with why where the read said. */
  let failed = $state<string | null>(null);
  let read = $state(false);

  /** The subagent as its session's conversation has it now: null once it
      has left the rows. */
  let subagent = $derived.by(() => {
    const link = linkOf(session.key);
    return link === null ? null : (subagentsOf(link.conversation).find((one) => one.call === open.call) ?? null);
  });
  let running = $derived(subagent?.state === "running" || subagent?.state === "asking");
  let parent = $derived(shownName(session));

  async function readIt(thread: string) {
    try {
      const history = await core().integratedHistory({
        agent: session.agent,
        project: session.project,
        cwd: session.startIn ?? undefined,
        session: thread,
        configDir: dirFor(session.account, session.agent),
      });
      if (thread !== open.thread) return;
      const next = new Conversation();
      next.lay(history ?? { items: [], cut: false }, null);
      conversation = next;
      failed = null;
    } catch (error) {
      if (thread !== open.thread) return;
      failed = typeof error === "string" ? error : error instanceof Error ? error.message : "";
    }
    read = true;
  }

  // Read when it opens, and again while the subagent runs and once more
  // as it stops.
  $effect(() => {
    const thread = open.thread;
    const again = running;
    untrack(() => void readIt(thread));
    if (!again) return;
    const timer = setInterval(() => void readIt(thread), READ_AGAIN_MS);
    return () => clearInterval(timer);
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

<div class="sub-thread" data-testid="subagent-thread" data-thread={open.thread}>
  <Thread
    {conversation}
    root={session.cwd ?? session.project}
    {intro}
    agent={harnessLabel(session.agent)}
    sender={() => ({ id: null, name: parent, key: null, asked: true })}
  />
  <div class="foot">
    <div class="held" data-testid="subagent-thread-held">
      <p>Runs for <b><Plain text={parent} /></b>, which {harnessLabel(session.agent)} directs. Write to it there.</p>
      <button class="btn" onclick={closeSubagentThread} title="Back to {parent}" data-testid="subagent-thread-back"
        ><span class="btn-words">{"Back to "}<Plain text={parent} /></span></button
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
    --conv-size: 13.5px;
    --conv-small: var(--row-size);
    --conv-meta: var(--meta-size);
    --conv-fine: calc(var(--meta-size) - 0.5px);
    --conv-measure: 140ch;
  }
  .sub-thread > :global(*) {
    --conv-gutter: clamp(24px, 2.5%, 48px);
    --conv-wide: calc((100% - 520px) * 1000);
  }
  :global(:root:not([data-look="modern"])) .sub-thread {
    --conv-size: 12.5px;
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
    height: 26px;
    padding: 0 11px;
    border: 0;
    border-radius: var(--radius);
    background: var(--surface);
    box-shadow: inset 0 0 0 1px var(--rule-strong);
    font: 500 12px var(--chrome);
    letter-spacing: var(--label-track-tight);
    text-transform: var(--label-case);
    color: var(--ink);
    cursor: pointer;
    white-space: nowrap;
    max-width: 40%;
  }
  .btn-words {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .btn:hover {
    background: color-mix(in srgb, var(--ink) 6%, transparent);
  }
</style>
