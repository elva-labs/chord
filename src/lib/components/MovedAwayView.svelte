<script lang="ts">
  import { linkOf } from "$lib/integrated.svelte";
  import { openOnOf } from "$lib/openable";
  import { clock } from "$lib/elsewhere.svelte";
  import { openOn, openingSaid } from "$lib/openOn.svelte";
  import { hostOf } from "$lib/remotePath";
  import ConfirmStrip from "$lib/components/ConfirmStrip.svelte";
  import MoveLine from "$lib/components/MoveLine.svelte";
  import Thread from "$lib/components/conversation/Thread.svelte";
  import { agentVisible } from "$lib/layout.svelte";
  import InfoTip from "$lib/components/InfoTip.svelte";
  import { Conversation } from "$lib/conversation.svelte";
  import type { MovedAway } from "$lib/core";
  import { layEarlier } from "$lib/earlier";
  import { harnessName } from "$lib/harness.svelte";
  import {
    anywayDetail,
    movedAway,
    startHereAnyway,
    stripTip,
    movedHost,
    movedMachine,
  } from "$lib/movedAway.svelte";
  import { thereOf } from "$lib/sending.svelte";
  import { sessions, leftToStart, wake, type Session } from "$lib/sessions.svelte";

  let { session, moved }: { session: Session; moved: MovedAway } = $props();

  const copy = new Conversation();
  const remote = $derived(sessions.all.find(row =>
    row.token === moved.token && hostOf(row.project) === movedHost(moved),
  ));
  const latest = $derived(remote && linkOf(remote.key)?.conversation);
  const local = $derived(linkOf(session.key)?.conversation);
  const conversation = $derived(latest?.entries.length ? latest : local?.entries.length ? local : copy);
  $effect(() => {
    if (conversation === copy) void layEarlier(session, copy, null, 0);
  });

  const there = $derived(thereOf(moved.token));
  const draft = $derived((remote && linkOf(remote.key)?.draft) || linkOf(session.key)?.draft);
  const still = $derived.by(() => {
    if (moved.deleted) return null;
    const access = there && openOnOf(there);
    const reason = access?.kind === "off" || access?.kind === "closed"
      ? access.line
      : (there && openingSaid(there)) ?? `${movedMachine(moved)} is unavailable.`;
    const last = conversation.entries.findLast(entry => "at" in entry && entry.at != null);
    const at = last && "at" in last && last.at != null ? last.at : moved.at;
    const permanent = access?.kind === "closed" || (access?.kind === "off" && !access.word) ||
      (access?.kind === "open" && openOn.failed[moved.token] !== undefined);
    const time = clock(at);
    const text = moved.stage !== "done" ? "Keeping its work here."
      : permanent ? `${reason} Copy from ${time}.`
      : access?.kind === "off" && access.word
        ? `${access.name} is ${access.word.toLowerCase()}, and this is its copy from ${time}. It turns live when the machine returns.`
        : openOn.lost[moved.token] ? `${reason} Trying again…`
        : `${reason} This copy turns live when the connection returns.`;
    const help = access?.kind === "closed" || access?.kind === "off" ? access.tip : null;
    const tip = help && !moved.kept ? help : [help, stripTip(moved)].filter(Boolean).join(" ");
    return { text, tip, move: access?.kind === "open" };
  });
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
  <Thread copy {conversation} root={remote && conversation === latest ? remote.cwd ?? remote.project : session.cwd ?? session.project} {intro} agent={harnessName(session.agent)} inView={agentVisible()} />
  <div class="foot">
    {#if moved.deleted}
      <div class="strip">
        <span>No longer in the account</span>
        <InfoTip text={stripTip(moved)} label="About this copy" size={13} testid="moved-info" />
        <span class="sp"></span>
        <button
          class="btn"
          onclick={() => (confirming = true)}
          disabled={confirming || starting}
          data-testid="moved-anyway">{starting ? "Starting here…" : "Start it here anyway"}</button
        >
      </div>
    {/if}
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
    <MoveLine copy token={moved.token} {still} />
    <div class="compose off" aria-disabled="true" data-testid="moved-composer">{moved.deleted ? "This session is no longer in the account" : draft || `Message ${harnessName(session.agent)}`}</div>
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
    --conv-size: calc(13.5px * var(--text-scale, 1));
    --conv-small: calc(var(--row-size) * var(--text-scale, 1));
    --conv-meta: calc(var(--meta-size) * var(--text-scale, 1));
    --conv-fine: calc((var(--meta-size) - 0.5px) * var(--text-scale, 1));
    --conv-measure: 140ch;
  }
  .moved > :global(*) {
    --conv-gutter: clamp(24px, 2.5%, 48px);
    --conv-wide: calc((100% - 520px) * 1000);
  }
  :global(:root:not([data-look="modern"])) .moved {
    --conv-size: calc(12.5px * var(--text-scale, 1));
  }
  .strip {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-bottom: 8px;
    font-size: 12.5px;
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
    overflow: auto;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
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
