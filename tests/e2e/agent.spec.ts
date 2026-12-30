import { expect, test, type Locator, type Page } from "@playwright/test";
import { fakeIntegrated } from "../fakeIntegrated";
import { installNoopCore } from "./noopCore";
import { BUILD_AND_REVIEW, foldedWidth, paletteChoice, sessionBox, sessionRowOf, startNew, startWith, openEarlier } from "./fake";

/**
 * Sessions, driven by a fake core.
 *
 * `window.__CHORD_CORE__` is the seam `src/lib/core.ts` already checks, so
 * these tests exercise the real terminals, the real write queue and the real
 * exit policy without emulating Tauri's IPC internals. The Rust side is covered
 * by `cargo test`, and the two meeting is covered by running the app.
 */

const AGENT = "section[data-pane='agent']";
const SESSIONS = "section[data-pane='sessions']";
const MOD = "ControlOrMeta";
/** The theme's chord: Shift+T on macOS, Shift+D elsewhere, where Shift+T
    opens a shell. */
const THEME = `${MOD}+Shift+${process.platform === "darwin" ? "T" : "D"}`;
const KEYBOARD = `${AGENT} .xterm-helper-textarea`;
const ONE = "/home/ada/dev/one";
const TWO = "/home/ada/dev/two";

interface FakeOptions {
  /** Projects the window opens with. Empty is a first run. */
  open?: string[];
  binary?: string | null;
  /** Where codex is installed. Absent for a machine without it. */
  codex?: string | null;
  /** Past codex sessions the core reports from the start. */
  codexTranscripts?: {
    id: string;
    title: string | null;
    modified: number;
    size: number;
  }[];
  failSpawn?: string | null;
  /** How long a spawn takes to answer, in milliseconds. */
  spawnDelay?: number;
  /** A machine whose settings start new sessions on the shipped workflow.
      Without it the machine keeps no settings and the window's own copy
      holds, which has new sessions following none. */
  withWorkflow?: boolean;
  /** A machine whose settings put the shipped workflow on another project
      alone, with new sessions following none. */
  workflowElsewhere?: boolean;
  /** A machine whose settings hold no workflows at all, so a new session
      has nothing to ask about how it runs where one agent is installed. */
  noWorkflows?: boolean;
  /** Agents and teams switched off in the machine's settings, so new
      sessions are offered the workflows. */
  agentsOff?: boolean;
}

declare global {
  interface Window {
    __fake: {
      writes: string[];
      writesTo: { ptyId: string; data: string }[];
      resizes: { cols: number; rows: number }[];
      spawns: {
        agent: string;
        project: string;
        session?: string;
        cols?: number;
        model?: string;
        instructions?: string;
      }[];
      killed: string[];
      titles: string[];
      /** Links handed to the system browser. */
      opened: string[];
      /** Counts put on the app's icon. */
      badges: (number | null)[];
      /** What the window asked the system to say. */
      notified: { title: string; body: string }[];
      chimes: number;
      picked: string | null;
      outputs: Record<string, (bytes: Uint8Array) => void>;
      enders: ((ended: unknown) => void)[];
      failSpawn: string | null;
      spawnDelay: number;
      binary: string | null;
      /** Where codex was found, or null for not installed. */
      codex: string | null;
      /** Past codex sessions the core reports for any project. */
      codexTranscripts: {
        id: string;
        title: string | null;
        modified: number;
        size: number;
      }[];
      transcripts: {
        id: string;
        title: string | null;
        modified: number;
        size: number;
      }[];
      /** What codex's index calls a session, by id. */
      codexTitles: Record<string, string>;
      /** The app's handler for an agent writing down its own session id. */
      identify: ((identified: unknown) => void) | null;
      /** The app's handler for a session hook firing. */
      sessionEvent: ((event: unknown) => void) | null;
      /** What the core says the agent's working directory is. */
      cwd: string | null;
      /** The app's handler for files dragged over the window. */
      drag: ((drag: unknown) => void) | null;
      emit: (ptyId: string, text: string) => void;
      end: (ptyId: string, code: number | null, clean: boolean) => void;
      buffer: () => string;
      bufferOf: (sessionKey: string) => string;
    };
  }
}

async function installFakeCore(page: Page, options: FakeOptions = {}) {
  await installNoopCore(page);
  await page.addInitScript(
    ({
      open,
      binary,
      failSpawn,
      codex,
      codexTranscripts,
      spawnDelay,
      withWorkflow,
      workflowElsewhere,
      noWorkflows,
      agentsOff,
      workflow,
      harnesses,
    }) => {
      const read = (term: any) => {
        if (!term) return "";
        const active = term.buffer.active;
        const lines: string[] = [];
        for (let i = 0; i < active.length; i++) {
          lines.push(active.getLine(i)?.translateToString(true) ?? "");
        }
        return lines.join("\n").trim();
      };
      const registry = () =>
        (window as unknown as { __CHORD_TERMINALS__?: Record<string, any> })
          .__CHORD_TERMINALS__ ?? {};

      const fake: Window["__fake"] = {
        writes: [],
        writesTo: [],
        resizes: [],
        spawns: [],
        killed: [],
        titles: [],
        opened: [],
        badges: [],
        notified: [],
        chimes: 0,
        picked: null,
        outputs: {},
        enders: [],
        failSpawn: failSpawn ?? null,
        spawnDelay: spawnDelay ?? 0,
        binary: binary === undefined ? "/usr/local/bin/claude" : binary,
        codex: codex ?? null,
        codexTranscripts: codexTranscripts ?? [],
        transcripts: [],
        codexTitles: {},
        identify: null,
        sessionEvent: null,
        cwd: null,
        drag: null,
        emit(ptyId, text) {
          fake.outputs[ptyId]?.(new TextEncoder().encode(text));
        },
        end(ptyId, code, clean) {
          for (const handler of fake.enders)
            handler({ id: ptyId, code, clean });
        },
        // The visible terminal, found the way a person would: the one on screen.
        buffer() {
          const visible = document.querySelector(
            "[data-testid='terminal']:not(.hidden)",
          ) as HTMLElement | null;
          const key = visible?.dataset.session;
          return key ? read(registry()[key]) : "";
        },
        bufferOf: (key) => read(registry()[key]),
      };
      window.__fake = fake;

      if (open.length > 0) {
        localStorage.setItem(
          "chord.workspace",
          JSON.stringify({ open, active: open[0] }),
        );
      } else {
        localStorage.removeItem("chord.workspace");
      }
      // The projects on record were in use a moment ago, so none of them
      // starts folded under Inactive unless a test says when it was used.
      if (localStorage.getItem("chord.used") === null) {
        localStorage.setItem(
          "chord.used",
          JSON.stringify(Object.fromEntries(open.map((path) => [path, Date.now()]))),
        );
      }

      let ptyCount = 0;
      (
        window as unknown as { __CHORD_CORE__: unknown }
      ).__CHORD_CORE__ = {
        ...window.__NOOP_CORE__,
        harnesses: async () => harnesses,
        detect: async (agent: string) => ({
          id: agent,
          path: agent === "codex" ? fake.codex : agent === "claude-code" ? fake.binary : null,
          caps: null,
          fromLoginShell: true,
        }),
        setupChecks: async () => ({
          checks: harnesses.map((harness) => ({
            id: harness.id,
            name: harness.product,
            binary: harness.binary,
            agent: true,
            path: harness.id === "codex" ? fake.codex : harness.id === "claude-code" ? fake.binary : null,
            version: null,
            signedIn: null,
            install: { command: `install ${harness.binary}`, link: `https://example.com/${harness.binary}` },
          })),
          fromLoginShell: true,
        }),
        pickProject: async () => fake.picked,
        projectInfo: async (path: string) => ({
          path,
          name: path.split("/").filter(Boolean).pop() ?? path,
          repository: path,
          isGit: true,
        }),
        setWindowTitle: async (title: string) => {
          fake.titles.push(title);
        },
        openUrl: async (url: string) => {
          fake.opened.push(url);
        },
        windowControl: async () => {},
        openAppMenu: async () => {},
        setBadge: async (count: number | null) => {
          fake.badges.push(count);
        },
        notify: async (title: string, body: string) => {
          fake.notified.push({ title, body });
        },
        unnotify: async () => {},
        onNoticeClicked: async () => () => {},
        onWindowFocus: async () => () => {},
        chime: async () => {
          fake.chimes += 1;
        },
        spawn: async (
          spawnOptions: any,
          onOutput: (bytes: Uint8Array) => void,
        ) => {
          if (fake.failSpawn) throw new Error(fake.failSpawn);
          if (fake.spawnDelay > 0)
            await new Promise((resolve) => setTimeout(resolve, fake.spawnDelay));
          const id = `pty-${++ptyCount}`;
          fake.spawns.push(spawnOptions);
          fake.outputs[id] = onOutput;
          // Codex mints its own id; the app hears it through identify.
          if (spawnOptions.agent === "codex") {
            return { ptyId: id, sessionId: spawnOptions.session ?? null };
          }
          return {
            ptyId: id,
            sessionId: spawnOptions.session ?? `session-${ptyCount}`,
          };
        },
        write: async (id: string, data: string) => {
          fake.writes.push(data);
          fake.writesTo.push({ ptyId: id, data });
        },
        orchestratorDir: async () => "/home/ada/.chord/orchestrator",
        chatsDir: async () => "/home/ada/.chord/chats",
        resize: async (_id: string, cols: number, rows: number) => {
          fake.resizes.push({ cols, rows });
        },
        kill: async (id: string) => {
          fake.killed.push(id);
        },
        ptyCwd: async () => fake.cwd,
        ptyProcesses: async () => [],
        stopProcess: async () => {},
        pluginSources: async () => [],
        pluginAdd: async () => {
          throw new Error("no plugins here");
        },
        pluginRemove: async () => {},
        pluginCheck: async () => null,
        pluginUpdate: async () => {
          throw new Error("no plugins here");
        },
        pluginEnable: async () => {
          throw new Error("no plugins here");
        },
        pluginProjects: async () => {},
        onPluginState: async () => () => {},
        onPluginSection: async () => () => {},
        onPluginNotice: async () => () => {},
        onPluginNotify: async () => () => {},
        onPluginMark: async () => () => {},
        onPluginOpenUrl: async () => () => {},
        onPluginStart: async () => () => {},
        onPluginSend: async () => () => {},
        onPluginTell: async () => () => {},
        onPluginHeard: async () => () => {},
        onPluginHears: async () => () => {},
        pluginAction: async () => {},
        onPluginView: async () => () => {},
        onPluginViewData: async () => () => {},
        onPluginPalette: async () => () => {},
        pluginPalettePick: async () => {},
        pluginViewMessage: async () => {},
        onRunChanged: async () => () => {},
        onSessionEnded: async (handler: (ended: unknown) => void) => {
          fake.enders.push(handler);
          return () => {};
        },
        onSessionIdentified: async (handler: (identified: unknown) => void) => {
          fake.identify = handler;
          return () => {};
        },
        onSessionEvent: async (handler: (event: unknown) => void) => {
          fake.sessionEvent = handler;
          return () => {};
        },
        onShowRequest: async () => () => {},
        onPresentRequest: async () => () => {},
        onDiffRequest: async () => () => {},
        onTerminalRequest: async () => () => {},
        onNotifyRequest: async () => () => {},
        onNameRequest: async () => () => {},
        onConductRequest: async () => () => {},
        onConductReceipt: async () => () => {},
        onConductCancel: async () => () => {},
        conductAnswer: async () => {},
        onBrowserRequest: async () => () => {},
        browserAnswer: async () => {},
        onSettingsRequest: async () => () => {},
        settingsAnswer: async () => {},
        // A machine that keeps no settings: the window's own copy holds.
        settingsGet: async () => {
          const switched = agentsOff ? { agentsOn: false } : {};
          if (noWorkflows)
            return { stored: true, settings: { ...switched, workflows: { list: [], default: null, overrides: {} } } };
          if (workflowElsewhere)
            return {
              stored: true,
              settings: {
                ...switched,
                workflows: { list: [workflow], default: null, overrides: { "/home/ada/dev/two": "Build and review" } },
              },
            };
          if (withWorkflow)
            return {
              stored: true,
              settings: {
                ...switched,
                workflows: { list: [workflow], default: "Build and review", overrides: {} },
              },
            };
          throw new Error("no settings here");
        },
        settingsSet: async () => {
          throw new Error("no settings here");
        },
        settingsHandOver: async () => {
          throw new Error("no settings here");
        },
        onSettingsChanged: async () => () => {},
        stylesGet: async () => {
          throw new Error("no styles here");
        },
        stylesSet: async () => {
          throw new Error("no styles here");
        },
        onStylesChanged: async () => () => {},
        onBrowserTabs: async () => () => {},
        browserTabs: async () => ({ revision: 0, tabs: [], owner: null, active: null }),
        browserFocus: async () => ({ revision: 0, tabs: [], owner: null, active: null }),
        browserCloseOwner: async () => ({ revision: 0, tabs: [], owner: null, active: null }),
        browserKeys: async () => {},
        onBrowserFocused: async () => () => {},
        onFullScreen: async () => () => {},
        // Leaving with unsaved edits and the File menu: nothing to ask here.
        setUnsaved: async () => {},
        setRunning: async () => {},
        onLeaveRequested: async () => () => {},
        leaveHeard: async () => {},
        leaveConfirmed: async () => {},
        onMenuAction: async () => () => {},
        menuKeys: async () => {},
        menuEnabled: async () => {},
        menuText: async () => {},
        worktreeAdd: async (project: string, name: string) =>
          `${project}/${name}`,
        setSelection: async () => {},
        onOpenSettings: async () => () => {},
        onRemoteState: async () => () => {},
        onIdleStopped: async () => () => {},
        onPtyTruncated: async () => () => {},
        remoteRunning: async () => [],
        remoteClient: async () => ({ client: "", label: "" }),
        onPhoneProject: async () => () => {},
        onStarted: async () => () => {},
        onClients: async () => () => {},
        onPtySized: async () => () => {},
        conductAsking: async () => {},
        onConductAsking: async () => () => {},
        controlsCentre: async () => {},
        onOpenRequested: async () => () => {},
        onAppEnding: async () => () => {},
        remoteDaemons: async () => [],
        onRemoteDaemon: async () => () => {},
        remoteRestart: async () => {},
        remoteRetire: async () => true,
        remoteRetry: async () => {},
        remoteStopSessions: async () => {},
        // The account hears of the window's sessions and of the ones that
        // leave the list for good, whose tokens are kept in `__sessionsGone`.
        accountSessionsHere: async () => {},
        accountSessionsGone: async (tokens: string[]) => {
          const w = window as unknown as { __sessionsGone?: string[] };
          (w.__sessionsGone ??= []).push(...tokens);
        },
        sessionTitle: async (_agent: string, id: string) =>
          fake.codexTitles[id] ?? null,
        onFileDrag: async (handler: (drag: unknown) => void) => {
          fake.drag = handler;
          return () => {};
        },

        // These tests are about sessions, so the repository is empty. The
        // changes pane still asks, and would break the page if it threw.
        transcripts: async (_project: string, agent: string) =>
          agent === "codex" ? fake.codexTranscripts : fake.transcripts,
        transcriptsMany: async (projects: string[], agent: string) =>
          projects.map(() =>
            agent === "codex" ? fake.codexTranscripts : fake.transcripts,
          ),
        hookStatus: async () => ({
          installed: false,
          settings: "",
          events: "",
        }),
        hookStatusMany: async (projects: string[]) =>
          projects.map(() => ({ installed: false, settings: "", events: "" })),
        hookInstall: async () => ({
          installed: true,
          settings: "",
          events: "",
        }),
        hookUninstall: async () => ({
          installed: false,
          settings: "",
          events: "",
        }),
        gitStatus: async () => [],
        gitGrep: async () => ({ hits: [], truncated: false }),
        gitFiles: async () => [],
        gitDiff: async () => ({ lines: [], binary: false, truncated: false }),
        gitContent: async () => ({
          lines: [],
          binary: false,
          truncated: false,
        }),
        gitWatch: async () => {},
        onGitChanged: async () => () => {},
        watchShown: async () => {},
        onShownChanged: async () => () => {},
      };
    },
    {
      open: options.open ?? [],
      binary: options.binary,
      failSpawn: options.failSpawn,
      codex: options.codex,
      codexTranscripts: options.codexTranscripts,
      spawnDelay: options.spawnDelay,
      withWorkflow: options.withWorkflow ?? false,
      workflowElsewhere: options.workflowElsewhere ?? false,
      noWorkflows: options.noWorkflows ?? false,
      agentsOff: options.agentsOff ?? false,
      workflow: BUILD_AND_REVIEW,
      harnesses: fakeIntegrated().harnesses(),
    },
  );
}

