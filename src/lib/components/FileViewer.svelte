<script lang="ts">
  import MediaFile from "$lib/components/MediaFile.svelte";
  import MediaStack from "$lib/components/MediaStack.svelte";
  import PluginView from "$lib/components/PluginView.svelte";
  import {
    absolute,
    canDiff,
    canPreview,
    closeViewer,
    effectiveView,
    files,
    isPicture,
    knownClean,
    pick,
    selectedEntry,
    setView,
    treeRoot,
    turnOf,
    type View,
  } from "$lib/files.svelte";
  import { lastSegment } from "$lib/paths";
  import { editAt } from "$lib/editor.svelte";
  import { chordFor, describe } from "$lib/keys.svelte";

  interface Props {
    /** No bar of its own: the editor's column shows a file's diff and its
        rendering this way, under its own tabs. */
    bare?: boolean;
    /** What the bar's close button does: the viewer closes, or in editor
        mode the editor comes back. */
    onClose?: () => void;
  }

  let { bare = false, onClose = closeViewer }: Props = $props();

  // Phase 2 swaps this rendering for @codemirror/merge on a diff and a
  // read-only EditorView on content, which is also where side-by-side comes
  // from: the merge view does two columns natively, so hand-rolling one here
  // would be thrown away. The chrome around it is what matters now.
  let entry = $derived(selectedEntry());
  let view = $derived(effectiveView());
  let diff = $derived(files.diff);
  let content = $derived(files.content);

  let viewer: HTMLDivElement;

  /** The switch in the bar: every way a file is shown, the one on screen
      marked and one this file does not have dimmed, with why. A picture is
      only ever itself; a file that cannot be shown has no switch. */
  let choices = $derived.by((): { view: View; label: string; why: string | null }[] => {
    if (entry === null) return [];
    const picture = isPicture(entry);
    if (entry.binary && !picture) return [];
    const changed = canDiff(entry);
    return [
      { view: "diff", label: "Diff", why: picture ? "A picture has no diff" : changed ? null : knownClean() ? "No uncommitted changes" : "No diff to show" },
      {
        view: "content",
        label: "Whole file",
        why: picture
          ? "A picture has no text"
          : entry.status === "D"
            ? "Deleted"
            : files.range !== null
              ? "Only the change is shown here"
              : null,
      },
      ...(picture || canPreview(entry) ? [{ view: "rendered" as const, label: "Rendered", why: null }] : []),
    ];
  });
  let shownView = $derived(entry !== null && isPicture(entry) ? "rendered" : view);
  /** The folder is let go before the name when the bar is narrow. */
  let folder = $derived(entry === null ? "" : entry.path.slice(0, entry.path.lastIndexOf("/") + 1));

  /** The place asked for, when it is this file's: a line or a range. */
  let target = $derived(
    entry !== null && files.target?.path === entry.path ? files.target : null,
  );
  const marked = (line: number | null | undefined) =>
    target !== null &&
    line !== null &&
    line !== undefined &&
    line >= target.line &&
    line <= (target.to ?? target.line);

  /** The lines the user selected, when they are this file's. */
  let picked = $derived(
    entry !== null && files.picked?.path === entry.path ? files.picked : null,
  );
  const inPick = (line: number | null | undefined) =>
    picked !== null && line !== null && line !== undefined && line >= picked.from && line <= picked.to;

  // The mouse selection, read off the document: the rows it touches make
  // the pick, which outlives the selection itself. A click in the viewer
  // lets the pick go; a click anywhere else, the agent above all, keeps it.
  $effect(() => {
    const onSelectionChange = () => {
      const selection = document.getSelection();
      if (!viewer || selection === null || selection.rangeCount === 0) return;
      const range = selection.getRangeAt(0);
      if (range.collapsed) {
        if (viewer.contains(range.startContainer)) pick(null);
        return;
      }
      let from: number | null = null;
      let to: number | null = null;
      for (const row of viewer.querySelectorAll<HTMLTableRowElement>("tr[data-line]")) {
        const own = document.createRange();
        own.selectNodeContents(row);
        // Touched with some of its text, not met at an edge: the selection
        // starts before the row ends and ends after the row starts.
        const touched =
          range.compareBoundaryPoints(Range.END_TO_START, own) === -1 &&
          range.compareBoundaryPoints(Range.START_TO_END, own) === 1;
        if (!touched) continue;
        const line = Number(row.dataset.line);
        from = from === null ? line : Math.min(from, line);
        to = to === null ? line : Math.max(to, line);
      }
      if (from !== null && to !== null) pick({ from, to });
    };
    document.addEventListener("selectionchange", onSelectionChange);
    return () => document.removeEventListener("selectionchange", onSelectionChange);
  });

  /** The line drawn nearest to one a diff leaves out. */
  function nearest(line: number): HTMLElement | null {
    if (line <= 0) return null;
    let best: HTMLElement | null = null;
    let away = Infinity;
    for (const row of viewer.querySelectorAll<HTMLElement>("tr[data-line]")) {
      const off = Math.abs(Number(row.dataset.line) - line);
      if (off < away) [best, away] = [row, off];
    }
    return best;
  }

  // Once the lines are there, bring the target into view. Bound to what is
  // rendered, so it runs again when the content arrives after the target.
  $effect(() => {
    target;
    content;
    diff;
    if (target === null || !viewer) return;
    const { line } = target;
    queueMicrotask(() =>
      (viewer.querySelector(".target") ?? nearest(line))?.scrollIntoView({ block: "center" }),
    );
  });
