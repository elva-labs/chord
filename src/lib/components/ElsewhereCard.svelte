<script lang="ts">
  /**
   * A session of another of the user's machines, in the conversation's
   * place: where it is and how its turn stands there, its notes and open
   * items as they reached the account, how its work stands there, and the
   * checks on continuing it here, each a line with what continuing does
   * about it. Continue here runs the steps in place of the buttons, with
   * Cancel while it can still stop; a run that stops says what became of
   * what it did, and one whose home could not be read offers to claim it
   * again, undo it, or keep it as it is. While it runs, the steps take
   * the place of the notes, the work and the checks. A warning about the
   * other machine offers to tell the user when it ends. Where the session's
   * machine lets other machines open it and is there, Open on that machine
   * leads the ways on and opens the session live there, and the offer to
   * be told is left out; where it is there no longer, Open on stays off
   * with a line saying why, and where it does not let others open it,
   * only the line says so. Going on from its
   * notes starts a fresh session of the same harness, briefed with them,
   * and asks first while the session still runs there. The composer under
   * it is off. Its heading takes the focus as it opens, and the checks are
   * read again whenever what they are read from changes.
   */
  import { tick, untrack } from "svelte";
  import { chordAccount } from "$lib/chordAccount.svelte";
  import InfoTip from "$lib/components/InfoTip.svelte";
  import type { ElsewhereSession } from "$lib/core";
  import {
    clock,
    composerWords,
    elsewhere,
    elsewhereName,
    goOnFromNotes,
    goOnOff,
    kicker,
    machineName,
    newerWorkTip,
    snapshotLines,
    stillRunningWords,
    workAsOf,
    workLines,
  } from "$lib/elsewhere.svelte";
  import { focusPane } from "$lib/layout.svelte";
  import {
    RUN_STEPS,
    cancelContinuing,
    checkLines,
    checksReady,
    claimAgain,
    continueHere,
    continuing,
    dismissRun,
    keepAsItIs,
    readChecks,
    stepWords,
    stripOf,
    switchPlace,
    toggleWatch,
    undoContinuing,
  } from "$lib/continuing.svelte";
  import { accounts } from "$lib/accounts.svelte";
  import { installed } from "$lib/harness.svelte";
  import { openAgentAccounts, openSetup } from "$lib/settings.svelte";
  import { openOn, openOnMachine, openOnOf } from "$lib/openOn.svelte";
  import { workspace } from "$lib/workspace.svelte";

  let { session, project }: { session: ElsewhereSession; project: string } = $props();

  let snapshot = $derived(snapshotLines(session));
  let lines = $derived([...(session.work === null ? [] : workLines(session.work)), ...snapshot]);
  let checks = $derived(continuing.checks[session.token] ?? null);
  let checksFailed = $derived(continuing.failedChecks[session.token] ?? null);
  let checked = $derived(checks === null ? [] : checkLines(checks, project, snapshot.length > 0));
  let strip = $derived(checks === null ? null : stripOf(checks, machineName(session), workAsOf(session), elsewhere.now));
  let ready = $derived(checks !== null && checksReady(session.token));
  let watch = $derived(continuing.watching[session.token] ?? null);
  /** What a warning on the card offers to tell the user the end of. */
  let watchable = $derived(
    strip === null ? null : strip.kind === "running" ? ("stops" as const) : ("arrives" as const),
  );
  let coming = $derived({
    head: session.work?.head ?? null,
    branch: session.work?.branch ?? null,
    files: session.work?.changed.count ?? 0,
  });
  let run = $derived(continuing.runs[session.token] ?? null);
  let running = $derived(run?.phase === "running" ? run : null);
  let unsure = $derived(run?.phase === "unsure" ? run : null);
  let ended = $derived(run?.phase === "ended" ? run : null);
  // A session the account does not list is on the card only for a run of
  // continuing it here, and offers no way on of its own.
  let listed = $derived((chordAccount.overview.elsewhere ?? []).some((one) => one.token === session.token));
  /** Too late to cancel once the home is being written. */
  let pastCancel = $derived(running !== null && running.steps.home.state !== "waiting");
  let cancelButton = $state<HTMLButtonElement>();
  let continueButton = $state<HTMLButtonElement>();
  let asOf = $derived(workAsOf(session));
  let hasNewerWork = $derived((session.workSince ?? null) !== null);
  let notes = $derived(session.notes);
  let hasNotes = $derived(notes.notes.length > 0 || notes.items.length > 0);
  let going = $derived(elsewhere.going === session.token);
  let failed = $derived(elsewhere.failed[session.token] ?? null);
  let off = $derived(goOnOff(session));
  let asking = $derived(elsewhere.asking === session.token);
  let heading = $state<HTMLHeadingElement>();
  let startButton = $state<HTMLButtonElement>();
  let goOnButton = $state<HTMLButtonElement>();

  let askRow = $state<HTMLDivElement>();
  /** What the card offers of opening the session on its machine. */
  let there = $derived(openOnOf(session, elsewhere.now));
  /** Open on leads while it can open the machine now. */
  let opens = $derived(there?.kind === "open");
  let opening = $derived(openOn.opening === session.token);
  let openFailed = $derived(openOn.failed[session.token] ?? null);

  // The ask is about a turn running there; once it is not, it goes, and
  // the focus it held moves to the way on.
  $effect(() => {
    if (session.turn === "running" || elsewhere.asking !== session.token) return;
    const held = askRow?.contains(document.activeElement) ?? false;
    elsewhere.asking = null;
    if (held) void tick().then(() => goOnButton?.focus());
  });

  /** Takes the ask back and puts the focus where it came from. */
  function cancelAsk() {
    elsewhere.asking = null;
    void tick().then(() => goOnButton?.focus());
  }

  // The heading takes the focus as a session's card opens, so the first
  // Tab reaches its way on; a fresh overview of the same session leaves
  // the focus where it is. An ending the card showed is let go as the card
  // opens or is left.
  let token = $derived(session.token);
  $effect(() => {
    const now = token;
    void tick().then(() => heading?.focus({ preventScroll: true }));
    untrack(() => dismissRun(now));
    return () => untrack(() => dismissRun(now));
  });

  // What the checks are read from: the session as the account lists it,
  // the harnesses here, the accounts with their directories, and the
  // projects open with their branches. They are read again as any of it
  // changes, while no run is under way or waiting.
  let inputs = $derived(
    JSON.stringify([
      token,
      session.turn,
      session.turnAt,
      session.workAt,
      session.workSince ?? null,
      session.snapshot?.at ?? null,
      session.snapshot?.stream ?? null,
      session.snapshotRemoved ?? false,
      installed(),
      Object.entries(accounts.list),
      workspace.open.map((one) => [one.path, one.branch ?? null]),
    ]),
  );
  $effect(() => {
    void inputs;
    untrack(() => {
      const phase = continuing.runs[token]?.phase;
      if (phase !== "running" && phase !== "unsure") void readChecks(token);
    });
  });

  async function goContinue() {
    const title = session.title === null ? null : elsewhereName(session);
    const started = continueHere(session.token, project, title);
    void tick().then(() => cancelButton?.focus());
    if ((await started) !== null) focusPane("agent");
    else void tick().then(() => continueButton?.focus());
  }

  async function claim() {
    const title = session.title === null ? null : elsewhereName(session);
    if ((await claimAgain(session.token, project, title)) !== null) focusPane("agent");
  }

  function wayOut(action: "change" | "install" | "account") {
    if (action === "change") switchPlace(session.token);
    else if (action === "install") openSetup();
    else openAgentAccounts();
  }

  function askOrGoOn() {
    if (session.turn === "running") {
      elsewhere.asking = session.token;
      void tick().then(() => startButton?.focus());
      return;
    }
    void goOn();
  }

  async function openThere() {
    if ((await openOnMachine(session)) !== null) focusPane("agent");
  }

  async function goOn() {
    const started = await goOnFromNotes(session.token, project);
    if (started !== null) focusPane("agent");
  }
