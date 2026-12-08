<script lang="ts">
  import { tick } from "svelte";
  import type { Conversation } from "$lib/conversation.svelte";
  import type { GoalTarget, HarnessId, SessionGoal } from "$lib/core";
  import {
    GOAL_TRIES,
    clearGoal,
    closeGoalForm,
    goalForms,
    openGoalForm,
    pauseGoal,
    resumeGoal,
    setGoal,
    setSaid,
    spent,
    whoChecks,
    whoWillCheck,
  } from "$lib/goals.svelte";
  import { capsOf } from "$lib/harness.svelte";
  import { clock } from "$lib/thread";
  import Icon from "./Icon.svelte";
  import Plain from "./Plain.svelte";

  /**
   * A conversation's goal, as one quiet line above the composer in the run
   * strip's shape. Closed, the objective cut to the line and what was spent
   * on it, or where its work stands in a word with what can be done there.
   * Opened upward, the objective whole, who checks it, what was spent, the
   * last check that found it not met, the tries in a row, who set it, and
   * Edit, Pause or Resume, and Clear goal. Setting or editing it is a small
   * form in the line's place.
   */
  interface Props {
    sessionKey: string;
    project: string;
    /** The conversation's id, null before it has one. */
    id: string | null;
    harness: HarnessId;
    /** The integrated session running it. */
    handle: string | null;
    goal: SessionGoal | null;
    conversation: Conversation;
    /** The keyboard back to the composer, where the form was opened. */
    onBack?: () => void;
  }

  let { sessionKey, project, id, harness, handle, goal, conversation, onBack = () => {} }: Props = $props();

  let open = $state(false);
  let refused = $state<string | null>(null);
  let busy = $state(false);
  let field = $state<HTMLTextAreaElement | null>(null);
  let box = $state<HTMLDivElement | null>(null);
  /** The form was opened from the opened line's Edit, which takes the
      keyboard back when the form closes and the line is still open. */
  let fromEdit = false;

  let form = $derived(goalForms.get(sessionKey) ?? null);
  let running = $derived(conversation.current !== null);
  let target = $derived<GoalTarget | null>(id === null ? null : { project, conversation: id, harness, session: handle });

  // A goal gone or set again closes what was open of the one before.
  let generation = $derived(goal?.generation ?? null);
  $effect(() => {
    void generation;
    refused = null;
  });

  /** What is written in the form, from what it opened with. */
  let draft = $state("");
  // The form takes what it opened with, and the keyboard.
  $effect(() => {
    if (form === null) return;
    draft = form.draft;
    void tick().then(() => {
      fit();
      field?.focus();
      field?.setSelectionRange(draft.length, draft.length);
    });
  });

  /** Where the goal's work stands, as the closed line says it. */
  let stands = $derived.by(() => {
    if (goal === null) return null;
    if (goal.paused)
      return running
        ? { kind: "pausing", icon: "goal-pause", tone: "q", word: "Paused. No more goal turns after this one." }
        : { kind: "paused", icon: "goal-pause", tone: "q", word: "Paused" };
    switch (goal.status) {
      case "met":
        return { kind: "met", icon: "goal-met", tone: "ok", word: "Met" };
      case "stuck":
        return { kind: "stuck", icon: "goal-warn", tone: "w", word: "Stuck" };
      case "stopped":
        return { kind: "stopped", icon: "goal-warn", tone: "w", word: `Stopped after ${GOAL_TRIES} tries` };
      case "budgetSpent":
        return { kind: "spent", icon: "goal-warn", tone: "w", word: "Budget spent" };
      case "waitsForLimit": {
        const at = resetsAt();
        return { kind: "limit", icon: "clock", tone: "q", word: at === null ? "Waits for the limit" : `Waits for the limit · goes on at ${clock(at)}` };
      }
      default:
        return { kind: "active", icon: "target", tone: "", word: null };
    }
  });

  /** When the usage limit that holds the goal resets, from the last turn it
      cut short. */
  function resetsAt(): number | null {
    const turns = Object.values(conversation.turns);
    for (let i = turns.length - 1; i >= 0; i--) {
      const at = turns[i]?.limit?.resetsAt;
      if (at != null) return at * 1000;
    }
    return null;
  }

  let warm = $derived(stands !== null && stands.tone === "w");
  /** The goal can be paused, resumed or cleared here: an engine this Chord
      knows runs it. */
  let known = $derived(goal !== null && (goal.engine === "native" || goal.engine === "chord"));
  let canResume = $derived(goal !== null && known && (goal.paused || goal.status === "stopped"));
  let canPause = $derived(goal !== null && known && !goal.paused && (goal.status === "active" || goal.status === "waitsForLimit"));

  async function act(run: () => Promise<string | null>) {
    if (busy) return;
    busy = true;
    refused = await run();
    busy = false;
  }

  /** The form's field grows with what is written in it, up to its cap. */
  function fit() {
    if (field === null) return;
    field.style.height = "auto";
    field.style.height = `${field.scrollHeight + 2}px`;
  }

  /** The keyboard, once the form closes or the line goes: to Edit when the
      line is still open after an edit, else to the composer. */
  async function back() {
    const toEdit = fromEdit;
    fromEdit = false;
    await tick();
    const edit = toEdit && open ? box?.querySelector<HTMLButtonElement>("[data-testid='goal-edit']") : null;
    if (edit) edit.focus();
    else onBack();
  }

  const pause = () => target && goal && act(() => pauseGoal(target!, goal!.generation));
  const resume = () => target && goal && act(() => resumeGoal(target!, goal!.generation));
  const clear = () =>
    target &&
    goal &&
    act(async () => {
      const why = await clearGoal(target!, goal!.generation);
      if (why === null) {
        open = false;
        void back();
      }
      return why;
    });

  /** `/goal clear` from the composer: clears the goal there is, saying
      under the line why when the core refuses. */
  export function clearAsked() {
    void clear();
  }

  function edit() {
    if (goal === null) return;
    fromEdit = true;
    openGoalForm(sessionKey, goal.objective);
  }

  function cancel() {
    closeGoalForm(sessionKey);
    refused = null;
    void back();
  }

  async function submit() {
    if (form === null || target === null || busy) return;
    const objective = draft.trim();
    if (objective === "") return;
    busy = true;
    const why = await setGoal(target, objective);
    busy = false;
    refused = why;
    if (why === null) {
      closeGoalForm(sessionKey);
      open = false;
      void back();
    }
  }

  /** Escape closes the opened line and gives the keyboard to its toggle;
      it does not stop the turn. */
  function lineKeys(event: KeyboardEvent) {
    if (event.key !== "Escape" || !open) return;
    event.preventDefault();
    event.stopPropagation();
    open = false;
    box?.querySelector<HTMLButtonElement>("[data-testid='goal-toggle']")?.focus();
  }

  function formKeys(event: KeyboardEvent) {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      cancel();
    } else if (event.key === "Enter" && !event.shiftKey && !event.altKey && !event.isComposing) {
      event.preventDefault();
      void submit();
    }
  }

  let checks = $derived(goal === null ? "" : whoChecks(goal, harness));
  let willCheck = $derived(whoWillCheck(harness, goal?.engine ?? capsOf(harness).goals));