const buffer = (page: Page) => page.evaluate(() => window.__fake.buffer());
const typed = (page: Page) =>
  page.evaluate(() => window.__fake.writes.join(""));
/** What was typed to one pty, in order. */
const writtenTo = (page: Page, ptyId: string) =>
  page.evaluate(
    (ptyId) =>
      window.__fake.writesTo
        .filter((w) => w.ptyId === ptyId)
        .map((w) => w.data)
        .join(""),
    ptyId,
  );
/** The xterm instance a row draws with, read for the numbers a test checks. */
const terminalOf = (page: Page, key: string) =>
  page.evaluate((key) => {
    const terminal = (window as unknown as { __CHORD_TERMINALS__?: Record<string, any> })
      .__CHORD_TERMINALS__?.[key];
    return { cols: terminal.cols, rows: terminal.rows, size: terminal.options.fontSize };
  }, key);
const spawns = (page: Page) => page.evaluate(() => window.__fake.spawns);
const spawnCount = (page: Page) =>
  page.evaluate(() => window.__fake.spawns.length);
const killed = (page: Page) => page.evaluate(() => window.__fake.killed);
/** The width of the bar the sessions pane draws beside the row under its
    cursor: 3px while the keyboard is in the pane, nothing otherwise. */
const cursorBar = (page: Page) =>
  page.evaluate(() => {
    const row = document.querySelector("[data-testid='sessions-nav'] .cursor");
    return row === null ? null : getComputedStyle(row, "::before").width;
  });
/** A new session in the project on screen, from the + on its header: the
    palette opens on the project's New session row, and the row starts it. */
const startHere = async (page: Page) => {
  await page.locator("[data-testid='project-head'].on [data-testid='project-new-session']").click();
  await startNew(page);
};
/** A running session in the project you are looking at, started if there
    is none: nothing starts by itself any more. */
const running = async (page: Page) => {
  if ((await spawnCount(page)) === 0) await startHere(page);
  await expect(page.getByTestId("status-bar")).toHaveAttribute("data-state", "running");
};
const rows = (page: Page) => page.locator("[data-testid='session-row']");
/** The row of the session with this name, wherever the order puts it: the
    latest change is on top. A row with no name of its own reads New session,
    so "session N" finds the Nth session by its close button. */
const named = (page: Page, name: string) => {
  const numbered = /^session (\d+)$/.exec(name);
  if (numbered !== null) return sessionRowOf(page, Number(numbered[1]));
  return rows(page).filter({ has: page.locator(".label", { hasText: new RegExp(`^${name}$`) }) });
};
/** The session on screen, when it is the Nth. */
const onSession = (page: Page, number: number) => sessionBox(page, number).and(page.locator(".session.on"));

async function open(page: Page, options: FakeOptions = {}) {
  await installFakeCore(page, options);
  await page.goto("/");
  // The window registers its drag handler on mount, with the keyboard ready.
  await page.waitForFunction(() => window.__fake.drag !== null);
  await expect(page.locator(AGENT)).toBeVisible();
}

/** The agent pane's empty state stands its message over its one button,
    both centred across the pane. */
async function centredOverButton(page: Page, button: string) {
  const pane = (await page.locator(AGENT).boundingBox())!;
  const message = (await page.locator(`${AGENT} [data-testid='agent-status'] .message`).boundingBox())!;
  const action = (await page.getByTestId(button).boundingBox())!;
  const middle = pane.x + pane.width / 2;
  expect(Math.abs(message.x + message.width / 2 - middle)).toBeLessThanOrEqual(1);
  expect(Math.abs(action.x + action.width / 2 - middle)).toBeLessThanOrEqual(1);
  expect(action.y).toBeGreaterThanOrEqual(message.y + message.height);
}

test.describe("with no project", () => {
  test.beforeEach(async ({ page }) => {
    await open(page);
  });

  test("asks for a project rather than starting anything", async ({ page }) => {
    await expect(page.getByTestId("agent-status")).toContainText(
      "Open a project",
    );
    // The agent pane's button is the one way to open one; the sessions pane
    // lists nothing.
    await expect(page.getByTestId("empty-open")).toHaveCount(1);
    await expect(page.locator(`${SESSIONS} .tree`)).toBeEmpty();
    await page.waitForTimeout(300);
    expect(await spawnCount(page)).toBe(0);
  });

  test("says so first, offers only to open a project, and has no changes pane", async ({ page }) => {
    await expect(page.getByTestId("agent-status")).toHaveText(/^Open a project to start\.\s*Open/);
    await expect(page.getByTestId("empty-open")).toBeVisible();
    await centredOverButton(page, "empty-open");
    await expect(page.getByTestId("start-agent")).toHaveCount(0);
    await expect(page.locator("section[data-pane='changes']")).toBeHidden();
  });
});

test.describe("go to with nothing open", () => {
  test("offers to open a project, and says so in the footer", async ({ page }) => {
    await open(page);
    await page.keyboard.press(`${MOD}+P`);
    const rows = page.getByTestId("palette-row");
    await expect(rows).toHaveCount(1);
    await expect(rows.first()).toContainText("Open project");
    await expect(page.getByTestId("palette-hints")).toContainText("open");
    await expect(page.getByTestId("palette-hints")).not.toContainText("go to");
    await page.evaluate((path) => (window.__fake.picked = path), TWO);
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("palette")).toHaveCount(0);
    await expect(page.locator(".project.on")).toContainText("two");
  });

  test("keeps the Open project row while what is typed matches it", async ({ page }) => {
    await open(page);
    await page.keyboard.press(`${MOD}+P`);
    await page.keyboard.type("open");
    await expect(page.getByTestId("palette-row")).toHaveCount(1);
    await expect(page.getByTestId("palette-row").first()).toContainText("Open project");
    await page.keyboard.type("zzz");
    await expect(page.getByTestId("palette-row")).toHaveCount(0);
  });
});

test.describe("one project", () => {
  test.beforeEach(async ({ page }) => {
    await open(page, { open: [ONE] });
  });

  // A workbench whose purpose is running an agent opens with one running.
  // Restarting the app must not pile up fresh sessions: what runs is what
  // you asked for, resumed from the list or started outright.
  test("waits to be asked before starting a session", async ({ page }) => {
    await expect(page.getByTestId("agent-status")).toContainText(
      "No session open in one.",
    );
    await page.waitForTimeout(300);
    expect(await spawnCount(page)).toBe(0);

    await expect(page.getByTestId("start-agent")).toHaveText("New session");
    await centredOverButton(page, "start-agent");
    await page.getByTestId("start-agent").click();
    await expect(page.getByTestId("palette")).toHaveAttribute("data-mode", "new");
    await expect(page.getByTestId("palette-row").and(page.locator("[data-kind='ready']"))).toBeVisible();
    expect(await spawnCount(page)).toBe(0);
    await startNew(page);
    await expect(page.getByTestId("status-bar")).toHaveAttribute("data-state", "running");
    await expect(page.getByTestId("agent-status")).toHaveCount(0);
    expect(await spawnCount(page)).toBe(1);
    expect((await spawns(page))[0].project).toBe(ONE);
    await expect(rows(page)).toHaveCount(1);
  });

  test("names the project in the pane and the window title", async ({
    page,
  }) => {
    await expect(page.locator(SESSIONS)).toContainText("one");
    expect((await page.evaluate(() => window.__fake.titles)).at(-1)).toContain(
      "one",
    );
  });

  // Claude Code names the session in the terminal title, glyph and all.
  test("calls the session what the agent calls it", async ({ page }) => {
    await running(page);
    await expect(rows(page).first()).toContainText("New session");
    await expect(rows(page).first().locator(".label")).toHaveClass(/\bunnamed\b/);
    await page.evaluate(() =>
      window.__fake.emit(
        "pty-1",
        "\x1b]0;\u2733 fix-activity-tracking-bugs\x07",
      ),
    );
    await expect(rows(page).first()).toContainText(
      "fix-activity-tracking-bugs",
    );
    await expect(rows(page).first()).not.toContainText("New session");
    await expect(rows(page).first().locator(".label")).not.toHaveClass(/\bunnamed\b/);
  });

  test("two nameless sessions both read New session", async ({ page }) => {
    await running(page);
    await page.getByTestId("project-new-session").click();
    await startNew(page);
    await expect(rows(page)).toHaveCount(2);
    for (const label of await rows(page).locator(".label").all()) {
      await expect(label).toHaveText("New session");
      await expect(label).toHaveClass(/\bunnamed\b/);
    }
  });

  // Enter sends; Shift+Enter is a new line. xterm would send the same bare
  // carriage return for both, so the app sends Meta+Enter instead.
  test("sends Shift+Enter as a newline, not a send", async ({ page }) => {
    await running(page);
    await page.keyboard.press("Shift+Enter");
    await expect.poll(() => typed(page)).toContain("\x1b\r");
    expect(await typed(page)).not.toMatch(/(^|[^\x1b])\r/);
  });

  // The process is told the grid xterm draws. A shell wraps a long line
  // where it believes the edge is, so a narrower size garbles its redraw.
  test("tells the process the width of the grid", async ({ page }) => {
    await running(page);
    const cols = await page.evaluate(
      () =>
        (window as unknown as { __CHORD_TERMINALS__?: Record<string, any> })
          .__CHORD_TERMINALS__?.["s1"]?.cols,
    );
    const spawned = await spawns(page);
    expect(spawned[0].cols).toBe(cols);
  });

  // Cmd+click on a link is the terminal convention; a plain click stays
  // the program's, which may be using the mouse itself.
  test("opens a link on mod+click, and not on a plain click", async ({
    page,
  }) => {
    await running(page);
    await page.evaluate(() =>
      window.__fake.emit(
        "pty-1",
        "Created: https://example.com/issues/6932 \r\n",
      ),
    );
    await expect.poll(() => buffer(page)).toContain("example.com");

    const term = page.locator(`${AGENT} [data-testid='terminal']`);
    const box = await term.boundingBox();
    if (!box) throw new Error("no terminal");
    // Row 0, a few cells into the URL. Cells are measured from the padding
    // edge: xterm's element carries the 8px inset.
    const cell = await page.evaluate(() => {
      const t = (
        window as unknown as { __CHORD_TERMINALS__?: Record<string, any> }
      ).__CHORD_TERMINALS__?.["s1"];
      const size = t?._core._renderService.dimensions.css.cell;
      return size ? { w: size.width, h: size.height } : null;
    });
    if (!cell) throw new Error("no cell size");
    const x = box.x + 12 + cell.w * 20;
    const y = box.y + 8 + cell.h / 2;

    await page.mouse.click(x, y);
    expect(await page.evaluate(() => window.__fake.opened)).toEqual([]);

    await page.keyboard.down(MOD);
    await page.mouse.click(x, y);
    await page.keyboard.up(MOD);
    await expect
      .poll(() => page.evaluate(() => window.__fake.opened))
      .toEqual(["https://example.com/issues/6932"]);
  });

  test("switches session from the keyboard and lands in the agent", async ({
    page,
  }) => {
    await running(page);
    await startHere(page);
    await expect(rows(page)).toHaveCount(2);

    await page.keyboard.press(`${MOD}+1`);
    await expect(page.getByTestId("status-bar")).toHaveAttribute("data-focus", "sessions");
    // The second started last, so it is on top and the first is under it.
    await page.keyboard.press("ArrowDown");
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("status-bar")).toHaveAttribute("data-focus", "agent");
    await expect(onSession(page, 1)).toHaveCount(1);
    // Typing goes into the terminal without a click.
    await page.keyboard.type("x");
    await expect.poll(() => typed(page)).toContain("x");
  });

  test("steps between sessions with a chord, from anywhere", async ({
    page,
  }) => {
    await running(page);
    await startHere(page);
    await expect(onSession(page, 2)).toHaveCount(1);
    await page.keyboard.press(`${MOD}+Shift+ArrowDown`);
    await expect(onSession(page, 1)).toHaveCount(1);
    await page.keyboard.press(`${MOD}+Shift+ArrowUp`);
    await expect(onSession(page, 2)).toHaveCount(1);
  });

  test("hands the keyboard back to the agent on Escape from a list pane", async ({
    page,
  }) => {
    await running(page);
    await page.keyboard.press(`${MOD}+1`);
    await expect(page.getByTestId("status-bar")).toHaveAttribute("data-focus", "sessions");
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("status-bar")).toHaveAttribute("data-focus", "agent");
  });

  // A dropped file is its path, typed where the pointer is. Claude Code reads
  // a pasted path, and shows an image file as an attachment.
  test("types the paths of files dropped on it", async ({ page }) => {
    await running(page);
    const term = page.locator(`${AGENT} [data-testid='terminal']`);
    const box = await term.boundingBox();
    if (!box) throw new Error("no terminal");
    const x = box.x + box.width / 2;
    const y = box.y + box.height / 2;

    await page.evaluate(
      ([x, y]) => window.__fake.drag?.({ type: "over", x, y }),
      [x, y],
    );
    await expect(term).toHaveClass(/target/);

    await page.evaluate(
      ([x, y]) =>
        window.__fake.drag?.({
          type: "drop",
          paths: ["/Users/ada/Screen Shot.png", "/Users/ada/notes.md"],
          x,
          y,
        }),
      [x, y],
    );
    await expect(term).not.toHaveClass(/target/);
    await expect
      .poll(() => typed(page))
      .toContain("/Users/ada/Screen\\ Shot.png /Users/ada/notes.md ");
  });

  test("takes a drop on the pane's chrome as a drop on the agent", async ({
    page,
  }) => {
    await running(page);
    await page.evaluate(() =>
      window.__fake.drag?.({ type: "drop", paths: ["/tmp/x.txt"], x: 2, y: 2 }),
    );
    await expect.poll(() => typed(page)).toContain("/tmp/x.txt ");
  });

  // The agent moves into a worktree; the changes pane follows, and says so.
  test("follows the session into a worktree", async ({ page }) => {
    await running(page);
    const changes = page.locator("section[data-pane='changes']");
    await expect(changes).not.toContainText("worktree");

    await page.evaluate(() => {
      window.__fake.cwd = "/home/ada/dev/one/.claude/worktrees/feature";
    });
    await expect(changes).toContainText("worktree feature", { timeout: 6000 });
  });

  test("writes output into the terminal", async ({ page }) => {
    await running(page);
    await page.evaluate(() =>
      window.__fake.emit("pty-1", "rename the token cache module"),
    );
    await expect
      .poll(() => buffer(page))
      .toContain("rename the token cache module");
  });

  test("joins chunks, including one split mid-character", async ({ page }) => {
    await running(page);
    await page.evaluate(() => {
      const full = new TextEncoder().encode("⏺ Read");
      window.__fake.outputs["pty-1"](full.slice(0, 1));
      window.__fake.outputs["pty-1"](full.slice(1));
    });
    await expect.poll(() => buffer(page)).toContain("⏺ Read");
  });

  test("sends what you type through", async ({ page }) => {
    await running(page);
    await page.locator(KEYBOARD).press("h");
    await page.locator(KEYBOARD).press("i");
    await expect.poll(() => typed(page)).toBe("hi");
  });

  // Ctrl+C belongs to the agent. The app claims Cmd chords and nothing else.
  test("passes Ctrl+C through rather than claiming it", async ({ page }) => {
    await running(page);
    await page.locator(KEYBOARD).press("Control+c");
    await expect.poll(() => typed(page)).toContain("\u0003");
  });

  test("resizes the pty when the column count changes", async ({ page }) => {
    await running(page);
    await page.evaluate(() => {
      window.__fake.resizes.length = 0;
    });
    await page.setViewportSize({ width: 1100, height: 900 });
    await expect
      .poll(() => page.evaluate(() => window.__fake.resizes.length))
      .toBeGreaterThan(0);
  });

  // The last row is the one the prompt lives on. It has to be inside the
  // pane at every height, not just the ones that happen to divide evenly.
  test("keeps the last row inside the pane at any height", async ({ page }) => {
    await running(page);
    for (const height of [900, 811, 723, 677]) {
      await page.setViewportSize({ width: 1200, height });
      await page.waitForTimeout(100);
      const host = await page
        .locator(`${AGENT} [data-testid='terminal']`)
        .boundingBox();
      const screen = await page.locator(`${AGENT} .xterm-screen`).boundingBox();
      expect(host).not.toBeNull();
      expect(screen).not.toBeNull();
      expect(screen!.y + screen!.height).toBeLessThanOrEqual(
        host!.y + host!.height - 8,
      );
      expect(screen!.y).toBeGreaterThanOrEqual(host!.y + 8);
    }
  });

  test("says a session ended and offers another", async ({ page }) => {
    await running(page);
    await page.evaluate(() => window.__fake.end("pty-1", 0, true));

    await expect(page.getByTestId("agent-status")).toContainText(
      "The session ended.",
    );
    await expect(page.getByTestId("start-agent")).toHaveText("New session");
  });

  // Never respawn on its own: a broken install would otherwise become a loop.
  test("names the exit code on a crash and waits to be asked", async ({
    page,
  }) => {
    await running(page);
    await page.evaluate(() => window.__fake.end("pty-1", 127, false));

    await expect(page.getByTestId("agent-status")).toContainText("code 127");
    await page.waitForTimeout(400);
    expect(await spawnCount(page)).toBe(1);
  });

  test("keeps a stopped session's output on screen to be read", async ({
    page,
  }) => {
    await running(page);
    await page.evaluate(() => {
      window.__fake.emit("pty-1", "panicked at src/main.rs");
      window.__fake.end("pty-1", 101, false);
    });

    await expect(page.getByTestId("agent-status")).toContainText("code 101");
    await expect.poll(() => buffer(page)).toContain("panicked at");
  });

  test("survives being hidden and shown again while reviewing", async ({
    page,
  }) => {
    await running(page);
    await page.setViewportSize({ width: 720, height: 800 });

    await page.keyboard.press(`${MOD}+d`);
    await expect(page.getByTestId("shell")).toHaveAttribute("data-mode", "reviewing");
    await expect(page.locator(AGENT)).toBeHidden();

    await page.keyboard.press(`${MOD}+d`);
    await expect(page.locator(AGENT)).toBeVisible();
    await running(page);
    expect(await spawnCount(page)).toBe(1);
  });

  test("recolours without respawning", async ({ page }) => {
    await running(page);
    const background = () =>
      page.evaluate(() => {
        const visible = document.querySelector(
          "[data-testid='terminal']:not(.hidden)",
        ) as HTMLElement;
        const registry = (window as any).__CHORD_TERMINALS__;
        return registry[visible.dataset.session!].options.theme.background;
      });

    const before = await background();
    await page.keyboard.press(THEME);
    await page.keyboard.press(THEME);

    await expect.poll(background).not.toBe(before);
    expect(await spawnCount(page)).toBe(1);
  });
});