</script>

<div class="card-layer" data-testid="elsewhere-card">
  <div class="body">
    <div class="resume">
      <div class="kicker" data-testid="elsewhere-kicker">
        <span>{running !== null ? `Coming from ${machineName(session)}` : kicker(session, elsewhere.now)}</span>{#if session.harnessAccount !== null}<span>·</span><span
            class="tag account"
            data-testid="elsewhere-account">{session.harnessAccount}</span
          >{/if}
      </div>
      <h3 tabindex="-1" bind:this={heading} data-testid="elsewhere-title">{elsewhereName(session)}</h3>

      {#if running !== null || unsure !== null}
        <!-- The steps, or what waits, take the place of the card's reading. -->
      {:else if strip !== null}
        <div class="strip warm" data-testid={strip.kind === "running" ? "elsewhere-running-strip" : "elsewhere-newer-strip"}>
          {#if strip.kind === "running"}
            <svg class="strip-ic" width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true">
              <circle cx="8" cy="8" r="6.2" />
              <path d="M8 4.6V8l2.2 1.4" stroke-linecap="round" />
            </svg>
          {:else}
            <svg class="strip-ic" width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true">
            <circle cx="8" cy="8" r="6.2" />
            <path d="M8 4.8v3.6M8 11v.01" stroke-linecap="round" />
          </svg>
          {/if}
          <span>
            <b>{strip.title}</b><InfoTip text={strip.tip} label="About {strip.title}" size={13} testid="elsewhere-strip-info" />
          </span>
        </div>
      {:else if hasNewerWork}
        <div class="strip warm" data-testid="elsewhere-newer-strip">
          <svg class="strip-ic" width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true">
            <circle cx="8" cy="8" r="6.2" />
            <path d="M8 4.8v3.6M8 11v.01" stroke-linecap="round" />
          </svg>
          <span>
            <b>Newer work is still on {machineName(session)}.</b><InfoTip
              text={newerWorkTip(session)}
              label="About newer work"
              size={13}
              testid="elsewhere-newer-info"
            />
          </span>
        </div>
      {/if}

      {#if hasNotes && running === null && unsure === null}
        <div class="lbl">Its notes</div>
        <div class="notebox" data-testid="elsewhere-notes">
          <ul>
            {#each notes.notes as note (note.id)}
              <li data-testid="elsewhere-note">
                {note.title}{#if note.summary.trim() !== ""}<InfoTip
                    text={note.summary}
                    label="About {note.title}"
                    size={13}
                  />{/if}
              </li>
            {/each}
            {#each notes.items as item (item.id)}
              <li class="open" data-testid="elsewhere-item">Open: {item.text}</li>
            {/each}
          </ul>
        </div>
      {/if}

      {#if (lines.length > 0 || checked.length > 0) && running === null && unsure === null}
        <div class="lbl" data-testid="elsewhere-work-label">
          Its work{#if asOf !== null}, as of {clock(asOf)}{/if}
        </div>
        <div class="checks" data-testid="elsewhere-work">
          {#each lines as line (line.text)}
            <div class="ck" data-testid={line.testid ?? "elsewhere-work-line"}>
              {#if line.icon === "branch"}
                <svg class="ic acc" width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"
                  ><circle cx="4.5" cy="4" r="1.6" /><circle cx="4.5" cy="12" r="1.6" /><circle cx="11.5" cy="6" r="1.6" /><path
                    d="M4.5 5.6v4.8M11.5 7.6c0 2-2 2.6-5.4 3.4"
                  /></svg
                >
              {:else if line.icon === "files"}
                <svg class="ic acc" width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"
                  ><path d="M4 2.5h5l3 3v8H4z" /><path d="M9 2.5v3h3" /></svg
                >
              {:else if line.icon === "warn"}
                <svg class="ic warn" width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" aria-hidden="true"
                  ><circle cx="8" cy="8" r="6.2" /><path d="M8 4.8v3.6M8 11v.01" stroke-linecap="round" /></svg
                >
              {:else if line.icon === "info"}
                <svg class="ic" width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"
                  ><circle cx="8" cy="8" r="6.2" /><path d="M8 4.6V8l2.2 1.4" stroke-linecap="round" /></svg
                >
              {:else}
                <svg class="ic ok" width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
                  ><path d="m3.5 8.5 3 3 6-7" /></svg
                >
              {/if}
              <div class="tx">
                <b>
                  {#if line.code !== undefined}
                    {line.prefix ?? ""}<code>{line.code}</code>{line.suffix ?? ""}
                  {:else}
                    {line.text}
                  {/if}
                </b><InfoTip text={line.tip} label="About {line.text}" size={13} />
              </div>
              {#if line.action !== undefined}
                <span class="act q">{line.action}</span>
              {/if}
            </div>
          {/each}
          {#each checked as shown, at (at)}
            <div class="ck" data-testid="continue-check" data-kind={shown.line.kind} data-level={shown.line.level}>
              {#if shown.line.level === "info"}
                <svg class="ic ok" width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
                  ><path d="m3.5 8.5 3 3 6-7" /></svg
                >
              {:else if shown.line.level === "warn"}
                <svg class="ic warn" width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" aria-hidden="true"
                  ><circle cx="8" cy="8" r="6.2" /><path d="M8 4.8v3.6M8 11v.01" stroke-linecap="round" /></svg
                >
              {:else}
                <svg class="ic bad" width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" aria-hidden="true"
                  ><circle cx="8" cy="8" r="6.2" /><path d="m5.6 5.6 4.8 4.8M10.4 5.6l-4.8 4.8" /></svg
                >
              {/if}
              <div class="tx">
                <b>{shown.title}{#if shown.code !== undefined}<code>{shown.code}</code>{/if}{shown.after ?? ""}</b><InfoTip
                  text={shown.line.text}
                  label="About {shown.title}{shown.code ?? ''}{shown.after ?? ''}"
                  size={13}
                />
              </div>
              {#if shown.action !== undefined && running === null && unsure === null}
                {@const action = shown.action}
                <button class="act" onclick={() => wayOut(action)} data-testid="continue-check-{action}"
                  >{action === "change" ? "Change" : action === "install" ? "Install" : "Add the account"}</button
                >
              {/if}
            </div>
          {/each}
        </div>
      {/if}

      {#if running !== null}
        <div class="steps" role="status" aria-label="Continuing it here" data-testid="continue-steps">
          {#each RUN_STEPS as step (step)}
            {@const now = running.steps[step]}
            {@const said = stepWords(step, now, session.harness, coming)}
            <div class="st" class:wait={now.state === "waiting"} data-testid="continue-step" data-step={step} data-state={now.state}>
              {#if now.state === "done"}
                <svg class="si ok" width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
                  ><path d="m3.5 8.5 3 3 6-7" /></svg
                >
              {:else if now.state === "started" || now.state === "fetching" || now.state === "undoing"}
                <span class="spin" aria-hidden="true"></span>
              {:else if now.state === "failed"}
                <svg class="si bad" width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" aria-hidden="true"
                  ><circle cx="8" cy="8" r="6.2" /><path d="m5.6 5.6 4.8 4.8M10.4 5.6l-4.8 4.8" /></svg
                >
              {:else}
                <span class="ring" aria-hidden="true"></span>
              {/if}
              <span class="sx"
                ><b>{said.text}</b>{#if said.tip !== undefined}<InfoTip text={said.tip} label="About {said.text}" size={13} />{/if}</span
              >
              <span class="v">{said.value}</span>
            </div>
          {/each}
        </div>
        <div class="ways">
          <button
            class="btn t"
            bind:this={cancelButton}
            onclick={() => cancelContinuing(session.token)}
            disabled={running.cancelling || pastCancel}
            data-testid="continue-cancel">{running.cancelling ? "Cancelling…" : "Cancel"}</button
          >
        </div>
      {:else if unsure !== null}
        <div class="strip warm" role="alert" data-testid="continue-unsure">
          <svg class="strip-ic" width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true">
            <circle cx="8" cy="8" r="6.2" />
            <path d="M8 4.8v3.6M8 11v.01" stroke-linecap="round" />
          </svg>
          <span>
            <b>{unsure.onlyForget ? "Continuing it here needs a look." : "Not known whether its home moved here."}</b>
            <span class="said" data-testid="continue-unsure-text"
              >{unsure.onlyForget
                ? unsure.reason
                : unsure.whole
                  ? `Whether the account took this machine as its home could not be read. The work stays in ${unsure.checkout} and the conversation placed until you claim it again or undo it.`
                  : `An undo stopped partway. What is left stays in ${unsure.checkout} until you undo it again or keep it as it is.`}{unsure.kept === null
                ? ""
                : ` This checkout's own changes are on ${unsure.kept}.`}</span
            >
          </span>
          {#if !unsure.onlyForget}
            <InfoTip text={unsure.reason} label="About why it waits" size={13} testid="continue-unsure-why" />
          {/if}
        </div>
        {#if unsure.left !== null}
          <p class="failed" role="alert" data-testid="continue-unsure-left">{unsure.left}</p>
        {/if}
        <div class="ways">
          {#if unsure.onlyForget}
            <button class="btn pri" onclick={() => void keepAsItIs(session.token)} disabled={unsure.acting !== null} data-testid="continue-keep"
              >{unsure.acting === "forget" ? "Letting go…" : "Let it go"}</button
            >
          {:else if unsure.whole}
            <button class="btn pri" onclick={() => void claim()} disabled={unsure.acting !== null} data-testid="continue-claim"
              >{unsure.acting === "claim" ? "Claiming…" : "Claim it again"}</button
            >
            <button class="btn" onclick={() => void undoContinuing(session.token)} disabled={unsure.acting !== null} data-testid="continue-undo"
              >{unsure.acting === "undo" ? "Undoing…" : "Undo"}</button
            >
          {:else}
            <button class="btn pri" onclick={() => void undoContinuing(session.token)} disabled={unsure.acting !== null} data-testid="continue-undo"
              >{unsure.acting === "undo" ? "Undoing…" : "Undo again"}</button
            >
            <button class="btn" onclick={() => void keepAsItIs(session.token)} disabled={unsure.acting !== null} data-testid="continue-keep"
              >Keep it as it is</button
            >
          {/if}
        </div>
      {:else}
        {#if ended !== null}
          <p class="outcome" role="status" data-testid="continue-ended"><b>{ended.title}</b> {ended.detail}</p>
        {/if}
      {#if listed && asking}
          <div class="ask" bind:this={askRow} role="group" aria-label="Start here while it runs there" data-testid="elsewhere-ask">
            <span>{stillRunningWords(session)}</span>
            <button class="btn pri" bind:this={startButton} onclick={() => void goOn()} disabled={going} data-testid="elsewhere-ask-start"
              >Start</button
            >
            <button class="btn" onclick={cancelAsk} data-testid="elsewhere-ask-cancel">Cancel</button>
          </div>
        {:else if listed}
          <div class="ways">
            {#if there !== null && there.kind === "open"}
              <button class="btn pri" class:busy={opening} onclick={() => void openThere()} disabled={opening} data-testid="open-on"
                >{#if opening}<span class="spin on-accent" aria-hidden="true"></span>Opening {there.name}…{:else}Open on {there.name}{/if}</button
              >
            {/if}
            <button
              class="btn"
              class:pri={!opens}
              bind:this={continueButton}
              onclick={() => void goContinue()}
              disabled={opening || !ready || checks === null || !checks.canContinue}
              aria-describedby={checksFailed !== null ? "continue-off" : undefined}
              data-testid="continue-here">{checks?.warned ? "Continue anyway" : "Continue here"}</button
            >
            {#if there !== null && there.kind === "off"}
              <button class="btn" disabled aria-describedby="open-on-line" data-testid="open-on">Open on {there.name}</button>
            {/if}
            {#if watchable !== null && !opens}
              {@const on = watch?.kind === watchable}
              <button
                class="btn"
                class:on
                aria-pressed={on}
                onclick={() => toggleWatch(session, watchable)}
                data-testid="continue-watch"
                >{#if on}<svg class="bi" width="12" height="12" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
                    ><path d="m3.5 8.5 3 3 6-7" /></svg
                  >{/if}{watchable === "stops" ? "Tell me when it stops" : "Tell me when its work arrives"}</button
              >
            {/if}
            <button
              class="btn t"
              bind:this={goOnButton}
              onclick={askOrGoOn}
              disabled={going || opening || off !== null}
              aria-describedby={off !== null ? "elsewhere-go-on-off" : undefined}
              data-testid="elsewhere-go-on">Go on from its notes</button
            >
            {#if off !== null}
              <span class="why" id="elsewhere-go-on-off" data-testid="elsewhere-go-on-off">{off}</span>
            {/if}
          </div>
          {#if there !== null && there.kind !== "open"}
            <p class="why line" id="open-on-line" data-testid="open-on-line">{there.line}</p>
          {/if}
          {#if checksFailed !== null}
            <p class="why" id="continue-off" data-testid="continue-off">It cannot continue here: {checksFailed}</p>
          {/if}
          {#if openFailed !== null}
            <p class="failed" role="alert" data-testid="open-on-failed">{openFailed}</p>
          {/if}
        {/if}
      {/if}
      {#if failed !== null}
        <p class="failed" role="alert" data-testid="elsewhere-failed">{failed}</p>
      {/if}
    </div>
  </div>
  <div class="foot">
    <div class="compose off" aria-disabled="true" data-testid="elsewhere-composer">{composerWords(session)}</div>
  </div>
</div>

<style>
  .card-layer {
    position: absolute;
    inset: 0;
    z-index: 2;
    display: flex;
    flex-direction: column;
    background: var(--surface);
    font-family: var(--chrome);
    color: var(--ink);
  }
  :global(:root[data-cards]) .card-layer {
    background: var(--paint-surface);
  }
  .body {
    flex: 1;
    min-height: 0;
    overflow: auto;
    padding: 22px 28px;
  }
  .foot {
    flex: none;
    padding: 10px 14px 14px;
  }
  .resume {
    max-width: 620px;
    margin: 0 auto;
  }
  .kicker {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
    margin-bottom: 4px;
    font-size: 12px;
    color: var(--ink-3);
  }
  .tag {
    flex: none;
    align-self: center;
    padding: 0 4px;
    border: 1px solid var(--rule-strong);
    border-radius: var(--radius-tag, 6px);
    font-size: 9.5px;
    line-height: 1.4;
    letter-spacing: var(--label-track-tight);
    text-transform: var(--label-case);
    white-space: nowrap;
    color: var(--ink-3);
  }
  .tag.account {
    border-color: var(--accent-soft);
    color: var(--accent);
  }
  h3 {
    outline: none;
    margin: 0 0 14px;
    font: 600 18px/1.3 var(--chrome);
    letter-spacing: -0.01em;
  }
  :global(:root:not([data-look="modern"])) h3 {
    font-size: 15px;
    letter-spacing: 0;
  }
  .lbl {
    margin: 0 0 6px 2px;
    font-size: 12px;
    font-weight: 600;
    color: var(--ink);
  }
  :global(:root:not([data-look="modern"])) .lbl {
    text-transform: var(--label-case);
    letter-spacing: var(--label-track-tight);
  }
  .notebox {
    margin: 0 0 14px;
    padding: 9px 14px;
    border-radius: var(--card-radius, 10px);
    background: var(--surface-2);
    font-size: 12.5px;
    color: var(--ink-2);
  }
  :global(:root:not([data-look="modern"])) .notebox {
    background: none;
    box-shadow: inset 0 0 0 1px var(--rule);
  }
  .notebox ul {
    margin: 0;
    padding-left: 16px;
  }
  .notebox li {
    margin: 2px 0;
  }
  .notebox li :global(button) {
    margin-left: 6px;
    vertical-align: middle;
  }
  .notebox li.open::marker {
    color: var(--dormant);
  }
  .checks {
    margin: 0 0 14px;
    border-radius: var(--card-radius, 10px);
    box-shadow: inset 0 0 0 1px var(--rule);
  }
  .ck {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    padding: 9px 14px;
    font-size: 12.5px;
  }
  .ck + .ck {
    border-top: 1px solid var(--rule);
  }
  .ck .ic {
    flex: none;
    margin-top: 3px;
    color: var(--ink-3);
  }
  .ck .ic.ok {
    color: var(--add);
  }
  .ck .ic.acc {
    color: var(--accent);
  }
  .ck .ic.warn {
    color: var(--dormant);
  }
  .ck .tx {
    flex: 1;
    min-width: 0;
    color: var(--ink-2);
  }
  .ck .tx b {
    font-weight: 500;
    color: var(--ink);
  }
  .ck code {
    font: 11.5px var(--mono);
    color: var(--ink);
  }
  .ck .act {
    flex: none;
    margin-top: 1px;
    font-size: 12px;
    white-space: nowrap;
    color: var(--accent);
  }
  .ck .act.q {
    color: var(--ink-3);
  }
  .ck .tx :global(button) {
    margin-left: 6px;
    vertical-align: middle;
  }
  .strip {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    margin: 0 0 14px;
    padding: 10px 12px;
    border-radius: var(--radius);
    background: color-mix(in srgb, var(--accent-soft) 60%, var(--surface));
    font-size: 12.5px;
    color: var(--ink-2);
  }
  .strip.warm {
    background: color-mix(in srgb, var(--dormant) 11%, var(--surface));
  }
  :global(:root:not([data-look="modern"])) .strip.warm {
    background: none;
    box-shadow: inset 0 0 0 1px var(--dormant);
  }
  .strip-ic {
    flex: none;
    margin-top: 3px;
    color: var(--dormant);
  }
  .strip b {
    font-weight: 600;
    color: var(--ink);
  }
  .strip :global(button) {
    margin-left: 6px;
    vertical-align: middle;
  }
  .ways {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }
  .btn {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    height: 30px;
    padding: 0 13px;
    border: 0;
    border-radius: var(--radius);
    background: var(--surface);
    box-shadow: inset 0 0 0 1px var(--rule-strong);
    font: 500 12.5px var(--chrome);
    letter-spacing: var(--label-track-tight);
    text-transform: var(--label-case);
    white-space: nowrap;
    color: var(--ink);
    cursor: pointer;
  }
  .btn:hover:not(:disabled) {
    background: color-mix(in srgb, var(--ink) 6%, transparent);
  }
  .btn.pri {
    box-shadow: none;
    background: var(--accent);
    color: var(--on-accent, var(--surface));
  }
  .btn.pri:hover:not(:disabled) {
    background: var(--accent);
    filter: brightness(1.06);
  }
  .why {
    font-size: 12px;
    color: var(--ink-3);
  }
  .why.line {
    display: block;
    margin: 8px 2px 0;
  }
  .ask {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    font-size: 12.5px;
    color: var(--ink);
  }
  .ask span {
    margin-right: 4px;
  }
  .btn:disabled {
    cursor: default;
    color: var(--ink-3);
  }
  /* Off, a button drops its fill for an outline, as the system's do. */
  .btn.pri:disabled {
    background: none;
    box-shadow: inset 0 0 0 1px var(--rule-strong);
    color: var(--ink-3);
    filter: none;
  }
  /* Opening, the button keeps its fill while it is off. */
  .btn.pri.busy:disabled {
    background: var(--accent);
    box-shadow: none;
    color: var(--on-accent, var(--surface));
    filter: brightness(0.92);
  }
  .btn:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .btn.on {
    box-shadow: inset 0 0 0 1px var(--accent);
    color: var(--accent);
  }
  .btn .bi {
    flex: none;
  }
  .btn.t {
    box-shadow: none;
    background: none;
    color: var(--ink-2);
  }
  .btn.t:hover:not(:disabled) {
    color: var(--ink);
  }
  .btn.t:disabled {
    color: var(--ink-3);
  }
  .ck .ic.bad {
    color: var(--del);
  }
  button.act {
    border: 0;
    padding: 0;
    background: none;
    font: inherit;
    font-size: 12px;
    cursor: pointer;
  }
  button.act:hover {
    text-decoration: underline;
  }
  button.act:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .steps {
    margin: 0 0 14px;
    border-radius: var(--card-radius, 10px);
    box-shadow: inset 0 0 0 1px var(--rule);
  }
  .st {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 9px 14px;
    font-size: 12.5px;
  }
  .st + .st {
    border-top: 1px solid var(--rule);
  }
  .st b {
    font-weight: 500;
    color: var(--ink);
  }
  .st.wait b {
    font-weight: 400;
    color: var(--ink-3);
  }
  .st .sx {
    flex: 1;
    min-width: 0;
  }
  .st .v {
    flex: none;
    font: 11.5px var(--mono);
    color: var(--ink-3);
  }
  .si {
    flex: none;
  }
  .si.ok {
    color: var(--add);
  }
  .si.bad {
    color: var(--del);
  }
  .spin,
  .ring {
    flex: none;
    width: 11px;
    height: 11px;
    margin: 1px;
    border-radius: 50%;
    box-sizing: border-box;
  }
  .ring {
    border: 1.5px solid var(--rule-strong);
  }
  .spin {
    border: 1.5px solid var(--rule-strong);
    border-top-color: var(--accent);
    animation: turn 0.9s linear infinite;
  }
  /* On the accent's fill, the spinner turns in the fill's own ink. */
  .spin.on-accent {
    margin: 0;
    border-color: color-mix(in srgb, var(--on-accent, var(--surface)) 45%, transparent);
    border-top-color: var(--on-accent, var(--surface));
  }
  @media (prefers-reduced-motion: reduce) {
    .spin {
      animation: none;
      border-color: var(--accent);
    }
  }
  @keyframes turn {
    to {
      transform: rotate(360deg);
    }
  }
  .strip .said {
    display: block;
    margin-top: 2px;
  }
  .outcome {
    margin: 0 0 12px 2px;
    font-size: 12.5px;
    color: var(--ink-2);
  }
  .outcome b {
    font-weight: 600;
    color: var(--ink);
  }
  .failed {
    margin: 10px 2px 0;
    font-size: 12px;
    color: var(--del);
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
