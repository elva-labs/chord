<script lang="ts">
  import { onMount, tick, untrack } from "svelte";
  import { Terminal } from "@xterm/xterm";
  import { WebLinksAddon } from "@xterm/addon-web-links";
  import { WebglAddon } from "@xterm/addon-webgl";

  import { core } from "$lib/core";
  import { drops, register, unregister } from "$lib/drops.svelte";
  import { register as registerScreen } from "$lib/screens";
  import { isMac, resolveAction } from "$lib/keymap";
  import { references } from "$lib/refs";
  import { layout, overlayHoldsKeyboard, questionHoldsKeyboard, sliding } from "$lib/layout.svelte";
  import { typed } from "$lib/sessions.svelte";
  import { keptLine, keptRead, terminalOff } from "$lib/reconnect.svelte";
  import { heardSized, sizedElsewhere } from "$lib/computers.svelte";
  import { isRemote } from "$lib/remote.svelte";
  import {
    GridFit,
    WriteQueue,
    colorReply,
    domRendererChosen,
    pageColours,
    sameTheme,
    softwareGl,
  } from "$lib/terminal";
  import { cardsThrough, theme } from "$lib/theme.svelte";
  import { DEFAULT_SIZE } from "$lib/zoom.svelte";

  /**
   * One xterm over one pty. What the pty runs is the caller's business: the
   * agent pane and the terminal panel both mount this and hand it a `start`
   * that spawns their kind of process against the grid the terminal measured.
   */
  interface Props {
    /** The row's key: stable, and what the end-to-end tests look up. */
    id: string;
    /** Null until the process is up, and again once it has gone. */
    ptyId: string | null;
    /** Hidden rather than unmounted: the PTY keeps its size, so a background
        session is never resized and never reflows. */
    active: boolean;
    /** Whether the pane holding this terminal is on screen at all. */
    shown?: boolean;
    /** Whether the keyboard should be here: the pane has focus and this is
        the terminal it means. */
    focused?: boolean;
    /** Spawns the process. True once it is up and the row owns it. */
    start: (cols: number, rows: number, onOutput: (bytes: Uint8Array) => void) => Promise<boolean>;
    /** The process set the terminal's title. */
    onTitle?: (title: string) => void;
    /** The process rang the bell or sent a notification: it wants the user. */
    onAttention?: () => void;
    /** Send Shift+Enter as Meta+Enter, which the agent takes as a newline
        rather than a send. A shell gets a plain Enter either way. */
    newlineOnShiftEnter?: boolean;
    /** A reference to a place in a file in the output, `path:line`, was
        opened with the same modifier and click as a link. */
    onFileRef?: (path: string, line: number) => void;
    /** How large the terminal is drawn, in pixels: its own zoom. */
    fontSize?: number;
    /** Drawn a step toward the ground, as a shell beside the one with the
        keyboard is. */
    dim?: boolean;
  }

  let {
    id,
    ptyId = null,
    active,
    shown = true,
    focused = false,
    start,
    onTitle,
    onAttention,
    newlineOnShiftEnter = false,
    onFileRef,
    fontSize = DEFAULT_SIZE,
    dim = false,
  }: Props = $props();

  /** The colours the terminal draws in: the theme's, on the well's ground
      where it is drawn a step toward the ground. The ground stays the
      card's own tone while the cards let a background through, so what
      xterm works out from it, an inverse cell's text, stays right; the page
      clears it there. */
  function colours() {
    return pageColours(theme.painted, dim);
  }

  /** Whether the cards let a background through, which the renderer
      follows: a share moving within it changes nothing here. */
  let through = $derived(cardsThrough());

  /** Whether a background or a share of it is being picked. */
  let picking = $derived(theme.preview !== null);

  /** What WebGL here draws with, unmasked where the browser allows. */
  function glRenderer(): string | null {
    const canvas = document.createElement("canvas");
    const gl = canvas.getContext("webgl2") ?? canvas.getContext("webgl");
    if (!gl) return null;
    const info = gl.getExtension("WEBGL_debug_renderer_info");
    const renderer = info
      ? gl.getParameter(info.UNMASKED_RENDERER_WEBGL)
      : gl.getParameter(gl.RENDERER);
    gl.getExtension("WEBGL_lose_context")?.loseContext();
    return typeof renderer === "string" ? renderer : null;
  }

  /** Whether the GPU renderer can draw here, and the one drawing now. */
  let gpu = false;
  let webgl: WebglAddon | null = null;

  /** The GPU renderer where there is one. A software rasteriser gives a
      context that presents late or not at all, and a headless X server may
      give none; the DOM renderer is the fallback for both: slower under a
      flood of output. It also draws while the cards let a background
      through, since only it leaves the cells of the terminal's own ground
      unpainted: the GPU renderer would need a clear ground, on which it
      draws glyphs thinner than the page draws text and leaves dark text on
      a dark colour a program paints faint. While a share is being picked a
      terminal drawing with the DOM renderer keeps it, so a slider drawn
      through none does not swap every terminal's renderer twice; it takes
      the GPU renderer back once none is kept. A context once lost stays
      lost for this terminal. */
  function useRenderer() {
    if (terminal === null) return;
    const want = gpu && !cardsThrough() && !(picking && webgl === null);
    if (want && webgl === null) {
      try {
        const addon = new WebglAddon();
        addon.onContextLoss(() => {
          gpu = false;
          addon.dispose();
          if (webgl === addon) webgl = null;
        });
        terminal.loadAddon(addon);
        webgl = addon;
      } catch {
        // DOM renderer it is.
      }
    } else if (!want && webgl !== null) {
      webgl.dispose();
      webgl = null;
    }
  }

  let host: HTMLDivElement;
  let terminal: Terminal | null = null;
  let fit: GridFit | null = null;
  let queue: WriteQueue | null = null;
  let observer: ResizeObserver | null = null;

  /** Last size actually sent. Cols and rows are integers, so most pixel
      changes cross no character boundary and need no round trip. */
  let sent = { cols: 0, rows: 0 };

  /** A link opens on Cmd+click (Ctrl elsewhere), as in a terminal app. A
      plain click stays the program's: the TUI may be using the mouse. */
  function follow(event: MouseEvent, uri: string) {
    const mod = isMac() ? event.metaKey : event.ctrlKey;
    if (!mod) return;
    core()
      .openUrl(uri)
      .catch(() => {});
  }

  onMount(() => {
    terminal = new Terminal({
      allowProposedApi: true,
      convertEol: false,
      cursorBlink: false,
      fontFamily: getComputedStyle(document.body).getPropertyValue("--mono").trim(),
      // The weights the app ships. Without the bold face the browser
      // thickens the regular one, and the glyphs no longer fit their cells.
      fontWeight: 400,
      fontWeightBold: 700,
      fontSize,
      lineHeight: 1.35,
      scrollback: 10_000,
      theme: colours(),
      // Links the program marked up itself (OSC 8), as Claude Code does.
      linkHandler: { activate: follow },
    });

    fit = new GridFit();
    terminal.loadAddon(fit);
    // Bare URLs in the output, found by the addon.
    terminal.loadAddon(new WebLinksAddon(follow));
    // References to a place in a file, `path:line`, as the agent writes
    // them: opened in the viewer on the same modifier and click.
    if (onFileRef !== undefined) {
      const open = onFileRef;
      terminal.registerLinkProvider({
        provideLinks(y, callback) {
          const line = terminal?.buffer.active.getLine(y - 1);
          if (!line) return callback(undefined);
          const text = line.translateToString(true);
          const links = references(text).map((ref) => ({
            range: { start: { x: ref.start + 1, y }, end: { x: ref.end, y } },
            text: text.slice(ref.start, ref.end),
            activate: (event: MouseEvent) => {
              const mod = isMac() ? event.metaKey : event.ctrlKey;
              if (mod) open(ref.path, ref.line);
            },
          }));
          callback(links.length > 0 ? links : undefined);
        },
      });
    }
    // The renderer is chosen before the terminal opens. Opened without one,
    // xterm draws with its DOM renderer until the GPU one takes over, and
    // the stylesheets that renderer puts into the page and takes out again
    // restyle the whole window twice. A GPU renderer that could not start
    // leaves the DOM renderer drawing, as when none was wanted.
    gpu = !softwareGl(glRenderer()) && !domRendererChosen();
    useRenderer();
    terminal.open(host);
    if (webgl !== null && host.querySelector("canvas") === null) {
      gpu = false;
      webgl.dispose();
      webgl = null;
    }
    host.style.setProperty("--term-selection", terminal.options.theme?.selectionBackground ?? null);

    measure();
    queue = new WriteQueue((data) => terminal?.write(data));

    // xterm stops propagation for any key it handles, so Ctrl+D would reach
    // the agent as EOT and never reach the app at all. This asks the focus
    // model first: anything it claims is refused here and left to bubble to
    // the window handler, and everything else is the agent's, untouched.
    terminal.attachCustomKeyEventHandler((event) => {
      const shiftEnter =
        newlineOnShiftEnter &&
        event.key === "Enter" &&
        event.shiftKey &&
        !event.ctrlKey &&
        !event.metaKey &&
        !event.altKey;
      if (shiftEnter) {
        // xterm would send a bare carriage return, which is a send. ESC CR is
        // Meta+Enter to the agent, and Meta+Enter is a newline. Refused on
        // every phase: the keypress would otherwise send the return itself.
        if (event.type === "keydown" && ptyId !== null && off === null) {
          typed(ptyId, "\x1b\r");
          core().write(ptyId, "\x1b\r").catch(() => {});
        }
        return false;
      }
      if (event.type !== "keydown") return true;
      return (
        resolveAction(event, {
          focus: layout.focus,
          reviewing: layout.mode === "reviewing",
        }) === null
      );
    });

    // The browser writes a shifted letter into xterm's hidden textarea and
    // xterm sends it on, but empties the textarea only on Enter, so with
    // Shift held the letters pile up there, Backspace never touches them,
    // and a later composition flushes the pile into the pty a second time.
    // Emptied after every key instead, except mid-composition, where the
    // text there is the composition's own.
    const textarea = terminal.textarea;
    if (textarea) {
      let composing = false;
      textarea.addEventListener("compositionstart", () => (composing = true));
      textarea.addEventListener("compositionend", () => (composing = false));
      textarea.addEventListener("keyup", () => {
        if (!composing && textarea.value !== "") textarea.value = "";
      });
    }

    terminal.onData((data) => {
      // A write that fails is a process that has gone; the exit event is what
      // reports that, not every keystroke after it.
      // Its machine out of reach takes no typing until it is back. One not
      // in front takes none either: a hidden terminal can keep the focus
      // until the browser next draws.
      if (ptyId !== null && off === null && active) {
        if (elsewhereSize !== null) fitHere();
        typed(ptyId, data);
        keptRead(ptyId);
        core().write(ptyId, data).catch(() => {});
      }
    });

    terminal.onCursorMove(keepCursorInSight);
    terminal.onResize(keepCursorInSight);
    terminal.onTitleChange((title) => onTitle?.(title));
    // BEL is how Claude Code asks for attention; OSC 9 and OSC 777 are the
    // terminal notifications Codex sends. All three mean the same here.
    terminal.onBell(() => onAttention?.());
    for (const osc of [9, 777]) {
      terminal.parser.registerOscHandler(osc, () => {
        onAttention?.();
        return true;
      });
    }
    // A program asking for the colours gets the theme's; a program setting
    // them is left to xterm.
    for (const osc of [10, 11] as const) {
      terminal.parser.registerOscHandler(osc, (data) => {
        const reply = colorReply(osc, data, terminal!.options.theme ?? {});
        if (reply === null) return false;
        if (ptyId !== null) core().write(ptyId, reply).catch(() => {});
        return true;
      });
    }
    register(id, host, terminal);
    // The lines it draws, for the conductor's read tool to answer with.
    const forgetScreen = registerScreen(id, terminal);

    observer = new ResizeObserver(() => measure());
    observer.observe(host);

    // The end-to-end tiers read the buffer to check that bytes arriving on
    // the channel actually land on screen; the WebGL renderer draws to a
    // canvas rather than to the DOM. The browser tier runs on a fake core and
    // the driver tier on the real binary, so it is always there.
    const registry = window as unknown as { __CHORD_TERMINALS__?: Record<string, Terminal> };
    registry.__CHORD_TERMINALS__ ??= {};
    registry.__CHORD_TERMINALS__[id] = terminal;

    spawn();

    return () => {
      unregister(id);
      forgetScreen();
      observer?.disconnect();
      queue?.dispose();
      terminal?.dispose();
      terminal = null;
      // Deliberately does not kill the pty. A row only unmounts because it was
      // closed, and `close()` already stopped it; killing here too would send
      // a second signal against an id that has since been reused. On shutdown
      // the pty master closes with the process and the child sees SIGHUP.
    };
  });

  /** The size the pty runs at where it is sized for another computer's
      window: drawn at that size here, top left, and said along its foot. */
  let elsewhereSize = $derived(sizedElsewhere(ptyId));

  /** The grid this window would draw: its own fit. Measured while hidden,
      where fit has nothing to work with, it is none; the next observation
      will have real numbers. */
  function ownGrid(): { cols: number; rows: number } | null {
    try {
      return fit?.proposeDimensions() ?? null;
    } catch {
      return null;
    }
  }

  /** The rows a grid drawn at a taller window's size is moved up by, so
      the cursor's row stays in sight above the strip, as tmux scrolls a
      smaller client's view with the cursor. */
  let shift = $state(0);
  /** The height of one row as drawn, in pixels. */
  let rowHeight = $state(0);

  /** Moves a grid taller than this pane only as far as keeps the cursor
      in sight, and puts a grid that fits back where it was. */
  function keepCursorInSight() {
    const own = terminal !== null && elsewhereSize !== null ? ownGrid() : null;
    if (terminal === null || own === null) {
      shift = 0;
      return;
    }
    // The strip along the foot covers a row.
    const room = Math.max(1, own.rows - 1);
    const over = terminal.rows - room;
    if (over <= 0) {
      shift = 0;
      return;
    }
    const cursor = terminal.buffer.active.cursorY;
    let next = shift;
    if (cursor < next) next = cursor;
    if (cursor >= next + room) next = cursor - room + 1;
    shift = Math.min(over, Math.max(0, next));
    const screen = host.querySelector(".xterm-screen");
    if (screen instanceof HTMLElement && terminal.rows > 0) rowHeight = screen.clientHeight / terminal.rows;
  }

  function measure() {
    if (!fit || !terminal || !active || sliding()) return;
    const own = ownGrid();
    if (own === null) return;
    const other = elsewhereSize;
    if (other !== null) {
      if (terminal.cols !== other.cols || terminal.rows !== other.rows) terminal.resize(other.cols, other.rows);
    } else {
      fit.fit();
    }
    keepCursorInSight();
    if (own.cols === sent.cols && own.rows === sent.rows) return;
    sent = own;
    tell(own, false);
  }

  /** Tells the pty this window's size, and takes in the size it runs at. */
  function tell(size: { cols: number; rows: number }, used: boolean) {
    if (ptyId === null) return;
    const id = ptyId;
    core()
      .resize(id, size.cols, size.rows, used)
      .then((runs) => {
        if (runs) heardSized({ id, ...runs });
      })
      .catch(() => {});
  }

  /** Sizes the pty for this window: a key typed in it, a click in it, or
      Fit here, where it was sized for another computer's. */
  function fitHere() {
    const own = ownGrid();
    if (own === null) return;
    sent = own;
    tell(own, true);
  }

  async function spawn() {
    if (!terminal) return;
    const spawned = { cols: terminal.cols, rows: terminal.rows };
    const up = await start(spawned.cols, spawned.rows, (bytes) => queue?.push(bytes));
    if (!up || !terminal) return;
    // The process has the grid it was spawned with. The grid may have changed
    // while it started, so it is measured once the pty id has reached this
    // component, and a difference is sent.
    sent = spawned;
    await tick();
    if (!terminal) return;
    measure();
    // A terminal on a machine other computers reach may run at another
    // window's size: the machine says whose when told this one's, which a
    // measure that changed nothing did not.
    if (sent === spawned && ptyId !== null && isRemote(ptyId)) tell(spawned, false);
    // A dialog or a question that holds the keyboard keeps it.
    if (focused && active && shown && !overlayHoldsKeyboard() && !questionHoldsKeyboard()) terminal.focus();
  }

  // Focus by key or by click on the list lands in the terminal itself, so
  // typing goes where the status bar says it does. Read so a request to take
  // the keyboard again re-runs this: a dialog closing leaves the document's
  // focus on nothing. Another control of the same pane, a splitter or a
  // button, keeps the keyboard it was given; the terminal takes it from
  // anywhere else, another terminal's own input included: that one is about
  // to be hidden and would leave the keyboard on nothing.
  $effect(() => {
    layout.focusRequest;
    if (!focused || !active || !shown || !terminal || !host) return;
    if (overlayHoldsKeyboard()) return;
    const owner = document.activeElement;
    if (owner !== null && owner !== document.body && !host.contains(owner)) {
      if (
        host.closest("section[data-pane]")?.contains(owner) &&
        owner.closest("[data-terminal]") === null
      )
        return;
    }
    untrack(() => terminal!.focus());
  });

  // Live setter: the TUI recolours without a respawn, and its ground
  // clears or fills as the cards start or stop letting a background through.
  // A repaint that leaves its colours as they were leaves it as it is.
  $effect(() => {
    theme.painted;
    void dim;
    void through;
    void picking;
    if (!terminal) return;
    untrack(() => {
      useRenderer();
      const next = colours();
      if (sameTheme(terminal!.options.theme, next)) return;
      terminal!.options.theme = next;
      host.style.setProperty("--term-selection", next.selectionBackground ?? null);
    });
  });

  // The terminal is drawn in the family the settings chose. The cell is a
  // different size in another face, so the grid is measured again and the
  // process told what it now has.
  $effect(() => {
    theme.mono;
    if (!terminal) return;
    untrack(() => {
      terminal!.options.fontFamily = getComputedStyle(document.body)
        .getPropertyValue("--mono")
        .trim();
      queueMicrotask(() => measure());
    });
  });

  // The terminal is drawn at its own size. A larger cell is a smaller grid,
  // so the grid is measured again and the process told what it now has.
  $effect(() => {
    const size = fontSize;
    if (!terminal) return;
    untrack(() => {
      if (terminal!.options.fontSize === size) return;
      terminal!.options.fontSize = size;
      queueMicrotask(() => measure());
    });
  });

  // Coming back into view after being hidden, or after the panes moved, needs
  // a fresh measurement rather than a stale fit. A column that has finished
  // sliding is a move too.
  $effect(() => {
    active;
    shown;
    layout.width;
    layout.height;
    layout.treeDrawn;
    layout.terminalDrawn;
    const held = sliding();
    if (active && shown && !held) {
      untrack(() => queueMicrotask(() => measure()));
    }
  });
  /** Its machine is out of reach: why typing is off, along its foot. */
  let off = $derived(terminalOff(ptyId));
  /** Its machine no longer keeps its earlier output: said atop it. */
  let kept = $derived(keptLine(ptyId));

  /* The lines take rows from the grid, so it is measured again as each
     comes or goes, and it is drawn again at the size the pty runs at as
     that moves between windows. */
  $effect(() => {
    void off;
    void kept;
    void elsewhereSize;
    untrack(() => queueMicrotask(() => measure()));
  });