</script>

<div
  class="viewer"
  data-testid="viewer"
  data-view={files.pluginView !== null ? "plugin" : files.picture !== null ? "picture" : files.media !== null ? "media" : view}
  bind:this={viewer}
>
  {#if bare}
    <!-- Under the editor's tabs, which name the file. -->
  {:else if files.pluginView !== null}
    <div class="bar">
      <span class="path" title={files.pluginView.plugin} data-testid="plugin-view-name">{files.pluginView.plugin}</span>
      <button class="close" onclick={onClose} aria-label="Close the viewer">Esc</button>
    </div>
  {:else if files.picture !== null}
    <div class="bar">
      <span class="path" title={files.picture.caption} data-testid="picture-caption">{files.picture.caption}</span>
      <button class="close" onclick={onClose} aria-label="Close the viewer">Esc</button>
    </div>
  {:else if files.media !== null}
    <div class="bar">
      <span class="path" title={files.media.files.join("\n")} data-testid="media-caption"
        >{files.media.caption ?? `${files.media.files.length} ${files.media.files.length === 1 ? "file" : "files"}`}</span
      >
      <button class="close" onclick={onClose} aria-label="Close the viewer">Esc</button>
    </div>
  {:else if files.unshown !== null}
    <div class="bar">
      <span class="path" title={files.unshown.path}>{files.unshown.path}</span>
      <button class="close" onclick={onClose} aria-label="Close the viewer">Esc</button>
    </div>
  {:else if entry !== null}
    <div class="bar">
      <span class="path file" title={entry.path}
        ><span class="dir"><bdi>{folder}</bdi></span><span class="name">{lastSegment(entry.path)}</span></span
      >
      {#if choices.length > 0}
        <span
          class="views"
          role="radiogroup"
          aria-label="How the file is shown"
          title="Switch the view ({describe(chordFor('view'))})"
          data-testid="viewer-views"
        >
          {#each choices as choice (choice.view)}
            <button
              role="radio"
              aria-checked={shownView === choice.view}
              class={{ on: shownView === choice.view }}
              disabled={choice.why !== null}
              title={choice.why}
              onclick={() => setView(choice.view)}
              data-testid="view-{choice.view}">{choice.label}</button
            >
          {/each}
        </span>
      {/if}
      {#if entry.status !== "D" && !entry.binary}
        <!-- To the editor at the line the viewer marks, or the first. -->
        <button
          class="edit"
          onclick={() => editAt(entry.path, target !== null && target.line > 0 ? target.line : picked?.from)}
          title="Edit this file in editor mode"
          data-testid="viewer-edit">Edit</button
        >
      {/if}
      <button class="close" onclick={onClose} aria-label="Close the viewer">Esc</button>
    </div>
  {/if}
  {#if target?.note}
    <p class="note" data-testid="viewer-note">{target.note}</p>
  {/if}
  {#if target?.diff && !files.loading && files.error === null}
    <!-- What the agent asked for, said plainly: the change in a commit, or
         that there is none to show. -->
    {#if diff !== null && (diff.lines.length > 0 || diff.binary)}
      {#if target.rev && view === "diff"}
        <p class="said" data-testid="viewer-diff-of">Changes in {target.rev}</p>
      {/if}
    {:else if content !== null}
      <p class="said" data-testid="viewer-unchanged">
        {target.rev ? `No changes in ${target.rev}.` : "No uncommitted changes."}
      </p>
    {/if}
  {/if}
  {#if view === "diff" && turnOf(entry) !== null && !files.loading && files.error === null}
    <p class="said" data-testid="viewer-turn">
      {#await turnOf(entry)!.committed then committed}{committed ? "Committed since. " : ""}{/await}This is what this turn changed.
    </p>
  {/if}
  {#if files.pluginView !== null}
    <PluginView page={files.pluginView} />
  {:else if files.picture !== null}
    <div class="rendered" data-testid="viewer-picture">
      <img class="picture" src={files.picture.src} alt={files.picture.caption} />
    </div>
  {:else if files.media !== null}
    <MediaStack item={files.media} />
  {:else if files.unshown !== null}
    <p class="empty" data-testid="viewer-unshown">{files.unshown.why}</p>
  {:else if entry === null}
    <p class="empty">Pick a file to read it.</p>
  {:else if isPicture(entry) || view === "rendered"}
    <!-- A picture, or a document rendered: read where it is, as what the
         agent presents is, and read again when the tree moves or the core
         sees the file change. -->
    {const path = $derived(absolute(entry.path))}
    {const reload = $derived(`${files.treeReads}:${files.shownReads}`)}
    {#if path !== null}
      <div class="rendered" data-testid="viewer-rendered">
        <MediaFile {path} alt={lastSegment(entry.path)} root={treeRoot()} {reload} again={reload} />
      </div>
    {/if}
  {:else if entry.binary}
    <p class="empty">Binary file, not shown.</p>
  {:else if view === "diff" && diff !== null && diff.lines.length > 0}
    <table class="lines diff">
      <tbody>
        {#each diff!.lines as line, i (i)}
          <tr
            class={[line.kind, { target: marked(line.new), picked: inPick(line.new) }]}
            data-line={line.new ?? undefined}
          >
            <td class="num">{line.old ?? ""}</td>
            <td class="num">{line.new ?? ""}</td>
            <td class="sign">{line.kind === "add" ? "+" : line.kind === "del" ? "−" : ""}</td>
            <td class="text">{line.text}</td>
          </tr>
        {/each}
      </tbody>
    </table>
  {:else if content !== null && content.lines.length > 0}
    <table class="lines">
      <tbody>
        {#each content!.lines as line, i (i)}
          <tr class={{ target: marked(i + 1), picked: inPick(i + 1) }} data-line={i + 1}>
            <td class="num">{i + 1}</td>
            <td class="text">{line}</td>
          </tr>
        {/each}
      </tbody>
    </table>
  {:else if files.loading}
    <p class="empty">Reading…</p>
  {:else if content?.binary || diff?.binary}
    <p class="empty">Binary file, not shown.</p>
  {:else}
    <p class="empty">
      {entry.status === "D" ? "This file was deleted." : "Nothing to show."}
    </p>
  {/if}

  {#if diff?.truncated || content?.truncated}
    <p class="empty">Cut short: this file is too long to render in full.</p>
  {/if}
</div>

<style>
  .bar {
    display: flex;
    align-items: baseline;
    gap: 10px;
    padding: 6px var(--pane-pad);
    border-bottom: 1px solid var(--head-rule);
    position: sticky;
    top: 0;
    background: var(--paint-surface);
    z-index: 1;
  }

  .bar .path {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-family: var(--chrome);
    font-size: 11px;
    color: var(--ink-2);
  }

  /* The name is always whole: the folder gives way from its left end, and
     where the name and the buttons do not fit beside each other the
     buttons go to a line of their own. */
  .bar:has(.file) {
    flex-wrap: wrap;
    container-type: inline-size;
  }

  .bar .file {
    display: grid;
    grid-template-columns: minmax(0, max-content) auto;
    justify-content: start;
    flex: 1 1 0;
    min-width: min-content;
    max-width: 100%;
  }

  .dir {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    direction: rtl;
  }

  .views {
    flex: none;
    display: inline-flex;
    gap: 2px;
    margin-left: auto;
  }

  .views button {
    border: 1px solid transparent;
    border-radius: var(--radius-sm);
    background: none;
    font-family: var(--chrome);
    font-size: var(--label-size);
    letter-spacing: var(--label-track-tight);
    text-transform: var(--label-case);
    white-space: nowrap;
    color: var(--ink-3);
    padding: 1px 4px;
    cursor: pointer;
  }

  .views button.on {
    color: var(--accent);
    background: var(--paint-surface);
    border-color: var(--rule);
  }

  .views button:hover:not(.on, :disabled) {
    color: var(--ink);
  }

  .views button:disabled {
    opacity: 0.45;
    cursor: default;
  }

  @container (max-width: 330px) {
    .dir {
      display: none;
    }

    .views button {
      padding-inline: 2px;
    }

    .close,
    .edit {
      padding-inline: 7px;
    }
  }

  .close,
  .edit {
    flex: none;
    font-family: var(--chrome);
    font-size: var(--btn-size);
    font-weight: var(--btn-weight);
    letter-spacing: var(--label-track-tight);
    text-transform: var(--label-case);
    padding: 2px 8px;
    border: 1px solid var(--rule);
    border-radius: var(--radius);
    background: none;
    color: var(--ink-3);
    cursor: pointer;
  }

  .close:hover,
  .edit:hover {
    color: var(--accent);
    border-color: var(--accent);
  }

  tr.target td {
    background: var(--accent-soft);
  }

  /* The place asked for stands between two rules, and a line the diff adds
     keeps the colour that says so. */
  tr.target.add td {
    background: none;
  }

  tr.target:not(tr.target + tr.target) td {
    box-shadow: inset 0 1px 0 var(--accent);
  }

  tr.target:not(:has(+ tr.target)) td {
    box-shadow: inset 0 -1px 0 var(--accent);
  }

  tr.target:not(tr.target + tr.target):not(:has(+ tr.target)) td {
    box-shadow:
      inset 0 1px 0 var(--accent),
      inset 0 -1px 0 var(--accent);
  }

  /* The lines the user selected, kept marked after the selection itself
     has gone with the keyboard. */
  tr.picked td {
    background: color-mix(in srgb, var(--accent) 14%, transparent);
  }

  .said {
    margin: 0;
    padding: 6px 12px;
    font-size: 12px;
    line-height: 1.5;
    color: var(--muted);
    border-bottom: 1px solid var(--head-rule);
  }

  .note {
    margin: 0;
    padding: 8px 12px;
    font-size: 12.5px;
    line-height: 1.5;
    color: var(--ink);
    background: var(--accent-soft);
    border-bottom: 1px solid var(--head-rule);
  }

  .viewer {
    height: 100%;
    overflow: auto;
    background: var(--clear-surface);
  }

  .rendered {
    padding: 12px var(--pane-pad) 24px;
  }

  .picture {
    max-width: 100%;
    height: auto;
    border: 1px solid var(--rule);
    border-radius: var(--radius);
    background: var(--bg);
  }

  .lines {
    border-collapse: collapse;
    width: 100%;
    font-family: var(--mono);
    font-size: 11.5px;
    line-height: 1.55;
  }

  td {
    padding: 0 6px;
    vertical-align: top;
    white-space: pre;
  }

  .num {
    width: 1%;
    text-align: right;
    color: var(--ink-3);
    -webkit-user-select: none;
    user-select: none;
    font-variant-numeric: tabular-nums;
  }

  .sign {
    width: 1%;
    text-align: center;
    user-select: none;
    color: var(--ink-3);
  }

  .text {
    color: var(--ink-2);
    width: 100%;
  }

  .diff .add {
    background: color-mix(in srgb, var(--add) 12%, transparent);
  }

  .diff .add .text,
  .diff .add .sign {
    color: var(--add);
  }

  .diff .del {
    background: color-mix(in srgb, var(--del) 12%, transparent);
  }

  .diff .del .text,
  .diff .del .sign {
    color: var(--del);
  }

  .diff .hunk .text {
    color: var(--accent);
  }

  .diff .hunk {
    background: var(--accent-soft);
  }

  .empty {
    margin: 0;
    padding: 16px var(--pane-pad);
    font-size: 13px;
    color: var(--ink-3);
  }
</style>
