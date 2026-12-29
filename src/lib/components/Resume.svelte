<script lang="ts">
  import { fromAction } from "svelte/attachments";
  import { onMount } from "svelte";
  import { coversBrowser } from "$lib/browser.svelte";
  import { harnessTag, installed } from "$lib/harness.svelte";
  import { lastSegment } from "$lib/paths";
  import { returnFocus } from "$lib/layout.svelte";
  import { closeResume, offered, pickResume, resume, startedBy } from "$lib/resume.svelte";
  import { ago } from "$lib/thread";
  import { hasName, historyLabel, turnAt, type HistoryEntry } from "$lib/sessions.svelte";
  import { workspace } from "$lib/workspace.svelte";
  import SheetClose from "$lib/components/SheetClose.svelte";
  import { windowDialog } from "$lib/windowDialogs.svelte";

  /**
   * The sessions to resume, over the workbench like the settings: a filter
   * with the keyboard in it, the sessions under it, Enter or a click on one
   * starts it, Escape closes.
   */

  let dialog: HTMLDivElement;
  let field = $state<HTMLInputElement | null>(null);
  let cursor = $state(0);

  // The keyboard is taken on the way in and handed back on the way out,
  // whichever way the dialog closed.
  onMount(() => {
    dialog.focus();
    field?.focus();
    return returnFocus;
  });

  let rows = $derived(offered());
  let project = $derived(workspace.open.find((open) => open.path === resume.project));
  let counted = $derived(
    [rows.length, resume.agent === null ? null : harnessTag(resume.agent), rows.length === 1 ? "session" : "sessions", "to resume"]
      .filter((part) => part !== null)
      .join(" "),
  );
  let heading = $derived(`${project?.name ?? ""}: ${counted}`);

  function pick(index: number) {
    if (rows[index] !== undefined) pickResume(rows[index]);
  }

  /** Every agent's sessions together say whose each is, when there is more
      than one agent to tell apart. */
  let mixed = $derived(resume.agent === null && installed().length > 1);

  // The cursor stays within whatever the filter leaves.
  $effect(() => {
    if (cursor >= rows.length) cursor = Math.max(0, rows.length - 1);
  });

  function onKeydown(e: KeyboardEvent) {
    switch (e.key) {
      case "Escape":
        e.preventDefault();
        e.stopPropagation();
        closeResume();
        return;
      case "ArrowDown":
        cursor = Math.min(cursor + 1, Math.max(0, rows.length - 1));
        break;
      case "ArrowUp":
        cursor = Math.max(cursor - 1, 0);
        break;
      case "Enter":
        pick(cursor);
        break;
      default:
        return;
    }
    e.preventDefault();
  }

  /** What is said under a session's name: the worktree it ran in, the
      account it ran under, and whose it is when agents are mixed. */
  function said(entry: HistoryEntry): { text: string; title: string | undefined; testid: string }[] {
    const parts: { text: string; title: string | undefined; testid: string }[] = [];
    const starter = startedBy(entry);
    if (starter !== null) parts.push({ text: `Started by ${starter}`, title: starter, testid: "resume-starter" });
    if (entry.cwd) parts.push({ text: lastSegment(entry.cwd), title: entry.cwd, testid: "session-where" });
    if (entry.account !== null) parts.push({ text: entry.account, title: `account: ${entry.account}`, testid: "resume-account" });
    if (mixed) parts.push({ text: harnessTag(entry.agent), title: undefined, testid: "resume-agent" });
    return parts;
  }

  function onWindowKeydown(e: KeyboardEvent) {
    if (e.key === "Escape" && !dialog.contains(e.target as Node)) closeResume();
  }
</script>

<svelte:window onkeydown={onWindowKeydown} />

<!-- svelte-ignore a11y_click_events_have_key_events -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="s-scrim" onclick={closeResume} {@attach windowDialog(closeResume)} {@attach fromAction(coversBrowser)} data-testid="resume-scrim">
  <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div
    class="dialog s-dialog s-sheet"
    data-card
    role="dialog"
    aria-modal="true"
    aria-labelledby="resume-title"
    tabindex="-1"
    bind:this={dialog}
    onclick={(e) => e.stopPropagation()}
    onkeydown={onKeydown}
    data-testid="resume"
  >
    <header class="s-sheet-head">
      <h2 class="s-sheet-title" id="resume-title">{heading}</h2>
      <SheetClose onclick={closeResume} testid="resume-close" />
    </header>
    <div class="s-sheet-body">
      <input
        class="s-field"
        bind:this={field}
        bind:value={resume.query}
        placeholder="filter by name, id or worktree"
        autocomplete="off"
        spellcheck="false"
        aria-label="Filter"
        data-testid="resume-filter"
      />
      <div class="s-card s-opts list" role="listbox" aria-label="Sessions to resume">
        {#each rows as entry, index (entry.id)}
          {const parts = $derived(said(entry))}
          <button
            class={["s-opt", { lit: index === cursor }]}
            role="option"
            aria-selected={index === cursor}
            tabindex="-1"
            onclick={() => pickResume(entry)}
            title={historyLabel(entry)}
            data-testid="resume-row"
          >
            <span class="s-opt-name"
              ><span class={["label", { unnamed: !hasName(entry) }]}>{historyLabel(entry)}</span
              >{#if parts.length > 0}<span class="s-opt-sub"
                  >{#each parts as part, at (part.testid)}{#if at > 0}<span aria-hidden="true">{" · "}</span>{/if}<span
                      class="where"
                      title={part.title}
                      data-testid={part.testid}>{part.text}</span
                    >{/each}</span
                >{/if}</span
            >
            <span class="s-opt-aside">{ago(turnAt(entry) / 1000)}</span>
          </button>
        {:else}
          <p class="s-say quiet none">Nothing matches.</p>
        {/each}
      </div>
    </div>
  </div>
</div>

<style>
  .dialog {
    width: min(560px, calc(100vw - 48px));
  }

  .s-field {
    flex: none;
    width: 100%;
  }

  .list {
    overflow-y: auto;
    scrollbar-width: thin;
  }

  .label {
    unicode-bidi: isolate;
  }

  /* A session nothing names reads "New session", quietly. */
  .label.unnamed {
    color: var(--ink-3);
  }

  .where {
    unicode-bidi: isolate;
  }

  .none {
    padding: 8px 14px;
  }
</style>