</script>

{#if form !== null}
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div class="gbox edit" role="group" aria-label="Goal" onkeydown={formKeys} data-testid="goal-form">
    <div class="gform">
      <div class="h"><span class="gl"><Icon name="target" size={13} /></span>Goal</div>
      <textarea
        bind:this={field}
        bind:value={draft}
        oninput={fit}
        rows="2"
        maxlength="4000"
        placeholder="What should it keep working on until it is done?"
        aria-label="The goal's objective"
        data-testid="goal-objective"
      ></textarea>
      {#if refused !== null}<p class="refused" role="alert" data-testid="goal-refused"><Plain text={refused} /></p>{/if}
      <div class="ways">
        <span class="hint" data-testid="goal-form-checks">{willCheck}.</span>
        <span class="sp"></span>
        <button type="button" class="btn t" onclick={cancel} data-testid="goal-cancel">Cancel</button>
        <button
          type="button"
          class="btn pri"
          disabled={busy || draft.trim() === "" || target === null}
          onclick={() => void submit()}
          data-testid="goal-set">Set goal</button
        >
      </div>
    </div>
  </div>
{:else if goal !== null && stands !== null}
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div
    bind:this={box}
    class="gbox"
    class:open
    class:wbox={warm}
    role="group"
    aria-label="Goal"
    tabindex="-1"
    onkeydown={lineKeys}
    data-testid="goal-line"
    data-state={stands.kind}
  >
    <div class="gbar">
      <button
        type="button"
        class="toggle"
        aria-expanded={open}
        onclick={() => (open = !open)}
        title={open ? "Hide the goal" : "Show the goal"}
        data-testid="goal-toggle"
      >
        <span class="gl {stands.tone}"><Icon name={stands.icon} size={13} /></span>
        {#if stands.word === null}
          <span class="gk">Goal</span>
        {:else}
          <span class="gst {stands.tone}" class:long={stands.kind === "pausing"} data-testid="goal-state">{stands.word}</span>
        {/if}
        {#if stands.kind !== "pausing"}
          <span class="gobj" class:done={stands.kind === "paused" || stands.kind === "met" || stands.kind === "limit"} title={goal.objective} data-testid="goal-objective-line"
            ><Plain text={goal.objective} /></span
          >
        {/if}
        {#if stands.kind !== "pausing" && stands.kind !== "stopped"}
          <span class="gnum" data-testid="goal-spent">{spent(goal)}</span>
        {/if}
      </button>
      {#if !open}
        {#if canResume}
          <button type="button" class="btn" disabled={busy} onclick={() => void resume()} data-testid="goal-line-resume">Resume</button>
        {/if}
        {#if stands.kind === "met" || stands.kind === "stuck" || stands.kind === "stopped" || stands.kind === "spent"}
          <button type="button" class="btn t" disabled={busy} onclick={() => void clear()} data-testid="goal-line-clear">Clear</button>
        {/if}
      {/if}
      <button type="button" class="tg" tabindex="-1" aria-hidden="true" onclick={() => (open = !open)}>
        <Icon name={open ? "down" : "upc"} size={12} />
      </button>
    </div>
    {#if open}
      <div class="gbody" data-testid="goal-body">
        <div class="gfacts">
          <div class="obj" tabindex="-1" data-testid="goal-body-scroll"><Plain text={goal.objective} /></div>
          <p class="by" data-testid="goal-who">{checks}</p>
          <dl class="facts">
            <dt>Used</dt>
            <dd data-testid="goal-used">{spent(goal)}</dd>
            {#if goal.lastCheck !== undefined && goal.status !== "met"}
              <dt>Last check</dt>
              <dd class="flow" data-testid="goal-last-check">
                <span class="nt">Not yet</span><span class="rs"><Plain text={goal.lastCheck.reason} /></span><span class="tm"
                  >{clock(goal.lastCheck.at * 1000)}</span
                >
              </dd>
            {/if}
            <dt>Turns</dt>
            <dd data-testid="goal-turns">{goal.tries} of {GOAL_TRIES} since your last message</dd>
            <dt>Set</dt>
            <dd data-testid="goal-set-by">{setSaid(goal, harness)}</dd>
          </dl>
        </div>
        {#if refused !== null}<p class="refused" role="alert" data-testid="goal-refused"><Plain text={refused} /></p>{/if}
        <div class="ways">
          <button type="button" class="btn" disabled={busy || target === null} onclick={edit} data-testid="goal-edit">Edit</button>
          {#if canResume}
            <button type="button" class="btn" disabled={busy} onclick={() => void resume()} data-testid="goal-resume">Resume</button>
          {:else if canPause}
            <button type="button" class="btn" disabled={busy} onclick={() => void pause()} data-testid="goal-pause">Pause</button>
          {/if}
          <span class="sp"></span>
          <button type="button" class="btn t" disabled={busy} onclick={() => void clear()} data-testid="goal-clear">Clear goal</button>
        </div>
      </div>
    {:else if refused !== null}
      <p class="refused line" role="alert" data-testid="goal-refused"><Plain text={refused} /></p>
    {/if}
  </div>
{/if}

<style>
  .gbox {
    position: relative;
    max-width: 740px;
    margin: 0 auto 6px;
    border-radius: calc(var(--radius) + 5px);
    background: var(--field-bg);
    box-shadow: inset 0 0 0 1px var(--divider, var(--rule));
    font-family: var(--chrome);
    font-size: var(--conv-meta);
    color: var(--ink-2);
  }

  /* Focused by a click on its text, so Escape reaches it; its controls
     show the keyboard's place. */
  .gbox:focus,
  .obj:focus {
    outline: none;
  }

  .gbox.edit {
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--accent) 60%, var(--divider, var(--rule)));
  }

  .gbox.wbox {
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--dormant) 55%, var(--divider, var(--rule)));
  }

  .gbar {
    display: flex;
    align-items: center;
    gap: 6px;
    padding-right: 6px;
    min-width: 0;
  }

  .gbox.open .gbar {
    border-bottom: 1px solid var(--divider, var(--rule));
  }

  .toggle {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 4px 6px 12px;
    border: 0;
    border-radius: calc(var(--radius) + 5px);
    background: none;
    font: inherit;
    letter-spacing: normal;
    text-transform: none;
    color: var(--ink-2);
    white-space: nowrap;
    text-align: left;
    cursor: pointer;
  }

  .gl {
    flex: none;
    display: grid;
    place-items: center;
    color: var(--accent);
  }

  .gl.ok {
    color: var(--add);
  }

  .gl.w {
    color: var(--dormant);
  }

  .gl.q {
    color: var(--ink-3);
  }

  .gk {
    flex: none;
    color: var(--ink-3);
  }

  .gst {
    flex: none;
  }

  .gst.ok {
    color: var(--add);
  }

  .gst.w {
    color: var(--dormant);
  }

  .gst.q {
    color: var(--ink-3);
  }

  .gst.long {
    flex: 1 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .gobj {
    flex: 1;
    min-width: 48px;
    overflow: hidden;
    text-overflow: ellipsis;
    color: var(--ink);
  }

  .gobj.done {
    color: var(--ink-2);
  }

  .gnum {
    flex: none;
    font-variant-numeric: tabular-nums;
    color: var(--ink-2);
  }

  .gst.long + .gnum {
    margin-left: auto;
  }

  .tg {
    flex: none;
    display: grid;
    place-items: center;
    padding: 4px;
    border: 0;
    background: none;
    color: var(--ink-3);
    cursor: pointer;
  }

  .btn {
    flex: none;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 26px;
    padding: 0 11px;
    border: 0;
    border-radius: var(--radius);
    background: var(--surface);
    box-shadow: inset 0 0 0 1px var(--rule-strong);
    font: 500 12px var(--chrome);
    color: var(--ink);
    white-space: nowrap;
    cursor: pointer;
  }

  .gbar .btn {
    height: 22px;
    padding: 0 8px;
    font-size: 11.5px;
  }

  .btn:hover {
    background: var(--surface-2);
  }

  .btn.pri {
    background: var(--accent);
    box-shadow: none;
    color: var(--surface);
  }

  .btn.pri:hover {
    background: color-mix(in srgb, var(--accent) 88%, var(--ink));
  }

  .btn.t {
    padding: 0 8px;
    background: none;
    box-shadow: none;
    color: var(--ink-2);
  }

  .btn.t:hover {
    color: var(--ink);
  }

  .btn:disabled {
    opacity: 0.45;
    cursor: default;
  }

  .gbody {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 10px 14px 12px 34px;
  }

  .gfacts {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  /* A long objective scrolls on its own, so who checks, the facts, Edit,
     Pause and Clear goal stay in sight. */
  .obj {
    max-height: 30vh;
    overflow-y: auto;
    font-size: var(--conv-small);
    line-height: 1.5;
    color: var(--ink);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  .by {
    margin: -6px 0 0;
    font-size: var(--conv-fine);
    color: var(--ink-3);
  }

  .facts {
    display: grid;
    grid-template-columns: max-content minmax(0, 1fr);
    gap: 4px 14px;
    align-items: baseline;
    margin: 0;
  }

  .facts dt {
    color: var(--ink-3);
  }

  .facts dd {
    margin: 0;
    color: var(--ink-2);
    font-variant-numeric: tabular-nums;
  }

  .facts dd.flow > span + span::before {
    content: "·";
    margin: 0 6px;
    color: var(--ink-3);
  }

  .facts .nt,
  .facts .tm {
    color: var(--ink-3);
  }

  .facts .rs {
    color: var(--ink);
  }

  .ways {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .sp {
    flex: 1;
  }

  .gform {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 10px 12px;
  }

  .h {
    display: flex;
    align-items: center;
    gap: 7px;
    font-size: var(--conv-small);
    font-weight: 600;
    color: var(--ink);
  }

  textarea {
    min-height: 52px;
    max-height: 40vh;
    padding: 7px 9px;
    border: 0;
    border-radius: var(--radius);
    background: var(--surface-2);
    box-shadow: inset 0 0 0 1px var(--rule);
    font: inherit;
    font-size: var(--conv-small);
    line-height: 1.45;
    color: var(--ink);
    resize: vertical;
  }

  textarea:focus {
    outline: none;
    box-shadow: inset 0 0 0 1px var(--accent);
  }

  textarea::placeholder {
    color: var(--ink-3);
  }

  .hint {
    font-size: var(--conv-fine);
    color: var(--ink-3);
  }

  .refused {
    margin: 0;
    font-size: var(--conv-small);
    color: var(--del);
    overflow-wrap: anywhere;
  }

  .refused.line {
    padding: 0 12px 8px;
  }
</style>
