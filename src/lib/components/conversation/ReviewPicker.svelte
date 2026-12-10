<script lang="ts">
  import { tick } from "svelte";
  import { core, type ChangedFile, type ReviewTarget, type ReviewTargets } from "$lib/core";
  import {
    branchRows,
    commitRows,
    commitsSaid,
    customTarget,
    filesSaid,
    firstOn,
    stepMark,
    targetRows,
    type TargetId,
  } from "$lib/review";
  import Icon from "./Icon.svelte";
  import Plain from "./Plain.svelte";

  /**
   * What a review looks at, asked over the composer in the place of the
   * slash menu. Four targets, read from the project's git state, each
   * saying what it holds; one with nothing to review is greyed out and
   * says why, and the mark starts on the first that has something. The
   * changes not committed start the review at once; a base branch and a
   * commit open a list of their own, filtered by what is typed; custom
   * instructions open a small form.
   *
   * The picker takes the keyboard while it is open: the arrows mark,
   * Enter takes the marked row, and Escape goes a step back, from the
   * targets to whatever opened it. A press outside puts it away.
   */
  interface Props {
    /** Names the picker's lists by the session. */
    id: string;
    /** Who reviews, as the picker names it. */
    agent: string;
    /** The folder git reads the targets from; null where git reads none. */
    root: string | null;
    /** What Escape on the targets goes back to, in words for its keys
        line. */
    backTo: string;
    onstart: (target: ReviewTarget) => void;
    /** Escape on the targets. */
    onback: () => void;
    /** Cancel, or a press outside. */
    onclose: () => void;
  }

  let { id, agent, root, backTo, onstart, onback, onclose }: Props = $props();

  const NONE: ReviewTargets = { branch: null, defaultBranch: null, branches: [], commits: [] };

  let status = $state<ChangedFile[] | null>(null);
  let targets = $state<ReviewTargets | null>(null);

  $effect(() => {
    const folder = root;
    if (folder === null) {
      status = [];
      targets = NONE;
      return;
    }
    let gone = false;
    core()
      .gitStatus(folder)
      .then((read) => !gone && (status = read))
      .catch(() => !gone && (status = []));
    core()
      .gitReviewTargets(folder)
      .then((read) => !gone && (targets = read))
      .catch(() => !gone && (targets = NONE));
    return () => {
      gone = true;
    };
  });

  type Step = "targets" | "base" | "commit" | "custom";
  let step = $state<Step>("targets");
  let filter = $state("");
  let words = $state("");

  let rows = $derived(targetRows(status, targets, agent));
  /** The target the user marked, while it has something; the first that
      has otherwise. */
  let moved = $state<number | null>(null);
  let mark = $derived(moved !== null && rows[moved] !== undefined && !rows[moved].off ? moved : firstOn(rows));

  let branches = $derived(step === "base" ? branchRows(targets, filter) : []);
  let commits = $derived(step === "commit" ? commitRows(targets, filter) : []);
  let listed = $derived(step === "base" ? branches.length : commits.length);
  let picked = $state(0);
  let pick = $derived(Math.min(picked, Math.max(0, listed - 1)));

  let box = $state<HTMLDivElement | null>(null);
  let list = $state<HTMLDivElement | null>(null);
  let field = $state<HTMLInputElement | null>(null);
  let form = $state<HTMLTextAreaElement | null>(null);
  /** The room above what holds the picker, in the pane it is in. */
  let room = $state<number | null>(null);

  const ICONS: Record<TargetId, string> = {
    uncommitted: "uncommitted",
    base: "branch",
    commit: "commit",
    custom: "chat",
  };
  const rowId = (at: number) => `${id}-${step}-${at}`;

  // Each step takes the keyboard as it opens.
  $effect(() => {
    const now = step;
    void tick().then(() => {
      if (now === "targets") list?.focus();
      else if (now === "custom") form?.focus();
      else field?.focus();
    });
  });

  // The picker is never taller than the room between the top of the pane
  // and what holds it.
  $effect(() => {
    const holder = box?.parentElement;
    if (box === null || holder == null) return;
    const bound = holder.closest<HTMLElement>("[data-session]") ?? document.documentElement;
    const measure = () => {
      room = Math.max(120, holder.getBoundingClientRect().top - bound.getBoundingClientRect().top - 14);
    };
    measure();
    const watch = new ResizeObserver(measure);
    watch.observe(holder);
    watch.observe(bound);
    return () => watch.disconnect();
  });

  // A press anywhere outside puts it away.
  $effect(() => {
    const away = (e: PointerEvent) => {
      if (box !== null && !box.contains(e.target as Node)) onclose();
    };
    window.addEventListener("pointerdown", away, true);
    return () => window.removeEventListener("pointerdown", away, true);
  });

  // The marked row stays in view as the arrows move it.
  $effect(() => {
    const at = step === "targets" ? mark : pick;
    box?.querySelector<HTMLElement>(`#${CSS.escape(rowId(at))}`)?.scrollIntoView({ block: "nearest" });
  });

  function open(next: Step) {
    step = next;
    filter = "";
    picked = 0;
  }

  function take(at: number) {
    const row = rows[at];
    if (row === undefined || row.off) return;
    if (row.id === "uncommitted") onstart({ type: "uncommittedChanges" });
    else open(row.id);
  }

  function takeListed(at: number) {
    if (step === "base") {
      const branch = branches[at];
      if (branch !== undefined) onstart({ type: "baseBranch", branch: branch.name });
    } else {
      const commit = commits[at];
      if (commit !== undefined) onstart({ type: "commit", sha: commit.sha, title: commit.subject });
    }
  }

  function startCustom() {
    const target = customTarget(words);
    if (target !== null) onstart(target);
  }

  function onkeydown(e: KeyboardEvent) {
    if (e.isComposing || e.keyCode === 229) return;
    const plain = !e.shiftKey && !e.altKey && !e.metaKey && !e.ctrlKey;
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      if (step === "targets") onback();
      else open("targets");
      return;
    }
    if (step === "custom") {
      if (e.key === "Enter" && plain) {
        e.preventDefault();
        startCustom();
      }
      return;
    }
    if (!plain) return;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const by = e.key === "ArrowDown" ? 1 : -1;
      if (step === "targets") moved = stepMark(rows, mark, by);
      else if (listed > 0) picked = (pick + by + listed) % listed;
      return;
    }
    if (e.key === "Enter" || (step === "targets" && e.key === "ArrowRight" && rows[mark]?.next)) {
      e.preventDefault();
      if (step === "targets") take(mark);
      else takeListed(pick);
    }
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  bind:this={box}
  class="picker"
  data-card
  style:max-height={room === null ? undefined : `${room}px`}
  {onkeydown}
  data-testid="review-picker"
  data-step={step}