test.describe("several sessions in one project", () => {
  test.beforeEach(async ({ page }) => {
    await open(page, { open: [ONE] });
    await running(page);
    await startHere(page);
    await expect(rows(page)).toHaveCount(2);
  });

  test("adds a second without stopping the first", async ({ page }) => {
    expect(await spawnCount(page)).toBe(2);
    expect(await killed(page)).toEqual([]);
    await expect(sessionBox(page, 1)).toHaveCount(1);
    await expect(sessionBox(page, 2)).toHaveCount(1);
  });

  // The whole point of the model.
  test("switching back leaves both alive, each with its own scrollback", async ({
    page,
  }) => {
    await page.evaluate(() => {
      window.__fake.emit("pty-1", "first session output");
      window.__fake.emit("pty-2", "second session output");
    });
    await expect.poll(() => buffer(page)).toContain("second session output");

    await named(page, "session 1").click();
    await expect.poll(() => buffer(page)).toContain("first session output");
    expect(await buffer(page)).not.toContain("second session output");

    expect(await killed(page)).toEqual([]);
    expect(await spawnCount(page)).toBe(2);
  });

  test("typing goes to the session you are looking at", async ({ page }) => {
    await rows(page).first().click();
    await page
      .locator(
        `${AGENT} [data-testid='terminal']:not(.hidden) .xterm-helper-textarea`,
      )
      .press("a");
    await expect.poll(() => typed(page)).toBe("a");
  });

  test("cycling from the terminal leaves the keyboard in the one switched to", async ({
    page,
  }) => {
    await page.locator(`${AGENT} .xterm-helper-textarea`).last().focus();
    await page.keyboard.press(`${MOD}+Shift+ArrowDown`);
    await page.keyboard.type("q");
    await expect
      .poll(() =>
        page.evaluate(() =>
          window.__fake.writesTo.filter((w) => w.data.includes("q")),
        ),
      )
      .toEqual([{ ptyId: "pty-1", data: "q" }]);
  });

  test("one crashing leaves the other running", async ({ page }) => {
    await page.evaluate(() => window.__fake.end("pty-1", 1, false));

    await expect(page.locator(SESSIONS)).toContainText("stopped");
    await running(page);
  });

  test("closing one stops only that one", async ({ page }) => {
    await named(page, "session 1").click({ button: "right" });
    await page.getByTestId("session-menu-stop").click();

    await expect(rows(page)).toHaveCount(1);
    expect(await killed(page)).toEqual(["pty-1"]);
    await running(page);
  });

  // A restart brings both back. The one on screen resumes at once; the
  // other waits, with its dot green while it was used lately, until it is
  // picked.
  test("come back after a restart, each starting when selected", async ({
    page,
  }) => {
    await page.reload();
    await expect(rows(page)).toHaveCount(2);
    await expect(page.getByTestId("status-bar")).toHaveAttribute("data-state", "running");
    expect((await spawns(page)).map((spawn) => spawn.session)).toEqual([
      "session-2",
    ]);

    const left = await rows(page)
      .filter({ has: page.locator(".dot.dormant") })
      .locator("..")
      .getAttribute("data-row");
    const row = page.locator(`[data-row="${left}"] [data-testid='session-row']`);
    const waiting = row.locator(".dot");
    await expect(waiting).toHaveClass(/dormant/);
    // Used a moment ago, so its dot is green, not yet the yellow of a row
    // left for days.
    await expect(waiting).toHaveClass(/recent/);
    const green = await page.evaluate(() =>
      getComputedStyle(document.documentElement).getPropertyValue("--add").trim(),
    );
    const [r, g, b] = [1, 3, 5].map((at) =>
      parseInt(green.slice(at, at + 2), 16),
    );
    await expect(waiting).toHaveCSS(
      "background-color",
      `rgb(${r}, ${g}, ${b})`,
    );
    await expect(
      page.locator(`${AGENT} [data-testid='terminal']`),
    ).toHaveCount(1);

    await row.click();
    await expect.poll(() => spawnCount(page)).toBe(2);
    expect((await spawns(page)).at(-1)?.session).toBe("session-1");
    // Started, it moves from the quiet rows up among the running ones: the
    // row it leaves fades where it stood, and then there is one.
    await expect(row).toHaveCount(1);
    await expect(waiting).not.toHaveClass(/dormant/);
    await expect(row).toContainText("running");
  });

  // A running session with nothing from the agent takes one line, like a
  // row left from the last quit: the dot says it is running. On hover the
  // row's × takes the time's place and covers no word of the name.
  test("draws a running session with nothing to say on one line, its button in the time's place", async ({
    page,
  }) => {
    await page.reload();
    await expect(rows(page)).toHaveCount(2);
    await expect(page.getByTestId("status-bar")).toHaveAttribute("data-state", "running");
    const live = rows(page).filter({ has: page.locator(".dot.live") });
    const left = rows(page).filter({ has: page.locator(".dot.dormant") });
    // Measured once the rows have finished coming in, not while they move.
    await expect
      .poll(() =>
        page.evaluate(
          () =>
            document
              .getAnimations()
              .filter((motion) => motion.playState === "running" && motion.effect?.getTiming().iterations !== Infinity)
              .length,
        ),
      )
      .toBe(0);

    const name = (await live.locator(".label").boundingBox())!;
    const when = (await live.locator(".when").boundingBox())!;
    await expect(live.locator(".when")).toHaveText("now");
    expect(Math.abs(when.y + when.height / 2 - (name.y + name.height / 2))).toBeLessThan(3);
    expect(when.x).toBeGreaterThan(name.x + name.width - 1);
    await expect(live.locator(".second")).toHaveCount(0);
    await expect(left.locator(".second")).toHaveCount(0);
    await expect(left.locator(".when")).toBeVisible();
    const one = (await left.boundingBox())!;
    const two = (await live.boundingBox())!;
    expect(Math.abs(two.height - one.height)).toBeLessThan(1.5);
    await expect(page.getByTestId("agent-tag")).toHaveCount(0);

    const slot = live.locator("..");
    await live.hover();
    const close = slot.getByTestId("close-session");
    await expect(close).toBeVisible();
    await expect(live.locator(".when")).toBeHidden();
    const button = (await close.boundingBox())!;
    expect(button.x).toBeGreaterThanOrEqual(name.x + name.width - 1);
    expect(button.x + button.width).toBeLessThanOrEqual(two.x + two.width + 1);
  });

  test("a session closed before a restart stays closed", async ({ page }) => {
    await named(page, "session 1").click({ button: "right" });
    await page.getByTestId("session-menu-stop").click();
    await expect(rows(page)).toHaveCount(1);
    await page.reload();
    await expect(rows(page)).toHaveCount(1);
    await expect(page.getByTestId("status-bar")).toHaveAttribute("data-state", "running");
    expect((await spawns(page)).map((spawn) => spawn.session)).toEqual([
      "session-2",
    ]);
  });
});

test.describe("working, and waiting for you", () => {
  test.beforeEach(async ({ page }) => {
    await open(page, { open: [ONE] });
    await running(page);
    // A line sent to the first: from here its output can be work.
    await page.keyboard.press("Enter");
    await startHere(page);
    await expect(rows(page)).toHaveCount(2);
    // Looking at the second; the first works behind it.
  });

  test("shows a session working while its output flows, then waiting once it stops", async ({
    page,
  }) => {
    // Seconds of output running, the way an agent at work streams.
    for (let i = 0; i < 3; i += 1) {
      await page.evaluate(() => window.__fake.emit("pty-1", "x".repeat(400)));
      await page.waitForTimeout(1100);
    }
    await expect(named(page, "session 1")).toContainText("working");
    await expect(named(page, "session 1").locator(".dot")).toHaveClass(/working/);

    await expect(named(page, "session 1")).toContainText("waiting for you", {
      timeout: 6000,
    });
    await expect(named(page, "session 1").locator(".dot")).toHaveClass(/unread/);
    await expect(page.locator("[data-testid='session-row'] .dot.unread")).toHaveCount(1);
    expect((await page.evaluate(() => window.__fake.badges)).at(-1)).toBe(1);

    // Looking at it reads it.
    await named(page, "session 1").click();
    await expect(named(page, "session 1")).not.toContainText("waiting for you");
    await expect(page.locator("[data-testid='session-row'] .dot.unread")).toHaveCount(0);
    expect((await page.evaluate(() => window.__fake.badges)).at(-1)).toBeNull();
  });

  test("says so when no other session needs you, and stays where it is", async ({
    page,
  }) => {
    await page.evaluate(() => window.__fake.emit("pty-1", "\x07"));
    await expect(named(page, "session 1").locator(".dot")).toHaveClass(/unread/);
    await page.keyboard.press(`${MOD}+.`);
    await expect(onSession(page, 1)).toHaveCount(1);

    await page.keyboard.press(`${MOD}+.`);
    await expect(page.getByTestId("flash-readout")).toHaveText("Nothing else needs you");
    await expect(onSession(page, 1)).toHaveCount(1);
    await expect(page.getByTestId("status-bar")).toHaveAttribute("data-focus", "agent");
  });

  test("jumping to the session waiting leaves the keyboard in its terminal", async ({
    page,
  }) => {
    await page.locator(`${AGENT} .xterm-helper-textarea`).last().focus();
    await page.evaluate(() => window.__fake.emit("pty-1", "\x07"));
    await expect(named(page, "session 1").locator(".dot")).toHaveClass(/unread/);
    await page.keyboard.press(`${MOD}+.`);
    await page.keyboard.type("q");
    await expect
      .poll(() =>
        page.evaluate(() =>
          window.__fake.writesTo.filter((w) => w.data.includes("q")),
        ),
      )
      .toEqual([{ ptyId: "pty-1", data: "q" }]);
  });

  test("says so through the system only while the window is in the background", async ({
    page,
  }) => {
    await page.evaluate(() => window.__fake.emit("pty-1", "\x07"));
    await expect(named(page, "session 1").locator(".dot")).toHaveClass(/unread/);
    expect(await page.evaluate(() => window.__fake.notified)).toEqual([]);

    await named(page, "session 1").click();
    await named(page, "session 2").click();
    await page.evaluate(() => window.dispatchEvent(new Event("blur")));
    // At work again, so its bell is news rather than a reminder of what
    // was read.
    await page.evaluate(() =>
      window.__fake.sessionEvent?.({ sessionId: "session-1", kind: "prompt" }),
    );
    await page.evaluate(() => window.__fake.emit("pty-1", "\x07"));
    await expect(named(page, "session 1").locator(".dot")).toHaveClass(/unread/);
    await expect
      .poll(() => page.evaluate(() => window.__fake.notified))
      .toEqual([{ title: "one · New session, now", body: "Waiting for you" }]);
    // The chime is off until the user turns it on.
    expect(await page.evaluate(() => window.__fake.chimes)).toBe(0);
  });

  test("marks a session that rings behind another at once", async ({
    page,
  }) => {
    await page.evaluate(() => window.__fake.emit("pty-1", "\x07"));
    await expect(named(page, "session 1").locator(".dot")).toHaveClass(/unread/);
  });

  // What needs the user reads at a glance: an unread name is a step
  // stronger than the name of a session read and idle. A session that has
  // ended has a dot filled in the quiet grey, not a ring.
  test("tells an unread session from an idle one, and an ended one from one asking", async ({
    page,
  }) => {
    await page.evaluate(() => window.__fake.emit("pty-1", "\x07"));
    await expect(named(page, "session 1").locator(".dot")).toHaveClass(/unread/);
    const weight = (name: string) =>
      named(page, name).locator(".label").evaluate((label) => Number(getComputedStyle(label).fontWeight));
    expect(await weight("session 1")).toBeGreaterThan(await weight("session 2"));

    await page.evaluate(() => window.__fake.end("pty-2", 0, true));
    const dot = named(page, "session 2").locator(".dot");
    await expect(dot).not.toHaveClass(/live|unread|permission/);
    const fill = await dot.evaluate((dot) => getComputedStyle(dot).backgroundColor);
    expect(fill).not.toBe("rgba(0, 0, 0, 0)");
    const surface = await page.evaluate(() => getComputedStyle(document.body).backgroundColor);
    expect(fill).not.toBe(surface);
  });

  // With the hooks installed the transitions are exact: the agent says when
  // it starts, stops and asks, and quiet on the pty no longer means anything.
  test("takes the hooks' word over the heuristic", async ({ page }) => {
    const event = (kind: string) =>
      page.evaluate(
        (kind) =>
          window.__fake.sessionEvent?.({ sessionId: "session-1", kind }),
        kind,
      );

    await event("prompt");
    await expect(named(page, "session 1")).toContainText("working");
    // Quiet for longer than the heuristic's patience: still working.
    await page.waitForTimeout(2600);
    await expect(named(page, "session 1")).toContainText("working");

    await event("permission");
    await expect(named(page, "session 1")).toContainText("needs permission");
    await expect(named(page, "session 1").locator(".dot")).toHaveClass(/permission/);
    await expect(named(page, "session 1").locator(".dot")).toHaveClass(/unread/);

    // Granted: the agent goes on, which shows as output.
    await page.evaluate(() => window.__fake.emit("pty-1", "x".repeat(400)));
    await expect(named(page, "session 1")).toContainText("working");
    await expect(named(page, "session 1").locator(".dot")).not.toHaveClass(
      /permission/,
    );

    await event("stop");
    await expect(named(page, "session 1")).toContainText("waiting for you");
    await named(page, "session 1").click();
    // The hooks said the turn ended: at rest it is idle.
    await expect(named(page, "session 1")).toContainText("idle");
  });

  // Claude Code says it is waiting a minute after a turn ends, and again a
  // minute after each recap or compaction it does while idle. A row read
  // since stays read through all of them; the next turn is news again.
  test("keeps a read session read through the agent's idle notices", async ({
    page,
  }) => {
    const event = (kind: string, note?: string) =>
      page.evaluate(
        ({ kind, note }) =>
          window.__fake.sessionEvent?.({ sessionId: "session-1", kind, note }),
        { kind, note },
      );
    const dot = named(page, "session 1").locator(".dot");

    await event("prompt");
    await event("stop", "All green.");
    await expect(dot).toHaveClass(/unread/);
    await named(page, "session 1").click();
    await expect(dot).not.toHaveClass(/unread/);
    await named(page, "session 2").click();
    const badges = await page.evaluate(() => window.__fake.badges.length);

    await event("idle");
    await event("idle");
    await event("idle");
    // Claude Code set to ring its idle notice as well: with the hooks
    // reporting its turns, the bell says nothing new either. Taken in once
    // the words after it are on its screen.
    await page.evaluate(() => window.__fake.emit("pty-1", "\x07rang"));
    const key = await named(page, "session 1").evaluate((row) =>
      row.closest("[data-row]")!.getAttribute("data-row")!.replace("session:", ""),
    );
    await expect
      .poll(() => page.evaluate((key) => window.__fake.bufferOf(key), key))
      .toContain("rang");
    // Drawn once what came after the notices is.
    await page.evaluate(() =>
      window.__fake.sessionEvent?.({ sessionId: "session-2", kind: "prompt" }),
    );
    await expect(named(page, "session 2")).toContainText("working");
    await expect(dot).not.toHaveClass(/unread/);
    await expect(named(page, "session 1")).not.toContainText("waiting for you");
    await expect(named(page, "session 1").getByTestId("session-note")).toHaveCount(0);
    await expect(page.locator("[data-testid='session-row'] .dot.unread")).toHaveCount(0);
    expect(await page.evaluate(() => window.__fake.badges.length)).toBe(badges);

    await event("prompt");
    await event("stop", "Second answer.");
    await expect(dot).toHaveClass(/unread/);
    await expect(named(page, "session 1").getByTestId("session-note")).toHaveText(
      "Second answer.",
    );
  });

  // The agent ends its turn to wait on subagents it runs in the background,
  // and says so with its stop: the row works on through the still screen,
  // with the agent's parting line under the name.
  test("stays working while the agent waits on its subagents", async ({
    page,
  }) => {
    const event = (kind: string, note?: string) =>
      page.evaluate(
        ({ kind, note }) =>
          window.__fake.sessionEvent?.({ sessionId: "session-1", kind, note }),
        { kind, note },
      );

    await event("prompt");
    await page.evaluate(() => window.__fake.emit("pty-1", "x".repeat(400)));
    await event("delegated", "Reviewing in the background.");
    await expect(named(page, "session 1")).toContainText("working");
    await expect(page.getByTestId("session-note")).toHaveText(
      "Reviewing in the background.",
    );
    // Longer than the still screen that would otherwise end the turn.
    await page.waitForTimeout(5600);
    await expect(named(page, "session 1")).toContainText("working");
    await expect(named(page, "session 1").locator(".dot")).not.toHaveClass(/unread/);

    // The report comes back as a prompt, and that turn ends for real.
    await event("prompt");
    await expect(page.getByTestId("session-note")).toHaveCount(0);
    await event("stop", "Done.");
    await expect(named(page, "session 1")).toContainText("waiting for you");
    await expect(page.getByTestId("session-note")).toHaveText("Done.");
  });

  // A row's × appears over its end on hover and puts the session away. Stop
  // session in its menu ends it, and the past row it leaves has no ×.
  test("stops a session from its menu, which leaves it among the past ones with no ×", async ({
    page,
  }) => {
    await page.evaluate(() => {
      window.__fake.transcripts = [
        { id: "session-1", title: "the one", modified: Math.floor(Date.now() / 1000) - 3600, size: 10 },
      ];
    });
    const before = await rows(page).count();
    const row = named(page, "session 1").locator("..");
    await expect(row.locator(".actions")).toHaveCSS("opacity", "0");
    await named(page, "session 1").hover();
    await expect(row.locator(".actions")).toHaveCSS("opacity", "1");
    await named(page, "session 1").click({ button: "right" });
    await page.getByTestId("session-menu-stop").click();
    await expect(rows(page)).toHaveCount(before - 1);
    // The line it leaves goes once the pointer is off the list.
    await page.mouse.move(1000, 400);
    // Closed, it can be resumed from Earlier, so it stays on the account.
    const gone = () => page.evaluate(() => (window as unknown as { __sessionsGone?: string[] }).__sessionsGone ?? []);
    expect(await gone()).toEqual([]);
    await openEarlier(page);
    await expect(page.getByTestId("past-session")).toHaveText(/the one/);
    await page.getByTestId("past-session").hover();
    await expect(page.locator(".past-row .actions")).toHaveCount(0);
  });

  test("does not mark the session you are looking at", async ({ page }) => {
    // The second is the one on screen: a line to it, then seconds of output.
    await page.keyboard.press("Enter");
    for (let i = 0; i < 3; i += 1) {
      await page.evaluate(() => window.__fake.emit("pty-2", "x".repeat(400)));
      await page.waitForTimeout(1100);
    }
    await expect(named(page, "session 2")).toContainText("working");
    await expect(named(page, "session 2")).toContainText("running", { timeout: 6000 });
    await expect(named(page, "session 2").locator(".dot")).not.toHaveClass(/unread/);
  });
});

