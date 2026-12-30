<script lang="ts">
  import { core } from "$lib/core";
  import { runnable } from "$lib/bang";
  import { arrived, saidBlocks, settled } from "$lib/markdown";
  import { getContext, mount, tick, unmount, untrack } from "svelte";
  import { linkOpened } from "$lib/linkOpened";
  import Copy from "./Copy.svelte";
  import Run from "./Run.svelte";

  /**
   * What the agent wrote, as a reader sees it: the same Markdown and the
   * same safe HTML the viewer renders for a presented document, links
   * opening outside the window and no image fetched from anywhere.
   * While it streams it is drawn again at most once a frame, a block at a
   * time: the blocks before the last are rendered once and stay as they
   * are, only the last is rendered again as words come, and a caret
   * stands where the next words will come, so the text grows in place.
   * Every code block, at the top or in a list or a quote, has a Copy in its
   * top corner that copies its code; one in a block that is done keeps its
   * Copy, and the keyboard on it, while the words after it still come.
   * Given `onrun`, a code span or a line of a code block that is a command
   * for the user to run, `!` and a space and then the command, has a Run
   * after it once the text is whole.
   */
  interface Props {
    text: string;
    streaming?: boolean;
    /** Draws every fold open, as a plain block that cannot be shut. */
    flat?: boolean;
    /** Runs a command the text holds, without its `!`. */
    onrun?: (command: string) => void;
    /** The commands that may be run, where not every one may: any other has
        no Run. They can change with the text whole. */
    runs?: ReadonlySet<string>;
  }

  let { text, streaming = false, flat = false, onrun, runs: only }: Props = $props();
  const opened = getContext<((href: string) => void) | undefined>(linkOpened);

  // Drawn with its text from the first render, so the row it is in has its
  // full height when the thread measures it.
  let shown = $state(untrack(() => text));
  let frame: number | null = null;

  $effect(() => {
    const next = text;
    if (!streaming || shown === "") {
      if (frame !== null) cancelAnimationFrame(frame);
      frame = null;
      shown = next;
      return;
    }
    if (frame !== null) return;
    frame = requestAnimationFrame(() => {
      frame = null;
      shown = text;
    });
  });

  $effect(() => () => {
    if (frame !== null) cancelAnimationFrame(frame);
  });

  /** The whole blocks of a reply that streams: their text and what they
      render as, so they are rendered once. */
  let kept = { text: "", blocks: [] as string[] };
  /** A line that defines where a reference link leads. */
  const DEFINES = /^ {0,3}\[[^\]\n]+\]:/m;

  let blocks = $derived.by(() => {
    const now = streaming ? arrived(shown) : shown;
    // Whole, a reply is rendered whole once more, and one that defines a
    // reference link is rendered whole as it streams, so the link finds an
    // address defined after it as soon as it comes.
    if (!streaming || DEFINES.test(now)) {
      kept = { text: "", blocks: [] };
      return saidBlocks(now, flat);
    }
    if (!now.startsWith(kept.text)) kept = { text: "", blocks: [] };
    let rest = now.slice(kept.text.length);
    const whole = settled(rest);
    if (whole > 0) {
      kept = { text: kept.text + rest.slice(0, whole), blocks: [...kept.blocks, ...saidBlocks(rest.slice(0, whole), flat)] };
      rest = rest.slice(whole);
    }
    return [...kept.blocks, ...saidBlocks(rest, flat)];
  });

  let box = $state<HTMLDivElement | null>(null);

  /** The Copy put in each code block's box, by the box. A box goes when
      its block is drawn again, and its Copy with it. */
  const copies = new Map<HTMLElement, ReturnType<typeof mount>>();

  /** The Run put after each command in the text, by the code span or line
      that holds the command. It goes when its text is drawn again, and
      all of them while the text streams. */
  const runs = new Map<HTMLElement, ReturnType<typeof mount>>();

  /** Whether the text has left the page. What is mounted after that is
      never unmounted, and keeps the conversation it is in. */
  let gone = false;

  /** The code a block's box holds, as written. */
  function codeIn(code: HTMLElement): string {
    return (code.querySelector("pre code")?.textContent ?? "").replace(/\n$/, "");
  }

  // A link and a fold's summary are walked with the arrows in the thread,
  // which is one stop for Tab, rather than being stops of their own; each
  // code block gets its Copy, and each command its Run.
  $effect(() => {
    blocks;
    const node = box;
    const run = streaming ? undefined : onrun;
    const among = only;
    // After the text is drawn again, which can be a turn after this runs.
    void tick().then(() => {
      if (gone) return;
      for (const stop of node?.querySelectorAll<HTMLElement>("a[href], summary") ?? []) stop.tabIndex = -1;
      for (const [code, copy] of copies)
        if (!code.isConnected || node === null || !node.contains(code)) {
          void unmount(copy);
          copies.delete(code);
        }
      for (const code of node?.querySelectorAll<HTMLElement>("div.code[data-copy-host='code']") ?? []) {
        if (copies.has(code)) continue;
        copies.set(
          code,
          mount(Copy, {
            target: code,
            props: { label: "Copy", name: "Copy the code", text: () => codeIn(code), host: "code", place: "corner", testid: "copy-code" },
          }),
        );
      }
      for (const [held, mark] of runs)
        if (run === undefined || !held.isConnected || node === null || !node.contains(held) || among?.has(runnable(held.textContent ?? "") ?? "") === false) {
          void unmount(mark);
          runs.delete(held);
        }
      if (run === undefined) return;
      for (const held of node?.querySelectorAll<HTMLElement>("[data-run]") ?? []) {
        const command = runnable(held.textContent ?? "");
        if (runs.has(held) || command === null || among?.has(command) === false || held.parentNode === null) continue;
        runs.set(held, mount(Run, { target: held.parentNode as Element, anchor: held.nextSibling ?? undefined, props: { command, onrun: run } }));
      }
    });
  });

  $effect(() => () => {
    gone = true;
    for (const copy of copies.values()) void unmount(copy);
    copies.clear();
    for (const mark of runs.values()) void unmount(mark);
    runs.clear();
  });

  function onclick(e: MouseEvent) {
    const target = e.target as HTMLElement | null;
    const anchor = target?.closest("a");
    if (anchor === null || anchor === undefined) return;
    e.preventDefault();
    // A button in a link, a command's Run, does its own work and only that.
    const button = target?.closest("button");
    if (button !== null && button !== undefined && anchor.contains(button)) return;
    const href = anchor.getAttribute("href") ?? "";
    if (!/^https?:\/\//i.test(href)) return;
    core().openUrl(href).catch(() => {});
    opened?.(href);
  }
</script>

<!-- svelte-ignore a11y_click_events_have_key_events -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class={["md", { streaming }]} {onclick} bind:this={box} data-testid="markdown">
  {#each blocks as block, at (at)}
    {@html block}
  {/each}
</div>

<style>
  .md {
    overflow-wrap: anywhere;
    user-select: text;
    -webkit-user-select: text;
    cursor: text;
  }

  .md :global(p),
  .md :global(ul),
  .md :global(ol),
  .md :global(blockquote),
  .md :global(table),
  .md :global(pre),
  .md :global(details) {
    margin: 0 0 0.7em;
  }

  .md :global(ul),
  .md :global(ol) {
    padding-left: 1.4em;
  }

  /* Words keep a measure that still reads in a wide pane; code, tables
     and what steps print use the whole width. */
  .md > :global(:is(p, ul, ol, blockquote, h1, h2, h3, h4, h5, h6, div:not(.code), details)) {
    max-width: var(--conv-measure);
  }

  .md :global(li + li) {
    margin-top: 0.2em;
  }

  .md :global(h1),
  .md :global(h2),
  .md :global(h3),
  .md :global(h4),
  .md :global(h5),
  .md :global(h6) {
    margin: 1em 0 0.4em;
    font-size: 1.05em;
    font-weight: 600;
    line-height: 1.3;
    letter-spacing: 0;
    text-transform: none;
    color: var(--ink);
  }

  .md :global(h1) {
    font-size: 1.2em;
  }

  .md :global(code) {
    font-family: var(--mono);
    font-size: 0.89em;
    padding: 1px 5px;
    border-radius: var(--radius-sm);
    background: var(--surface-2);
  }

  .md :global(pre) {
    padding: 10px 12px;
    border: 1px solid var(--rule);
    border-radius: var(--radius);
    background: var(--surface-2);
    overflow-x: auto;
    line-height: 1.5;
  }

  .md :global(.code) {
    position: relative;
    margin: 0 0 0.7em;
  }

  .md :global(.code > pre) {
    margin: 0;
  }

  /* A block holding a Run keeps its lines clear of the corner its Copy
     takes, and wraps them, so the Run is always in sight and never under
     the Copy. */
  .md :global(.code:has(button.run) > pre) {
    padding-right: calc(12px + 6px + 74px);
    overflow-x: hidden;
  }

  .md :global(.code:has(button.run) pre code) {
    white-space: pre-wrap;
    overflow-wrap: break-word;
  }

  .md :global(pre code) {
    padding: 0;
    background: none;
    font-size: var(--conv-meta);
    white-space: pre;
  }

  /* A block of prose wraps at the block's width, which stops at the measure
     of the prose around it, at word boundaries; each
     line hangs its continuation under its own indent and list marker. */
  .md :global(.code[data-wrap]) {
    max-width: var(--conv-measure);
  }

  .md :global(.code[data-wrap] pre) {
    overflow-x: hidden;
    tab-size: 8;
  }

  .md :global(.code[data-wrap] pre code) {
    white-space: pre-wrap;
    overflow-wrap: break-word;
  }

  .md :global(.code[data-wrap] .line) {
    display: block;
    padding-left: var(--hang);
    text-indent: calc(-1 * var(--hang));
  }

  /* A key, raised off the line it stands in. */
  .md :global(kbd) {
    display: inline-block;
    min-width: 1.7em;
    padding: 0 5px;
    border: 1px solid var(--rule-strong);
    border-bottom-width: 2px;
    border-radius: var(--radius-sm);
    background: var(--surface-2);
    font-family: var(--mono);
    font-size: 0.85em;
    line-height: 1.5;
    text-align: center;
    white-space: nowrap;
    color: var(--ink);
  }

  /* One step down at most, so no nesting draws words too small to read. */
  .md :global(:is(sub, sup)) {
    line-height: 0;
  }

  .md :global(:is(sub, sup) :is(sub, sup)) {
    font-size: 1em;
  }

  .md :global(summary) {
    cursor: pointer;
  }

  .md :global(details[open] > summary) {
    margin-bottom: 0.4em;
  }

  /* Declared after every block's own margins, so a message starts and ends
     flush: a rule that comes first loses to the margin of a block, a
     heading or a table. */
  .md > :global(:first-child) {
    margin-top: 0;
  }

  .md > :global(:last-child) {
    margin-bottom: 0;
  }

  .md :global(blockquote) {
    padding-left: 12px;
    border-left: 3px solid var(--rule-strong);
    color: var(--ink-2);
  }

  /* A table lays its columns out by their words, and one wider than the
     thread scrolls sideways on its own. */
  .md :global(table) {
    display: block;
    max-width: 100%;
    overflow-x: auto;
    border-collapse: collapse;
    overflow-wrap: normal;
    font-size: 0.95em;
  }

  .md :global(th),
  .md :global(td) {
    padding: 4px 10px;
    border: 1px solid var(--rule);
    text-align: left;
    vertical-align: top;
  }

  .md :global(th) {
    background: var(--surface-2);
    font-weight: 600;
  }

  .md :global(a) {
    color: var(--accent);
  }

  /* An image narrowed to the text, or given both sizes, keeps its shape. */
  .md :global(img) {
    max-width: 100%;
    height: auto;
  }

  /* The address after a link reads in its own direction, whatever letters
     stand around it. */
  .md :global(.goes) {
    unicode-bidi: isolate;
  }

  .md :global(hr) {
    border: 0;
    border-top: 1px solid var(--rule);
    margin: 1em 0;
  }

  /* Where the next words will come. Inside the last paragraph or line
     while there is one, so the text does not move when it arrives. */
  .streaming > :global(:last-child:not(ul):not(ol):not(table):not(pre):not(.code))::after,
  .streaming > :global(:is(ul, ol):last-child > li:last-child)::after {
    content: "";
    display: inline-block;
    width: 0.5em;
    height: 1em;
    margin-left: 2px;
    vertical-align: -0.15em;
    border-radius: 2px;
    background: var(--accent);
    animation: caret 1.1s ease-in-out infinite;
  }

  @keyframes caret {
    50% {
      opacity: 0.3;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .streaming > :global(*)::after {
      animation: none !important;
    }
  }
</style>
