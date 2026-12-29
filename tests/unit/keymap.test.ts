import { beforeEach, describe, expect, it } from "vitest";
import {
  bindingsFor,
  chordNote,
  closeAlso,
  closeLabel,
  closeTarget,
  editsThere,
  isMac,
  resolveAction as resolve,
  resolveSequence,
  type CloseState,
  type KeyContext,
  type KeyState,
  type SequenceContext,
} from "$lib/keymap";
import { applyPreset, resetKeys, setBinding } from "$lib/keys.svelte";

// The tables are macOS's, as the chords below are.
beforeEach(() => resetKeys({ mac: true }));

const mod = (key: string, extra: Partial<KeyState> = {}): KeyState => ({
  key,
  metaKey: true,
  ...extra,
});

/** The tests run on macOS unless they say otherwise: Cmd is the modifier. */
const resolveAction = (e: KeyState, ctx: Partial<KeyContext> = {}) =>
  resolve(e, { focus: "agent", reviewing: false, mac: true, ...ctx });

const reviewing: KeyContext = { focus: "changes", reviewing: true };

describe("resolveAction", () => {
  it("maps the palette, the jump to who needs you, and the zoom", () => {
    expect(resolveAction(mod("p", { shiftKey: true }))).toEqual({ type: "palette" });
    expect(resolveAction(mod("p"))).toEqual({ type: "goto" });
    expect(resolveAction(mod("."))).toEqual({ type: "attention" });
    expect(resolveAction(mod("="))).toEqual({ type: "zoom", step: 1 });
    expect(resolveAction(mod("-"))).toEqual({ type: "zoom", step: -1 });
    expect(resolveAction(mod("0"))).toEqual({ type: "zoom", step: 0 });
  });

  it("takes the zoom from a terminal, as it does every chord", () => {
    expect(resolveAction(mod("="), { focus: "terminal" })).toEqual({ type: "zoom", step: 1 });
  });

  // A layout that puts = under Shift, or gives + a key of its own.
  it("zooms in on + and on a shifted =", () => {
    expect(resolveAction(mod("+", { shiftKey: true }))).toEqual({ type: "zoom", step: 1 });
    expect(resolveAction(mod("+"))).toEqual({ type: "zoom", step: 1 });
    expect(resolveAction(mod("=", { shiftKey: true }))).toEqual({ type: "zoom", step: 1 });
  });

  it("leaves a chord bound to Shift+= with what it is bound to", () => {
    expect(setBinding("theme", { key: "=", shift: true, alt: false })).toBeNull();
    expect(resolveAction(mod("=", { shiftKey: true }))).toEqual({ type: "cycleTheme" });
  });

  it("resolves the new chords with Ctrl where Ctrl is the modifier", () => {
    const ctrl = (key: string, extra: Partial<KeyState> = {}): KeyState => ({
      key,
      ctrlKey: true,
      ...extra,
    });
    expect(resolveAction(ctrl("p", { shiftKey: true }), { mac: false })).toEqual({
      type: "palette",
    });
    expect(resolveAction(ctrl("="), { mac: false })).toEqual({ type: "zoom", step: 1 });
  });

  it("opens the palettes on Cmd+; and Cmd+P in the vim preset", () => {
    applyPreset("vim");
    expect(resolveAction(mod(";"))).toEqual({ type: "palette" });
    expect(resolveAction(mod("p"))).toEqual({ type: "goto" });
  });

  it("maps modifier digits to pane focus", () => {
    expect(resolveAction(mod("1"))).toEqual({ type: "focus", pane: "sessions" });
    expect(resolveAction(mod("2"))).toEqual({ type: "focus", pane: "agent" });
    expect(resolveAction(mod("3"))).toEqual({ type: "focus", pane: "changes" });
    expect(resolveAction(mod("4"))).toEqual({ type: "focus", pane: "terminal" });
  });

  it("maps the terminal toggle", () => {
    expect(resolveAction(mod("j"))).toEqual({ type: "toggleTerminal" });
    expect(resolveAction(mod("J"))).toEqual({ type: "toggleTerminal" });
  });

  it("maps the pane toggles", () => {
    expect(resolveAction(mod("b"))).toEqual({ type: "toggle", pane: "sessions" });
    expect(resolveAction(mod("B"))).toEqual({ type: "toggle", pane: "sessions" });
    expect(resolveAction(mod("\\"))).toEqual({ type: "toggle", pane: "changes" });
  });

  it("maps the viewer controls", () => {
    expect(resolveAction(mod("d"))).toEqual({ type: "toggleReview" });
    expect(resolveAction(mod("e"))).toEqual({ type: "toggleView" });
    expect(resolveAction(mod("a", { shiftKey: true }))).toEqual({ type: "toggleScope" });
  });

  it("treats ctrl as the modifier for Windows and Linux", () => {
    expect(resolveAction({ key: "1", ctrlKey: true }, { mac: false })).toEqual({
      type: "focus",
      pane: "sessions",
    });
  });

  // One modifier per platform. On macOS every Ctrl chord is the agent's:
  // Ctrl+B and Ctrl+E are readline inside the TUI, and Ctrl+D is EOT.
  it("leaves every ctrl chord to the agent on macOS", () => {
    for (const key of ["1", "4", "b", "d", "e", "j", "\\"]) {
      expect(resolveAction({ key, ctrlKey: true }, { mac: true })).toBeNull();
    }
  });

  it("does not answer to cmd where there is no cmd", () => {
    expect(resolveAction({ key: "d", metaKey: true }, { mac: false })).toBeNull();
  });

  it("tells the platforms apart by what the browser reports", () => {
    expect(isMac({ platform: "MacIntel" })).toBe(true);
    expect(isMac({ platform: "Linux x86_64" })).toBe(false);
    expect(isMac({ platform: "Win32" })).toBe(false);
    expect(isMac({ userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 14_0)" })).toBe(true);
    expect(isMac(undefined)).toBe(false);
  });

  it("steps between sessions on shift+mod+arrows", () => {
    expect(resolveAction(mod("ArrowDown", { shiftKey: true }))).toEqual({ type: "cycle", direction: 1 });
    expect(resolveAction(mod("ArrowUp", { shiftKey: true }))).toEqual({ type: "cycle", direction: -1 });
    expect(resolveAction(mod("ArrowDown"))).toBeNull();
  });

  it("cycles the theme on shift+mod+T", () => {
    expect(resolveAction(mod("t", { shiftKey: true }))).toEqual({ type: "cycleTheme" });
    expect(resolveAction(mod("T", { shiftKey: true }))).toEqual({ type: "cycleTheme" });
  });

  // The whole point of the focus model: these belong to the agent, not to us.
  it.each(["c", "r", "Tab", "d", "e", "l", "k"])("passes %s through when unmodified", (key) => {
    expect(resolveAction({ key })).toBeNull();
  });

  it("does not claim ctrl+c, ctrl+r or shift+tab from the agent", () => {
    expect(resolveAction({ key: "c", ctrlKey: true })).toBeNull();
    expect(resolveAction({ key: "r", ctrlKey: true })).toBeNull();
    expect(resolveAction({ key: "Tab", shiftKey: true })).toBeNull();
    expect(resolveAction({ key: "Tab", ctrlKey: true, shiftKey: true })).toBeNull();
  });

  it("ignores unbound modifier chords rather than swallowing them", () => {
    expect(resolveAction(mod("9"))).toBeNull();
    expect(resolveAction(mod("z"))).toBeNull();
    expect(resolveAction(mod("x", { shiftKey: true }))).toBeNull();
  });

  it("publishes a binding for every action it resolves", () => {
    const bindings = bindingsFor(true);
    expect(bindings.length).toBeGreaterThan(0);
    for (const binding of bindings) {
      expect(binding.keys).not.toBe("");
      expect(binding.does).not.toBe("");
    }
  });

  // Narrowing the tree is the changes pane's own. In a terminal the chord is
  // the process's: Ctrl+F is forward-char in a shell.
  it("claims the filter only outside the terminals, and the search anywhere", () => {
    expect(resolveAction(mod("f"), { focus: "changes" })).toEqual({ type: "find", mode: "files" });
    expect(resolveAction(mod("f"), { focus: "sessions" })).toEqual({ type: "find", mode: "files" });
    expect(resolveAction(mod("f"), { focus: "agent" })).toBeNull();
    expect(resolveAction(mod("f"), { focus: "terminal" })).toBeNull();
    expect(resolveAction(mod("f", { shiftKey: true }), { focus: "agent" })).toEqual({
      type: "find",
      mode: "lines",
    });
  });

  it("opens the settings on mod+comma", () => {
    expect(resolveAction(mod(","))).toEqual({ type: "openSettings" });
  });

  // The chords are the user's: a preset or a chord of their own is what
  // resolves, and the status bar follows.
  it("resolves whatever the keymap says", () => {
    applyPreset("vim");
    expect(resolveAction(mod("h"))).toEqual({ type: "focus", pane: "sessions" });
    expect(resolveAction(mod("l"))).toEqual({ type: "focus", pane: "changes" });
    expect(resolveAction(mod("j"))).toEqual({ type: "focus", pane: "terminal" });
    expect(resolveAction(mod("j", { shiftKey: true }))).toEqual({ type: "toggleTerminal" });
    expect(resolveAction(mod("1"))).toBeNull();
    expect(bindingsFor(true).map((b) => b.keys)).toContain("⌘⇧J");

    setBinding("review", { key: "g", shift: false, alt: false });
    expect(resolveAction(mod("g"))).toEqual({ type: "toggleReview" });
    expect(resolveAction(mod("d"))).toBeNull();
  });

  // The status bar shows the keys you actually have.
  it("spells the bindings in the platform's own keys", () => {
    expect(bindingsFor(true).map((b) => b.keys)).toContain("⌘D");
    expect(bindingsFor(true).map((b) => b.keys)).toContain("⌘J");
    expect(bindingsFor(false).map((b) => b.keys)).toContain("Ctrl+D");
    expect(bindingsFor(false).every((b) => !b.keys.includes("⌘"))).toBe(true);
  });
});

describe("Escape", () => {
  it("closes the viewer when a pane other than the agent has focus", () => {
    expect(resolveAction({ key: "Escape" }, reviewing)).toEqual({ type: "exitReview" });
  });

  // Claude Code needs Escape. It is only ours when the agent is not listening.
  it("is the agent's whenever the agent has focus", () => {
    expect(resolveAction({ key: "Escape" }, { focus: "agent", reviewing: true })).toBeNull();
  });

  // A shell in the panel is a terminal too: vi and less want Escape.
  it("belongs to the terminal panel when that has focus", () => {
    expect(resolveAction({ key: "Escape" }, { focus: "terminal", reviewing: true })).toBeNull();
  });

  // A look at a side pane ends where typing resumes.
  it("hands the keyboard back to the agent from a list pane", () => {
    expect(resolveAction({ key: "Escape" }, { focus: "changes", reviewing: false })).toEqual({
      type: "focus",
      pane: "agent",
    });
    expect(resolveAction({ key: "Escape" }, { focus: "sessions", reviewing: false })).toEqual({
      type: "focus",
      pane: "agent",
    });
  });

  it("is the shell's in the terminal panel", () => {
    expect(resolveAction({ key: "Escape" }, { focus: "terminal", reviewing: false })).toBeNull();
  });

  it("is the agent's by default", () => {
    expect(resolveAction({ key: "Escape" })).toBeNull();
  });

  // An integrated session's composer takes Escape to stop a running turn,
  // and lets it through when none runs: then it is the app's.
  it("closes the viewer from an integrated session, and does nothing else there", () => {
    expect(
      resolveAction({ key: "Escape" }, { focus: "agent", reviewing: true, integrated: true }),
    ).toEqual({ type: "exitReview" });
    expect(
      resolveAction({ key: "Escape" }, { focus: "agent", reviewing: false, integrated: true }),
    ).toBeNull();
  });

  it("finds in the conversation on the find chord in an integrated session, and leaves it to a terminal", () => {
    expect(
      resolveAction({ key: "f", metaKey: true }, { focus: "agent", reviewing: false, integrated: true, mac: true }),
    ).toEqual({ type: "findInThread" });
    expect(
      resolveAction({ key: "f", ctrlKey: true }, { focus: "agent", reviewing: false, integrated: true, mac: false }),
    ).toEqual({ type: "findInThread" });
    // A terminal session's pane and a shell keep it, Ctrl+F most of all.
    expect(resolveAction({ key: "f", metaKey: true }, { focus: "agent", reviewing: false, mac: true })).toBeNull();
    expect(resolveAction({ key: "f", ctrlKey: true }, { focus: "agent", reviewing: false, mac: false })).toBeNull();
    expect(
      resolveAction({ key: "f", ctrlKey: true }, { focus: "terminal", reviewing: false, integrated: true, mac: false }),
    ).toBeNull();
    // A list pane still filters the files.
    expect(
      resolveAction({ key: "f", metaKey: true }, { focus: "changes", reviewing: false, integrated: true, mac: true }),
    ).toEqual({ type: "find", mode: "files" });
  });
});

describe("editor mode", () => {
  const editor: Partial<KeyContext> = { focus: "changes", editing: true, inEditor: true };
  const tree: Partial<KeyContext> = { focus: "changes", editing: true, inEditor: false };

  it("flips the mode on Shift+Cmd+E from anywhere, a terminal included", () => {
    expect(resolveAction(mod("e", { shiftKey: true }))).toEqual({ type: "toggleMode" });
    expect(resolveAction(mod("E", { shiftKey: true }), editor)).toEqual({ type: "toggleMode" });
  });

  it("starts a new file on Alt+Cmd+N, read from the key's place", () => {
    // macOS spells Option+N as a dead key; the chord is the key it sits on.
    expect(resolveAction(mod("Dead", { altKey: true, code: "KeyN" }))).toEqual({ type: "newFile" });
    expect(resolveAction(mod("n", { altKey: true, code: "KeyN" }), tree)).toEqual({ type: "newFile" });
  });

  it("turns wrapping on or off on Alt+Cmd+Z, in editor mode alone", () => {
    const wrap = mod("z", { altKey: true, code: "KeyZ" });
    expect(resolveAction(wrap, editor)).toEqual({ type: "toggleWrap" });
    expect(resolveAction(wrap, tree)).toEqual({ type: "toggleWrap" });
    expect(resolveAction(wrap, { focus: "agent" })).toBeNull();
  });

  it("saves on Cmd+S anywhere in editor mode but a terminal", () => {
    expect(resolveAction(mod("s"), editor)).toEqual({ type: "save" });
    expect(resolveAction(mod("s"), tree)).toEqual({ type: "save" });
    expect(resolveAction(mod("s"), { focus: "agent", editing: true })).toBeNull();
    expect(resolveAction(mod("s"))).toBeNull();
  });

  it("closes on Cmd+W from anywhere in editor mode, a terminal included", () => {
    expect(resolveAction(mod("w"), editor)).toEqual({ type: "close" });
    expect(resolveAction(mod("w"), tree)).toEqual({ type: "close" });
    expect(resolveAction(mod("w"), { focus: "terminal", editing: true })).toEqual({ type: "close" });
    expect(resolveAction(mod("w"), { focus: "agent", editing: true })).toEqual({ type: "close" });
  });

  it("finds in the file from the editor, and filters the tree from the tree", () => {
    expect(resolveAction(mod("f"), editor)).toEqual({ type: "findInFile" });
    expect(resolveAction(mod("f"), tree)).toEqual({ type: "find", mode: "files" });
  });

  it("leaves every chord on an arrow key to the editor", () => {
    expect(resolveAction(mod("ArrowDown", { shiftKey: true }), editor)).toBeNull();
    expect(resolveAction(mod("ArrowUp", { shiftKey: true }), editor)).toBeNull();
    expect(resolveAction(mod("ArrowDown", { shiftKey: true }), tree)).toEqual({ type: "cycle", direction: 1 });
  });

  it("keeps the app's other chords while the editor has the keyboard", () => {
    expect(resolveAction(mod("1"), editor)).toEqual({ type: "focus", pane: "sessions" });
    expect(resolveAction(mod("e"), editor)).toEqual({ type: "toggleView" });
  });

  it("leaves Cmd+D to the editor, and does nothing with it elsewhere in editor mode", () => {
    expect(resolveAction(mod("d"), editor)).toBeNull();
    expect(resolveAction(mod("d"), tree)).toBeNull();
    expect(resolveAction(mod("d"), { focus: "changes" })).toEqual({ type: "toggleReview" });
  });

  it("leaves Escape to the editor, and sends it there from the panes around it", () => {
    expect(resolveAction({ key: "Escape" }, editor)).toBeNull();
    expect(resolveAction({ key: "Escape" }, tree)).toEqual({ type: "toEditor" });
    expect(resolveAction({ key: "Escape" }, { focus: "sessions", editing: true })).toEqual({ type: "toEditor" });
    expect(resolveAction({ key: "Escape" }, { focus: "agent", editing: true })).toBeNull();
  });

  describe("with an integrated session beside the editor", () => {
    const composer: Partial<KeyContext> = { focus: "agent", editing: true, integrated: true };

    it("hands the keyboard back to the editor on Escape from the composer", () => {
      expect(resolveAction({ key: "Escape" }, composer)).toEqual({ type: "toEditor" });
      // Agent mode is as main has it: the viewer closes, and otherwise
      // nothing happens.
      expect(resolveAction({ key: "Escape" }, { focus: "agent", reviewing: true, integrated: true })).toEqual({ type: "exitReview" });
      expect(resolveAction({ key: "Escape" }, { focus: "agent", integrated: true })).toBeNull();
    });

    it("leaves Escape to the editor, and sends it there from the tree, as with a terminal", () => {
      expect(resolveAction({ key: "Escape" }, { ...editor, integrated: true })).toBeNull();
      expect(resolveAction({ key: "Escape" }, { ...tree, integrated: true })).toEqual({ type: "toEditor" });
    });

    it("saves and closes from the composer, which is no terminal", () => {
      expect(resolveAction(mod("s"), composer)).toEqual({ type: "save" });
      expect(resolveAction(mod("w"), composer)).toEqual({ type: "close" });
      expect(resolveAction({ key: "s", ctrlKey: true }, { ...composer, mac: false })).toEqual({ type: "save" });
      expect(resolveAction({ key: "w", ctrlKey: true }, { ...composer, mac: false })).toEqual({ type: "close" });
      // Not in agent mode, where there is nothing to save.
      expect(resolveAction(mod("s"), { focus: "agent", integrated: true })).toBeNull();
    });

    it("finds in the conversation from the composer, finds in the file from the editor, and flips the mode", () => {
      expect(resolveAction(mod("f"), composer)).toEqual({ type: "findInThread" });
      expect(resolveAction(mod("f"), { ...editor, integrated: true })).toEqual({ type: "findInFile" });
      expect(resolveAction(mod("e", { shiftKey: true }), composer)).toEqual({ type: "toggleMode" });
    });
  });

  it("follows a chord the user moved", () => {
    expect(setBinding("file.save", { key: "s", shift: true, alt: false })).toBeNull();
    expect(resolveAction(mod("s", { shiftKey: true }), editor)).toEqual({ type: "save" });
    expect(resolveAction(mod("s"), editor)).toBeNull();
  });
});

describe("close", () => {
  const ctrl = (key: string, extra: Partial<KeyState> = {}): KeyState => ({ key, ctrlKey: true, ...extra });

  it("is Cmd+W from anywhere on macOS, the agent's terminal and a shell included", () => {
    for (const focus of ["sessions", "agent", "changes", "terminal"] as const) {
      expect(resolveAction(mod("w"), { focus })).toEqual({ type: "close" });
    }
    expect(resolveAction(mod("w"), { focus: "agent", reviewing: true })).toEqual({ type: "close" });
  });

  it("leaves Ctrl+W to a terminal on macOS, where it deletes a word", () => {
    expect(resolveAction(ctrl("w"), { focus: "terminal" })).toBeNull();
    expect(resolveAction(ctrl("w"), { focus: "agent" })).toBeNull();
  });

  it("leaves Shift+Cmd+W to the window's own Close Window", () => {
    expect(resolveAction(mod("w", { shiftKey: true }), { focus: "terminal" })).toBeNull();
    expect(resolveAction(mod("w", { shiftKey: true }), { focus: "changes" })).toBeNull();
  });

  describe("off macOS", () => {
    beforeEach(() => resetKeys({ mac: false }));
    const off = (focus: KeyContext["focus"], extra: Partial<KeyContext> = {}) => ({ focus, mac: false, ...extra });

    it("is Ctrl+W outside a terminal, which keeps it", () => {
      expect(resolveAction(ctrl("w"), off("changes"))).toEqual({ type: "close" });
      expect(resolveAction(ctrl("w"), off("sessions"))).toEqual({ type: "close" });
      expect(resolveAction(ctrl("w"), off("terminal"))).toBeNull();
      expect(resolveAction(ctrl("w"), off("agent"))).toBeNull();
      expect(resolveAction(ctrl("w"), off("agent", { editing: true }))).toBeNull();
    });

    it("is Ctrl+Shift+W too, from anywhere, a terminal included", () => {
      for (const focus of ["sessions", "agent", "changes", "terminal"] as const) {
        expect(resolveAction(ctrl("W", { shiftKey: true }), off(focus))).toEqual({ type: "close" });
      }
    });

    it("moves its Shift chord with a close chord the user moves, and gives it up when that is taken", () => {
      expect(setBinding("file.close", { key: "q", shift: false, alt: false })).toBeNull();
      expect(resolveAction(ctrl("q", { shiftKey: true }), off("terminal"))).toEqual({ type: "close" });
      expect(resolveAction(ctrl("w", { shiftKey: true }), off("terminal"))).toBeNull();
      expect(setBinding("theme", { key: "q", shift: true, alt: false })).toBeNull();
      expect(resolveAction(ctrl("q", { shiftKey: true }), off("terminal"))).toEqual({ type: "cycleTheme" });
      expect(closeAlso(false)).toBeNull();
    });

    it("has none on macOS", () => {
      expect(closeAlso(true)).toBeNull();
      expect(closeAlso(false)).toEqual({ key: "w", shift: true, alt: false });
    });
  });
});

describe("what close closes", () => {
  const nothing: CloseState = {
    palette: false,
    dialog: false,
    question: false,
    focus: "agent",
    editing: false,
    reviewing: false,
    shell: false,
    tab: false,
    other: false,
    browserTab: false,
  };
  const at = (state: Partial<CloseState>) => closeTarget({ ...nothing, ...state });

  it("puts the palette away, or the dialog that has the keyboard, before anything under it", () => {
    expect(at({ palette: true, focus: "terminal", shell: true })).toBe("palette");
    expect(at({ dialog: true, editing: true, tab: true })).toBe("dialog");
  });

  it("closes nothing while a question in a strip has the keyboard", () => {
    expect(at({ question: true, editing: true, tab: true })).toBe("nothing");
    expect(at({ question: true, focus: "terminal", shell: true })).toBe("nothing");
  });

  it("closes the shell in front with the keyboard in the panel, in either mode", () => {
    expect(at({ focus: "terminal", shell: true })).toBe("shell");
    expect(at({ focus: "terminal", shell: true, editing: true, tab: true })).toBe("shell");
    expect(at({ focus: "terminal", shell: true, reviewing: true })).toBe("shell");
  });

  it("goes past an empty panel to what is in front", () => {
    expect(at({ focus: "terminal" })).toBe("window");
    expect(at({ focus: "terminal", editing: true, tab: true })).toBe("tab");
  });

  it("closes the editor's tab in front in editor mode, wherever else the keyboard is", () => {
    for (const focus of ["sessions", "agent", "changes"] as const) {
      expect(at({ focus, editing: true, tab: true })).toBe("tab");
    }
  });

  it("puts away what took the editor's place before its tab, and closes the browser's tab there", () => {
    expect(at({ editing: true, tab: true, other: true })).toBe("other");
    expect(at({ editing: true, tab: true, other: true, browserTab: true })).toBe("browserTab");
  });

  it("closes the browser's tab, or else the viewer, while reviewing", () => {
    expect(at({ reviewing: true })).toBe("viewer");
    expect(at({ reviewing: true, browserTab: true })).toBe("browserTab");
    expect(at({ reviewing: true, focus: "sessions" })).toBe("viewer");
  });

  it("closes the window where nothing smaller is in front, never the session", () => {
    for (const focus of ["sessions", "agent", "changes"] as const) {
      expect(at({ focus })).toBe("window");
    }
    expect(at({ editing: true })).toBe("window");
    // A browser shown with no viewer to show it in is not in front.
    expect(at({ browserTab: true })).toBe("window");
  });

  it("names what it closes in the File menu", () => {
    expect(closeLabel("shell")).toBe("Close Shell");
    expect(closeLabel("tab")).toBe("Close Tab");
    expect(closeLabel("browserTab")).toBe("Close Tab");
    expect(closeLabel("viewer")).toBe("Close Viewer");
    // What the agent presented, or a plugin's page, in the editor's place.
    expect(closeLabel("other")).toBe("Close Viewer");
    expect(closeLabel("window")).toBe("Close Window");
    expect(closeLabel("dialog")).toBe("Close");
  });
});

describe("a new shell", () => {
  it("opens on Cmd+T from anywhere, a terminal included", () => {
    for (const focus of ["sessions", "agent", "changes", "terminal"] as const) {
      expect(resolveAction(mod("t"), { focus })).toEqual({ type: "newShell" });
    }
    expect(resolveAction(mod("t"), { focus: "changes", editing: true, inEditor: true })).toEqual({ type: "newShell" });
  });

  it("leaves Ctrl+T to a terminal on macOS", () => {
    expect(resolveAction({ key: "t", ctrlKey: true }, { focus: "terminal" })).toBeNull();
  });

  it("opens one on Ctrl+Shift+T off macOS, leaving Ctrl+T to the terminal, and moves the theme to Ctrl+Shift+D", () => {
    resetKeys({ mac: false });
    const off = { focus: "terminal" as const, mac: false };
    expect(resolveAction({ key: "T", ctrlKey: true, shiftKey: true }, off)).toEqual({ type: "newShell" });
    expect(resolveAction({ key: "t", ctrlKey: true }, off)).toBeNull();
    expect(resolveAction({ key: "D", ctrlKey: true, shiftKey: true }, off)).toEqual({ type: "cycleTheme" });
  });
});

describe("the status bar", () => {
  it("takes the keyboard on Cmd+5 from anywhere, in both presets", () => {
    expect(resolveAction(mod("5"), { focus: "terminal" })).toEqual({ type: "focusStatus" });
    expect(resolveAction(mod("5"), { focus: "changes", editing: true, inEditor: true })).toEqual({ type: "focusStatus" });
    applyPreset("vim");
    expect(resolveAction(mod("5"), { focus: "agent" })).toEqual({ type: "focusStatus" });
  });
});

describe("sequences", () => {
  const ctrlX: KeyState = { key: "x", ctrlKey: true };
  const ctrlS: KeyState = { key: "s", ctrlKey: true };
  const s: KeyState = { key: "s" };
  const first = { key: "x", shift: false, alt: false, ctrl: true };
  const step = (e: KeyState, pending: Parameters<typeof resolveSequence>[1], ctx: Partial<SequenceContext> = {}) =>
    resolveSequence(e, pending, { focus: "agent", reviewing: false, integrated: true, mac: true, ...ctx });

  it("begins on Ctrl+X and sends now on S", () => {
    expect(step(ctrlX, null)).toEqual({ type: "begin", first });
    expect(step(s, first)).toEqual({ type: "complete", action: "send.now" });
  });

  it("ends on any other second key, which then goes where it would have gone", () => {
    expect(step({ key: "d" }, first)).toEqual({ type: "end" });
    expect(step({ key: "s", metaKey: true }, first)).toEqual({ type: "end" });
  });

  it("completes with Ctrl held on through the second key, unless a sequence has that key with it", () => {
    expect(step(ctrlS, first)).toEqual({ type: "complete", action: "send.now" });
    setBinding("review", { ...first, then: { key: "s", shift: false, alt: false, modifier: true } });
    expect(step(ctrlS, first)).toEqual({ type: "complete", action: "review" });
    expect(step(s, first)).toEqual({ type: "complete", action: "send.now" });
  });

  it("is cancelled by Escape, and waits past a modifier pressed alone", () => {
    expect(step({ key: "Escape" }, first)).toEqual({ type: "cancel" });
    expect(step({ key: "Shift", shiftKey: true }, first)).toBeNull();
    expect(step({ key: "Control", ctrlKey: true }, first)).toBeNull();
  });

  it("begins nothing on a chord no sequence starts with", () => {
    expect(step({ key: "k", ctrlKey: true }, null)).toBeNull();
    expect(step({ key: "x", metaKey: true }, null)).toBeNull();
    expect(step({ key: "x" }, null)).toBeNull();
  });

  it("leaves a Ctrl prefix to a terminal, the agent's and the shell's", () => {
    expect(step(ctrlX, null, { integrated: false })).toBeNull();
    expect(step(ctrlX, null, { focus: "terminal" })).toBeNull();
    resetKeys({ mac: false });
    expect(step(ctrlX, null, { mac: false, integrated: false })).toBeNull();
    expect(step(ctrlX, null, { mac: false })).toEqual({ type: "begin", first: { key: "x", shift: false, alt: false } });
  });

  it("begins a Cmd prefix on macOS in a terminal too, and lets Escape through to it", () => {
    setBinding("send.now", { key: "k", shift: false, alt: false, then: { key: "s", shift: false, alt: false } });
    const cmdK = { key: "k", shift: false, alt: false };
    expect(step({ key: "k", metaKey: true }, null, { integrated: false })).toEqual({ type: "begin", first: cmdK });
    expect(step({ key: "Escape" }, cmdK, { integrated: false })).toEqual({ type: "end" });
    expect(step({ key: "Escape" }, cmdK, { focus: "sessions", terminal: true })).toEqual({ type: "end" });
  });

  it("takes a key in a terminal's field as in a terminal, whatever the pane in focus", () => {
    expect(step(ctrlX, null, { focus: "sessions", terminal: true })).toBeNull();
    resetKeys({ mac: false });
    expect(step(ctrlX, null, { mac: false, focus: "changes", terminal: true })).toBeNull();
  });

  it("lets a text field cut with a selection, and begins without one", () => {
    resetKeys({ mac: false });
    const off = { mac: false, field: "text" as const };
    expect(step(ctrlX, null, { ...off, selection: true })).toBeNull();
    expect(step(ctrlX, null, { ...off, selection: false })?.type).toBe("begin");
    expect(step(ctrlX, null, { mac: false, field: "code" })).toBeNull();
    // Ctrl+X cuts nothing on macOS, where Cmd+X cuts.
    resetKeys({ mac: true });
    expect(step(ctrlX, null, { field: "text", selection: true })?.type).toBe("begin");
  });
});

describe("what a field does with a first step", () => {
  const off = (key: string) => ({ key, shift: false, alt: false });
  const ctrl = (key: string) => ({ ...off(key), ctrl: true });

  it("is nothing outside a field", () => {
    expect(editsThere(off("a"), null, true)).toBe(false);
  });

  it("is select all, paste, undo and redo, and cut and copy with a selection", () => {
    for (const key of ["a", "v", "z", "y"]) expect(editsThere(off(key), "text", false)).toBe(true);
    expect(editsThere(off("x"), "text", false)).toBe(false);
    expect(editsThere(off("x"), "text", true)).toBe(true);
    expect(editsThere(off("c"), "code", false)).toBe(true);
    expect(editsThere(off("ArrowLeft"), "text", false)).toBe(true);
    expect(editsThere(off("k"), "text", false)).toBe(false);
  });

  it("is Cocoa's text keys with Ctrl on macOS", () => {
    expect(editsThere(ctrl("k"), "text", false)).toBe(true);
    expect(editsThere(ctrl("e"), "text", false)).toBe(true);
    expect(editsThere(ctrl("x"), "text", true)).toBe(false);
  });
});

describe("what the settings say beside the key of a new session and a new file", () => {
  it("names the view each works in while they share it, and nothing once they are parted", () => {
    expect(chordNote("session.new", true)).toBe("In the agent view");
    expect(chordNote("file.untitled", true)).toBe("In the editor");
    expect(chordNote("review", true)).toBeNull();
    setBinding("session.new", { key: "u", shift: false, alt: false });
    expect(chordNote("session.new", true)).toBeNull();
    expect(chordNote("file.untitled", true)).toBeNull();
  });

  it("says off macOS that a terminal keeps it, but not one with Shift", () => {
    expect(chordNote("session.new", false)).toBe("In the agent view. In a terminal the key stays the terminal's");
    setBinding("session.new", { key: "u", shift: true, alt: false });
    expect(chordNote("session.new", false)).toBeNull();
    expect(resolve({ key: "u", ctrlKey: true, shiftKey: true }, { focus: "agent", reviewing: false, mac: false })).toEqual({
      type: "newSession",
    });
  });
});