test.describe("several projects", () => {
  test.beforeEach(async ({ page }) => {
    await open(page, { open: [ONE, TWO] });
  });

  test("opens both and starts a session only in the one you are looking at", async ({
    page,
  }) => {
    await running(page);
    await expect(page.locator(SESSIONS)).toContainText("one");
    await expect(page.locator(SESSIONS)).toContainText("two");
    expect(await spawnCount(page)).toBe(1);
  });

  // No confirm dialog: switching project destroys nothing, so there is nothing
  // to warn about.
  test("switching project leaves the other project's sessions alive", async ({
    page,
  }) => {
    await running(page);
    await page.evaluate(() => window.__fake.emit("pty-1", "work in one"));
    await expect.poll(() => buffer(page)).toContain("work in one");
    const inOne = await page.locator("[data-row^='session:']").getAttribute("data-row");

    await page.locator(SESSIONS).getByText("two", { exact: true }).click();
    await startHere(page);
    await expect.poll(() => spawnCount(page)).toBe(2);
    expect(await killed(page)).toEqual([]);

    // The project comes forward with no session; its row brings it back.
    await page.locator(SESSIONS).getByText("one", { exact: true }).click();
    await expect(page.locator(AGENT)).toContainText("No session open in one.");
    await page.locator(`${SESSIONS} [data-row="${inOne}"]`).click();
    await expect.poll(() => buffer(page)).toContain("work in one");
    expect(await killed(page)).toEqual([]);
    expect(await spawnCount(page)).toBe(2);
  });

  test("never asks before switching, because nothing is lost", async ({
    page,
  }) => {
    await running(page);
    await page.locator(SESSIONS).getByText("two", { exact: true }).click();
    await expect(page.getByTestId("switch-confirm")).toHaveCount(0);
  });

  // A project nobody has used within the span folds under Inactive at the
  // foot, closed, with when it was last used; picking it brings it back.
  test("folds a project nobody has used lately under Inactive at the foot", async ({
    page,
  }) => {
    await page.evaluate(
      ([one, two]) =>
        localStorage.setItem(
          "chord.used",
          JSON.stringify({ [one]: Date.now(), [two]: Date.now() - 10 * 24 * 3600 * 1000 }),
        ),
      [ONE, TWO],
    );
    await page.reload();
    await expect(page.locator(AGENT)).toBeVisible();
    const fold = page.getByTestId("inactive-fold");
    await expect(fold).toHaveText(/Inactive\s*1 project/);
    await expect(page.getByTestId("inactive-project")).toHaveCount(0);
    const projectRow = page.locator(SESSIONS).locator("[data-row^='project:']");
    await expect(projectRow).toHaveCount(1);
    const above = await projectRow.boundingBox();
    const foldBox = await fold.boundingBox();
    expect(foldBox!.y).toBeGreaterThan(above!.y + above!.height - 1);

    await fold.click();
    const idle = page.getByTestId("inactive-project");
    await expect(idle).toBeVisible();
    await expect(idle).toContainText("two");
    await expect(page.getByTestId("inactive-when")).toHaveText("1w");
    const idleBox = await idle.boundingBox();
    expect(idleBox!.y).toBeGreaterThanOrEqual(foldBox!.y + foldBox!.height - 1);

    // Picked, it stays under the pointer, marked, and comes last once the
    // pointer has left.
    await idle.click();
    await expect(page.locator(".idle.marked")).toContainText("two");
    expect((await idle.boundingBox())!.y).toBe(idleBox!.y);
    await page.mouse.move(1000, 400);
    await expect(page.getByTestId("inactive-fold")).toHaveCount(0);
    await expect(projectRow).toHaveCount(2);
    await expect(projectRow.last()).toContainText("two");
    await expect(page.locator(SESSIONS).locator(".project.on")).toContainText("two");
  });

  // The sort menu orders the projects by last used or by name, and the
  // choice is kept across a restart.
  test("orders the projects from the sort menu, and remembers the order", async ({
    page,
  }) => {
    await page.evaluate(
      ([one, two]) =>
        localStorage.setItem(
          "chord.used",
          JSON.stringify({ [one]: Date.now() - 1000, [two]: Date.now() - 60_000 }),
        ),
      [ONE, TWO],
    );
    await page.reload();
    await expect(page.locator(AGENT)).toBeVisible();
    const top = async (name: string) =>
      (await page.locator(SESSIONS).locator("[data-row^='project:']", { hasText: name }).boundingBox())!.y;

    await expect(page.getByTestId("project-sort")).toHaveAttribute("aria-label", "Sort projects: Last used");
    expect(await top("one")).toBeLessThan(await top("two"));
    // Picking two uses it, and nothing moves, with the pointer over the
    // pane or away from it.
    await page.locator(SESSIONS).getByText("two", { exact: true }).click();
    await expect(page.locator(`[data-row="project:${TWO}"]`)).toHaveClass(/on/);
    expect(await top("one")).toBeLessThan(await top("two"));
    const agent = (await page.locator(AGENT).boundingBox())!;
    await page.mouse.move(agent.x + agent.width / 2, agent.y + agent.height / 2);
    expect(await top("one")).toBeLessThan(await top("two"));

    // Picking Last used again puts them in order.
    await page.getByTestId("project-sort").click();
    await page.getByTestId("project-sort-used").click();
    await expect.poll(async () => (await top("two")) < (await top("one"))).toBe(true);

    await page.getByTestId("project-sort").click();
    const menu = page.getByTestId("project-sort-menu");
    await expect(menu).toBeVisible();
    await page.getByTestId("project-sort-name").click();
    await expect(menu).toHaveCount(0);
    await expect(page.getByTestId("project-sort")).toHaveAttribute("aria-label", "Sort projects: Name");
    await expect.poll(async () => (await top("one")) < (await top("two"))).toBe(true);

    await page.reload();
    await expect(page.locator(AGENT)).toBeVisible();
    await expect(page.getByTestId("project-sort")).toHaveAttribute("aria-label", "Sort projects: Name");
    await expect(page.getByTestId("view-switch")).toHaveCount(0);
  });

  // The title's row carries the sort and the menu; under it, the head is a
  // field that opens go to with a new-session button beside it, and
  // nothing more. Each project's header stays in view while its rows
  // scroll under it, a hairline between projects. With no accounts there
  // is no foot, and the rows run to the pane's edge.
  test("keeps a project's header in view while its rows scroll, under a head of two rows", async ({
    page,
  }) => {
    await page.setViewportSize({ width: 1440, height: 440 });
    for (let n = 1; n <= 12; n += 1) {
      await startHere(page);
      await expect(rows(page)).toHaveCount(n);
    }
    const pane = (await page.locator(SESSIONS).boundingBox())!;

    const title = (await page.locator(`${SESSIONS} > header`).boundingBox())!;
    const sort = (await page.getByTestId("project-sort").boundingBox())!;
    const more = (await page.getByTestId("sessions-menu").boundingBox())!;
    for (const tool of [sort, more]) {
      expect(tool.y).toBeGreaterThanOrEqual(title.y - 1);
      expect(tool.y + tool.height).toBeLessThanOrEqual(title.y + title.height + 1);
    }
    const field = (await page.getByTestId("go-to").boundingBox())!;
    const add = (await page.getByTestId("new-session").boundingBox())!;
    expect(Math.abs(field.y + field.height / 2 - (add.y + add.height / 2))).toBeLessThan(1);
    expect(add.x).toBeGreaterThan(field.x + field.width - 1);
    expect(field.width).toBeGreaterThan(add.width * 3);
    await expect(page.getByTestId("go-to")).toContainText("Go to a session or project");

    await expect(page.locator(`${SESSIONS} .foot`)).toHaveCount(0);
    const list = (await page.locator(`${SESSIONS} .tree`).boundingBox())!;
    expect(list.y).toBeLessThan(field.y + field.height + 16);
    expect(Math.abs(list.y + list.height - (pane.y + pane.height))).toBeLessThan(2);

    const tree = page.locator(`${SESSIONS} .tree`);
    const top = (await tree.boundingBox())!.y;
    const head = page.locator(`[data-row="project:${ONE}"]`);
    await tree.evaluate((list) => (list.scrollTop = 80));
    await expect.poll(() => tree.evaluate((list) => list.scrollTop)).toBeGreaterThan(60);
    const stuck = (await head.boundingBox())!;
    expect(Math.abs(stuck.y - top)).toBeLessThan(1.5);
    await expect(head).toBeVisible();
    // A row has gone under it.
    const under = await rows(page).evaluateAll((all) => all.map((row) => row.getBoundingClientRect().top));
    expect(under.some((y) => y < stuck.y + stuck.height - 1)).toBe(true);

    // The next project's header sits below a hairline.
    await tree.evaluate((list) => (list.scrollTop = list.scrollHeight));
    const second = page.locator(`${SESSIONS} [data-testid='project-section']`).nth(1);
    await expect(second).toHaveCSS("border-top-width", "1px");
    await expect(second).toContainText("two");

    // The field opens go to, and the menu the settings.
    await page.getByTestId("go-to").click();
    await expect(page.getByTestId("palette")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("palette")).toHaveCount(0);
    await page.getByTestId("sessions-menu").click();
    await page.getByTestId("menu-settings").click();
    await expect(page.getByTestId("settings")).toBeVisible();
  });

  test("closing a project stops its sessions and keeps the rest", async ({
    page,
  }) => {
    await running(page);
    await page.locator(SESSIONS).getByText("two", { exact: true }).click();
    await startHere(page);
    await expect.poll(() => spawnCount(page)).toBe(2);

    const head = page.locator(`[data-row="project:${ONE}"]`);
    await head.hover();
    await head.getByTestId("project-more").click();
    await head.getByTestId("close-project").click();

    await expect.poll(() => killed(page)).toEqual(["pty-1"]);
    await expect(page.locator("[data-row^='project:']")).toHaveCount(1);
    await running(page);
  });

  test("opens a picked project and starts a session in it when asked", async ({
    page,
  }) => {
    await running(page);
    await page.evaluate(() => {
      window.__fake.picked = "/home/ada/dev/three";
    });

    await page.getByTestId("sessions-menu").click();
    await page.getByTestId("open-project").click();
    await expect(page.locator(SESSIONS)).toContainText("three");
    await startHere(page);
    await expect.poll(() => spawnCount(page)).toBe(2);
    expect((await spawns(page)).at(-1)!.project).toBe("/home/ada/dev/three");
  });
});

test.describe("two projects of one name", () => {
  const WORK = "/home/ada/work/main-truck";
  const SPIKE = "/home/ada/spike/main-truck";

  // Folded to its narrow column, the pane shows each project's own name
  // cut at the edge, not the part of the path that tells the two apart.
  test("shows the name, not what tells them apart, in the folded column", async ({ page }) => {
    await open(page, { open: [WORK, SPIKE] });
    const prefix = page.locator(`[data-row="project:${SPIKE}"] .prefix`);
    await expect(prefix).toHaveText("spike/");
    await expect(prefix).toBeVisible();
    await page.keyboard.press(`${MOD}+b`);
    const folded = await foldedWidth(page);
    await expect.poll(async () => (await page.locator(SESSIONS).boundingBox())!.width).toBeLessThanOrEqual(folded + 1);
    await expect(prefix).toBeHidden();
    const name = page.locator(`[data-row="project:${SPIKE}"] .name`);
    const column = (await page.locator(SESSIONS).boundingBox())!;
    const box = (await name.boundingBox())!;
    expect(box.x).toBeLessThan(column.x + column.width);
    await expect(name).toHaveText("main-truck", { useInnerText: true });
  });
});

