<script lang="ts">
  import { transfers } from "$lib/draftTransfer.svelte";
  import { preparations, cancelPreparation } from "$lib/sessionProject.svelte";
  import { cloneRow } from "$lib/cloneJobs.svelte";
  /**
   * The one line above the composer that says how a session's move stands,
   * here or from here to another machine: on its way, waiting for its
   * turn, asking, stopped, or put back. `still` is what it says of a
   * session that cannot be opened on its machine now, with the button that
   * asks its machine for a move, and the one that reads
   * the copy again where that failed. Nothing is drawn while there is
   * nothing to say.
   */
  import { tick } from "svelte";
  import ConfirmStrip from "$lib/components/ConfirmStrip.svelte";
  import InfoTip from "$lib/components/InfoTip.svelte";
  import { chordAccount } from "$lib/chordAccount.svelte";
  import {
    answerMove,
    cancelMove,
    continuing,
    dismissMove,
    forgetMove,
    moveHere,
    moveNow,
    startReturning,
  } from "$lib/continuing.svelte";
  import { elsewhereFor, goOnFromNotes, machineName } from "$lib/elsewhere.svelte";
  import { focusPane } from "$lib/layout.svelte";
  import { bothDetail } from "$lib/movedAway.svelte";
  import { cannotAskWords, partWords, unansweredWords, type Question, type Still } from "$lib/moveWords";
  import { apart } from "$lib/relay.svelte";
  import { openAgentAccounts, openSetup } from "$lib/settings.svelte";
  import { moveTo, thereOf } from "$lib/sending.svelte";
  import { sources } from "$lib/sourceHold.svelte";
  import { midTurn, sessions } from "$lib/sessions.svelte";
  import { workspace } from "$lib/workspace.svelte";

  let {
    token,
    still = null,
  }: { token: string; still?: Still | null } = $props();

  let move = $derived(continuing.moves[token] ?? null);
  /** The machine it is sent to; none for a move here. */
  let to = $derived(move === null ? null : (continuing.to[token] ?? null));
  let one = $derived(thereOf(token));
  let machine = $derived.by(() => {
    if (one !== null) return machineName(one);
    const from = continuing.arrived[token]?.machine;
    if (from !== undefined) return from;
    const listed = continuing.waiting.find((run) => run.token === token)?.machine ?? null;
    return listed === null ? "another machine" : apart(listed);
  });
  let waiting = $derived(move?.phase === "moving" && !move.cancelling && sources[token]?.waiting === true);
  /** Whether a turn holds the move there; else the sessions it started. */
  let turn = $derived(one?.turn === "running" || sessions.all.some((row) => row.token === token && midTurn(row)));

  /** Cancel takes itself away with the line. The keyboard goes back to the
      composer then, unless it went elsewhere meanwhile. */
  let cancelledHere = $state(false);
  function cancel() {
    cancelledHere = true;
    cancelMove(token);
  }
  $effect(() => {
    if (!cancelledHere || move?.phase === "moving" || move?.phase === "asking") return;
    cancelledHere = false;
    if (move !== null) return;
    void tick().then(() => {
      if (document.activeElement === null || document.activeElement === document.body) focusPane("agent");
    });
  });

  /** Whether the user is asked to confirm that a session going back starts
      here all the same. */
  let confirming = $state(false);
  let anyway = $derived(move?.phase === "returning" && move.anyway !== null);
  $effect(() => {
    if (!anyway) confirming = false;
  });

  function go(question: Question) {
    switch (question.way?.kind) {
      case "accept":
        return answerMove(token, "go");
      case "install":
        return openSetup();
      case "account":
        return openAgentAccounts();
      case "notes": {
        answerMove(token, "cancel");
        const project = workspace.open.find((each) => elsewhereFor(each.path).some((row) => row.token === token));
        if (project !== undefined)
          void goOnFromNotes(token, project.path).then((started) => started !== null && focusPane("agent"));
      }
    }
  }
