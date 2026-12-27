<script lang="ts">
  import { fromAction } from "svelte/attachments";
  import { buildTree, flatten, parentOf, type Row, type TreeNode } from "$lib/tree";
  import { files, isOpen, toggleDir, visible } from "$lib/files.svelte";
  import { layout, overlayHoldsKeyboard } from "$lib/layout.svelte";
  import { theme } from "$lib/theme.svelte";
  import { userStyles } from "$lib/userStyles.svelte";
  import { cutMiddle, kindOf, rowLabel } from "$lib/treeRow";
  import Chevron from "./Chevron.svelte";
  import Icon from "./conversation/Icon.svelte";
  import { onMount, untrack } from "svelte";

  /** Rows that follow the tree's own in the same column, the media section
      under it, which the tree's one cursor runs on into: the keyboard stays
      on the tree, and these are driven from here. */
  export interface Beyond {
    /** The rows' element ids, in order. */
    ids: string[];
    /** Which of them the cursor is on, or -1 when it is in the tree. */
    cursor: number;
    onCursor: (index: number) => void;
    /** Enter or Space on one. */
    activate: (index: number) => void;
    /** Any other key on one, before the tree reads it: true when the
        section took it. */
    key?: (index: number, e: KeyboardEvent) => boolean;
    /** Left folds, Right unfolds, as they close and open a folder. */
    fold: (index: number, open: boolean) => void;
  }

  /** A name field in the tree: for a new file or folder, in place in the
      folder it goes in, or over a row being renamed. */
  export interface NameField {
    /** The folder a new one goes in, null for the top. */
    folder: string | null;
    /** The row being renamed, when it is a rename. */
    rename: string | null;
    /** A folder shown open before it exists, the field inside it. */
    pending: string | null;
    folderIcon: boolean;
    value: string;
    problem: string | null;
    label: string;
    /** What goes in the empty field, saying what it is for. */
    placeholder: string;
    /** Counts the namings begun: the field is one element for as long as
        one naming lasts, whatever the rows around it do. */
    session: number;
    onInput: (value: string) => void;
    onCommit: () => void;
    onCancel: () => void;
    /** The field lost the keyboard. */
    onLeave: () => void;
  }

  interface Props {
    /** Called when a file row is activated. Folders are handled here. */
    onOpen: (path: string) => void;
    /** A double-click on a file row. */
    onDouble?: (path: string) => void;
    /** Whether a file has edits not yet saved: its row carries a dot. */
    unsaved?: (path: string) => boolean;
    /** A click on the tree itself, below the last row. */
    onBlank?: () => void;
    /** The pane has focus: the keyboard belongs on the tree, so the arrows
        work without a click first. */
    focused?: boolean;
    beyond?: Beyond;
    field?: NameField | null;
    /** A right-click on a row, or on the tree below its rows with no path. */
    onMenu?: (path: string | null, dir: boolean, x: number, y: number) => void;
    /** The row the cursor is on, once the user has moved it, and whenever
        they move it after. */
    onCursorRow?: (row: { path: string; dir: boolean } | null) => void;
    /** A row marked while a menu for it is open. */
    marked?: string | null;
  }

  let {
    onOpen,
    onDouble,
    unsaved,
    onBlank,
    focused = false,
    beyond,
    field = null,
    onMenu,
    onCursorRow,
    marked = null,
  }: Props = $props();

  let root: HTMLDivElement;

  $effect(() => {
    // Read so a request to take the keyboard again re-runs this: the
    // viewer's close leaves the document's focus on nothing.
    layout.focusRequest;
    if (!focused || !root || overlayHoldsKeyboard()) return;
    const active = document.activeElement;
    if (active === root || root.contains(active)) return;
    // Another control of the same pane, the filter field most of all, keeps
    // the keyboard it was given; the tree takes it from anywhere else, the
    // editor beside it included.
    if (
      active !== null &&
      active.closest(".cm-editor") === null &&
      root.closest("section[data-pane]")?.contains(active)
    )
      return;
    root.focus();
  });

  let rows = $derived(flatten(buildTree(visible()), isOpen));

  /** Rows drawn beyond each end of the view, so a scroll of a few rows
      finds them drawn. */
  const OVERSCAN = 20;
  /** A row's height and the tree's padding above its first row, read from
      the page once a row is drawn; every row is the one height. */
  let rowHeight = $state(18);
  let padTop = $state(6);
  let scrollTop = $state(0);
  let viewHeight = $state(typeof window === "undefined" ? 800 : window.innerHeight);

  /** The rows drawn: those in view and a few either side. The rest are
      spacers of their height, so a tree of thousands of rows lays out and
      paints what is on screen and no more. */
  let start = $derived(Math.max(0, Math.floor((scrollTop - padTop) / rowHeight) - OVERSCAN));
  let end = $derived(
    Math.min(rows.length, Math.ceil((scrollTop - padTop + viewHeight) / rowHeight) + OVERSCAN),
  );
  /** The ranges of rows drawn: the view's, and the row the name field for
      a new file follows when that row is out of view, so the field always
      has its row beside it, wherever the tree is scrolled. */
  let ranges = $derived.by(() => {
    const view = { from: start, to: end };
    const after = placement?.after ?? -1;
    if (after < 0 || (after >= start && after < end)) return [view];
    const pin = { from: after, to: after + 1 };
    return after < start ? [pin, view] : [view, pin];
  });
  let drawn = $derived(ranges.flatMap((range) => rows.slice(range.from, range.to)));

  function isDrawn(index: number): boolean {
    return ranges.some((range) => index >= range.from && index < range.to);
  }

  /** Reads the row height and padding from the page, after a look or a
      stylesheet may have changed them. */
  function measureRows() {
    if (!root) return;
    const pad = parseFloat(getComputedStyle(root).paddingTop) || 0;
    if (pad !== padTop) padTop = pad;
    const one = root.querySelector<HTMLElement>(".row[role='treeitem']");
    const height = one === null ? 0 : parseFloat(getComputedStyle(one).height);
    if (height > 0 && height !== rowHeight) rowHeight = height;
    if (root.clientHeight > 0 && root.clientHeight !== viewHeight) viewHeight = root.clientHeight;
  }

  /** Scrolls the tree just enough to show a row of it, drawn or not. */
  function reveal(index: number) {
    if (!root || index < 0 || index >= rows.length) return;
    const top = padTop + index * rowHeight;
    const bottom = top + rowHeight;
    if (top < root.scrollTop) root.scrollTop = top;
    else if (bottom > root.scrollTop + root.clientHeight) root.scrollTop = bottom - root.clientHeight;
    scrollTop = root.scrollTop;
  }

  // Roving focus lives on the tree, not on every row: one tab stop, and arrow
  // keys move a cursor within it. That is what makes a few hundred rows
  // navigable without tabbing through all of them.
  let cursor = $state(0);

  // A file chosen elsewhere, by a search hit or the agent, takes the
  // cursor and is brought into view once, when it is chosen or its row
  // first appears. The tree's rows changing after that leave the scroll
  // where the user put it.
  let unrevealed: string | null = null;
  function revealSelected() {
    if (unrevealed === null) return;
    const path = unrevealed;
    const at = rows.findIndex((row) => row.node.path === path);
    if (at === -1) return;
    unrevealed = null;
    cursor = at;
    reveal(at);
  }
  $effect(() => {
    unrevealed = files.selected;
    untrack(revealSelected);
  });
  $effect(() => {
    rows;
    untrack(revealSelected);
  });

  let total = $derived(rows.length + (beyond?.ids.length ?? 0));

  // The rows shrink under the cursor when a folder or the section under
  // the tree folds: the cursor stays on the last row there is.
  $effect(() => {
    if (cursor > total - 1) cursor = Math.max(0, total - 1);
  });

  // The cursor stays on its row as the tree's rows come and go: on the
  // same file or folder while the tree has it, else on the row that took
  // its place or the tree's last row, rather than running on into the
  // sections beneath. On a row under the tree it keeps its place among
  // those rows, which the pane keeps on the row it was on.
  let held: { rows: Row[]; at: number } | null = null;
  $effect(() => {
    const now = rows;
    const at = cursor;
    untrack(() => {
      const was = held;
      held = { rows: now, at };
      if (was === null || was.rows === now || was.at !== at) return;
      let next = at;
      if (at >= was.rows.length) {
        // Over an empty tree a cursor nobody has put anywhere is the first
        // row's to be, not one of the sections'.
        if (was.rows.length === 0 && !touched) return;
        next = now.length + (at - was.rows.length);
      } else {
        const path = was.rows[at].node.path;
        const found = now.findIndex((row) => row.node.path === path);
        if (found !== -1) next = found;
        else if (at >= now.length && now.length > 0) next = now.length - 1;
      }
      if (next === at) return;
      cursor = next;
      held = { rows: now, at: next };
    });
  });

  /** The tree's row under the cursor, none when the cursor is beyond. */
  let active = $derived(cursor < rows.length ? rows[cursor] : undefined);
  /** Which of the rows beyond the cursor is on, -1 in the tree. */
  let beyondAt = $derived(cursor >= rows.length ? cursor - rows.length : -1);

  // The pane moves the cursor onto a row beyond, when what the agent
  // presented opens; the cursor's own moves are told back the same way.
  $effect(() => {
    const want = beyond?.cursor ?? -1;
    if (want >= 0) untrack(() => moveTo(rows.length + want));
  });
  $effect(() => {
    const at = beyondAt;
    untrack(() => beyond?.onCursor(at));
  });

  // Where a new file or folder is named: after the last row inside the
  // folder it goes in, a step in from it, under a folder shown before it
  // exists when there is one. A folder the tree draws as part of a longer
  // row, or not at all, puts the field at the end, its path written before.
  let placement = $derived.by(() => {
    if (field === null || field.rename !== null) return null;
    const host = field.pending ?? field.folder;
    if (host === null) return { after: rows.length - 1, depth: 0, prefix: "", virtual: null };
    let at = -1;
    for (let i = 0; i < rows.length; i++) {
      const node = rows[i].node;
      if (!node.dir) continue;
      if (node.path === host || host.startsWith(`${node.path}/`)) {
        if (at === -1 || node.path.length > rows[at].node.path.length) at = i;
      }
    }
    if (at === -1) {
      return field.pending === null
        ? { after: rows.length - 1, depth: 0, prefix: `${host}/`, virtual: null }
        : { after: rows.length - 1, depth: 1, prefix: "", virtual: { name: host, depth: 0 } };
    }
    const shown = rows[at];
    let end = at + 1;
    while (end < rows.length && rows[end].depth > shown.depth) end++;
    if (shown.node.path === host) {
      return { after: end - 1, depth: shown.depth + 1, prefix: "", virtual: null };
    }
    const rest = host.slice(shown.node.path.length + 1);
    if (field.pending !== null && field.pending === host) {
      return {
        after: end - 1,
        depth: shown.depth + 2,
        prefix: "",
        virtual: { name: rest, depth: shown.depth + 1 },
      };
    }
    return { after: end - 1, depth: shown.depth + 1, prefix: `${rest}/`, virtual: null };
  });

  // A naming that starts brings the end of its folder into view, where the
  // field is.
  $effect(() => {
    if (field?.session === undefined) return;
    untrack(() => {
      if (placement !== null) reveal(placement.after);
    });
  });

  /** The order the name field takes among the rows. */
  const FIELD_ORDER = 1;

  /** A row's order among the rest: none, which draws the rows as they are
      listed, and past the name field the one order after the field's. The
      tree is a flex column, and WebKit walks one in its children once for
      every order they hold, in each layout and each paint, so an order of
      its own on each of a few thousand rows makes every one of those walks
      take millions of steps. */
  function orderOf(index: number): number | undefined {
    if (placement === null || index <= placement.after) return undefined;
    return FIELD_ORDER + 1;
  }

  /** The user has put the cursor somewhere: by a key, a click or the menu.
      Until then it sits on the first row by default and says nothing. */
  let touched = $state(false);

  // Tells whoever asked where the user put the cursor, for where a new
  // file goes.
  $effect(() => {
    const row = active;
    if (!touched) return;
    untrack(() => onCursorRow?.(row === undefined ? null : { path: row.node.path, dir: row.node.dir }));
  });

  function menu(e: MouseEvent, row: Row | null) {
    if (onMenu === undefined) return;
    e.preventDefault();
    if (row !== null) {
      cursor = rows.indexOf(row);
      touched = true;
    }
    root.focus();
    onMenu(row?.node.path ?? null, row?.node.dir ?? true, e.clientX, e.clientY);
  }

  /** The field takes the keyboard as it opens, with the name selected up to
      its extension, so typing replaces the name and keeps the kind. */
  function takeKeys(node: HTMLInputElement) {
    node.focus();
    const dot = node.value.lastIndexOf(".");
    node.setSelectionRange(0, dot > 0 ? dot : node.value.length);
  }

  /** The field lost the keyboard. One taken off the page, or made for a
      naming that has ended, has nothing to say: only the field of the
      naming going on, still on the page, was left by the user. */
  function left(e: FocusEvent) {
    const input = e.currentTarget as HTMLElement;
    if (!input.isConnected || field === null) return;
    if (input.dataset.session !== String(field.session)) return;
    field.onLeave();
  }

  function fieldKeys(e: KeyboardEvent) {
    // Every key is the field's: the tree's arrows and Enter stand down.
    e.stopPropagation();
    if (e.key === "Enter") {
      e.preventDefault();
      field?.onCommit();
    } else if (e.key === "Escape") {
      e.preventDefault();
      field?.onCancel();
    }
  }

  /** A file's icon by its kind, a folder's by whether it is open. */
  function iconOf(node: TreeNode): string {
    if (node.dir) return isOpen(node) ? "dir-open" : "dir";
    return `page-${kindOf(node.name)}`;
  }

  /** Whether a row draws a change stat and a status letter or unsaved dot.
      A row with neither gives their columns to its name. */
  function columnsOf(node: TreeNode): { stat: boolean; letter: boolean } {
    if (node.dir) return { stat: false, letter: false };
    const entry = node.entry;
    return {
      stat: Boolean(entry && (entry.add || entry.del)),
      letter: (entry?.status ?? null) !== null || unsaved?.(node.path) === true,
    };
  }

  /** The names too long for their row, by path, cut in the middle so the
      end and the extension stay in view. A name not here is drawn whole. */
  let cuts = $state.raw(new Map<string, string>());
  let measuring: CanvasRenderingContext2D | null = null;
  let measuredFont = "";
  /** What each text measured in the font last measured in. */
  const widths = new Map<string, number>();
  /** Each name cut before in that font, by path, with the room worked out
      for it then: a row whose name and room are unchanged keeps its cut
      without reading its room from the page or measuring a cut again. */
  const kept = new Map<string, { name: string; room: number; cut: string }>();

  function measure(text: string): number {
    let width = widths.get(text);
    if (width === undefined) {
      width = measuring?.measureText(text).width ?? 0;
      widths.set(text, width);
    }
    return width;
  }

  /** Forgets every width and cut, for a font or a stylesheet that may
      measure them apart. */
  function forget() {
    measuredFont = "";
    widths.clear();
    kept.clear();
  }

  /** Cuts every name to the room its row gives it. The room is the name's
      own column, which the name does not size, so the cut never changes
      it. Only a name the canvas says may not fit has its room read from
      the page: the rest are measured against a room worked out from one
      row, the step each level in takes, and their change stat. */
  function recut() {
    if (!root) return;
    measureRows();
    const first = root.querySelector<HTMLElement>(".row > .name[data-path]");
    if (first === null) {
      if (cuts.size > 0) cuts = new Map();
      return;
    }
    const style = getComputedStyle(first);
    const font = `${style.fontStyle} ${style.fontWeight} ${style.fontSize} ${style.fontFamily}`;
    measuring ??= document.createElement("canvas").getContext("2d");
    if (measuring === null) return;
    if (font !== measuredFont) {
      forget();
      measuredFont = font;
      measuring.font = font;
    }
    const spacing = parseFloat(style.letterSpacing) || 0;
    const width = spacing === 0 ? measure : (text: string) => measure(text) + spacing * text.length;

    // The room a name spanning the row's last three columns has at the
    // first row's depth, read once; one with a stat or a letter gives up
    // the letter's column, the gaps and the stat.
    const step = parseFloat(getComputedStyle(root).getPropertyValue("--tree-step"));
    const firstRow = first.parentElement!;
    const firstDepth = Number(firstRow.style.getPropertyValue("--depth")) || 0;
    const rowStyle = getComputedStyle(firstRow);
    const gap = parseFloat(rowStyle.columnGap) || 0;
    const letter = parseFloat(rowStyle.gridTemplateColumns.split(" ").at(-1) ?? "") || 0;
    const wide = firstRow.getBoundingClientRect().right - parseFloat(rowStyle.paddingRight) - first.getBoundingClientRect().left;

    const next = new Map<string, string>();
    const unsure: { node: TreeNode; room: number }[] = [];
    for (const row of drawn) {
      const node = row.node;
      if (field?.rename === node.path) continue;
      let room = NaN;
      if (Number.isFinite(step) && Number.isFinite(wide)) {
        room = wide - (row.depth - firstDepth) * step;
        const shown = columnsOf(node);
        if (shown.stat || shown.letter) room -= 2 * gap + letter;
        // The stat's text in the name's font, which is larger than its own,
        // and the gap between its two counts, with a little to spare.
        if (shown.stat) room -= width(`+${node.entry!.add} −${node.entry!.del}`) + 8;
        if (width(node.name) <= room - 1) continue;
        const before = kept.get(node.path);
        if (before && before.name === node.name && before.room === room) {
          if (before.cut !== node.name) next.set(node.path, before.cut);
          continue;
        }
      }
      unsure.push({ node, room });
    }

    const rooms = unsure.map(({ node }) => {
      const name = document.getElementById(`tree-${node.path}`)?.querySelector<HTMLElement>(":scope > .name");
      return name ? name.getBoundingClientRect().width : Infinity;
    });
    unsure.forEach(({ node, room }, at) => {
      // A pixel short of the room, for what the canvas and the page measure
      // apart.
      const cut = cutMiddle(node.name, rooms[at] - 1, width);
      if (cut !== node.name) next.set(node.path, cut);
      if (Number.isFinite(room) && Number.isFinite(rooms[at])) kept.set(node.path, { name: node.name, room, cut });
    });
    if (next.size !== cuts.size || [...next].some(([path, cut]) => cuts.get(path) !== cut)) cuts = next;
  }

  let frame = 0;
  /** Cuts the names at the next frame, once what changed is laid out. */
  function recutLater() {
    cancelAnimationFrame(frame);
    frame = requestAnimationFrame(recut);
  }

  /** A font has arrived: what was measured before it may have been
      measured in another. */
  function fontsArrived() {
    forget();
    recutLater();
  }

  // Names are cut again as the rows change, once they are drawn, and when
  // the look, the interface or monospace font, the user's stylesheet, the
  // tree's width or a font that has arrived changes what fits.
  $effect(() => {
    // Unsaved edits give a row its letter's column, taking it from the name.
    for (const row of drawn) if (!row.node.dir) unsaved?.(row.node.path);
    field?.rename;
    untrack(recutLater);
  });

  $effect(() => {
    theme.look;
    theme.sans;
    theme.mono;
    userStyles.on;
    userStyles.css;
    untrack(() => {
      forget();
      recutLater();
      requestAnimationFrame(measureRows);
    });
  });

  onMount(() => {
    let wide = root.clientWidth;
    measureRows();
    const resized = new ResizeObserver(() => {
      viewHeight = root.clientHeight || viewHeight;
      if (root.clientWidth === wide) return;
      wide = root.clientWidth;
      recutLater();
    });
    resized.observe(root);
    document.fonts?.addEventListener("loadingdone", fontsArrived);
    return () => {
      cancelAnimationFrame(frame);
      resized.disconnect();
      document.fonts?.removeEventListener("loadingdone", fontsArrived);
    };
  });

  function rowId(row: Row) {
    return `tree-${row.node.path}`;
  }

  function idAt(index: number): string | undefined {
    if (index < rows.length) return rowId(rows[index]);
    return beyond?.ids[index - rows.length];
  }

  /** The cursor's element, for the tree's active descendant: none while
      its row is scrolled out of the drawn ones. */
  function activeId(): string | undefined {
    if (cursor < rows.length && !isDrawn(cursor)) return undefined;
    return idAt(cursor);
  }

  /** The rows a page of the view holds, for PageUp and PageDown. */
  function page(): number {
    return Math.max(1, Math.floor(viewHeight / rowHeight) - 1);
  }

  function activate(node: TreeNode) {
    if (node.dir) toggleDir(node);
    else onOpen(node.path);
  }

  function moveTo(index: number) {
    cursor = Math.max(0, Math.min(index, total - 1));
    if (cursor < rows.length) {
      reveal(cursor);
      return;
    }
    const id = idAt(cursor);
    if (id !== undefined) document.getElementById(id)?.scrollIntoView({ block: "nearest" });
  }

  function onKeydown(e: KeyboardEvent) {
    if (
      ["ArrowDown", "ArrowUp", "ArrowLeft", "ArrowRight", "Home", "End", "PageUp", "PageDown"].includes(e.key)
    )
      touched = true;
    if (!active) {
      if (beyond === undefined || beyondAt < 0) return;
      if (beyond.key?.(beyondAt, e) === true) {
        e.preventDefault();
        return;
      }
      // On a row beyond the tree: the arrows still walk, Home comes back
      // up, and Enter, Left and Right are the section's own.
      switch (e.key) {
        case "ArrowDown":
          moveTo(cursor + 1);
          break;
        case "ArrowUp":
          moveTo(cursor - 1);
          break;
        case "Home":
          moveTo(0);
          break;
        case "End":
          moveTo(total - 1);
          break;
        case "PageUp":
          moveTo(cursor - page());
          break;
        case "PageDown":
          moveTo(cursor + page());
          break;
        case "Enter":
        case " ":
          beyond.activate(beyondAt);
          break;
        case "ArrowLeft":
          beyond.fold(beyondAt, false);
          break;
        case "ArrowRight":
          beyond.fold(beyondAt, true);
          break;
        default:
          return;
      }
      e.preventDefault();
      return;
    }
    const node = active.node;

    switch (e.key) {
      case "ArrowDown":
        moveTo(cursor + 1);
        break;
      case "ArrowUp":
        moveTo(cursor - 1);
        break;
      case "ArrowRight":
        // Open a closed folder, then step into it. A file has nowhere to go.
        if (node.dir && !isOpen(node)) toggleDir(node);
        else if (node.dir) moveTo(cursor + 1);
        else return;
        break;
      case "ArrowLeft": {
        if (node.dir && isOpen(node)) {
          toggleDir(node);
          break;
        }
        const parent = parentOf(node.path);
        if (parent === null) return;
        const at = rows.findIndex((row) => row.node.path === parent);
        if (at === -1) return;
        moveTo(at);
        break;
      }
      case "Home":
        moveTo(0);
        break;
      case "End":
        moveTo(total - 1);
        break;
      // A page of rows at a time, the cursor staying in the tree: the
      // sections beneath it are a step past its last row.
      case "PageUp":
        moveTo(cursor - page());
        break;
      case "PageDown":
        moveTo(Math.min(cursor + page(), rows.length - 1));
        break;
      case "Enter":
      case " ":
        activate(node);
        break;
      default:
        return;
    }
    e.preventDefault();
  }