test.describe("with codex installed too", () => {
  test.beforeEach(async ({ page }) => {
    // New sessions follow a workflow, which an agent picked does not.
    await open(page, { open: [ONE], codex: "/usr/local/bin/codex", withWorkflow: true });
  });

  test("Codex breathes only during a reported turn, even with continuous redraws", async ({ page }) => {
    await page.getByTestId("start-agent").click();
    await startWith(page, "Codex");
    await running(page);
    await page.clock.install();
    const dot = rows(page).first().locator(".dot");
    const redraw = async () => {
      await page.evaluate(() => window.__fake.outputs["pty-1"]?.(
        new TextEncoder().encode("\r" + "idle screen".repeat(100)),
      ));
      await page.clock.runFor(1010);
    };
    await page.clock.runFor(61_000);
    for (let i = 0; i < 4; i++) await redraw();
    await expect(dot).toHaveCSS("animation-name", "none");
    await page.evaluate(() => {
      window.__fake.sessionEvent?.({ sessionId: "cx-1", kind: "prompt" });
      window.__fake.identify?.({ ptyId: "pty-1", sessionId: "cx-1", title: null });
    });
    await expect(dot).toHaveCSS("animation-name", /breathe/);
    await page.clock.runFor(10_000);
    await expect(dot).toHaveCSS("animation-name", /breathe/);
    await page.evaluate(() => window.__fake.sessionEvent?.({ sessionId: "cx-1", kind: "stop" }));
    for (let i = 0; i < 4; i++) await redraw();
    await expect(dot).toHaveCSS("animation-name", "none");
    await expect(dot).toBeVisible();
  });

  test("offers each agent from the agent pane when no session is open", async ({
    page,
  }) => {
    const start = page.getByTestId("start-agent");
    await expect(start).toHaveText("New session");
    await start.click();
    await expect(page.getByTestId("palette")).toBeVisible();
    await page.locator("[data-testid='palette-row'][data-kind='change']").click();
    await expect(paletteChoice(page, "Claude Code")).toBeVisible();
    await expect(paletteChoice(page, "Codex")).toBeVisible();
    expect(await spawns(page)).toHaveLength(0);

    await paletteChoice(page, "Codex").click();
    await expect.poll(() => spawns(page)).toHaveLength(1);
    // The agent picked is what starts, alone, though the project follows a
    // workflow whose orchestrator is Claude Code's.
    expect((await spawns(page))[0]).toMatchObject({ agent: "codex" });
    expect((await spawns(page))[0].instructions).toBeUndefined();
    await expect(page.getByTestId("agent-status")).toHaveCount(0);
  });

  test("starts Claude Code picked from the pane's row alone, on no model", async ({ page }) => {
    await page.getByTestId("start-agent").click();
    await startWith(page, "Claude Code");
    await expect.poll(() => spawns(page)).toHaveLength(1);
    const [spawn] = await spawns(page);
    expect(spawn.agent).toBe("claude-code");
    expect(spawn.model).toBeUndefined();
    expect(spawn.instructions).toBeUndefined();
  });

  test("backs out of the palette's choice without starting anything", async ({ page }) => {
    await page.getByTestId("start-agent").click();
    await expect(page.getByTestId("palette")).toBeVisible();
    await page.keyboard.press("ArrowDown");
    await page.keyboard.press("Enter");
    await expect(paletteChoice(page, "Codex")).toBeVisible();
    // Backspace on the empty field steps back to the New session row, and Escape closes.
    await page.keyboard.press("Backspace");
    await expect(page.locator("[data-testid='palette-row'][data-kind='ready']")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("palette")).toHaveCount(0);
    await expect(page.getByTestId("start-agent")).toHaveText("New session");
    expect(await spawns(page)).toHaveLength(0);
  });

  test("offers both agents and starts the one you pick", async ({ page }) => {
    await page.getByTestId("start-agent").click();
    await page.locator("[data-testid='palette-row'][data-kind='change']").click();
    await expect(paletteChoice(page, "Claude Code")).toBeVisible();
    await expect(paletteChoice(page, "Codex")).toBeVisible();
    await paletteChoice(page, "Codex").click();
    await expect(page.getByTestId("palette")).toHaveCount(0);
    await expect.poll(() => spawns(page)).toHaveLength(1);
    expect((await spawns(page))[0].agent).toBe("codex");
    // No row says whose agent it is.
    await expect(page.getByTestId("agent-tag")).toHaveCount(0);
    await expect(page.locator(AGENT)).toContainText("Codex");
  });

  // Codex mints its own id. The core reports it, and the name with it.
  test("learns a codex session's id and name, and lists it to resume later", async ({
    page,
  }) => {
    await page.getByTestId("start-agent").click();
    await startWith(page, "Codex");
    await running(page);
    await page.evaluate(() => {
      window.__fake.codexTranscripts = [
        { id: "cx-1", title: "Refactor billing", modified: Math.floor(Date.now() / 1000) - 3600, size: 10 },
      ];
      window.__fake.identify?.({
        ptyId: "pty-1",
        sessionId: "cx-1",
        title: "Refactor billing",
      });
    });
    await expect(rows(page).first()).toContainText("Refactor billing");

    await rows(page).first().click({ button: "right" });
    await page.getByTestId("session-menu-stop").click();
    await page.mouse.move(1000, 400);
    await openEarlier(page);
    await expect(page.getByTestId("past-session")).toContainText(
      "Refactor billing",
    );
  });

  test("counts codex sessions from outside with the earlier ones, and resumes one", async ({
    page,
  }) => {
    await open(page, {
      open: [ONE],
      codex: "/usr/local/bin/codex",
      codexTranscripts: [
        { id: "old", title: "Old thread", modified: Math.floor(Date.now() / 1000) - 3700, size: 10 },
      ],
    });
    const fold = page.getByTestId("earlier-fold");
    await expect(fold).toHaveText("Earlier · 1");
    await fold.click();
    await expect(page.getByTestId("resume-filter")).toBeFocused();
    await page.getByTestId("resume-row").click();
    await expect(page.getByTestId("resume")).toHaveCount(0);
    await expect.poll(() => spawns(page)).toHaveLength(1);
    expect((await spawns(page))[0]).toMatchObject({
      agent: "codex",
      session: "old",
    });
  });
});

test.describe("when a dialog closes", () => {
  // The dialog had the keyboard. Once it is gone, the pane it opened from
  // has the keyboard again, on the row it was on: the cursor shows, the
  // arrows move it, and Enter does what it did before.
  test("the sessions pane takes the keyboard back where it was", async ({
    page,
  }) => {
    await open(page, {
      open: [ONE, TWO],
      codex: "/usr/local/bin/codex",
      codexTranscripts: [
        { id: "old", title: "Old thread", modified: Math.floor(Date.now() / 1000) - 3700, size: 10 },
      ],
    });
    await page.keyboard.press(`${MOD}+1`);
    await expect(page.getByTestId("sessions-nav")).toBeFocused();
    const fold = page.getByTestId("earlier-fold").first();
    await expect(fold).toHaveText("Earlier · 1");
    await page.keyboard.press("End");
    await page.keyboard.press("ArrowUp");
    await page.keyboard.press("ArrowUp");
    await expect(fold).toHaveClass(/cursor/);
    await expect.poll(() => cursorBar(page)).toBe("3px");
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("resume-filter")).toBeFocused();
    await expect.poll(() => cursorBar(page)).not.toBe("3px");

    await page.keyboard.press("Escape");
    await expect(page.getByTestId("resume")).toHaveCount(0);
    await expect(page.getByTestId("sessions-nav")).toBeFocused();
    await expect(fold).toHaveClass(/cursor/);
    await expect.poll(() => cursorBar(page)).toBe("3px");

    // Down to the other project, and Enter brings it forward.
    await page.keyboard.press("ArrowDown");
    await expect(page.locator(".project.cursor")).toContainText("two");
    await page.keyboard.press("Enter");
    await expect(page.locator(".project.on")).toContainText("two");
  });

  test("the palette and the jump leave an open dialog alone", async ({ page }) => {
    await open(page, { open: [ONE] });
    await running(page);
    await page.keyboard.press(`${MOD}+,`);
    const settings = page.getByTestId("settings");
    await expect(settings).toBeFocused();
    const inside = () =>
      page.evaluate(
        () => !!document.activeElement?.closest("[data-testid='settings']"),
      );

    await page.keyboard.press(`${MOD}+Shift+P`);
    await expect(page.getByTestId("palette")).toHaveCount(0);
    expect(await inside()).toBe(true);

    await page.keyboard.press(`${MOD}+.`);
    await expect(page.getByTestId("palette")).toHaveCount(0);
    expect(await inside()).toBe(true);

    await page.keyboard.press("Escape");
    await expect(settings).toHaveCount(0);
  });

  test("typing reaches the agent again after the settings close", async ({
    page,
  }) => {
    await open(page, { open: [ONE] });
    await running(page);
    await page.keyboard.press(`${MOD}+,`);
    await expect(page.getByTestId("settings")).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("settings")).toHaveCount(0);
    await expect(page.locator(KEYBOARD)).toBeFocused();
    await page.keyboard.type("x");
    await expect.poll(() => typed(page)).toContain("x");
  });
});

test.describe("when things are missing", () => {
  test("explains a missing binary and starts nothing", async ({ page }) => {
    await open(page, { open: [ONE], binary: null });
    await expect(page.getByTestId("agent-status")).toContainText(
      "Chord looked for claude, codex and agy on the PATH that your login shell sets up, and found none.",
    );
    expect(await spawnCount(page)).toBe(0);
  });

  test("reports a spawn that never got started, and does not retry", async ({
    page,
  }) => {
    await open(page, { open: [ONE], failSpawn: "no pty available" });
    await startHere(page);
    await expect(page.getByTestId("agent-status")).toContainText(
      "no pty available",
    );

    await page.waitForTimeout(400);
    expect(await spawnCount(page)).toBe(0);
  });
});

