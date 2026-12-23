<script lang="ts">
  /**
   * A session of this machine that went on on another machine, in its
   * conversation's place: its conversation as it was read when it left,
   * under a strip that says where and when it went on and offers to move
   * it here, and taking the newer work when the core did not take it
   * by itself. One whose record was deleted there cannot be moved: it is
   * started here once the user confirms it. Nothing runs behind it, and its
   * composer is off.
   */
  import ConfirmStrip from "$lib/components/ConfirmStrip.svelte";
  import MoveLine from "$lib/components/MoveLine.svelte";
  import Thread from "$lib/components/conversation/Thread.svelte";
  import InfoTip from "$lib/components/InfoTip.svelte";
  import { Conversation } from "$lib/conversation.svelte";
  import type { MovedAway } from "$lib/core";
  import { layEarlier } from "$lib/earlier";
  import { moveHere, moving } from "$lib/continuing.svelte";
  import { harnessLabel } from "$lib/harness.svelte";
  import {
    anywayDetail,
    movedAway,
    movedComposer,
    startHereAnyway,
    stripTip,
    stripTitle,
    takeNewerWork,
  } from "$lib/movedAway.svelte";
  import { machineName } from "$lib/elsewhere.svelte";
  import { canMoveHere } from "$lib/lastCopy.svelte";
  import { thereOf } from "$lib/sending.svelte";
  import { leftToStart, wake, type Session } from "$lib/sessions.svelte";

  let { session, moved }: { session: Session; moved: MovedAway } = $props();

  const conversation = new Conversation();
  $effect(() => {
    void layEarlier(session, conversation, null, 0);
  });

  /** The account's row of it on the other machine, which a move needs. */
  let there = $derived(thereOf(moved.token));
  let bringable = $derived(there !== null && canMoveHere(there));
  let taking = $derived(movedAway.taking === moved.token);
  let failed = $derived(movedAway.failed[moved.token] ?? null);
  let starting = $derived(movedAway.starting === moved.token);
  let confirming = $state(false);
  // With its record back it moves here as any other, so nothing is left to
  // confirm.
  $effect(() => {
    if (!moved.deleted) confirming = false;
  });

  async function startAnyway() {
    const { key } = session;
    confirming = false;
    if (!(await startHereAnyway(moved.token))) return;
    // A terminal whose run ended for the move starts on its conversation.
    leftToStart(key);
    wake(key);
  }

  let intro = $derived(
    conversation.earlier === "read"
      ? "No earlier messages were found for this session."
      : conversation.earlier === "unread"
        ? `Its conversation could not be read here.${conversation.earlierWhy ? ` ${conversation.earlierWhy}.` : ""}`
        : "Reading its conversation…",
  );
</script>

<div class="moved" data-testid="moved-away">
  <div class="top">
    <div class="strip" data-testid="moved-strip">
      <svg class="strip-ic" width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"
        ><path d="M2.5 8h9M8.5 4.5 12 8l-3.5 3.5" /></svg
      >
      <span class="said"
        ><b data-testid="moved-title">{stripTitle(moved)}</b><InfoTip
          text={stripTip(moved)}
          label="About {stripTitle(moved)}"
          size={13}
          testid="moved-info"
        /></span
      >
      <span class="sp"></span>
      {#if moved.offer}
        <button class="btn" onclick={() => void takeNewerWork(moved.token)} disabled={taking} data-testid="moved-take"
          >{taking ? "Taking the newer work…" : "Take the newer work"}</button
        >
      {/if}
      {#if moved.deleted}
        <button
          class="btn"
          onclick={() => (confirming = true)}
          disabled={confirming || starting}
          data-testid="moved-anyway">{starting ? "Starting here…" : "Start it here anyway"}</button
        >
      {:else}
        <button
          class="btn"
          onclick={() => void moveHere(moved.token)}
          disabled={!bringable || moving(moved.token)}
          title={bringable
            ? undefined
            : there === null
              ? "The account does not list it on another machine just now."
              : `Your account has no copy that reads here. It can move once ${machineName(there)} is back.`}
          data-testid="moved-bring-back">Move here</button
        >
      {/if}
    </div>
    {#if confirming}
      <div class="confirm">
        <ConfirmStrip
          question="Start it here anyway?"
          detail={anywayDetail(moved)}
          action="Start it here"
          onConfirm={() => void startAnyway()}
          onCancel={() => (confirming = false)}
          testid="moved-anyway-ask"
        />
      </div>
    {/if}
    {#if failed !== null}
      <p class="failed" role="alert" data-testid="moved-failed">{failed}</p>
    {/if}
  </div>
  <Thread {conversation} root={session.cwd ?? session.project} {intro} agent={harnessLabel(session.agent)} />
  <div class="foot">
    <MoveLine token={moved.token} />
    <div class="compose off" aria-disabled="true" data-testid="moved-composer">{movedComposer(moved)}</div>
  </div>
</div>

<style>
  .moved {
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
  .moved > :global(*) {
    --conv-gutter: clamp(24px, 2.5%, 48px);
    --conv-wide: calc((100% - 520px) * 1000);
  }
  :global(:root:not([data-look="modern"])) .moved {
    --conv-size: 12.5px;
  }
  .top {
    flex: none;
    padding: 14px max(14px, min(var(--conv-gutter), var(--conv-wide))) 0;
  }
  .strip {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    padding: 10px 12px;
    border-radius: var(--radius);
    background: color-mix(in srgb, var(--accent-soft) 60%, var(--surface));
    font-size: 12.5px;
    color: var(--ink-2);
  }
  :global(:root:not([data-look="modern"])) .strip {
    background: none;
    box-shadow: inset 0 0 0 1px var(--accent-soft);
  }
  .strip-ic {
    flex: none;
    margin-top: 6px;
    color: var(--accent);
  }
  .said {
    align-self: center;
  }
  .strip b {
    font-weight: 600;
    color: var(--ink);
  }
  .said :global(button) {
    margin-left: 6px;
    vertical-align: middle;
  }
  .sp {
    flex: 1;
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
  }
  .btn:hover:not(:disabled) {
    background: color-mix(in srgb, var(--ink) 6%, transparent);
  }
  .btn:disabled {
    cursor: default;
    opacity: 0.55;
  }
  .confirm {
    margin-top: 8px;
  }
  .failed {
    margin: 8px 2px 0;
    font-size: 12px;
    color: var(--del);
  }
  .foot {
    flex: none;
    padding: 0 max(14px, min(var(--conv-gutter), var(--conv-wide))) 14px;
  }
  .compose {
    height: 64px;
    padding: 10px 12px;
    border-radius: var(--radius);
    background: var(--surface-2);
    font-size: 13px;
    color: var(--ink-3);
  }
  .compose.off {
    opacity: 0.55;
  }
  :global(:root:not([data-look="modern"])) .compose {
    background: none;
    box-shadow: inset 0 0 0 1px var(--rule);
  }
</style>