>
  {#if step === "targets"}
    <p class="head" data-testid="review-picker-head"><b>Review with <Plain text={agent} /></b></p>
    <div
      bind:this={list}
      class="rows"
      id="{id}-targets"
      role="listbox"
      tabindex="0"
      aria-label="What {agent} reviews"
      aria-activedescendant={rowId(mark)}
    >
      {#each rows as row, at (row.id)}
        <button
          class="row"
          class:on={at === mark}
          class:off={row.off}
          id={rowId(at)}
          role="option"
          tabindex="-1"
          aria-selected={at === mark}
          aria-disabled={row.off}
          onpointerdown={(e) => e.preventDefault()}
          onclick={() => take(at)}
          onpointermove={(e) => {
            if ((e.movementX !== 0 || e.movementY !== 0) && !row.off) moved = at;
          }}
          data-testid="review-target"
          data-target={row.id}
        >
          <span class="ic"><Icon name={ICONS[row.id]} size={13} /></span>
          <span class="name"
            ><Plain text={row.name} /><span class="sep">,</span> <small data-testid="review-target-about"
              ><Plain text={row.about} /></small
            ></span
          >
          <span class="extra" data-testid="review-target-extra"
            >{#if row.files !== null}{filesSaid(row.files)} <span class="plus">+{row.files.add}</span>
              <span class="minus">−{row.files.del}</span>{:else if row.commits !== null}{commitsSaid(row.commits)}{/if}{#if row.next}<kbd
                aria-hidden="true">→</kbd
              >{/if}</span
          >
        </button>
      {/each}
    </div>
    <p class="keys" aria-hidden="true">
      <span><kbd>↑</kbd> <kbd>↓</kbd> choose</span>
      <span><kbd>↵</kbd> review</span>
      <span><kbd>esc</kbd> {backTo}</span>
    </p>
  {:else if step === "custom"}
    <p class="head">
      <button class="back" tabindex="-1" onclick={() => open("targets")} aria-label="Back to the targets" data-testid="review-back"
        ><Icon name="chev" size={12} /></button
      ><b>Custom instructions</b>
    </p>
    <div class="form">
      <textarea
        bind:this={form}
        bind:value={words}
        rows="3"
        maxlength="4000"
        placeholder="What should {agent} look at?"
        aria-label="What {agent} should review"
        data-testid="review-words"
      ></textarea>
      <div class="ways">
        <span class="hint"><Plain text={agent} /> reviews the project by these words.</span>
        <span class="sp"></span>
        <button type="button" class="btn t" onclick={onclose} data-testid="review-cancel">Cancel</button>
        <button type="button" class="btn pri" disabled={words.trim() === ""} onclick={startCustom} data-testid="review-start"
          >Start review</button
        >
      </div>
    </div>
  {:else}
    <p class="head">
      <button class="back" tabindex="-1" onclick={() => open("targets")} aria-label="Back to the targets" data-testid="review-back"
        ><Icon name="chev" size={12} /></button
      ><b>{step === "base" ? "Against a base branch" : "A commit"}</b>
    </p>
    <label class="filter">
      <Icon name="search" size={12} />
      <input
        bind:this={field}
        bind:value={filter}
        oninput={() => (picked = 0)}
        autocomplete="off"
        spellcheck="false"
        placeholder={step === "base" ? "Filter branches" : "Filter by hash or subject"}
        role="combobox"
        aria-expanded="true"
        aria-controls="{id}-{step}"
        aria-activedescendant={listed > 0 ? rowId(pick) : undefined}
        data-testid="review-filter"
      />
    </label>
    {#if listed === 0}
      <p class="empty" data-testid="review-empty">
        {#if targets === null}
          Reading the {step === "base" ? "branches" : "commits"}…
        {:else if filter.trim() === ""}
          {step === "base" ? "No other branch to compare with." : "No commits yet."}
        {:else}
          No {step === "base" ? "branch" : "commit"} matches <code><Plain text={filter.trim()} /></code>.
        {/if}
      </p>
    {:else}
      <div class="rows" id="{id}-{step}" role="listbox" aria-label={step === "base" ? "Branches" : "Commits"}>
        {#if step === "base"}
          {#each branches as branch, at (branch.name)}
            <button
              class="row"
              class:on={at === pick}
              id={rowId(at)}
              role="option"
              tabindex="-1"
              aria-selected={at === pick}
              onpointerdown={(e) => e.preventDefault()}
              onclick={() => takeListed(at)}
              onpointermove={(e) => {
                if (e.movementX !== 0 || e.movementY !== 0) picked = at;
              }}
              data-testid="review-branch"
            >
              <span class="ic"><Icon name="branch" size={13} /></span>
              <span class="name"
                ><span class="mono"><Plain text={branch.name} /></span>{#if branch.isDefault}
                  <span class="tag">default</span>{/if}<span class="sep">,</span>
                <small><Plain text={branch.about} /></small></span
              >
              <span class="extra">{commitsSaid(branch.ahead)}</span>
            </button>
          {/each}
        {:else}
          {#each commits as commit, at (commit.sha)}
            <button
              class="row"
              class:on={at === pick}
              id={rowId(at)}
              role="option"
              tabindex="-1"
              aria-selected={at === pick}
              onpointerdown={(e) => e.preventDefault()}
              onclick={() => takeListed(at)}
              onpointermove={(e) => {
                if (e.movementX !== 0 || e.movementY !== 0) picked = at;
              }}
              data-testid="review-commit"
            >
              <span class="ic"><Icon name="commit" size={13} /></span>
              <span class="name"
                ><span class="mono">{commit.short}</span> <Plain text={commit.subject} /><span class="sep">,</span>
                <small>{commit.age}</small></span
              >
              <span class="extra"></span>
            </button>
          {/each}
        {/if}
      </div>
    {/if}
    <p class="keys" aria-hidden="true">
      <span><kbd>↑</kbd> <kbd>↓</kbd> choose</span>
      <span><kbd>↵</kbd> review</span>
      <span><kbd>esc</kbd> back to the targets</span>
    </p>
  {/if}
</div>

<style>
  .picker {
    position: absolute;
    left: 0;
    right: 0;
    bottom: calc(100% + 6px);
    z-index: 5;
    max-width: 560px;
    display: flex;
    flex-direction: column;
    padding: 4px;
    border-radius: calc(var(--radius) + 2px);
    background: var(--paint-surface);
    box-shadow:
      0 0 0 1px var(--divider, var(--rule)),
      0 12px 32px color-mix(in srgb, black 24%, transparent);
    font-family: var(--chrome);
    font-size: var(--row-size);
    white-space: normal;
    text-transform: none;
    letter-spacing: normal;
    cursor: default;
  }

  .head {
    flex: none;
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 0;
    padding: 5px 8px 6px;
    font-size: var(--label-size);
    color: var(--ink-3);
  }

  .head b {
    font-weight: 600;
    color: var(--ink-2);
    letter-spacing: var(--label-track-fine, 0);
    text-transform: var(--label-case, none);
  }

  .back {
    display: grid;
    place-items: center;
    padding: 0;
    border: 0;
    background: none;
    color: var(--ink-3);
    cursor: pointer;
  }

  .back :global(svg) {
    transform: rotate(180deg);
  }

  .back:hover {
    color: var(--ink);
  }

  .rows {
    min-height: 0;
    overflow-y: auto;
    overscroll-behavior: contain;
    outline: none;
  }

  .row {
    display: grid;
    grid-template-columns: 18px minmax(0, 1fr) auto;
    align-items: center;
    column-gap: 8px;
    width: 100%;
    padding: 6px 8px;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    font: inherit;
    font-size: var(--row-size);
    color: var(--ink-2);
    text-align: left;
    outline: none;
    cursor: pointer;
  }

  .row.on {
    background: var(--accent-soft);
    color: var(--ink);
  }

  .row.off {
    opacity: 0.55;
    cursor: default;
  }

  .ic {
    display: grid;
    place-items: center;
    color: var(--ink-3);
  }

  .row.on .ic {
    color: var(--accent);
  }

  .name {
    min-width: 0;
    color: var(--ink);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .name small {
    display: block;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: calc(var(--meta-size) - 0.5px);
    color: var(--ink-3);
  }

  /* A screen reader hears a row's parts apart by a comma drawn at no
     size. */
  .sep {
    display: inline-block;
    width: 0;
    overflow: hidden;
  }

  .mono {
    font-family: var(--mono);
    font-size: calc(var(--row-size) - 0.5px);
  }

  .tag {
    margin-left: 4px;
    padding: 0 5px;
    border-radius: var(--radius-tag, 6px);
    box-shadow: inset 0 0 0 1px var(--rule-strong);
    font-size: calc(var(--meta-size) - 1.5px);
    color: var(--ink-3);
  }

  .extra {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: var(--label-size);
    color: var(--ink-3);
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
  }

  .extra kbd {
    font: inherit;
    color: var(--ink-3);
  }

  .plus {
    color: var(--add);
  }

  .minus {
    color: var(--del);
  }

  .filter {
    flex: none;
    display: flex;
    align-items: center;
    gap: 6px;
    height: 26px;
    margin: 0 4px 4px;
    padding: 0 8px;
    border-radius: var(--radius-sm);
    background: var(--surface-2);
    box-shadow: inset 0 0 0 1px var(--rule);
    color: var(--ink-3);
  }

  .filter:focus-within {
    box-shadow: inset 0 0 0 1px var(--accent);
  }

  .filter input {
    flex: 1;
    min-width: 0;
    padding: 0;
    border: 0;
    background: none;
    font: inherit;
    font-size: var(--row-size);
    color: var(--ink);
    outline: none;
  }

  .filter input::placeholder {
    color: var(--ink-3);
  }

  .empty {
    margin: 0;
    padding: 8px 8px 6px;
    color: var(--ink-2);
  }

  .empty code {
    font-family: var(--mono);
    font-size: 0.92em;
  }

  .keys {
    flex: none;
    display: flex;
    flex-wrap: wrap;
    gap: 4px 14px;
    margin: 4px -4px -4px;
    padding: 6px 10px;
    border-top: 1px solid var(--divider, var(--rule));
    font-size: calc(var(--meta-size) - 0.5px);
    color: var(--ink-3);
  }

  .keys kbd {
    font: inherit;
    font-size: calc(var(--meta-size) - 1px);
    padding: 0 4px;
    border-radius: 4px;
    box-shadow: inset 0 0 0 1px var(--rule-strong);
    color: var(--ink-2);
    text-transform: none;
    letter-spacing: 0;
  }

  .form {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 4px 8px 8px;
  }

  textarea {
    min-height: 64px;
    max-height: 40vh;
    padding: 7px 9px;
    border: 0;
    border-radius: var(--radius);
    background: var(--surface-2);
    box-shadow: inset 0 0 0 1px var(--rule);
    font: inherit;
    font-size: var(--conv-small, var(--row-size));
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

  .ways {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .sp {
    flex: 1;
  }

  .hint {
    font-size: var(--conv-fine, calc(var(--meta-size) - 0.5px));
    color: var(--ink-3);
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
</style>