test.describe("the palettes", () => {
  const PALETTE = "palette";
  const COMMANDS = `${MOD}+Shift+P`;
  const GOTO = `${MOD}+P`;
  const field = (page: Page) => page.getByTestId("palette-field");
  const entries = (page: Page) => page.getByTestId("palette-row");
  const chosen = (page: Page) => page.locator("[data-testid='palette-row'][aria-selected='true']");
  const kind = (page: Page, name: string) => page.locator(`[data-testid='palette-row'][data-kind='${name}']`);
  const names = (page: Page) => entries(page).evaluateAll((all) => all.map((el) => el.querySelector("[data-testid='palette-label']")!.textContent!.trim()));

  test.beforeEach(async ({ page }) => {
    await open(page, { open: [ONE, TWO] });
    await running(page);
    await startHere(page);
    await expect(rows(page)).toHaveCount(2);
  });

  test.describe("commands", () => {
    test("open in the middle of the window with the keyboard in the field, and close on the same chord", async ({
      page,
    }) => {
      await page.keyboard.press(COMMANDS);
      await expect(field(page)).toBeFocused();
      await expect(page.getByTestId("palette-prefix")).toBeVisible();
      const box = (await page.getByTestId(PALETTE).boundingBox())!;
      const view = page.viewportSize()!;
      expect(Math.abs(box.x + box.width / 2 - view.width / 2)).toBeLessThan(2);
      expect(box.y).toBeGreaterThan(0);
      expect(box.y + box.height).toBeLessThan(view.height);

      await page.keyboard.press(COMMANDS);
      await expect(page.getByTestId(PALETTE)).toHaveCount(0);
      await expect(page.locator(KEYBOARD).last()).toBeFocused();
      await expect(page.getByTestId("status-bar")).toHaveAttribute("data-focus", "agent");
    });

    test("list the commands without a chord and the actions with theirs, and no sessions", async ({ page }) => {
      await page.keyboard.press(COMMANDS);
      const all = await names(page);
      expect(all.slice(0, 6)).toEqual([
        "Next session that needs you",
        "New session",
        "New session in one",
        "Collapse all folders",
        "Open project",
        "New project",
      ]);
      expect(all).toContain("Open settings");
      expect(all).toContain("Go to a session or project");
      await expect(kind(page, "session")).toHaveCount(0);
      await expect(kind(page, "action").first().locator("kbd")).toBeVisible();
    });

    test("Escape closes them and the keyboard goes back to the agent", async ({ page }) => {
      await page.keyboard.press(COMMANDS);
      await page.keyboard.press("Escape");
      await expect(page.getByTestId(PALETTE)).toHaveCount(0);
      await expect(page.getByTestId("status-bar")).toHaveAttribute("data-focus", "agent");
      await page.keyboard.type("x");
      await expect.poll(() => writtenTo(page, "pty-2")).toBe("x");
    });

    test("Escape opened over the viewer closes only the palette", async ({ page }) => {
      await page.keyboard.press(`${MOD}+d`);
      await expect(page.getByTestId("shell")).toHaveAttribute("data-mode", "reviewing");
      const inChanges = () =>
        page.evaluate(
          () => document.activeElement?.closest("section[data-pane='changes']") !== null,
        );
      await expect.poll(inChanges).toBe(true);
      await page.keyboard.press(COMMANDS);
      await expect(field(page)).toBeFocused();
      await page.keyboard.press("Escape");
      await expect(page.getByTestId(PALETTE)).toHaveCount(0);
      await expect(page.getByTestId("shell")).toHaveAttribute("data-mode", "reviewing");
      await expect(page.getByTestId("viewer")).toBeVisible();
      expect((await page.getByTestId("viewer").boundingBox())!.width).toBeGreaterThan(0);
      await expect.poll(inChanges).toBe(true);
    });

    test("a click on the scrim closes them and a click inside does not", async ({ page }) => {
      await page.keyboard.press(COMMANDS);
      await page.getByTestId(PALETTE).click({ position: { x: 4, y: 4 } });
      await field(page).click();
      await expect(page.getByTestId(PALETTE)).toBeVisible();

      await page.getByTestId("palette-scrim").click({ position: { x: 8, y: 8 } });
      await expect(page.getByTestId(PALETTE)).toHaveCount(0);
    });

    test("the terminal action ends in a shell", async ({ page }) => {
      await page.keyboard.press(COMMANDS);
      await page.keyboard.type("show hide terminal");
      await page.keyboard.press("Enter");
      await expect(page.locator("section[data-pane='terminal']")).toBeVisible();
      await expect(page.getByTestId("status-bar")).toHaveAttribute("data-focus", "terminal");
    });

    test("the sessions action ends on the sessions nav", async ({ page }) => {
      await page.keyboard.press(COMMANDS);
      await page.keyboard.type("focus sessions");
      await page.keyboard.press("Enter");
      await expect(page.getByTestId("sessions-nav")).toBeFocused();
      await expect(page.getByTestId("status-bar")).toHaveAttribute("data-focus", "sessions");
    });

    test("the settings action ends in the dialog, and Escape there returns to the pane", async ({ page }) => {
      await page.keyboard.press(COMMANDS);
      await page.keyboard.type("open settings");
      await page.keyboard.press("Enter");
      await expect(page.getByTestId("settings")).toBeFocused();
      await page.keyboard.press("Escape");
      await expect(page.getByTestId("settings")).toHaveCount(0);
      await expect(page.locator(KEYBOARD).last()).toBeFocused();
      await page.keyboard.type("k");
      await expect.poll(() => writtenTo(page, "pty-2")).toBe("k");
    });

    test("open project reaches the folder picker and there is no separate machine command", async ({ page }) => {
      await page.keyboard.press(COMMANDS);
      await page.keyboard.type("another machine");
      await expect(kind(page, "command")).toHaveCount(0);
      await page.keyboard.press("Escape");
      await page.keyboard.press(COMMANDS);
      await page.keyboard.type("open project");
      await page.keyboard.press("Enter");
      await expect(page.getByTestId("palette")).toHaveCount(0);
    });

    test("swallow other chords while they are up", async ({ page }) => {
      await page.keyboard.press(COMMANDS);
      // Added after the page's own listener, so it runs after it.
      await page.evaluate(() => {
        const seen: boolean[] = [];
        (window as unknown as { __prevented: boolean[] }).__prevented = seen;
        window.addEventListener("keydown", (e) => {
          if (e.key === "j" || e.key === ",") seen.push(e.defaultPrevented);
        });
      });
      const before = await page.evaluate(() => window.__fake.writesTo.length);
      await page.keyboard.press(`${MOD}+j`);
      await expect(page.locator("section[data-pane='terminal']")).toBeHidden();
      await page.keyboard.press(`${MOD}+,`);
      await expect(page.getByTestId("settings")).toHaveCount(0);
      await expect(page.getByTestId(PALETTE)).toBeVisible();
      await expect(field(page)).toBeFocused();
      expect(
        await page.evaluate(() => (window as unknown as { __prevented: boolean[] }).__prevented),
      ).toEqual([true, true]);
      await page.keyboard.type("abc");
      await expect(field(page)).toHaveValue("abc");
      expect(await page.evaluate(() => window.__fake.writesTo.length)).toBe(before);
    });

    test("Down and Up move the selection and stop at the ends", async ({ page }) => {
      await page.keyboard.press(COMMANDS);
      await expect(field(page)).toBeFocused();
      const count = await entries(page).count();
      expect(count).toBeGreaterThan(4);
      const selected = () =>
        entries(page).evaluateAll((all) => all.findIndex((el) => el.getAttribute("aria-selected") === "true"));
      // The jump leads and does nothing with nothing waiting, so the cursor starts under it.
      await expect.poll(selected).toBe(1);
      await page.keyboard.press("ArrowUp");
      await expect.poll(selected).toBe(1);
      await page.keyboard.press("ArrowDown");
      await expect.poll(selected).toBe(2);
      await page.keyboard.press("ArrowUp");
      await expect.poll(selected).toBe(1);
      for (let i = 0; i < count + 3; i += 1) await page.keyboard.press("ArrowDown");
      await expect.poll(selected).toBe(count - 1);
      const id = await field(page).getAttribute("aria-activedescendant");
      await expect(page.locator(`#${id}`)).toHaveAttribute("aria-selected", "true");
    });

    test("keep the selected row inside the list's visible box", async ({ page }) => {
      await page.setViewportSize({ width: 1200, height: 420 });
      await page.keyboard.press(COMMANDS);
      await expect(field(page)).toBeFocused();
      const list = page.locator("#palette-list");
      await expect.poll(() => list.evaluate((el) => el.scrollHeight - el.clientHeight)).toBeGreaterThan(0);
      const count = await entries(page).count();
      for (let i = 0; i < count; i += 1) {
        await page.keyboard.press("ArrowDown");
        const visible = await page.evaluate(() => {
          const row = document.querySelector("[data-testid='palette-row'][aria-selected='true']")!.getBoundingClientRect();
          const box = document.getElementById("palette-list")!.getBoundingClientRect();
          return row.top >= box.top - 1 && row.bottom <= box.bottom + 1;
        });
        expect(visible).toBe(true);
      }
    });

    test("narrow as words are typed, say when nothing is left, and Enter then does nothing", async ({ page }) => {
      await page.keyboard.press(COMMANDS);
      await expect(field(page)).toBeFocused();
      const all = await entries(page).count();
      await page.keyboard.type("zoom");
      await expect.poll(() => entries(page).count()).toBeLessThan(all);
      await page.keyboard.type("zzzz");
      await expect(entries(page)).toHaveCount(0);
      await expect(page.getByText("Nothing matches.")).toBeVisible();
      await page.keyboard.press("Enter");
      await expect(page.getByTestId(PALETTE)).toBeVisible();
      await expect(onSession(page, 2)).toHaveCount(1);
    });

    test("the nothing-waiting row does nothing on Enter or a click", async ({ page }) => {
      await page.keyboard.press(COMMANDS);
      await page.keyboard.type("next session that needs");
      const row = entries(page).first();
      await expect(row).toHaveAttribute("data-kind", "attention");
      await expect(row).toContainText("nothing waiting");
      await page.keyboard.press("Enter");
      await expect(page.getByTestId(PALETTE)).toBeVisible();
      // Forced: Playwright treats aria-disabled as disabled and would wait forever.
      await row.click({ force: true });
      await expect(page.getByTestId(PALETTE)).toBeVisible();
      await expect(onSession(page, 2)).toHaveCount(1);
    });

    test("hovering the nothing-waiting row does not select it", async ({ page }) => {
      await page.keyboard.press(COMMANDS);
      const row = entries(page).first();
      await expect(row).toHaveAttribute("data-kind", "attention");
      const box = (await row.boundingBox())!;
      await page.mouse.move(box.x + 20, box.y + box.height / 2);
      await page.mouse.move(box.x + 40, box.y + box.height / 2, { steps: 4 });
      await expect(row).toHaveAttribute("aria-selected", "false");
      await expect(chosen(page)).toHaveAttribute("data-kind", "command");
    });

    test("keep the cursor on its entry while a session starts waiting", async ({ page }) => {
      await page.keyboard.press(COMMANDS);
      await page.keyboard.press("ArrowDown");
      const name = (await chosen(page).locator("[data-testid='palette-label']").innerText()).trim();
      await page.evaluate(() => window.__fake.emit("pty-1", "\x07"));
      await expect(kind(page, "attention")).toContainText("1 waiting");
      await expect(chosen(page).locator("[data-testid='palette-label']")).toHaveText(name);
    });

    test("the jump takes the keyboard to the session waiting", async ({ page }) => {
      await page.evaluate(() => window.__fake.emit("pty-1", "\x07"));
      await expect(page.locator(`${SESSIONS} .label.unread`)).toHaveCount(1);
      await page.keyboard.press(COMMANDS);
      await expect(kind(page, "attention")).toContainText("1 waiting");
      await expect(chosen(page)).toHaveAttribute("data-kind", "attention");
      await page.keyboard.press("Enter");
      await expect(page.getByTestId(PALETTE)).toHaveCount(0);
      await expect(onSession(page, 1)).toHaveCount(1);
      await page.keyboard.type("w");
      await expect.poll(() => writtenTo(page, "pty-1")).toBe("w");
    });
  });

  test.describe("go to", () => {
    /** A third session in the project on screen, on screen once started, so
        the list has two: session 2, seen last before it, then session 1. */
    async function third(page: Page) {
      await page.getByTestId("new-session").click();
      await startNew(page);
      await expect(onSession(page, 3)).toHaveCount(1);
    }

    test("opens in the middle of the window with the keyboard in the field, and closes on the same chord", async ({
      page,
    }) => {
      await page.keyboard.press(GOTO);
      await expect(field(page)).toBeFocused();
      await expect(page.getByTestId("palette-prefix")).toHaveCount(0);
      const box = (await page.getByTestId(PALETTE).boundingBox())!;
      expect(Math.abs(box.x + box.width / 2 - page.viewportSize()!.width / 2)).toBeLessThan(2);

      await page.keyboard.press(GOTO);
      await expect(page.getByTestId(PALETTE)).toHaveCount(0);
      await expect(page.locator(KEYBOARD).last()).toBeFocused();
      await expect(page.getByTestId("status-bar")).toHaveAttribute("data-focus", "agent");
    });

    test("lists the sessions with their project and time, then every open project", async ({ page }) => {
      await page.keyboard.press(GOTO);
      // The one on screen is not among them.
      await expect(kind(page, "session")).toHaveCount(1);
      await expect(kind(page, "project")).toHaveCount(2);
      const heads = page.getByTestId("palette-group");
      await expect(heads).toHaveText(["Last seen", "Projects"]);
      const first = kind(page, "session").first();
      await expect(first.getByTestId("palette-dot")).toBeVisible();
      await expect(first.getByTestId("palette-detail")).toHaveText("one");
      await expect(first.getByTestId("palette-end")).toHaveText("now");
      await expect(kind(page, "project").first().getByTestId("palette-end")).toHaveText("2 live");
      await expect(kind(page, "project").last().getByTestId("palette-end")).toHaveText("");

      // Sessions above their heading's projects, nothing overlapping.
      const lastSession = (await kind(page, "session").last().boundingBox())!;
      const projectHead = (await heads.last().boundingBox())!;
      const firstProject = (await kind(page, "project").first().boundingBox())!;
      expect(projectHead.y).toBeGreaterThanOrEqual(lastSession.y + lastSession.height - 1);
      expect(projectHead.y + projectHead.height).toBeLessThanOrEqual(firstProject.y + 1);
    });

    test("lists the session seen last first, whatever changed since, and Enter goes to it", async ({ page }) => {
      await third(page);
      // A session that changes stays where it was.
      await page.evaluate(() => window.__fake.emit("pty-1", "\x07"));
      await expect(page.locator(`${SESSIONS} .label.unread`)).toHaveCount(1);
      await page.keyboard.press(GOTO);
      await expect(kind(page, "session")).toHaveCount(2);
      await expect(kind(page, "session").first()).toHaveAttribute("aria-selected", "true");
      await page.keyboard.press("Enter");
      await expect(page.getByTestId(PALETTE)).toHaveCount(0);
      await expect(onSession(page, 2)).toHaveCount(1);
      await page.keyboard.type("y");
      await expect.poll(() => writtenTo(page, "pty-2")).toBe("y");
    });

    test("goes to the session under the cursor, with the keyboard in its terminal", async ({ page }) => {
      await expect(onSession(page, 2)).toHaveCount(1);
      await page.keyboard.press(GOTO);
      await page.keyboard.type("new session");
      await expect(kind(page, "session")).toHaveCount(2);
      // Typing finds the one on screen too, after the rest.
      await expect(kind(page, "session").first()).toHaveAttribute("aria-selected", "true");
      await page.keyboard.press("ArrowDown");
      await expect(kind(page, "session").nth(1)).toHaveAttribute("aria-selected", "true");
      await page.keyboard.press("ArrowUp");
      await page.keyboard.press("Enter");
      await expect(page.getByTestId(PALETTE)).toHaveCount(0);
      await expect(onSession(page, 1)).toHaveCount(1);
      await expect(page.getByTestId("status-bar")).toHaveAttribute("data-focus", "agent");
      await page.keyboard.type("x");
      await expect.poll(() => writtenTo(page, "pty-1")).toBe("x");
      expect(await writtenTo(page, "pty-2")).toBe("");
    });

    test("matches a session on its project as well as its name", async ({ page }) => {
      await page.keyboard.press(GOTO);
      await page.keyboard.type("one");
      await expect(kind(page, "session")).toHaveCount(2);
      await expect(kind(page, "project")).toHaveCount(1);
      await page.keyboard.type(" new");
      await expect(kind(page, "session")).toHaveCount(2);
      await page.keyboard.type(" two");
      await expect(entries(page)).toHaveCount(0);
    });

    test("narrows to the one session a word names", async ({ page }) => {
      await page.evaluate(() => window.__fake.emit("pty-1", "\x1b]0;\u2733 retry\x07"));
      await expect(sessionBox(page, 1).locator(".label").first()).toHaveText("retry");
      await page.keyboard.press(GOTO);
      await page.keyboard.type("retry");
      await expect(kind(page, "session")).toHaveCount(1);
      await page.keyboard.press("Enter");
      await expect(page.getByTestId(PALETTE)).toHaveCount(0);
      await expect(onSession(page, 1)).toHaveCount(1);
    });

    test("brings a project forward", async ({ page }) => {
      await expect(page.locator(".project.on")).toContainText("one");
      await page.keyboard.press(GOTO);
      await page.keyboard.type("two");
      await expect(entries(page)).toHaveCount(1);
      await expect(entries(page).first()).toHaveAttribute("data-kind", "project");
      await page.keyboard.press("Enter");
      await expect(page.getByTestId(PALETTE)).toHaveCount(0);
      await expect(page.locator(".project.on")).toContainText("two");
      // Project two has no session, so the keyboard waits in the sessions
      // pane and no terminal receives what is typed.
      await expect(page.getByTestId("status-bar")).toHaveAttribute("data-focus", "sessions");
      await page.keyboard.type("y");
      await page.waitForTimeout(200);
      expect(await writtenTo(page, "pty-1")).toBe("");
      expect(await writtenTo(page, "pty-2")).toBe("");
    });

    // Where the keyboard is, as the page has it: inside the sessions pane.
    const inSessions = (page: Page) =>
      page.evaluate(
        () => document.activeElement?.closest("[data-pane='sessions']") != null,
      );

    test("brings a project forward with the sessions pane hidden, and the keyboard goes to the pane it shows", async ({ page }) => {
      await page.keyboard.press(`${MOD}+b`);
      await expect(page.getByTestId("unfold-sessions")).toBeVisible();
      await page.keyboard.press(GOTO);
      await page.keyboard.type("two");
      await page.keyboard.press("Enter");
      await expect(page.getByTestId(PALETTE)).toHaveCount(0);
      await expect(page.locator(".project.on")).toContainText("two");
      await expect(page.getByTestId("unfold-sessions")).toHaveCount(0);
      await expect(page.getByTestId("status-bar")).toHaveAttribute("data-focus", "sessions");
      await expect.poll(() => inSessions(page)).toBe(true);
      await page.keyboard.type("y");
      await page.waitForTimeout(200);
      expect(await writtenTo(page, "pty-1")).toBe("");
      expect(await writtenTo(page, "pty-2")).toBe("");
    });

    test("brings a project forward while reviewing, peeking the pane and keeping the viewer", async ({ page }) => {
      await page.keyboard.press(`${MOD}+d`);
      await expect(page.getByTestId("shell")).toHaveAttribute("data-mode", "reviewing");
      await page.keyboard.press(GOTO);
      await page.keyboard.type("two");
      await page.keyboard.press("Enter");
      await expect(page.getByTestId(PALETTE)).toHaveCount(0);
      await expect(page.locator(".project.on")).toContainText("two");
      await expect(page.getByTestId("shell")).toHaveAttribute("data-mode", "reviewing");
      await expect(page.getByTestId("unfold-sessions")).toHaveCount(0);
      await expect(page.getByTestId("status-bar")).toHaveAttribute("data-focus", "sessions");
      await expect.poll(() => inSessions(page)).toBe(true);
      await page.keyboard.type("y");
      await page.waitForTimeout(200);
      expect(await writtenTo(page, "pty-1")).toBe("");
      expect(await writtenTo(page, "pty-2")).toBe("");
    });

    const savedSessionsChosen = (page: Page) =>
      page.evaluate(() => JSON.parse(localStorage.getItem("chord.layout") ?? "{}").sessionsChosen);

    test("brings a project forward in a window too narrow for the sessions pane, leaving the pane as the user set it and the keyboard on New session", async ({
      page,
    }) => {
      await page.keyboard.press(`${MOD}+b`);
      await expect(page.getByTestId("unfold-sessions")).toBeVisible();
      await expect.poll(() => savedSessionsChosen(page)).toBe(false);
      await page.setViewportSize({ width: 600, height: 800 });
      // Too narrow for the pane, its unfold button gives way.
      await expect(page.getByTestId("unfold-sessions")).toBeDisabled();
      await page.keyboard.press(GOTO);
      await page.keyboard.type("two");
      await page.keyboard.press("Enter");
      await expect(page.getByTestId(PALETTE)).toHaveCount(0);
      await expect(page.locator(".project.on")).toContainText("two");
      await expect(page.getByTestId("start-agent")).toBeFocused();
      await page.keyboard.type("y");
      await page.waitForTimeout(200);
      expect(await writtenTo(page, "pty-1")).toBe("");
      expect(await writtenTo(page, "pty-2")).toBe("");
      expect(await savedSessionsChosen(page)).toBe(false);
      // Wide again, the pane is still the one the user hid.
      await page.setViewportSize({ width: 1200, height: 800 });
      await expect(page.getByTestId("unfold-sessions")).toBeVisible();
    });

    test("Escape from go to leaves the keyboard on New session in a project with no session", async ({ page }) => {
      await page.setViewportSize({ width: 600, height: 800 });
      await page.keyboard.press(GOTO);
      await page.keyboard.type("two");
      await page.keyboard.press("Enter");
      await expect(page.getByTestId(PALETTE)).toHaveCount(0);
      await expect(page.getByTestId("start-agent")).toBeFocused();
      await page.keyboard.press(GOTO);
      await expect(field(page)).toBeFocused();
      await page.keyboard.press("Escape");
      await expect(page.getByTestId(PALETTE)).toHaveCount(0);
      await expect(page.getByTestId("start-agent")).toBeFocused();
      await expect(page.getByTestId("status-bar")).toHaveAttribute("data-focus", "agent");
    });

    test("narrowing the window past the sessions pane hands the keyboard to the agent pane, and the palette gives it back there", async ({ page }) => {
      await page.keyboard.press(GOTO);
      await page.keyboard.type("two");
      await page.keyboard.press("Enter");
      await expect.poll(() => inSessions(page)).toBe(true);
      await page.setViewportSize({ width: 600, height: 800 });
      await expect(page.getByTestId("status-bar")).toHaveAttribute("data-focus", "agent");
      await page.keyboard.press(GOTO);
      await expect(field(page)).toBeFocused();
      await page.keyboard.press("Escape");
      await expect(page.getByTestId(PALETTE)).toHaveCount(0);
      await expect(page.getByTestId("start-agent")).toBeFocused();
    });

    for (const project of ["one", "two"]) {
      test(`narrowing the window with go to open from the sessions pane in "${project}" leaves the keyboard in the field`, async ({
        page,
      }) => {
        await page.keyboard.press(GOTO);
        await page.keyboard.type(project);
        await page.keyboard.press("Enter");
        await expect(page.getByTestId(PALETTE)).toHaveCount(0);
        await page.keyboard.press(`${MOD}+1`);
        await expect.poll(() => inSessions(page)).toBe(true);
        await page.keyboard.press(GOTO);
        await expect(field(page)).toBeFocused();
        await page.setViewportSize({ width: 600, height: 800 });
        await expect(page.getByTestId("status-bar")).toHaveAttribute("data-focus", "agent");
        await page.waitForTimeout(200);
        await expect(field(page)).toBeFocused();
        await page.keyboard.type("y");
        await page.waitForTimeout(200);
        await expect(field(page)).toHaveValue("y");
        expect(await writtenTo(page, "pty-1")).toBe("");
        expect(await writtenTo(page, "pty-2")).toBe("");
      });
    }

    test("narrowing the window with the settings open leaves the keyboard in the dialog", async ({ page }) => {
      await page.keyboard.press(`${MOD}+1`);
      await expect.poll(() => inSessions(page)).toBe(true);
      await page.keyboard.press(`${MOD}+,`);
      await expect(page.getByTestId("settings")).toBeFocused();
      await page.setViewportSize({ width: 600, height: 800 });
      await expect(page.getByTestId("status-bar")).toHaveAttribute("data-focus", "agent");
      await page.waitForTimeout(200);
      await expect(page.getByTestId("settings")).toBeFocused();
      await page.keyboard.type("y");
      await page.waitForTimeout(200);
      expect(await writtenTo(page, "pty-1")).toBe("");
      expect(await writtenTo(page, "pty-2")).toBe("");
      await page.keyboard.press("Escape");
      await expect(page.getByTestId("settings")).toHaveCount(0);
      await expect(page.locator(KEYBOARD).last()).toBeFocused();
    });

    test("the agent chord from the sessions pane lands on New session in a project with no session", async ({ page }) => {
      await page.keyboard.press(GOTO);
      await page.keyboard.type("two");
      await page.keyboard.press("Enter");
      await expect(page.getByTestId(PALETTE)).toHaveCount(0);
      await expect.poll(() => inSessions(page)).toBe(true);
      await page.keyboard.press(`${MOD}+2`);
      await expect(page.getByTestId("status-bar")).toHaveAttribute("data-focus", "agent");
      await expect(page.getByTestId("start-agent")).toBeFocused();
    });

    test("picking go to from the commands opens that palette", async ({ page }) => {
      await page.keyboard.press(COMMANDS);
      await page.keyboard.type("go to a session");
      await expect(entries(page)).toHaveCount(1);
      await page.keyboard.press("Enter");
      await expect(page.getByTestId(PALETTE)).toHaveAttribute("data-mode", "goto");
      await expect(field(page)).toBeFocused();
    });

    const hints = (page: Page) => page.getByTestId("palette-hints");

    test("shows in the footer only what the list can do", async ({ page }) => {
      await page.keyboard.press(GOTO);
      await expect(hints(page)).toContainText("go to");
      await expect(hints(page)).toContainText("new session in the project");
      await page.keyboard.type("zzzz");
      await expect(entries(page)).toHaveCount(0);
      await expect(hints(page)).toContainText("commands");
      await expect(hints(page)).toContainText("close");
      await expect(hints(page)).not.toContainText("go to");
      await expect(hints(page)).not.toContainText("new session");
      await page.keyboard.press(`${MOD}+a`);
      await page.keyboard.type(">zzzz");
      await expect(entries(page)).toHaveCount(0);
      await expect(hints(page)).not.toContainText("run");
      await expect(hints(page)).toContainText("close");
    });

    test("sets the group headings smaller and quieter than the rows", async ({ page }) => {
      await page.keyboard.press(GOTO);
      const head = page.getByTestId("palette-group").first();
      const label = entries(page).first().getByTestId("palette-label");
      const style = (locator: Locator) =>
        locator.evaluate((el) => {
          const css = getComputedStyle(el);
          return { size: parseFloat(css.fontSize), weight: Number(css.fontWeight), color: css.color };
        });
      const heading = await style(head);
      const row = await style(label);
      const quiet = await style(entries(page).first().getByTestId("palette-end"));
      expect(heading.size).toBeLessThan(row.size);
      expect(heading.weight).toBeLessThanOrEqual(500);
      expect(heading.color).toBe(quiet.color);
    });

    test("dims the window with black in both looks, and fades out unless motion is reduced", async ({ page }) => {
      const dim = () =>
        page
          .getByTestId("palette-scrim")
          .evaluate((el) => (getComputedStyle(el).backgroundColor.match(/[\d.]+/g) ?? []).map(Number));
      await page.keyboard.press(GOTO);
      expect(await dim()).toEqual([0, 0, 0, 0.42]);
      await page.evaluate(() => document.documentElement.setAttribute("data-theme", "light"));
      expect(await dim()).toEqual([0, 0, 0, 0.42]);
      await page.evaluate(() => document.documentElement.setAttribute("data-theme", "dark"));
      expect(await dim()).toEqual([0, 0, 0, 0.42]);

      const closeAndLook = () =>
        page.evaluate(async () => {
          const input = document.querySelector("[data-testid='palette-field']")!;
          input.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
          await new Promise((done) => requestAnimationFrame(() => done(null)));
          return document.querySelector("[data-testid='palette-scrim']") !== null;
        });
      expect(await closeAndLook()).toBe(true);
      await expect(page.getByTestId("palette-scrim")).toHaveCount(0);

      await page.emulateMedia({ reducedMotion: "reduce" });
      await page.keyboard.press(GOTO);
      await expect(field(page)).toBeFocused();
      expect(await closeAndLook()).toBe(false);
    });

    test("drops a session that is closed while the list is up", async ({ page }) => {
      await third(page);
      await page.keyboard.press(GOTO);
      await expect(kind(page, "session")).toHaveCount(2);
      await expect(kind(page, "session").first()).toHaveAttribute("aria-selected", "true");
      // Another way of stopping a session: through the scrim, from the
      // pane behind the palette. Session 1 is not under the cursor.
      await named(page, "session 1").evaluate((el) =>
        el.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true })),
      );
      await page.getByTestId("session-menu-stop").evaluate((el) => (el as HTMLElement).click());
      await expect(kind(page, "session")).toHaveCount(1);
      await expect(chosen(page)).toHaveCount(1);
      await expect(chosen(page)).toHaveAttribute("data-kind", "session");
    });

    test("moves the cursor on when the session under it is closed", async ({ page }) => {
      await third(page);
      await page.keyboard.press(GOTO);
      await expect(kind(page, "session")).toHaveCount(2);
      await expect(kind(page, "session").first()).toHaveAttribute("aria-selected", "true");
      await named(page, "session 2").evaluate((el) =>
        el.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true })),
      );
      await page.getByTestId("session-menu-stop").evaluate((el) => (el as HTMLElement).click());
      await expect(kind(page, "session")).toHaveCount(1);
      await expect(chosen(page)).toHaveCount(1);
      await expect(chosen(page)).toHaveAttribute("data-kind", "session");
    });

    test("keeps the cursor on its entry while sessions change under it", async ({ page }) => {
      await third(page);
      await page.keyboard.press(GOTO);
      await expect(kind(page, "session")).toHaveCount(2);
      await page.keyboard.press("ArrowDown");
      await expect(kind(page, "session").nth(1)).toHaveAttribute("aria-selected", "true");
      await named(page, "session 2").evaluate((el) =>
        el.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true })),
      );
      await page.getByTestId("session-menu-stop").evaluate((el) => (el as HTMLElement).click());
      // Session 2 went, so session 1 moves to the top and the cursor with it.
      await expect(kind(page, "session")).toHaveCount(1);
      await expect(kind(page, "session").first()).toHaveAttribute("aria-selected", "true");
      // The menu behind the palette took the keyboard with it.
      await field(page).focus();
      await page.keyboard.press("Enter");
      await expect(onSession(page, 1)).toHaveCount(1);
    });

    test("switches to commands on a > typed first", async ({ page }) => {
      await page.keyboard.press(GOTO);
      await expect(kind(page, "session")).toHaveCount(1);
      await page.keyboard.type(">");
      await expect(page.getByTestId("palette-prefix")).toBeVisible();
      await expect(field(page)).toHaveValue("");
      await expect(field(page)).toBeFocused();
      await expect(kind(page, "session")).toHaveCount(0);
      await page.keyboard.type("usual size");
      await expect(entries(page)).toHaveCount(1);
      await expect(entries(page).first()).toContainText("Text at its usual size");
    });

    test("and the commands chord switch between each other, and the same one closes", async ({ page }) => {
      await page.keyboard.press(GOTO);
      await expect(kind(page, "session")).toHaveCount(1);
      await page.keyboard.press(COMMANDS);
      await expect(page.getByTestId(PALETTE)).toHaveAttribute("data-mode", "commands");
      await expect(field(page)).toBeFocused();
      await page.keyboard.press(GOTO);
      await expect(page.getByTestId(PALETTE)).toHaveAttribute("data-mode", "goto");
      await page.keyboard.press(GOTO);
      await expect(page.getByTestId(PALETTE)).toHaveCount(0);
    });

    test("stay shut while a dialog is up, and Escape gives the keyboard back", async ({ page }) => {
      await page.keyboard.press(`${MOD}+,`);
      const settings = page.getByTestId("settings");
      await expect(settings).toBeFocused();
      await page.keyboard.press(GOTO);
      await expect(page.getByTestId(PALETTE)).toHaveCount(0);
      await expect(settings).toBeFocused();
      await page.keyboard.press("Escape");
      await expect(settings).toHaveCount(0);
      await page.keyboard.press(GOTO);
      await page.keyboard.press("Escape");
      await expect(page.getByTestId(PALETTE)).toHaveCount(0);
      await page.keyboard.type("k");
      await expect.poll(() => writtenTo(page, "pty-2")).toBe("k");
    });
  });
});