</script>

{#if kept !== null && active}
  <p class="kept" data-testid="terminal-kept">{kept}</p>
{/if}
{#if off !== null && active}
  <p class="strip" data-testid="terminal-off">{off}</p>
{:else if elsewhereSize !== null && active}
  <button
    type="button"
    class="strip sized"
    data-testid="terminal-sized"
    aria-label="Sized for the window on {elsewhereSize.label}. Fit here"
    onclick={fitHere}
  >
    Sized for the window on {elsewhereSize.label}.<span class="fit">Fit here</span>
  </button>
{/if}
<!-- A click in a terminal sized for another window sizes it for this one. -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="term"
  onmousedown={() => {
    if (elsewhereSize !== null) fitHere();
  }}
  class:off={off !== null}
  class:elsewhere={elsewhereSize !== null}
  style:--shift={shift > 0 ? `${shift * rowHeight}px` : null}
  class:with-kept={kept !== null}
  class:hidden={!active}
  class:target={drops.over === id}
  bind:this={host}
  data-testid="terminal"
  data-session={id}
  data-terminal={id}
></div>

<style>
  .term {
    position: absolute;
    inset: 0;
    /* xterm gives its canvas layers explicit z-indexes. Without a stacking
       context of its own they join the wrapper's, and paint over the status
       overlay: the button is visible and unclickable. */
    isolation: isolate;
  }

  /* The inset lives on xterm's own element, which is the one the fit addon
     subtracts padding from. The app sizes boxes border-box, so padding on
     the host would be counted as room for rows and the last row would be
     drawn past the bottom edge. */
  .term :global(.xterm) {
    padding: 8px var(--pane-pad);
  }

  .term.with-kept :global(.xterm) {
    padding-top: 30px;
  }

  .term.off :global(.xterm) {
    padding-bottom: 30px;
  }

  .term.off :global(.xterm-screen) {
    opacity: 0.6;
  }

  .kept,
  .strip {
    position: absolute;
    left: 0;
    right: 0;
    z-index: 1;
    margin: 0;
    padding: 4px var(--pane-pad);
    font-size: var(--label-size);
    color: var(--ink-3);
    pointer-events: none;
  }

  .kept {
    top: 0;
    border-bottom: 1px dashed var(--rule-strong);
  }

  .strip {
    bottom: 0;
    background: var(--surface-2);
    border-top: 1px solid var(--rule);
  }

  /* Sized for another window: the strip takes clicks, and the grid drawn
     at that size shows its edge. */
  .strip.sized {
    pointer-events: auto;
    cursor: pointer;
    border: none;
    border-top: 1px solid var(--rule);
    font: inherit;
    font-size: var(--label-size);
    text-align: left;
    color: var(--ink-2);
    background: color-mix(in srgb, var(--surface-2) 92%, transparent);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .strip .fit {
    margin-left: 6px;
    color: var(--accent);
    font-weight: 500;
  }

  .term.elsewhere :global(.xterm) {
    transform: translateY(calc(-1 * var(--shift, 0px)));
  }

  .term.elsewhere :global(.xterm-screen) {
    box-shadow:
      1px 0 0 0 var(--rule-strong),
      0 1px 0 0 var(--rule-strong);
  }

  .term.hidden {
    visibility: hidden;
    pointer-events: none;
  }

  /* A file is being dragged over this terminal: the drop will paste here. */
  .term.target {
    box-shadow: inset 0 0 0 2px var(--accent);
  }

  /* While the cards let a background through, the DOM renderer draws the
     terminal: its ground is cleared so the card or the well shows through,
     and a selection is the accent let through over it rather than a blend
     over the solid tone. */
  :global(:root[data-cards]) .term :global(.xterm-scrollable-element) {
    background-color: transparent !important;
  }

  :global(:root[data-cards]) .term :global(.xterm-selection div) {
    background-color: var(--term-selection) !important;
  }

  /* xterm sizes its own rows; keep its scrollbar out of the app's chrome. */
  .term :global(.xterm-viewport) {
    scrollbar-width: thin;
    background: transparent !important;
  }
</style>