</script>

<div
  class="tree no-select"
  role="tree"
  aria-label="Files"
  aria-activedescendant={activeId()}
  aria-owns={beyond?.ids.join(" ")}
  tabindex="0"
  bind:this={root}
  onkeydown={onKeydown}
  onscroll={() => (scrollTop = root.scrollTop)}
  onclick={(e) => {
    if (e.target === e.currentTarget) onBlank?.();
  }}
  oncontextmenu={(e) => {
    if (e.target === e.currentTarget) menu(e, null);
  }}
  data-testid="file-tree"
>
  {#snippet nameInput(depth: number, prefix: string, order: number)}
    <div class="row naming" style:--depth={depth} style:order={order} data-testid="name-row">
      <span class="twist"></span>
      <span class="kind" class:dir={field?.folderIcon}>
        <Icon name={field?.folderIcon ? "dir" : `page-${kindOf(field?.value ?? "")}`} size={15} />
      </span>
      <span class="field-box">
        {#if prefix !== ""}<span class="prefix">{prefix}</span>{/if}
        <input
          value={field?.value ?? ""}
          {@attach fromAction(takeKeys)}
          oninput={(e) => field?.onInput((e.currentTarget as HTMLInputElement).value)}
          onkeydown={fieldKeys}
          onblur={left}
          data-session={field?.session}
          placeholder={field?.placeholder}
          aria-label={field?.label}
          aria-invalid={field?.problem !== null}
          spellcheck="false"
          autocomplete="off"
          data-testid="name-field"
        />
      </span>
    </div>
    {#if field?.problem}
      <p
        class="problem"
        style:--depth={depth}
        style:order={order}
        role="alert"
        data-testid="name-problem"
      >
        {field.problem}
      </p>
    {/if}
  {/snippet}
  {#each ranges as range, r (r)}
    {const gap = $derived(range.from - (r === 0 ? 0 : ranges[r - 1].to))}
    <div
      class="spacer"
      style:height="{gap * rowHeight}px"
      style:order={orderOf(range.from - 1)}
      aria-hidden="true"
    ></div>
    {#each rows.slice(range.from, range.to) as row, at (row.node.path)}
      {const index = $derived(range.from + at)}
      {const node = $derived(row.node)}
      {const renaming = $derived(field !== null && field.rename === node.path)}
      {const status = $derived(node.entry?.status ?? null)}
      {const cut = $derived(cuts.get(node.path))}
      <!-- Keyboard handling belongs to the tree, not to each row: that is the
           ARIA tree pattern, and one tab stop is what keeps a few hundred rows
           navigable. -->
      <!-- svelte-ignore a11y_click_events_have_key_events -->
      <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
      <!-- svelte-ignore a11y_interactive_supports_focus -->
      <div
        id={rowId(row)}
        class="row"
        class:dir={node.dir}
        class:selected={!node.dir && files.selected === node.path}
        class:cursor={active === row}
        class:quiet={!node.hasChange}
        class:marked={marked === node.path}
        class:naming={renaming}
        data-status={status}
        role="treeitem"
        aria-label={rowLabel(node.name, {
          status: node.dir ? null : status,
          add: node.dir ? 0 : node.entry?.add,
          del: node.dir ? 0 : node.entry?.del,
          unsaved: !node.dir && unsaved?.(node.path) === true,
          changesInside: node.dir && node.hasChange && !isOpen(node),
        })}
        aria-level={row.depth + 1}
        aria-posinset={row.pos}
        aria-setsize={row.size}
        aria-selected={!node.dir && files.selected === node.path}
        aria-expanded={node.dir ? isOpen(node) : undefined}
        style:--depth={row.depth}
        style:order={orderOf(index)}
        onclick={() => {
          cursor = index;
          touched = true;
          activate(node);
        }}
        ondblclick={() => {
          if (!node.dir) onDouble?.(node.path);
        }}
        oncontextmenu={(e) => menu(e, row)}
      >
        <span class="twist">
          {#if node.dir}<Chevron open={isOpen(node)} turns={false} />{/if}
        </span>
        <span class="kind" class:dir={node.dir} data-testid="tree-icon">
          <Icon name={iconOf(node)} size={15} />
          <!-- A changed file, or a folded folder holding one. -->
          {#if status !== null || (node.dir && node.hasChange && !isOpen(node))}
            <b class="badge" data-testid="tree-badge"></b>
          {/if}
        </span>

        {#if renaming && field !== null}
          <span class="field-box">
            <input
              value={field.value}
              {@attach fromAction(takeKeys)}
              oninput={(e) => field?.onInput((e.currentTarget as HTMLInputElement).value)}
              onkeydown={fieldKeys}
              onblur={left}
              data-session={field.session}
              onclick={(e) => e.stopPropagation()}
              aria-label={field.label}
              aria-invalid={field.problem !== null}
              spellcheck="false"
              autocomplete="off"
              data-testid="name-field"
            />
          </span>
        {:else}
          {const shown = $derived(columnsOf(node))}
          <span
            class="name"
            class:wide={!shown.stat && !shown.letter}
            data-path={node.path}
            title={cut === undefined ? undefined : node.name}>{cut ?? node.name}</span
          >
          {#if shown.stat || shown.letter}
            {#if shown.stat}
              <span class="stat" aria-hidden="true" data-testid="tree-stat">
                {#if node.entry?.add}<span class="add">+{node.entry.add}</span>{/if}
                {#if node.entry?.del}<span class="del">−{node.entry.del}</span>{/if}
              </span>
            {:else}
              <span></span>
            {/if}
            <span class="letter" aria-hidden="true" data-testid="tree-letter">
              {#if unsaved?.(node.path)}
                <span class="unsaved" title="Unsaved" data-testid="tree-unsaved"></span>
              {:else}
                {status}
              {/if}
            </span>
          {/if}
        {/if}
      </div>
      {#if field !== null && field.rename === node.path && field.problem}
        <p
          class="problem"
          style:--depth={row.depth}
          style:order={orderOf(index)}
          role="alert"
          data-testid="name-problem"
        >
          {field.problem}
        </p>
      {/if}
    {/each}
  {/each}
  <div
    class="spacer"
    style:height="{(rows.length - ranges[ranges.length - 1].to) * rowHeight}px"
    style:order={orderOf(ranges[ranges.length - 1].to)}
    aria-hidden="true"
  ></div>
  <!-- The field for a new file or folder, and a folder shown before it
       exists, are drawn once for the naming and set among the rows by
       their order, so rows coming and going around them, as the agent adds
       files, never make them again. -->
  {#if field !== null && placement !== null}
    {#key field.session}
      {const order = $derived(FIELD_ORDER)}
      {#if placement.virtual !== null}
        <div
          class="row dir pending"
          style:--depth={placement.virtual.depth}
          style:order={order}
          data-testid="pending-folder"
        >
          <span class="twist"><Chevron open turns={false} /></span>
          <span class="kind dir"><Icon name="dir-open" size={15} /></span>
          <span class="name">{placement.virtual.name}</span>
        </div>
      {/if}
      {@render nameInput(placement.depth, placement.prefix, order)}
    {/key}
  {/if}
</div>

<style>
  /* A column of rows, in the order each says: the name field takes its
     place among them by its own. */
  .tree {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    overflow: auto;
    padding: 6px 0;
    font-family: var(--chrome);
    font-size: var(--row-size);
    line-height: var(--tree-row);
    /* Modified: the user's --mod, else the palette's, else the terminal's
       yellow, resolved here so a tinted pane's yellow is the one taken. */
    --tree-mod: var(--mod, var(--palette-mod, var(--ansi-yellow)));
  }

  .tree:focus-visible {
    outline: none;
  }

  /* The height of the rows not drawn, above and below the ones that are. */
  .spacer {
    flex: none;
  }

  /* Every row one height, in five columns: the chevron, the icon, the
     name, the change stat and the status letter. A row is a step in for
     each level it is down. Something changed at the row or beneath it
     draws its name in the full ink; the rest are a step quieter. */
  .row {
    flex: none;
    min-width: 0;
    height: var(--tree-row);
    display: grid;
    grid-template-columns: var(--tree-glyph) 15px minmax(0, 1fr) auto 10px;
    column-gap: 5px;
    align-items: center;
    margin: 0 var(--row-inset);
    padding: 0 8px 0 calc(6px + var(--depth, 0) * var(--tree-step));
    border-radius: var(--radius);
    color: var(--ink);
    cursor: pointer;
    white-space: nowrap;
  }

  .row.quiet {
    color: var(--ink-2);
  }

  .row:hover {
    background: var(--surface-2);
  }

  /* The open file. Folders are drawn in the accent too, so its fill takes
     a little more of the accent than the soft one alone, which on some
     palettes is no further from the ground than a hover. */
  .row.selected {
    background: color-mix(in srgb, var(--accent) 10%, var(--accent-soft));
  }

  /* The keyboard cursor is distinct from the open file: you can walk the tree
     without changing what the viewer is showing. */
  .tree:focus-visible .row.cursor {
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--accent) 75%, transparent);
  }

  /* The row a menu is open for, ringed dashed so it stays apart from the
     cursor's ring. */
  .row.marked {
    box-shadow: none;
    outline: 1px dashed var(--accent);
    outline-offset: -1px;
  }

  /* The chevron, turned down while its folder is open. It turns at once
     here: see Chevron. */
  .twist {
    display: grid;
    place-items: center;
    color: var(--ink-3);
  }

  .row:hover .twist {
    color: var(--ink-2);
  }

  /* A file's icon in the faint ink, the open file's in the accent. A
     folder's is drawn in the accent and lightly filled with it, and one
     with nothing changed beneath it a step toward the faint ink, so the
     folders that hold the changes stand out while a diff is read. */
  .kind {
    position: relative;
    width: 15px;
    height: 15px;
    color: var(--ink-3);
  }

  .kind :global(svg) {
    stroke-width: 1.4;
  }

  .kind.dir {
    color: var(--accent);
  }

  .kind.dir :global(svg) {
    fill: color-mix(in srgb, var(--accent) 28%, transparent);
  }

  .row.quiet .kind.dir {
    color: color-mix(in srgb, var(--accent) 65%, var(--ink-3));
  }

  .row.quiet .kind.dir :global(svg) {
    fill: color-mix(in srgb, var(--accent) 16%, transparent);
  }

  .row.selected .kind {
    color: var(--accent);
  }

  .row[data-status="D"] .kind {
    opacity: 0.55;
  }

  /* The status on the icon's corner, in the letter's colour; a folded
     folder with a change beneath it carries one in the second ink. The
     icon is cut away around it, so it stands clear on any ground. */
  .badge {
    position: absolute;
    right: -1px;
    bottom: 0;
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--tree-mod);
  }

  .kind:has(.badge) :global(svg) {
    mask-image: radial-gradient(circle at 12.5px 11.5px, transparent 4.75px, #000 5.25px);
  }

  .row[data-status="A"] .badge {
    background: var(--add);
  }

  .row[data-status="D"] .badge {
    background: var(--del);
  }

  .row[data-status="R"] .badge {
    background: var(--ink-3);
  }

  .row.dir .badge {
    background: var(--ink-2);
  }

  .name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  /* A row with no stat and no status: the name takes their columns. */
  .name.wide {
    grid-column: 3 / -1;
  }

  .row[data-status="D"] .name {
    color: var(--ink-3);
    text-decoration: line-through;
    text-decoration-color: color-mix(in srgb, var(--del) 70%, transparent);
  }

  .stat {
    display: inline-flex;
    gap: 4px;
    font-size: calc(var(--row-size) - 1.5px);
    font-variant-numeric: tabular-nums;
  }

  .add {
    color: var(--add);
  }

  .del {
    color: var(--del);
  }

  /* The status letter, tinted: modified yellow, added green, deleted red,
     anything else faint. */
  .letter {
    display: grid;
    place-items: center;
    font-size: calc(var(--row-size) - 2px);
    font-weight: 600;
    color: var(--ink-3);
  }

  .row[data-status="M"] .letter {
    color: var(--tree-mod);
  }

  .row[data-status="A"] .letter {
    color: var(--add);
  }

  .row[data-status="D"] .letter {
    color: var(--del);
  }

  /* Edits not yet saved, where the letter stands. */
  .unsaved {
    display: block;
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--ink-2);
  }

  /* The name field in place of a row's name, over the rest of the row:
     the row's height, ringed in the accent. */
  .row.naming,
  .row.naming:hover {
    background: none;
  }

  /* As tall as the row it stands in: the ring is drawn outside the line,
     so nothing below moves when the field opens. */
  .field-box {
    display: flex;
    align-items: center;
    min-width: 0;
    height: 100%;
    grid-column: 3 / -1;
    padding: 0 6px;
    margin: 0 -6px;
    border-radius: var(--radius-sm);
    background: var(--field-bg);
    box-shadow: 0 0 0 1.5px var(--accent);
  }

  .field-box input {
    flex: 1;
    min-width: 0;
    height: 100%;
    padding: 0;
    border: 0;
    background: none;
    font: inherit;
    color: var(--ink);
    outline: none;
  }

  .field-box input::placeholder {
    color: var(--ink-3);
  }

  .prefix {
    color: var(--ink-3);
  }

  .row.pending {
    color: var(--ink-2);
  }

  /* Under the name field, from where the name starts. */
  .problem {
    flex: none;
    min-width: 0;
    margin: 2px var(--row-inset) 4px;
    padding-left: calc(6px + var(--depth, 0) * var(--tree-step) + var(--tree-glyph) + 25px);
    font-size: 11.5px;
    line-height: 1.4;
    color: var(--del);
    white-space: normal;
  }
</style>