test.describe("a new session from the palette", () => {
  const COMMANDS = `${MOD}+Shift+P`;
  const GOTO = `${MOD}+P`;
  const field = (page: Page) => page.getByTestId("palette-field");
  const entries = (page: Page) => page.getByTestId("palette-row");
  const chosen = (page: Page) => page.locator("[data-testid='palette-row'][aria-selected='true']");
  const ready = (page: Page) => page.locator("[data-testid='palette-row'][data-kind='ready']");
  const chips = (page: Page) => page.getByTestId("palette-chip");
  const change = (page: Page) => page.locator("[data-testid='palette-row'][data-kind='change']");
  /** The new session command, up to the step it opens on. */
  const askNew = async (page: Page, command = "new session") => {
    await page.keyboard.press(COMMANDS);
    await page.keyboard.type(command);
    await page.keyboard.press("Enter");
  };
  /** Change, from the keyboard, so Backspace can step back from it. */
  const askChange = async (page: Page) => {
    await expect(ready(page)).toBeVisible();
    await page.keyboard.press("ArrowDown");
    await expect(chosen(page)).toHaveAttribute("data-kind", "change");
    await page.keyboard.press("Enter");
  };

  test("starts in the project on screen from the keyboard alone, with the keyboard in the new agent", async ({
    page,
  }) => {
    await open(page, { open: [ONE, TWO], noWorkflows: true });
    await page.keyboard.press(COMMANDS);
    await page.keyboard.type("new session");
    await expect(chosen(page)).toContainText("New session");
    await page.keyboard.press("Enter");

    await expect(page.getByTestId("palette")).toBeVisible();
    await expect(chips(page)).toHaveText(["New session"]);
    await expect(field(page)).toBeFocused();
    await expect(field(page)).toHaveValue("");
    await expect(field(page)).toHaveAttribute("placeholder", "Which project");
    // The project on screen leads, with the cursor on it.
    await expect(page.getByTestId("palette-group")).toHaveCount(0);
    await expect(entries(page).first()).toContainText("one");
    await expect(chosen(page)).toContainText("one");

    // The project answered, the defaults are one Enter away.
    await page.keyboard.press("Enter");
    await expect(ready(page)).toBeVisible();
    await expect(chips(page)).toHaveText(["New session", "one"]);
    // The chips stand inside the field's row, before the text.
    const last = (await chips(page).last().boundingBox())!;
    const first = (await chips(page).first().boundingBox())!;
    const input = (await field(page).boundingBox())!;
    const dialog = (await page.getByTestId("palette").boundingBox())!;
    expect(last.x + last.width).toBeLessThanOrEqual(input.x + 1);
    expect(first.x).toBeGreaterThanOrEqual(dialog.x);
    expect(Math.abs(first.y + first.height / 2 - (input.y + input.height / 2))).toBeLessThanOrEqual(1);
    expect(input.x + input.width).toBeLessThanOrEqual(dialog.x + dialog.width);
    await expect(chosen(page)).toHaveAttribute("data-kind", "ready");
    await expect(ready(page).getByTestId("palette-detail")).toHaveText("Claude Code · in a terminal");
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("palette")).toHaveCount(0);
    await expect.poll(() => spawnCount(page)).toBe(1);
    expect((await spawns(page))[0].project).toBe(ONE);
    await expect(onSession(page, 1)).toHaveCount(1);
    await expect(page.getByTestId("status-bar")).toHaveAttribute("data-focus", "agent");
    await page.keyboard.type("x");
    await expect.poll(() => writtenTo(page, "pty-1")).toBe("x");
  });

  test("steps back from a new session Cmd+Enter began in go to, to go to with what was typed", async ({ page }) => {
    await open(page, { open: [ONE, TWO], noWorkflows: true });
    await page.keyboard.press(GOTO);
    await page.keyboard.type("two");
    await expect(chosen(page)).toHaveAttribute("data-kind", "project");
    await page.keyboard.press(`${MOD}+Enter`);
    await expect(ready(page)).toBeVisible();
    await expect(chips(page)).toHaveText(["New session", "two"]);
    await page.keyboard.press("Backspace");
    await expect(page.getByTestId("palette")).toHaveAttribute("data-mode", "goto");
    await expect(chips(page)).toHaveCount(0);
    await expect(field(page)).toHaveValue("two");
    await expect(field(page)).toBeFocused();
    expect(await spawnCount(page)).toBe(0);
  });

  test("starts in another project that is typed", async ({ page }) => {
    await open(page, { open: [ONE, TWO], noWorkflows: true });
    await askNew(page);
    await page.keyboard.type("tw");
    await expect(entries(page)).toHaveCount(1);
    await page.keyboard.press("Enter");
    await page.keyboard.press("Enter");
    await expect.poll(() => spawnCount(page)).toBe(1);
    expect((await spawns(page))[0].project).toBe(TWO);
    await expect(page.locator(".project.on")).toContainText("two");
    await page.keyboard.type("y");
    await expect.poll(() => writtenTo(page, "pty-1")).toBe("y");
  });

  // The field at the head of the sessions pane is go to, with go to's chord
  // as the commands list it.
  test("opens go to from the sessions pane's field, which shows its chord", async ({ page }) => {
    await open(page, { open: [ONE, TWO] });
    await page.keyboard.press(COMMANDS);
    await page.keyboard.type("go to a session");
    await expect(entries(page)).toHaveCount(1);
    const chord = (await entries(page).first().locator("kbd").textContent())!.trim();
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("palette")).toHaveCount(0);
    await expect(page.getByTestId("go-to")).toBeVisible();
    await expect(page.getByTestId("go-to").locator("kbd")).toHaveText(chord);

    await page.getByTestId("go-to").click();
    await expect(page.getByTestId("palette")).toHaveAttribute("data-mode", "goto");
    await expect(field(page)).toBeFocused();
  });

  // The + beside it is the palette's New session with the project on screen
  // filled in: Backspace takes it out to pick another.
  test("fills in the project on screen from the sessions pane's +, and starts in another picked instead", async ({ page }) => {
    await open(page, { open: [ONE, TWO] });
    await page.getByTestId("new-session").click();
    await expect(page.getByTestId("palette")).toHaveAttribute("data-mode", "new");
    await expect(field(page)).toBeFocused();
    await expect(ready(page)).toBeVisible();
    await page.keyboard.press("Backspace");
    await expect(field(page)).toHaveAttribute("placeholder", "Which project");
    await expect(entries(page)).toHaveCount(2);
    await page.keyboard.type("tw");
    await expect(entries(page)).toHaveCount(1);
    await page.keyboard.press("Enter");
    await expect(ready(page)).toBeVisible();
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("palette")).toHaveCount(0);
    await expect.poll(() => spawnCount(page)).toBe(1);
    expect((await spawns(page))[0].project).toBe(TWO);
    await expect(page.locator(".project.on")).toContainText("two");
    await expect(page.getByTestId("status-bar")).toHaveAttribute("data-focus", "agent");
    await page.keyboard.type("y");
    await expect.poll(() => writtenTo(page, "pty-1")).toBe("y");
  });

  // With one project there is no project to ask: the + opens on the
  // defaults, and nothing starts until the row is picked.
  test("opens on the defaults from the sessions pane's + when there is no project to ask", async ({ page }) => {
    await open(page, { open: [ONE] });
    await page.getByTestId("new-session").click();
    await expect(ready(page)).toBeVisible();
    await expect(page.getByTestId("palette")).toHaveAttribute("data-mode", "new");
    await expect(field(page)).toBeFocused();
    expect(await spawnCount(page)).toBe(0);
    await page.keyboard.press("Enter");
    await expect.poll(() => spawnCount(page)).toBe(1);
    expect((await spawns(page))[0].project).toBe(ONE);
    await expect(page.getByTestId("palette")).toHaveCount(0);
    await expect(page.getByTestId("status-bar")).toHaveAttribute("data-focus", "agent");
    await page.keyboard.type("x");
    await expect.poll(() => writtenTo(page, "pty-1")).toBe("x");
  });

  test("opens on the defaults in the project on screen from its own command", async ({ page }) => {
    await open(page, { open: [ONE, TWO], noWorkflows: true });
    await page.keyboard.press(COMMANDS);
    await expect(field(page)).toBeFocused();
    await page.keyboard.type("new session in");
    await expect(entries(page)).toHaveCount(1);
    await expect(entries(page).first()).toContainText("New session in one");
    await page.keyboard.press("Enter");
    await expect(ready(page)).toBeVisible();
    await expect(field(page)).toBeFocused();
    expect(await spawnCount(page)).toBe(0);
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("palette")).toHaveCount(0);
    await expect.poll(() => spawnCount(page)).toBe(1);
    expect((await spawns(page))[0].project).toBe(ONE);
  });

  test("opens on the defaults from go to with the modifier and Enter on a project", async ({ page }) => {
    await open(page, { open: [ONE, TWO], noWorkflows: true });
    await page.keyboard.press(GOTO);
    await expect(field(page)).toBeFocused();
    await page.keyboard.type("tw");
    await expect(entries(page)).toHaveCount(1);
    await page.keyboard.press(`${MOD}+Enter`);
    await expect(ready(page)).toBeVisible();
    await expect(field(page)).toBeFocused();
    expect(await spawnCount(page)).toBe(0);
    await page.keyboard.press("Enter");
    await expect.poll(() => spawnCount(page)).toBe(1);
    expect((await spawns(page))[0].project).toBe(TWO);
    await expect(page.getByTestId("palette")).toHaveCount(0);
    await expect(page.locator(".project.on")).toContainText("two");
  });

  test("opens on the defaults from go to with the modifier and Enter on a session, in its project", async ({
    page,
  }) => {
    await open(page, { open: [ONE, TWO], noWorkflows: true });
    await running(page);
    await page.keyboard.press(`${MOD}+Shift+P`);
    await page.keyboard.type("go to");
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("palette")).toHaveAttribute("data-mode", "goto");
    await page.keyboard.type("session");
    await expect(entries(page).first()).toHaveAttribute("data-kind", "session");
    await page.keyboard.press(`${MOD}+Enter`);
    await expect(ready(page)).toBeVisible();
    await page.keyboard.press("Enter");
    await expect.poll(() => spawnCount(page)).toBe(2);
    expect((await spawns(page))[1].project).toBe(ONE);
    await expect(rows(page)).toHaveCount(2);
  });

  test("asks which agent where more than one is installed, and Backspace on an empty field steps back", async ({
    page,
  }) => {
    await open(page, { open: [ONE, TWO], codex: "/usr/local/bin/codex", noWorkflows: true });
    await askNew(page);
    await page.keyboard.type("two");
    await page.keyboard.press("Enter");
    await expect(ready(page)).toBeVisible();
    await expect(ready(page).getByTestId("palette-detail")).toHaveText("Claude Code · in a terminal");
    await expect(chips(page)).toHaveText(["New session", "two"]);
    await askChange(page);
    await expect(field(page)).toHaveAttribute("placeholder", "How should it run");
    await expect(chips(page)).toHaveText(["New session", "two"]);
    await expect(entries(page)).toHaveCount(2);
    await expect(entries(page).first()).toContainText("Claude Code");
    await expect(chosen(page)).toContainText("Claude Code");

    // Typing narrows, and Backspace erases the text before it steps back.
    await page.keyboard.type("zz");
    await expect(entries(page)).toHaveCount(0);
    await page.keyboard.press("Backspace");
    await page.keyboard.press("Backspace");
    await expect(entries(page)).toHaveCount(2);
    await expect(chips(page)).toHaveCount(2);
    await expect(ready(page)).toHaveCount(0);
    await page.keyboard.press("Backspace");
    await expect(ready(page)).toBeVisible();
    await expect(chips(page)).toHaveText(["New session", "two"]);
    await expect(field(page)).toBeFocused();
    await page.keyboard.press("Backspace");
    await expect(field(page)).toHaveAttribute("placeholder", "Which project");
    await expect(chips(page)).toHaveText(["New session"]);
    await expect(page.getByTestId("palette-group")).toHaveCount(0);
    await expect(entries(page)).toHaveCount(2);
    await page.keyboard.press("Backspace");
    await expect(page.getByTestId("palette")).toHaveAttribute("data-mode", "commands");
    await expect(chips(page)).toHaveCount(0);
    await expect(page.getByTestId("palette-prefix")).toBeVisible();
    await expect(field(page)).toHaveValue("new session");
    await expect(chosen(page)).toContainText("New session");

    await page.keyboard.press("Enter");
    await page.keyboard.press("Enter");
    await askChange(page);
    await page.keyboard.press("ArrowDown");
    await expect(chosen(page)).toContainText("Codex");
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("palette")).toHaveCount(0);
    await expect.poll(() => spawnCount(page)).toBe(1);
    expect((await spawns(page))[0]).toMatchObject({ project: ONE, agent: "codex" });
    await expect(page.getByTestId("status-bar")).toHaveAttribute("data-focus", "agent");
  });

  test("starts with one agent where no workflow was ever turned on, as before workflows", async ({ page }) => {
    // A fresh install: the shipped workflow is there, and nothing follows
    // it.
    await open(page, { open: [ONE] });
    await askNew(page, "new session in");
    await expect(ready(page).getByTestId("palette-detail")).toHaveText("Claude Code · in a terminal");
    await expect(change(page)).toHaveCount(0);
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("palette")).toHaveCount(0);
    await expect.poll(() => spawnCount(page)).toBe(1);
    expect((await spawns(page))[0]).toMatchObject({ project: ONE, agent: "claude-code" });
    expect((await spawns(page))[0].instructions).toBeUndefined();
  });

  test("starts with one agent where only another project follows a workflow", async ({ page }) => {
    await open(page, { open: [ONE], workflowElsewhere: true });
    await askNew(page, "new session in");
    await expect(change(page)).toHaveCount(0);
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("palette")).toHaveCount(0);
    await expect.poll(() => spawnCount(page)).toBe(1);
    expect((await spawns(page))[0]).toMatchObject({ project: ONE, agent: "claude-code" });
    expect((await spawns(page))[0].instructions).toBeUndefined();
  });

  test("offers the workflows above the agents, the project's own first, and starts what is picked", async ({
    page,
  }) => {
    await open(page, { open: [ONE], codex: "/usr/local/bin/codex", withWorkflow: true, agentsOff: true });
    await askNew(page, "new session in");
    // The project follows the workflow, so the defaults say so.
    await expect(ready(page).getByTestId("palette-detail")).toHaveText("Build and review · in a terminal");
    await askChange(page);
    await expect(field(page)).toHaveAttribute("placeholder", "How should it run");
    await expect(page.getByTestId("palette-group")).toHaveText(["Workflows", "No workflow"]);
    await expect(entries(page)).toHaveCount(3);
    const flow = entries(page).first();
    await expect(flow).toContainText("Build and review");
    await expect(flow).toContainText("Fable directs, Sonnet works, Opus reviews");
    // The project follows the default for new sessions, and says so.
    await expect(flow.getByTestId("palette-end")).toHaveText("default");
    // The workflows sit above the agents, and the cursor starts on the
    // project's own.
    const agentRow = (await entries(page).nth(1).boundingBox())!;
    expect((await flow.boundingBox())!.y).toBeLessThan(agentRow.y);
    await expect(chosen(page)).toContainText("Build and review");
    await page.keyboard.press("Enter");
    await expect.poll(() => spawnCount(page)).toBe(1);
    expect((await spawns(page))[0]).toMatchObject({ agent: "claude-code", model: "fable" });
    expect((await spawns(page))[0].instructions).toContain('workflow "Build and review"');

    // Codex picked is Codex alone.
    await askNew(page, "new session in");
    await askChange(page);
    await page.keyboard.type("codex");
    await page.keyboard.press("Enter");
    await expect.poll(() => spawnCount(page)).toBe(2);
    expect((await spawns(page))[1].agent).toBe("codex");
    expect((await spawns(page))[1].instructions).toBeUndefined();
  });

  test("starts the project's workflow from the project's + on the defaults, and an agent from Change", async ({
    page,
  }) => {
    await open(page, { open: [ONE], codex: "/usr/local/bin/codex", withWorkflow: true, agentsOff: true });
    await page.locator("[data-testid='project-head'].on [data-testid='project-new-session']").click();
    await expect(ready(page).getByTestId("palette-detail")).toHaveText("Build and review · in a terminal");
    await page.keyboard.press("Enter");
    await expect.poll(() => spawnCount(page)).toBe(1);
    expect((await spawns(page))[0]).toMatchObject({ agent: "claude-code", model: "fable" });
    expect((await spawns(page))[0].instructions).toContain('workflow "Build and review"');

    // Change offers the workflow first, above the agents, with the cursor
    // on it; an agent picked from the same question is that agent alone.
    await page.locator("[data-testid='project-head'].on [data-testid='project-new-session']").click();
    await change(page).click();
    await expect(entries(page).first()).toContainText("Build and review");
    await expect(chosen(page)).toContainText("Build and review");
    const flow = (await entries(page).first().boundingBox())!;
    const agentRow = (await paletteChoice(page, "Claude Code").boundingBox())!;
    expect(flow.y + flow.height).toBeLessThanOrEqual(agentRow.y + 1);
    await paletteChoice(page, "Codex").click();
    await expect(page.getByTestId("palette")).toHaveCount(0);
    await expect.poll(() => spawnCount(page)).toBe(2);
    expect((await spawns(page))[1].agent).toBe("codex");
    expect((await spawns(page))[1].instructions).toBeUndefined();
  });

  test("marks a workflow the project chose as the project's workflow", async ({ page }) => {
    await open(page, { open: [TWO], codex: "/usr/local/bin/codex", workflowElsewhere: true, agentsOff: true });
    await page.locator("[data-testid='project-head'].on [data-testid='project-new-session']").click();
    await change(page).click();
    await expect(entries(page).filter({ hasText: "project's workflow" })).toHaveCount(1);
  });

  test("with agents and teams on, starts the agent alone whatever the project follows and offers only the agents on Change", async ({
    page,
  }) => {
    await open(page, { open: [ONE], codex: "/usr/local/bin/codex", withWorkflow: true });
    await page.locator("[data-testid='project-head'].on [data-testid='project-new-session']").click();
    await expect(ready(page).getByTestId("palette-detail")).toHaveText("Claude Code · in a terminal");
    await page.keyboard.press("Enter");
    await expect.poll(() => spawnCount(page)).toBe(1);
    expect((await spawns(page))[0].agent).toBe("claude-code");
    expect((await spawns(page))[0].instructions).toBeUndefined();

    await page.locator("[data-testid='project-head'].on [data-testid='project-new-session']").click();
    await change(page).click();
    await expect(entries(page)).toHaveCount(2);
    await expect(entries(page).filter({ hasText: "Build and review" })).toHaveCount(0);
    await expect(chosen(page)).toContainText("Claude Code");
    await page.keyboard.press("Enter");
    await expect.poll(() => spawnCount(page)).toBe(2);
    expect((await spawns(page))[1].agent).toBe("claude-code");
    expect((await spawns(page))[1].instructions).toBeUndefined();
  });

  test("offers no workflow where the project follows none", async ({ page }) => {
    await open(page, { open: [ONE], codex: "/usr/local/bin/codex", workflowElsewhere: true, agentsOff: true });
    await page.locator("[data-testid='project-head'].on [data-testid='project-new-session']").click();
    await change(page).click();
    await expect(entries(page)).toHaveCount(2);
    await expect(paletteChoice(page, "Claude Code")).toBeVisible();
    await expect(paletteChoice(page, "Codex")).toBeVisible();
    await expect(entries(page).filter({ hasText: "Build and review" })).toHaveCount(0);
  });

  test("puts the agent last started in the project under the defaults", async ({ page }) => {
    await open(page, { open: [ONE], codex: "/usr/local/bin/codex" });
    await askNew(page, "new session in");
    await askChange(page);
    await page.keyboard.press("ArrowDown");
    await page.keyboard.press("Enter");
    await expect.poll(() => spawnCount(page)).toBe(1);
    await askNew(page, "new session in");
    await expect(ready(page).getByTestId("palette-detail")).toHaveText("Codex · in a terminal");
    await askChange(page);
    await expect(chosen(page)).toContainText("Codex");
    await expect(chosen(page)).toContainText("last picked");
  });

  test("Escape closes it from any step and the keyboard goes back", async ({ page }) => {
    await open(page, { open: [ONE, TWO], codex: "/usr/local/bin/codex", noWorkflows: true });
    await startHere(page);
    await expect(page.getByTestId("status-bar")).toHaveAttribute("data-state", "running");
    await askNew(page);
    await page.keyboard.press("Enter");
    await expect(ready(page)).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("palette")).toHaveCount(0);
    await expect(page.getByTestId("status-bar")).toHaveAttribute("data-focus", "agent");
    expect(await spawnCount(page)).toBe(1);

    // The commands chord puts it away too, and go to switches it.
    await askNew(page);
    await page.keyboard.press(GOTO);
    await expect(page.getByTestId("palette")).toHaveAttribute("data-mode", "goto");
    await expect(page.getByTestId("palette-prefix")).toHaveCount(0);
    await askNew(page);
    await page.keyboard.press(COMMANDS);
    await expect(page.getByTestId("palette")).toHaveCount(0);
    await page.keyboard.type("z");
    await expect.poll(() => writtenTo(page, "pty-1")).toBe("z");
  });

  test("stays shut over a question and a dialog", async ({ page }) => {
    await open(page, { open: [ONE] });
    await page.keyboard.press(`${MOD}+,`);
    await expect(page.getByTestId("settings")).toBeFocused();
    await page.keyboard.press(GOTO);
    await page.keyboard.press(COMMANDS);
    await expect(page.getByTestId("palette")).toHaveCount(0);
    await expect(page.getByTestId("settings")).toBeFocused();
  });
});