</script>

{#snippet info(tip: string | null)}
  {#if tip !== null}<InfoTip text={tip} label="Why" size={13} testid="move-info" />{/if}
{/snippet}

{#if anyway && confirming}
  <div class="confirm">
    <ConfirmStrip
      question="Start it here anyway?"
      detail={bothDetail(`back on ${machine}`)}
      action="Start it here"
      onConfirm={() => void startReturning(token)}
      onCancel={() => (confirming = false)}
      testid="move-anyway-ask"
    />
  </div>
{/if}
{#if preparations[token]}
  {@const line = preparations[token]}
  {@const change = transfers[sessions.all.find(s => s.token === token)?.key ?? ""]}
  {@const job = line.job ? cloneRow(line.job)?.job : undefined}
  <div class="line" data-testid="move-line">
    <div class="say" role="status">{#if line.cancel && !line.waiting}<span class="spin" aria-hidden="true"></span>{/if}<span data-testid="move-text">{change?.send ? `Sends on ${change.name} when it is ready` : line.text}{job ? " " + job.percent + "%" : ""}</span></div>
    <div class="acts"><button data-testid="prepare-cancel" onclick={() => {
      if (move?.phase === "moving") cancelMove(token);
      cancelPreparation(token);
    }}>{line.cancel ? "Cancel" : "Dismiss"}</button></div>
  </div>
{:else if move !== null || still !== null}
  <div class="line" data-testid="move-line" data-phase={waiting ? "waiting" : (move?.phase ?? "still")}>
    {#if move === null && still !== null}
      <div class="say" role="status"><span data-testid="move-text">{still.text}</span>{@render info(still.tip)}</div>
      {@const movable = one !== null && still.move}
      {#if movable || still.again !== null}
        <div class="acts">
          {#if still.again !== null}<button onclick={still.again} data-testid="copy-again">Try again</button>{/if}
          {#if movable}<button class="pri" onclick={() => void moveHere(token)} data-testid="move-here">Move here</button>{/if}
        </div>
      {/if}
    {:else if waiting}
      <div class="say" role="status">
        <span data-testid="move-text"
          >Moves {to === null ? "here" : `to ${to.name}`} when {turn ? "this turn ends" : "the sessions it started are done"}.</span
        >
      </div>
      <div class="acts">
        <button onclick={cancel} data-testid="move-cancel">Cancel</button>
        <button onclick={() => moveNow(token)} data-testid="move-now">Move now</button>
      </div>
    {:else if move?.phase === "moving"}
      <div class="say" role="status">
        <span class="spin" aria-hidden="true"></span>
        <span data-testid="move-text"
          >{move.cancelling ? "Stopping the move…" : to === null ? `Moving here from ${machine}…` : `Moving to ${to.name}…`}{#if move.count !== null && move.total !== null && !move.cancelling}{" "}<span class="q" data-testid="move-bytes">{partWords(move.count, move.total)}</span>{/if}</span
        >{@render info(move.reason === undefined ? null : unansweredWords(move.reason, chordAccount.overview))}
      </div>
      <div class="acts">
        <button onclick={cancel} disabled={move.cancelling || move.late} data-testid="move-cancel">Cancel</button>
      </div>
    {:else if move?.phase === "asking"}
      {@const question = move.question}
      <div class="say" role="alert"><span data-testid="move-text">{question.text}</span>{@render info(question.tip)}</div>
      <div class="acts">
        <button onclick={cancel} data-testid="move-cancel">Cancel</button>
        {#if question.other !== null}
          {@const other = question.other}
          <button onclick={() => answerMove(token, { account: other })} data-testid="move-other">Use {other}</button>
        {/if}
        {#if question.way !== null}
          <button class="pri" onclick={() => go(question)} data-testid="move-go">{question.way.label}</button>
        {/if}
      </div>
    {:else if move?.phase === "failed"}
      <div class="say" role="alert"><span data-testid="move-text">{move.text}</span>{@render info(move.tip)}</div>
      <div class="acts">
        <button onclick={() => dismissMove(token)} data-testid="move-dismiss">Dismiss</button>
        {#if move.again}<button class="pri" onclick={() => void (to === null ? moveHere(token) : moveTo(token, to.device))} data-testid="move-again">Try again</button>{/if}
      </div>
    {:else if move?.phase === "returning"}
      <div class="say" role="status">
        {#if move.anyway !== null}
          <span data-testid="move-text">It may be back on {machine}. {cannotAskWords(move.anyway, chordAccount.overview)}</span>
          {@render info("Your account had not said whether Undo went through when this machine could last ask it.")}
        {:else}
          <span class="spin" aria-hidden="true"></span><span data-testid="move-text">Moving back to {machine}…</span>
          {@render info(move.reason === null ? null : unansweredWords(move.reason, chordAccount.overview))}
        {/if}
      </div>
      {#if move.anyway !== null}
        <div class="acts">
          <button onclick={() => (confirming = true)} disabled={confirming} data-testid="move-anyway">Start it here anyway</button>
        </div>
      {/if}
    {:else if move?.phase === "unsure"}
      {#if move.waiting.onlyForget}
        <div class="say" role="alert">
          <span data-testid="move-text">An earlier move here could not be finished or put back.</span>{@render info(
            `${move.waiting.reason} Its work stays in ${move.waiting.checkout}.`,
          )}
        </div>
        <div class="acts">
          <button onclick={() => void forgetMove(token)} disabled={move.acting} data-testid="move-forget">Keep it as it is</button>
        </div>
      {:else}
        <div class="say" role="status">
          <span class="spin" aria-hidden="true"></span>
          <span data-testid="move-text">{move.waiting.whole ? `Moving here from ${machine}…` : "Putting back what the move did…"}</span
          >{@render info(unansweredWords(move.waiting.reason, chordAccount.overview))}
        </div>
      {/if}
    {/if}
  </div>
{/if}

<style>
  .line {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 12px;
    min-height: 38px;
    margin-bottom: 8px;
    padding: 5px 5px 5px 12px;
    border-radius: var(--card-radius);
    background: var(--surface-2);
    font-family: var(--chrome);
    font-size: 12.5px;
    color: var(--ink);
  }
  :global(:root:not([data-look="modern"])) .line {
    background: var(--surface);
    box-shadow: inset 0 0 0 1px var(--rule);
  }
  .confirm {
    margin-bottom: 8px;
    border-radius: var(--card-radius);
    background: var(--surface);
  }
  .say {
    flex: 1 1 200px;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 9px;
  }
  .q {
    color: var(--ink-3);
    font-variant-numeric: tabular-nums;
  }
  .acts {
    display: flex;
    gap: 2px;
    margin-left: auto;
  }
  .acts button {
    height: 28px;
    padding: 0 12px;
    border: 0;
    border-radius: var(--radius);
    background: none;
    font: 500 12.5px var(--chrome);
    white-space: nowrap;
    color: var(--ink-2);
    cursor: pointer;
  }
  .acts button:hover:not(:disabled) {
    background: color-mix(in srgb, var(--ink) 6%, transparent);
    color: var(--ink);
  }
  .acts button.pri {
    background: var(--accent);
    color: var(--surface);
  }
  .acts button.pri:hover:not(:disabled) {
    background: color-mix(in srgb, var(--accent) 88%, var(--ink));
    color: var(--surface);
  }
  .acts button:disabled {
    cursor: default;
    opacity: 0.45;
  }
  .spin {
    flex: none;
    width: 11px;
    height: 11px;
    border: 1.5px solid var(--rule-strong);
    border-top-color: var(--accent);
    border-radius: 50%;
    animation: move-turn 0.9s linear infinite;
  }
  @keyframes move-turn {
    to {
      transform: rotate(360deg);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .spin {
      animation: none;
    }
  }
</style>