test.describe("zoom", () => {
  const grid = terminalOf;
  const visibleKey = (page: Page) =>
    page.evaluate(
      () =>
        (document.querySelector("[data-testid='terminal']:not(.hidden)") as HTMLElement).dataset.session!,
    );

  test("draws the agent larger, tells the pty, and keeps the size with the session", async ({ page }) => {
    await open(page, { open: [ONE] });
    await running(page);
    const first = await visibleKey(page);
    const before = await grid(page, first);
    await page.keyboard.press(`${MOD}+=`);
    await page.keyboard.press(`${MOD}+=`);
    await expect.poll(async () => (await grid(page, first)).size).toBe(14);
    await expect(page.getByTestId("flash-readout")).toHaveText("14 px");
    const after = await grid(page, first);
    expect(after.cols).toBeLessThan(before.cols);
    await expect
      .poll(() => page.evaluate(() => window.__fake.resizes.at(-1)))
      .toMatchObject({ cols: after.cols, rows: after.rows });

    await startHere(page);
    await expect(rows(page)).toHaveCount(2);
    const second = await visibleKey(page);
    expect(second).not.toBe(first);
    await expect.poll(async () => (await grid(page, second)).size).toBe(12);
    await named(page, "session 1").click();
    await expect.poll(async () => (await grid(page, first)).size).toBe(14);

    await page.keyboard.press(`${MOD}+0`);
    await expect.poll(async () => (await grid(page, first)).size).toBe(12);
  });

  test("a zoom while the session is starting reaches the pty once, with the final grid", async ({ page }) => {
    await open(page, { open: [ONE], spawnDelay: 600 });
    await startHere(page);
    const key = await visibleKey(page);
    await page.keyboard.press(`${MOD}+=`);
    await page.keyboard.press(`${MOD}+=`);
    await expect.poll(async () => (await grid(page, key)).size).toBe(14);
    // Still starting: the pty had not been spawned when the zoom happened.
    expect(await spawnCount(page)).toBe(0);
    await expect(page.getByTestId("status-bar")).toHaveAttribute("data-state", "running");
    const final = await grid(page, key);
    await expect.poll(() => page.evaluate(() => window.__fake.resizes.length)).toBe(1);
    // Long enough for a second resize to show up; the test asserts none did.
    await page.waitForTimeout(300);
    const resizes = await page.evaluate(() => window.__fake.resizes);
    expect(resizes).toEqual([{ cols: final.cols, rows: final.rows }]);
    const spawned = (await spawns(page))[0];
    expect(spawned.cols).not.toBe(final.cols);
  });
});
