import { readFileSync } from "node:fs";
import { expect, type Page } from "@playwright/test";
import type { CloneJob, CloneSource, MachineChanges, MachineList, SessionHereRow, StartAnswer, StartEdit, StoredAccount } from "../../src/lib/core";
import { fakeIntegrated, type FakeIntegrated } from "../fakeIntegrated";
import { installNoopCore } from "./noopCore";

/**
 * A fake core, installed at the seam `src/lib/core.ts` already checks.
 *
 * Shared by the specs that need the app populated but are not about the core
 * itself: the layout and the file tree both want a repository to look at, and
 * neither wants to emulate Tauri's IPC to get one.
 */

export const PROJECT = "/home/ada/dev/demo";

export interface GitFixture {
  status: {
    path: string;
    status: string;
    add: number;
    del: number;
    binary: boolean;
  }[];
  files: string[];
}

/** Mirrors a repository mid-refactor: a rename in progress across three files. */
export const DEFAULT_FIXTURE: GitFixture = {
  status: [
    { path: "src/cache/mod.rs", status: "M", add: 18, del: 6, binary: false },
    { path: "src/lib.rs", status: "M", add: 2, del: 2, binary: false },
    { path: "src/token_cache.rs", status: "D", add: 0, del: 41, binary: false },
  ],
  files: [
    "Cargo.toml",
    "README.md",
    "docs/architecture.md",
    "docs/adapters.md",
    "src/adapter/acp.rs",
    "src/adapter/claude_code.rs",
    "src/adapter/mod.rs",
    "src/cache/eviction.rs",
    "src/cache/mod.rs",
    "src/cache/store.rs",
    "src/git/diff.rs",
    "src/git/status.rs",
    "src/git/watcher.rs",
    "src/lib.rs",
    "src/main.rs",
    "src/pty/env.rs",
    "src/pty/mod.rs",
    "tests/git_status.rs",
  ],
};

/** The workflow a fresh install has. */
export const BUILD_AND_REVIEW = {
  name: "Build and review",
  orchestrator: { agent: "claude-code", model: "fable" },
  steps: [
    {
      kind: "work",
      name: "Work",
      models: [{ agent: "claude-code", model: "sonnet" }],
      parallel: 1,
    },
    {
      kind: "review",
      name: "Review",
      models: [{ agent: "claude-code", model: "opus" }],
      reviewerApproves: true,
      orchestratorAgrees: true,
      backTo: "Work",
      limit: 3,
    },
  ],
};

/** The other workflow a fresh install has: one step of work, on any
    model, as many sessions at once as a session may run. */
export const DIRECT = {
  name: "Direct",
  orchestrator: { agent: "claude-code", model: "fable" },
  steps: [{ kind: "work", name: "Work", models: [], parallel: 8 }],
};

/** The `orchestrator` folder under the workbench's home, where the fake
    reports the past sessions a test gives it. */
export const ORCHESTRATOR_FOLDER = "/home/ada/.chord/orchestrator";

/** The `chats` folder under the workbench's home, where the fake runs every
    chat and reports the past chats a test gives it. */
export const CHATS_FOLDER = "/home/ada/.chord/chats";

/** A settings file with no workflows at all, for tests of starting and
    directing sessions as a session with none does. */
export const NO_WORKFLOW = {
  workflows: { list: [], default: null, overrides: {} },
};

/** A settings file whose new sessions follow the workflow a fresh install
    has, turned on, with agents and teams off: they are offered in place of
    workflows while they are on. */
export const WITH_WORKFLOW = {
  agentsOn: false,
  workflows: { list: [BUILD_AND_REVIEW], default: "Build and review", overrides: {} },
};

/** Where the fake keeps the settings file the core would keep, in the
    page's storage so a reload finds it the way a restart finds the file. */
export const SETTINGS_FILE = "fake.settings";

/** Where the app serves frames' documents on Windows, the form the fake
    core gives. */
export const FRAME_ROOT = "http://chord-page.localhost/frame/";

/** The policy the app holds every frame's document to, from the file the
    app reads it from, with the scheme as Windows takes it. */
export const FRAME_POLICY = readFileSync(new URL("../../src-tauri/frame-policy.txt", import.meta.url), "utf8")
  .split("\n")
  .filter((line) => line.trim() !== "")
  .map((line) => line.replaceAll("PAGES", "http://chord-page.localhost"))
  .join("; ");

/** The policy a frame is held to, with the script files of a drawing
    loaded anyhow, as the app adds them. */
const framePolicy = (scripts: string[]) =>
  scripts.length === 0
    ? FRAME_POLICY
    : FRAME_POLICY.replace(
        "script-src 'unsafe-inline' 'unsafe-eval'",
        `script-src 'unsafe-inline' 'unsafe-eval' ${scripts.join(" ")}`,
      );

/** What the app answers a frame with whose document it no longer keeps. */
const FRAME_GONE = `<!doctype html><script>parent.postMessage({workbenchFrameGone:location.href},"*")</script>`;
const FRAME_GONE_POLICY = "default-src 'none'; script-src 'unsafe-inline'; sandbox allow-scripts";
/** Where the fake keeps the user's stylesheet the same way. */
export const STYLES_FILE = "fake.userStyles";
/** Where the fake keeps the core's session store the same way. */
export const SESSION_STORE_FILE = "fake.sessions";

/** The container of the Nth session of a project, whatever it reads as,
    by the number it carries for tests: a row with no name reads "New
    session". The number counts within a project, so with two projects
    open the project's path picks its section. The container carries the
    `on` class. */
export const sessionBox = (page: Page, number: number, project?: string) =>
  (project === undefined
    ? page
    : page.getByTestId("project-section").filter({ has: page.locator(`[data-row='project:${project}']`) })
  ).locator(`[data-row^='session:'][data-ordinal='${number}']`);

/** The row button of the Nth session of a project. */
export const sessionRowOf = (page: Page, number: number, project?: string) =>
  sessionBox(page, number, project).getByTestId("session-row");

/** Starts one session the other way from the defaults, alone, through the
    palette's command for it: an integrated one where sessions run in a
    terminal, a terminal one where they run integrated. */
async function startTheOtherWay(page: Page, command: string) {
  // The chord is heard once the app has mounted, so it is pressed until the
  // palette is up on the command.
  await expect(async () => {
    if ((await page.getByTestId("palette").count()) === 0) await page.keyboard.press("ControlOrMeta+Shift+P");
    await page.keyboard.press("ControlOrMeta+a");
    await page.keyboard.type(command);
    await expect(page.getByTestId("palette-row").first()).toContainText(command, { timeout: 1000 });
  }).toPass();
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("palette")).toHaveCount(0);
}
export const startIntegrated = (page: Page) => startTheOtherWay(page, "New session in Chord");
export const startTerminal = (page: Page) => startTheOtherWay(page, "New session in a terminal");

/** Starts a session on the defaults a new session offers: asking for one
    opens the palette on its "New session" row, and a click on the row starts
    it. Call it right after the click that asks. */
export async function startNew(page: Page) {
  const row = page.locator("[data-testid='palette-row'][data-kind='ready']");
  await row.click();
  await expect(page.getByTestId("palette")).toHaveCount(0);
}

/** Tells the window where a machine's connection stands, as the app does
    when it drops, retries, is let go of or comes back. */
export async function tellRemote(page: Page, state: Record<string, unknown>) {
  await page.evaluate((news) => {
    (window as unknown as { __remoteState: (news: unknown) => void }).__remoteState(news);
  }, state);
}

/** The connection to a machine dropped: the first try is under way. */
export const dropped = (host: string, more: Record<string, unknown> = {}) => ({
  host,
  state: "reconnecting",
  kept: true,
  tries: 0,
  trying: true,
  nextIn: null,
  offline: false,
  ...more,
});

/** Tells the window what an opening of a machine heard of its daemon, as
    the app does on each hello, accepted or refused. */
export async function tellDaemon(page: Page, seen: Record<string, unknown>) {
  await page.evaluate((heard) => {
    (window as unknown as { __remoteDaemon: (seen: unknown) => void }).__remoteDaemon(heard);
  }, daemonSeen(seen));
}

/** What a hello heard: a daemon at a version, with what waits there and
    which side it refused, if any. */
export const daemonSeen = (seen: Record<string, unknown>) => ({
  version: "1.0.0-test",
  waiting: null,
  installed: null,
  refused: null,
  running: null,
  at: Date.now(),
  ...seen,
});

/** What the window asked of the machines: retry, disconnect, stop,
    restart, retire. */
export const remoteCalls = (page: Page) =>
  page.evaluate(() => (window as unknown as { __remoteCalls?: string[] }).__remoteCalls ?? []);

/** The row of a palette step that offers choices, by its label. */
export const paletteChoice = (page: Page, label: string) =>
  page
    .locator("[data-testid='palette-row']")
    .filter({ has: page.locator("[data-testid='palette-label']", { hasText: new RegExp(`^${label}$`) }) });

/** Opens every folder of a tree of `paths` as if each had been opened by
    hand, kept for the project, and loads the page again on them. `first`
    is a folder row on screen, clicked once for the project's folds to be
    kept. */
export async function openEveryFolder(page: Page, paths: string[], first: string) {
  await page.locator(`[data-testid='file-tree'] [id='tree-${first}']`).click();
  const folders = new Set<string>();
  for (const path of paths)
    for (let cut = path.indexOf("/"); cut !== -1; cut = path.indexOf("/", cut + 1))
      folders.add(path.slice(0, cut));
  await page.evaluate((open) => {
    const project = Object.keys(JSON.parse(localStorage.getItem("chord.folds")!))[0];
    localStorage.setItem("chord.folds", JSON.stringify({ [project]: { open, closed: [], missing: {} } }));
  }, [...folders]);
  await page.reload();
}

/** Scrolls the file tree until the row named `name` is drawn. */
export async function scrollToRow(page: Page, name: string) {
  const tree = page.locator("[data-testid='file-tree']");
  const named = tree.getByText(name, { exact: true });
  await tree.evaluate((element) => (element.scrollTop = 0));
  // Each step, a view at a time, waits for the rows the scroll brings into
  // view to be drawn before looking for the row among them.
  const views = await tree.evaluate((element) => Math.ceil(element.scrollHeight / element.clientHeight));
  for (let step = 0; step <= views && (await named.count()) === 0; step++) {
    const moved = await tree.evaluate(
      (element) =>
        new Promise<boolean>((done) => {
          const before = element.scrollTop;
          element.scrollTop += element.clientHeight;
          const moved = element.scrollTop !== before;
          requestAnimationFrame(() => requestAnimationFrame(() => done(moved)));
        }),
    );
    if (!moved) break;
  }
  await named.scrollIntoViewIfNeeded();
}

/** Starts a session on answers other than the defaults: Change lists the
    questions in steps, and each label is the row picked in turn, the last
    one starting the session. Call it right after the click that asks. */
export async function startWith(page: Page, ...labels: string[]) {
  await page.locator("[data-testid='palette-row'][data-kind='change']").click();
  for (const label of labels) await paletteChoice(page, label).click();
  await expect(page.getByTestId("palette")).toHaveCount(0);
}

/** Puts the pointer on the conversation, off the composer's chip row. A
    chip at its default shows only while the pointer or the keyboard is in
    the row, and a pick by the pointer leaves it where the menu was, above
    the row: whether the browser has noticed the pointer left with the menu
    is up to its next hover update, so a test reading a chip at its default
    after such a pick moves the pointer first. */
export async function leaveRow(page: Page) {
  await page.getByRole("log", { name: "The conversation" }).hover();
}

/** Brings a setting's chip up from behind the composer's plus, by the name
    the plus lists it under; its menu opens with it. */
export async function fromPlus(page: Page, name: string) {
  await page.locator("[data-testid='more-chip']:visible").click();
  await page.getByTestId("more-option").filter({ hasText: name }).click();
}

/** How wide the folded sessions column is where the page runs: wider on
    macOS, where it holds the window's buttons, and in each look its own. */
export async function foldedWidth(page: Page): Promise<number> {
  return page
    .locator(".frame")
    .evaluate((frame) => parseFloat(getComputedStyle(frame).getPropertyValue("--folded")));
}

/** Makes the pages loaded from here on take themselves for Linux, where the
    app draws the window's own buttons. The app's chords there are Ctrl's, so
    such a page is sent `Control`, whatever the machine running the test. */
export async function asLinux(page: Page) {
  await page.addInitScript(() => Object.defineProperty(Navigator.prototype, "platform", { get: () => "Linux x86_64" }));
}

/** Waits until the columns and the terminal panel are at rest: none waits
    to move or is on its way, so each has the size the layout asks for, and
    the grid reads the same two frames apart, so a new window size has been
    taken in too. A test that measures the panes after a change reads them
    after this, once the change has been asked for. */
export async function columnsAtRest(page: Page) {
  await expect(page.getByTestId("shell")).not.toHaveAttribute("data-moving");
  await expect
    .poll(() =>
      page.evaluate(
        () =>
          new Promise<boolean>((resolve) => {
            const shell = document.querySelector("[data-testid='shell']")!;
            const read = () => getComputedStyle(shell).gridTemplateColumns;
            const first = read();
            requestAnimationFrame(() => requestAnimationFrame(() => resolve(read() === first)));
          }),
      ),
    )
    .toBe(true);
}

/** Waits until the window's background is drawn at rest: every gradient
    at full size and decoded, so its pixels no longer change on their own.
    A test that compares a background's pixels reads them after this. The
    window must have a background. */
export async function backgroundAtRest(page: Page) {
  await expect(page.locator(":root")).toHaveAttribute("data-background-rested", "");
}

/** The pages that serve frames' documents already: a test may install the
    fake core on a page more than once. */
/** Each page's frame documents, by token. */
const framed = new WeakMap<Page, Map<string, { html: string; scripts: string[] }>>();

/** Lets every frame document the fake keeps for `page` go, as the app does
    with the oldest once it keeps too many. */
export function forgetFrameDocuments(page: Page) {
  framed.get(page)?.clear();
}

export async function installFakeCore(
  page: Page,
  options: {
    open?: string[];
    keepWorkspace?: boolean;
    opened?: string[];
    fixture?: GitFixture;
    /** A settings file already on the machine. */
    settings?: Record<string, unknown>;
    /** A stylesheet of the user's already on the machine. */
    styles?: string;
    /** The agents the machine has, Claude Code alone unless said. */
    agents?: string[];
    accountHomes?: boolean;
    /** The agents the core can drive in messages, Claude Code alone unless
        said. */
    integrable?: string[];
    /** Keeps the integrated sessions across a reload, as the core does. */
    keepIntegrated?: boolean;
    /** The mode the user's own agent settings start an integrated session
        in when the start names none. */
    policies?: import("../fakeIntegrated").FakeIntegratedOptions["policies"];
    defaultMode?: string;
    /** Past sessions the core reports for the first project, each Claude
        Code's unless it names another agent, and from the agent's own
        directory unless it names an account's. */
    transcripts?: {
      id: string;
      modified: number;
      size: number;
      title: string | null;
      configDir?: string;
      agent?: string;
      cwd?: string | null;
    }[];
    /** The project in front when the window last closed; the first open
        one unless said. */
    active?: string;
    /** How long ago the user last used each project, in milliseconds. A
        project left out was used a moment ago, unless none is given. */
    used?: Record<string, number>;
    /** Projects whose description waits until the test answers for them
        with `__describe(path)`, as a machine that is slow to answer does. */
    held?: string[];
    /** Past sessions the core reports for the `orchestrator` folder under
        the workbench's home, as for the first project. With none the folder
        is not there. */
    orchestratorTranscripts?: {
      id: string;
      modified: number;
      size: number;
      title: string | null;
      configDir?: string;
      agent?: string;
      cwd?: string | null;
    }[];
    /** The files in the `chats` folder the core says the workbench did
        not write. */
    chatsForeign?: string[];
    /** Why the core cannot use the `chats` folder, when it cannot. */
    chatsError?: string;
    /** Past chats the core reports for the `chats` folder, as for the
        first project. */
    chatTranscripts?: {
      id: string;
      modified: number;
      size: number;
      title: string | null;
      configDir?: string;
      agent?: string;
      cwd?: string | null;
    }[];
    /** Project sync identities by path: `{ identity, identityWhy }`. Paths
        omitted default to `{ remote: "github.com/example/<name>" }`. */
    projectIdentities?: Record<
      string,
      {
        identity: { remote: string; subpath?: string | null } | null;
        identityWhy?: "noRemote" | "multipleRemotes" | "localRemote" | "unsupportedPath" | "unsupportedRemotePath" | null;
        isGit?: boolean;
      }
    >;
  } = {},
) {
  // Frames' documents, served as the app serves them: from an address of
  // their own, so a frame takes no policy from the window. A spec that
  // routes these addresses itself falls back to this for a frame's.
  if (!framed.has(page)) {
    const frames = new Map<string, { html: string; scripts: string[] }>();
    framed.set(page, frames);
    // A spec may hand a document with no scripts: it then runs none from files.
    await page.exposeBinding("__frameDocument", (_source, id: string, html: string, scripts: string[] = []) => {
      frames.set(id, { html, scripts });
    });
    await page.route(`${FRAME_ROOT}*`, (route) => {
      const kept = frames.get(route.request().url().slice(FRAME_ROOT.length));
      return kept === undefined
        ? route.fulfill({
            status: 404,
            contentType: "text/html; charset=utf-8",
            headers: { "Content-Security-Policy": FRAME_GONE_POLICY },
            body: FRAME_GONE,
          })
        : route.fulfill({
            contentType: "text/html; charset=utf-8",
            headers: { "Content-Security-Policy": framePolicy(kept.scripts) },
            body: kept.html,
          });
    });
  }

  await installNoopCore(page);
  await page.addInitScript(
    ({ open, keepWorkspace, opened, fixture, settings, settingsFile, styles, stylesFile, sessionStoreFile, transcripts, agents, integrable, active, used, held, buildAndReview, direct, orchestratorFolder, orchestratorTranscripts, chatsFolder, chatsForeign, chatsError, chatTranscripts, projectIdentities, accountHomes }) => {
      const state = { fixture, changed: null as unknown, opened };
      (window as unknown as Record<string, unknown>).__fixture = state;
      const hostFromProject = (project: string): string | null => /^chord:\/\/[^/#]*/.exec(project)?.[0] ?? null;
      // A pty on another machine is named with its host, as the app names
      // it.
      const ptyOn = (project: string | undefined, id: string) => {
        const host = hostFromProject(project ?? "");
        return host === null ? id : `${host}#${id}`;
      };
      // A pty on another machine is kept there, past a reload.
      const keepRemote = (id: string) => {
        if (!id.startsWith("chord://")) return;
        const kept: string[] = JSON.parse(localStorage.getItem("fake.remotePtys") ?? "[]");
        localStorage.setItem("fake.remotePtys", JSON.stringify([...kept, id]));
      };
      const heldRows = () => (window as unknown as { __heldRows?: SessionHereRow[] }).__heldRows;
      const guardTerminal = (token?: string) => {
        if (!token) return;
        const held = heldRows()?.find(row => row.terminal && row.token === token);
        if (held?.run) throw new Error("session already running: " + held.run.split("#").at(-1));
      };
      const remoteCalls = () =>
        ((window as unknown as { __remoteCalls?: string[] }).__remoteCalls ??= []);
      const cloneJobs = (): CloneJob[] => JSON.parse(sessionStorage.getItem("fake.jobs") ?? "[]");
      let progress: ((job: CloneJob) => void) | undefined;
      const sendClone = (job: CloneJob) => {
        sessionStorage.setItem("fake.jobs", JSON.stringify([...cloneJobs().filter(old => old.id !== job.id), job]));
        progress?.(job);
        return job;
      };
      (window as unknown as { __clone: typeof sendClone }).__clone = sendClone;
      const addressOf = (text: string) => {
        const ssh = text.startsWith("git@github.com:");
        const path = text.replace(/^(?:https:\/\/github\.com\/|git@github\.com:)/, "").replace(/\.git$/, "");
        if (!/^[\w.-]+\/[\w.-]+$/.test(path)) throw new Error("Invalid address");
        return { host: "github.com", path, remote: "github.com/" + path,
          ssh: ssh ? text : "git@github.com:" + path, https: "https://github.com/" + path, first: ssh ? "ssh" : null };
      };
      const relayOfOpen = () => {
        const ids = [...new Set(open.flatMap((path) => hostFromProject(path)?.slice("chord://".length) ?? []))];
        return {
          relay: { state: ids.length === 0 ? "off" : "connected" },
          machines: ids.map((id) => ({
            device: `d-${id}`,
            machine: id,
            name: id,
            platform: "linux",
            state: "online",
            choosable: true,
            canCreateProject: true,
            chordVersion: "1.0.0",
            lastSeen: Math.floor(Date.now() / 1000),
          })),
        };
      };
      const relayRead = (): ReturnType<typeof relayOfOpen> => {
        const put = localStorage.getItem("fake.relay");
        return put === null ? relayOfOpen() : JSON.parse(put);
      };
      let listSeq = 0;
      function changeMark(project: string, token: string, unread: boolean, turn: number | null = null) {
        const machines = machineLists();
        const host = hostFromProject(project);
        const row = machines.find(m => host === 'chord://' + m.machine)?.rows.find(r => r.token === token);
        if (!row || (turn !== null && (row.lastTurn ?? 0) > turn)) return;
        row.unread = unread;
        (window as unknown as { __setMachineLists?: (next: MachineList[]) => void }).__setMachineLists?.(machines);
      }
      const machineLists = (): MachineList[] => JSON.parse(localStorage.getItem("fake.machineLists") ?? "[]");
      const remoteState = () =>
        (window as unknown as { __remoteState?: (state: unknown) => void }).__remoteState;
      // The machines away, as `fake.remoteStates` holds them across a
      // reload and as the window was told since: what the window asks of
      // one fails as the app's would, saying it is reconnecting.
      type Standing = { host: string; state: string };
      const standings = (): Standing[] => JSON.parse(localStorage.getItem("fake.remoteStates") ?? "[]");
      const stood = (news: Standing) => {
        const others = standings().filter((one) => one.host !== news.host);
        localStorage.setItem("fake.remoteStates", JSON.stringify(news.state === "connected" ? others : [...others, news]));
      };
      const awayHost = (): string | null => standings()[0]?.host ?? null;
      // A machine in `fake.unreachable` is out of reach as the app starts,
      // and the app knows nothing of it: the first call to it fails, and the app tells the window it is reconnecting, as `Remotes`
      // does once a first opening fails.
      const unreachable = (): string | null => {
        const host = localStorage.getItem("fake.unreachable");
        if (host === null || awayHost() === host) return null;
        const news = { host, state: "reconnecting", kept: true, tries: 1, trying: false, nextIn: 2000, offline: false, reason: "the relay could not reach it" };
        const tell = () => {
          const heard = remoteState();
          if (heard === undefined) setTimeout(tell, 20);
          else heard(news);
        };
        tell();
        return news.reason;
      };

      if (!keepWorkspace || localStorage.getItem("chord.workspace") === null) {
        if (open.length > 0) {
          localStorage.setItem("chord.workspace", JSON.stringify({ open, active: active ?? open[0] }));
        } else {
          localStorage.removeItem("chord.workspace");
        }
      }
      // The projects on record were in use a moment ago, so none of them
      // starts folded under Inactive unless a test says when it was used.
      if (localStorage.getItem("chord.used") === null) {
        const ago = (path: string) => (used === null ? 0 : (used[path] ?? null));
        localStorage.setItem(
          "chord.used",
          JSON.stringify(
            Object.fromEntries(
              open
                .filter((path) => ago(path) !== null)
                .map((path) => [path, Date.now() - ago(path)!]),
            ),
          ),
        );
      }
      const answers = new Map<string, () => void>();
      (window as unknown as Record<string, unknown>).__describing = (path: string) => answers.has(path);
      (window as unknown as Record<string, unknown>).__describe = (path: string) => {
        answers.get(path)?.();
        answers.delete(path);
      };
      // A workspace on record with no hooks choice reads as a setup from
      // before the choice, which is told about hooks once: taken as read
      // here, unless a test or the app has said, so the word does not sit
      // over the agent pane in every test.
      if (localStorage.getItem("chord.notices") === null) {
        localStorage.setItem(
          "chord.notices",
          JSON.stringify({ hooks: "dismissed" }),
        );
      }

      // Past a reload, numbering goes on after the ptys still kept on
      // other machines, so none is named twice.
      let ptyCount = Math.max(
        0,
        ...(JSON.parse(localStorage.getItem("fake.remotePtys") ?? "[]") as string[]).map((id) => Number(id.split("pty-")[1]) || 0),
      );
      // The agents spawned in a pty, which a kill ends as the core says it
      // does: once the process has gone, through onSessionEnded.
      const agentPtys = new Set<string>();
      const endedHandlers = new Set<(event: { id: string; code: number | null; clean: boolean }) => void>();
      const quitPresses = new Map<string, number>();
      // An agent's process goes, and says so once it has.
      const endAgent = (id: string) => {
        if (!agentPtys.delete(id)) return;
        setTimeout(() => {
          for (const handler of endedHandlers) handler({ id, code: 0, clean: true });
        }, 0);
      };

      // The past sessions the core finds in a folder: the test's for the
      // first project, the orchestrator folder and the chats folder, none
      // elsewhere. A test adds to the first project's in `__transcripts`,
      // as an agent writing a new one does.
      (window as unknown as { __transcripts?: typeof transcripts }).__transcripts = transcripts;
      const pastIn = (project: string) =>
        project === open[0]
          ? transcripts
          : project === orchestratorFolder
            ? orchestratorTranscripts
            : project === chatsFolder
              ? chatTranscripts
              : // Any other project's, as a test puts them in `fake.past`
                // by its path, such as a project on another machine.
                ((JSON.parse(localStorage.getItem("fake.past") ?? "{}") as Record<string, typeof transcripts>)[project] ?? []);

      // The core's side of leaving with unsaved edits: what the window last
      // said, and the questions asked. A test quits through `__quit` and
      // picks a menu item through `__menuAction`.
      const leave = {
        unsaved: false,
        running: false,
        allowed: false,
        asked: 0,
        heard: 0,
        handler: null as ((ask: { kind: string; generation: number }) => void) | null,
      };
      const askToLeave = (kind: "window" | "quit") => {
        leave.asked += 1;
        leave.handler?.({ kind, generation: leave.asked });
      };
      (window as unknown as Record<string, unknown>).__quit = () => {
        const w = window as unknown as { __windowControls?: string[] };
        if ((leave.unsaved || leave.running) && !leave.allowed) askToLeave("quit");
        else (w.__windowControls ??= []).push("quit");
      };
      (window as unknown as Record<string, unknown>).__leave = leave;

      // The working tree's text by path, for the files the editor has
      // written; any other listed file reads as the viewer shows it.
      const disk = new Map<string, string>();
      const gone = new Set<string>();
      // What the core refuses: a read-only file, anything in .git, a folder
      // holding another repository; and a file that became binary.
      const readOnly = new Set<string>();
      const nested = new Set<string>();
      const binaryNow = new Set<string>();
      const inGit = (path: string) => path === ".git" || path.startsWith(".git/");
      const holdsRepository = (path: string) =>
        [...nested].some((repo) => repo === path || repo.startsWith(`${path}/`));
      (window as unknown as Record<string, unknown>).__refusals = { readOnly, nested, binaryNow };
      const listedPaths = () => [
        ...new Set([
          ...state.fixture.files,
          ...state.fixture.status.filter((f) => f.status !== "D").map((f) => f.path),
        ]),
      ].filter((path) => !gone.has(path));
      const textOf = (file: string): string | undefined => {
        if (gone.has(file)) return undefined;
        const written = disk.get(file);
        if (written !== undefined) return written;
        if (!listedPaths().includes(file)) return undefined;
        return `use std::collections::HashMap;\n\n// ${file}\n`;
      };
      // A stamp names exact content: FNV-1a over the text, and its length.
      const stampOf = (text: string) => {
        let hash = 0x811c9dc5;
        for (let i = 0; i < text.length; i++) {
          hash ^= text.charCodeAt(i);
          hash = Math.imul(hash, 0x01000193) >>> 0;
        }
        return `${hash.toString(16)}-${text.length}`;
      };
      const writeFile = (file: string, text: string) => {
        gone.delete(file);
        disk.set(file, text);
        if (!state.fixture.files.includes(file)) {
          state.fixture.files = [...state.fixture.files, file].sort();
          if (!state.fixture.status.some((f) => f.path === file))
            state.fixture.status = [
              ...state.fixture.status,
              { path: file, status: "A", add: text.split("\n").length, del: 0, binary: false },
            ];
        }
      };
      const removeFile = (file: string) => {
        disk.delete(file);
        gone.add(file);
        state.fixture.files = state.fixture.files.filter((path) => path !== file);
        state.fixture.status = state.fixture.status.filter((f) => f.path !== file);
      };
      // The watcher noticing: the tree is read again a moment later.
      const treeMoved = () => {
        const w = window as unknown as { __gitChanged?: (root: string) => void };
        setTimeout(() => w.__gitChanged?.(open[0] ?? ""), 20);
      };
      // A test changes a file behind the editor's back, as the agent would:
      // the core sees it on disk and says so, and the watcher fires.
      (window as unknown as Record<string, unknown>).__disk = {
        write: (file: string, text: string) => {
          writeFile(file, text);
          const w = window as unknown as {
            __shownChanged?: (files: string[]) => void;
          };
          w.__shownChanged?.([`${open[0]}/${file}`]);
          treeMoved();
        },
        read: (file: string) => textOf(file) ?? null,
        stamp: (file: string) => {
          const text = textOf(file);
          return text === undefined ? null : stampOf(text);
        },
      };

      // Installed by the script after this one, read once the window runs.
      const integrated = () =>
        (window as unknown as { __integrated: FakeIntegrated }).__integrated;

      // The token each session's tools name it by, by the agent's id for
      // it: what the window gave the session as it started. A call a test
      // makes as a session, by its id, reaches the window as that
      // session's tools make it, by its token.
      const tokens: Record<string, string> = {};

      // Forks that have said nothing yet, by their run, with where they came
      // from: the core keeps one in the session store with its first
      // message, command or review.
      const unsaidForks = new Map<
        string,
        { project: string; id: string; from: string; message: string | null; at: number }
      >();
      const forkSaid = (run: string) => {
        const fork = unsaidForks.get(run);
        if (fork === undefined) return;
        unsaidForks.delete(run);
        const res = readSessionStore(fork.project);
        if (!res.found || res.unreadable) return;
        const data = res.data as ReturnType<typeof emptySessions> & { forks?: Record<string, unknown> };
        data.forks = {
          ...data.forks,
          [fork.id]: { from: fork.from, at: fork.at, ...(fork.message === null ? {} : { message: fork.message }) },
        };
        data.revision = (data.revision ?? 0) + 1;
        localStorage.setItem(sessionKeyFor(fork.project), JSON.stringify(data));
        emitSessionStore(fork.project, data);
      };
      const named = <T extends { session?: string | null }>(request: T): T =>
        typeof request.session === "string" && tokens[request.session] !== undefined
          ? { ...request, session: tokens[request.session] }
          : request;

      // The secrets the core holds, by session token then name, as the
      // real core keeps them in memory; the asks that wait, by id; and the
      // window's handlers, which a test reaches through the functions set
      // on the window below.
      const secretValues: Record<string, Record<string, string>> = {};
      const secretAsks = new Map<string, { session: string; name: string }>();
      let secretsChangedTo: ((change: { session: string; names: string[] }) => void) | null = null;
      let secretCancelTo: ((request: { id: string }) => void) | null = null;
      // A session by its token, from the id a test knows it by: a
      // terminal's, or an integrated session's as it was started.
      const secretToken = (session: string): string => {
        if (tokens[session] !== undefined) return tokens[session];
        const started = integrated()
          ?.calls.filter((call) => call.method === "start" && call.id === session)
          .at(-1) as { options?: { token?: string } } | undefined;
        return started?.options?.token ?? session;
      };
      const secretsTell = (session: string) =>
        secretsChangedTo?.({ session, names: Object.keys(secretValues[session] ?? {}).sort() });
      // A test makes a session hold a value as a give would, by the
      // session's id or token; `untold` leaves the window unaware, as
      // when it missed the change.
      (window as unknown as Record<string, unknown>).__secretHold = (
        session: string,
        name: string,
        value: string,
        untold = false,
      ) => {
        const token = secretToken(session);
        (secretValues[token] ??= {})[name] = value;
        if (!untold) secretsTell(token);
      };

      // The embedded browser's tabs, kept the way the Rust model keeps
      // them: ids from 1, never reused; every tab has an owner, each owner
      // has its own tab in front; opening puts the new tab in front for its
      // owner, and closing the front tab brings the owner's right
      // neighbour forward, else its left.
      type FakeOwner =
        | { kind: "session"; key: string }
        | { kind: "project"; path: string };
      type FakeBrowserTab = {
        id: number;
        url: string;
        title: string;
        home: string | null;
        opener: { kind: "user" } | { kind: "agent" };
        owner: FakeOwner;
        front: boolean;
        loading: boolean;
        canGoBack: boolean;
        canGoForward: boolean;
        error: string | null;
      };

      const ownerKey = (owner: FakeOwner) =>
        owner.kind === "session" ? `s:${owner.key}` : `p:${owner.path}`;

      const browserState = {
        tabs: [] as FakeBrowserTab[],
        shown: null as FakeOwner | null,
        fronts: new Map<string, number>(),
        nextId: 1,
        // Per-tab back/forward stack: the urls visited, and where in them
        // the tab now stands.
        histories: new Map<number, { stack: string[]; index: number }>(),
        revision: 0,
      };

      const activeBrowserTab = (): number | null =>
        browserState.shown === null
          ? null
          : (browserState.fronts.get(ownerKey(browserState.shown)) ?? null);

      const browserSnapshot = () => ({
        revision: ++browserState.revision,
        tabs: browserState.tabs.map((tab) => ({
          ...tab,
          front: browserState.fronts.get(ownerKey(tab.owner)) === tab.id,
        })),
        owner: browserState.shown,
        active: activeBrowserTab(),
      });

      // The tab in front among an owner's after one of its tabs went:
      // the right neighbour among its own, else the left.
      const refront = (owner: FakeOwner, index: number) => {
        const own = (tab: FakeBrowserTab) =>
          ownerKey(tab.owner) === ownerKey(owner);
        const next =
          browserState.tabs.slice(index).find(own) ??
          browserState.tabs.slice(0, index).reverse().find(own);
        if (next) browserState.fronts.set(ownerKey(owner), next.id);
        else browserState.fronts.delete(ownerKey(owner));
      };

      const emitBrowserTabs = () => {
        const w = window as unknown as {
          __browserTabs?: (snapshot: unknown) => void;
        };
        w.__browserTabs?.(browserSnapshot());
      };

      // The tab a page-tool call names, or the active one for null.
      const resolveFakeTab = (id: number | null): FakeBrowserTab | undefined =>
        id === null
          ? browserState.tabs.find((tab) => tab.id === activeBrowserTab())
          : browserState.tabs.find((tab) => tab.id === id);

      const hostOf = (url: string) => {
        try {
          return new URL(url).hostname;
        } catch {
          return url;
        }
      };

      // The scheme `input` names, if it names one at all: a colon followed
      // by digits and the end of the authority is a port, not a scheme.
      const explicitScheme = (input: string): string | null => {
        const slashes = input.indexOf("://");
        if (slashes !== -1) return input.slice(0, slashes);
        const colon = input.indexOf(":");
        if (colon === -1) return null;
        const after = input.slice(colon + 1);
        const digits = after.match(/^\d*/)![0];
        if (digits.length > 0) {
          const rest = after.slice(digits.length);
          if (rest === "" || /^[/?#]/.test(rest)) return null;
        }
        return input.slice(0, colon);
      };

      // `http` or `https` for a scheme-less address, by what its host looks
      // like: localhost, an IPv4 address, or a single name with a port get
      // plain http, and anything else with a dot gets https.
      const classifyHost = (input: string): string => {
        const authorityEnd = input.search(/[/?#]/);
        const authority = authorityEnd === -1 ? input : input.slice(0, authorityEnd);
        if (authority === "") throw new Error("not an address");
        const port = authority.match(/^(.+):(\d+)$/);
        const host = port ? port[1] : authority;
        const hasPort = port !== null;
        if (host === "") throw new Error("not an address");
        const isIPv4 = /^\d{1,3}\.\d{1,3}\.\d{1,3}\.\d{1,3}$/.test(host);
        const local = host.toLowerCase() === "localhost" || isIPv4;
        if (local || (hasPort && !host.includes("."))) return "http";
        if (host.includes(".")) return "https";
        throw new Error("not an address");
      };

      // The same address rules the core applies, in a simplified form: no
      // search fallback, no scheme reads as http or https by the host's
      // shape, and anything else is refused with the reason to show.
      const normalizeBrowserAddress = (input: string): string => {
        const trimmed = input.trim();
        if (trimmed === "") throw new Error("enter an address");
        if (/\s/.test(trimmed)) throw new Error("not an address");
        const named = explicitScheme(trimmed);
        const scheme = named ?? classifyHost(trimmed);
        if (scheme.toLowerCase() !== "http" && scheme.toLowerCase() !== "https") {
          throw new Error("only http and https addresses open here");
        }
        const candidate = named !== null ? trimmed : `${scheme}://${trimmed}`;
        return new URL(candidate).href;
      };

      // A finished navigation: the url lands at once, the title becomes its
      // host, and the tab's history stack gains an entry, dropping whatever
      // was ahead of it.
      const browserNavigated = (tab: FakeBrowserTab, url: string) => {
        const history = browserState.histories.get(tab.id) ?? {
          stack: [],
          index: -1,
        };
        history.stack = history.stack.slice(0, history.index + 1);
        history.stack.push(url);
        history.index = history.stack.length - 1;
        browserState.histories.set(tab.id, history);
        tab.url = url;
        tab.title = hostOf(url);
        tab.loading = false;
        tab.error = null;
        tab.canGoBack = history.index > 0;
        tab.canGoForward = false;
      };

      type FakeSource = {
        id: string;
        kind: string;
        location: string;
        reference: string | null;
        commit: string | null;
        newer: string | null;
        error: string | null;
        known: boolean;
        plugins: Record<string, unknown>[];
      };

      /** A plugin the shipped list names and nothing has been fetched for:
          the name and the line, and nothing else. */
      const listed = (name: string, description: string) => ({
        name,
        path: "",
        description,
        version: "",
        run: [] as string[],
        build: [] as string[],
        tools: [] as string[],
        sections: [] as string[],
        commands: [] as string[],
        palette: [] as string[],
        view: null,
        enabled: false,
        state: "off",
        detail: null,
        hello: null,
      });

      /** The source the shipped list offers, as it stands unfetched. */
      const offered = (): FakeSource => ({
        id: "known-elva-labs",
        kind: "git",
        location: "https://github.com/elva-labs/chord-plugins",
        reference: "main",
        commit: null,
        newer: null,
        error: null,
        known: true,
        plugins: [
          listed(
            "todos",
            "The TODOs in the code, and notes to self, per project.",
          ),
          listed(
            "git",
            "The branch, what changed, the stashes and a graph of the log.",
          ),
        ],
      });

      const sources = (): FakeSource[] => {
        const w = window as unknown as { __pluginSources?: FakeSource[] };
        return (w.__pluginSources ??= [offered()]);
      };

      // The settings file, as the core keeps it: absent until the window
      // hands over its own copy or a change is made, checked the way the
      // core checks a change, and announced to the window on every change.
      if (settings !== null && localStorage.getItem(settingsFile) === null) {
        localStorage.setItem(settingsFile, JSON.stringify(settings));
      }
      if (styles !== null && localStorage.getItem(stylesFile) === null) {
        localStorage.setItem(stylesFile, styles);
      }
      const emptySessions = () => ({
        version: 1,
        revision: 0,
        mine: {} as Record<string, string[]>,
        names: {} as Record<string, string>,
        ownNames: [] as string[],
        placeholderNames: [] as string[],
        tokens: {} as Record<string, { token: string; project: string; team?: string }>,
        versions: {} as Record<string, number>,
        tokenVersions: {} as Record<string, number>,
        quarantined: [] as string[],
        tombstones: {} as Record<string, Record<string, number>>,
        goalChecks: {} as Record<string, Record<string, unknown>[]>,
        desktop: undefined as unknown,
        continuations: {} as Record<string, { from: string | null; back: string | null; took: string | null }>,
      });
      const versionOf = (data: ReturnType<typeof emptySessions>, id: string) =>
        data.versions[id] ?? 0;
      const bumpVersion = (data: ReturnType<typeof emptySessions>, id: string) => {
        const next = versionOf(data, id) + 1;
        data.versions[id] = next;
        return next;
      };
      const tokenVersionOf = (data: ReturnType<typeof emptySessions>, id: string) =>
        data.tokenVersions[id] ?? 0;
      const bumpTokenVersion = (data: ReturnType<typeof emptySessions>, id: string) => {
        data.tokenVersions[id] = tokenVersionOf(data, id) + 1;
      };
      const entryOf = (data: ReturnType<typeof emptySessions>, id: string) => ({
        id,
        version: versionOf(data, id),
        tokenVersion: tokenVersionOf(data, id),
        quarantined: data.quarantined.includes(id),
        projects: Object.entries(data.mine)
          .filter(([, ids]) => ids.includes(id))
          .map(([p]) => p),
        tombstonedIn: Object.entries(data.tombstones)
          .filter(([, ids]) => id in ids)
          .map(([p]) => p),
        ...(id in data.names ? { name: data.names[id] } : {}),
        own: data.ownNames.includes(id),
        placeholder: data.placeholderNames.includes(id),
        ...(id in data.tokens ? { token: data.tokens[id] } : {}),
      });
      const sessionKeyFor = (project: string) => {
        const host = hostFromProject(project);
        return host === null ? sessionStoreFile : `${sessionStoreFile}@${host}`;
      };
      const readSessionStore = (project: string) => {
        const raw = localStorage.getItem(sessionKeyFor(project));
        if (raw === null) return { found: false as const, unreadable: false as const, data: emptySessions() };
        try {
          const parsed = JSON.parse(raw) as Record<string, unknown>;
          return {
            found: true as const,
            unreadable: false as const,
            data: { ...emptySessions(), ...parsed },
          };
        } catch {
          return { found: true as const, unreadable: true as const, data: emptySessions() };
        }
      };
      type FakeGoal = Record<string, unknown> & {
        objective: string;
        generation: string;
        paused: boolean;
        status: string;
        tries: number;
      };
      type GoalTarget = { project: string; conversation: string; harness: string; session?: string | null };
      const goalsOf = (project: string): Record<string, FakeGoal> =>
        (readSessionStore(project).data as { goals?: Record<string, FakeGoal> }).goals ?? {};
      /** The harness a goal request names, checked as the core checks it
          before any engine is asked. */
      const goalHarness = (target: GoalTarget) => {
        if (target.conversation === "") throw new Error("a goal belongs to a conversation, and none was named");
        const harness = integrated().harnesses().find((h) => h.id === target.harness);
        if (!harness) throw new Error(`no harness is called ${target.harness}`);
        if (harness.caps.goals === null) throw new Error(`${harness.product} sessions take no goal`);
        if (target.session != null && !integrated().holds(target.session)) {
          throw new Error(`no session ${target.session} runs here`);
        }
        return harness;
      };
      /** Carries out a goal request as the core does: records it, then keeps
          what `change` makes of the goal, None to clear it, tells the window
          of a change, and answers with the goal kept. `change` answers the
          goal it was given for a request that changes nothing. */
      const keepGoal = (
        target: GoalTarget,
        ask: "set" | "clear" | "pause" | "resume" | "budget",
        change: (goal: FakeGoal) => FakeGoal | null,
        generation?: string,
      ) => {
        goalHarness(target);
        const res = readSessionStore(target.project);
        if (res.unreadable || !res.found) throw new Error("the session store is not there to keep a goal in");
        const data = res.data as ReturnType<typeof emptySessions> & { goals?: Record<string, FakeGoal> };
        const goals = { ...(data.goals ?? {}) };
        const kept = goals[target.conversation];
        if (kept === undefined && ask !== "set") throw new Error("this session has no goal");
        if (ask !== "set" && kept?.generation !== generation) {
          throw new Error("the goal was set again since this request was made");
        }
        const next = change(kept as FakeGoal);
        if (next === kept) return kept;
        const asked = next ?? kept;
        const known = asked.engine === "native" || asked.engine === "chord";
        if ((ask === "pause" || ask === "resume" || ask === "budget") && !known) {
          throw new Error("a later version of Chord runs this goal");
        }
        const w = window as unknown as {
          __goalAsks?: unknown[];
          __goalChanged?: (event: unknown) => void;
          __goalCleared?: (event: unknown) => void;
        };
        // A goal no engine here runs goes from the store without one.
        if (known) {
          (w.__goalAsks ??= []).push({
            conversation: target.conversation,
            harness: target.harness,
            session: target.session ?? null,
            ask,
            objective: asked.objective,
            generation: asked.generation,
            ...((ask === "set" || ask === "budget") && asked.budget !== undefined ? { budget: asked.budget } : {}),
          });
        }
        if (next === null) delete goals[target.conversation];
        else goals[target.conversation] = next;
        data.goals = goals;
        data.revision = (data.revision ?? 0) + 1;
        localStorage.setItem(sessionKeyFor(target.project), JSON.stringify(data));
        emitSessionStore(target.project, data);
        const host = hostFromProject(target.project);
        const told = {
          ...(host === null ? {} : { host }),
          conversation: target.conversation,
        };
        if (next === null) w.__goalCleared?.(told);
        else w.__goalChanged?.({ ...told, goal: next });
        return next;
      };
      // What an engine does to a goal as it works, which no engine of the
      // fake does by itself: a test changes the kept goal of a conversation
      // with `patch`, and the window is told as the core tells it. Each
      // check the change makes is kept in the store as the core keeps it,
      // where `patch` names no `goalChecks` of its own.
      (window as unknown as Record<string, unknown>).__goalEngine = (
        project: string,
        conversation: string,
        patch: Record<string, unknown>,
      ) => {
        const res = readSessionStore(project);
        const data = res.data as ReturnType<typeof emptySessions> & { goals?: Record<string, FakeGoal> };
        const kept = data.goals?.[conversation];
        if (kept === undefined) throw new Error("this session has no goal");
        const { goalChecks, ...change } = patch;
        const next = { ...kept, ...change, updatedAt: Math.floor(Date.now() / 1000) } as FakeGoal;
        type Check = { generation: unknown; at: number; ms: number; met: boolean; reason?: string; engine: unknown; tries: number };
        const logs = (data.goalChecks ?? {}) as Record<string, Check[]>;
        const checks = (goalChecks as Check[] | undefined) ?? [...(logs[conversation] ?? [])];
        if (goalChecks === undefined) {
          const ms = Date.now();
          const base = { generation: next.generation, ms, engine: next.engine, tries: 0 };
          const check = next.lastCheck as { reason: string; at: number } | undefined;
          if (check !== undefined && JSON.stringify(check) !== JSON.stringify(kept.lastCheck))
            checks.push({ ...base, at: check.at, met: false, reason: check.reason });
          const met = next.metCheck as { at: number } | undefined;
          if (met !== undefined && next.status === "met" && kept.status !== "met") checks.push({ ...base, at: met.at, met: true });
          const last = checks[checks.length - 1];
          if (last !== undefined && !last.met && next.tries > kept.tries) checks[checks.length - 1] = { ...last, tries: next.tries };
        }
        data.goalChecks = { ...logs, [conversation]: checks };
        data.goals = { ...data.goals, [conversation]: next };
        data.revision = (data.revision ?? 0) + 1;
        localStorage.setItem(sessionKeyFor(project), JSON.stringify(data));
        emitSessionStore(project, data);
        const host = hostFromProject(project);
        const w = window as unknown as { __goalChanged?: (event: unknown) => void };
        w.__goalChanged?.({ ...(host === null ? {} : { host }), conversation, goal: next });
        return next;
      };
      const emitSessionStore = (project: string, data: ReturnType<typeof emptySessions>) => {
        const host = hostFromProject(project);
        const w = window as unknown as {
          __sessionStoreChanged?: (event: { host?: string; data: unknown }) => void;
        };
        w.__sessionStoreChanged?.(host === null ? { data } : { host, data });
      };
      const normalizedDirectory = (agent: string, dir?: string) => dir?.replace(/^~(?=\/|$)/, "/home/ada") || `/home/ada/${integrated().harnesses().find(harness => harness.id === agent)?.defaultDir ?? ""}`;
      const limitsKey = (agent: string, dir: string | undefined, table: Record<string, unknown> | undefined) => Object.keys(table ?? {}).find(key => {
        const space = key.indexOf(" ");
        return key.slice(0, space) === agent && normalizedDirectory(agent, key.slice(space + 1)) === normalizedDirectory(agent, dir);
      }) ?? `${agent} ${dir ?? ""}`;
      const settingsDefaults = {
        appearance: "system",
        look: "modern",
        palette: "teal",
        terminalFont: "system",
        interfaceFont: "system",
        keys: {},
        hooks: { everywhere: true, overrides: {} },
        accounts: { list: {}, everywhere: null, overrides: {} },
        // A fresh install: the shipped workflows, followed by nothing.
        workflows: { list: [buildAndReview, direct], default: null, overrides: {} },
        pastSessions: "forever",
        integrated: [],
        inactiveAfter: "week",
        themes: {},
        backgrounds: {},
        cards: {},
        userStyles: false,
        notifications: true,
        chime: false,
        askEveryStart: false,
        notesOn: true,
        agentsOn: true,
        stepTools: true,
        lastChosen: {},
        ownCompactAt: null,
        startedCompactAt: null,
      };
      const allowed: Record<string, string[]> = {
        appearance: ["system", "light", "dark"],
        look: ["modern", "terminal"],
        palette: ["teal", "indigo", "amber", "rose", "mono"],
        terminalFont: ["system", "plex", "jetbrains"],
        interfaceFont: ["system", "plex", "inter"],
        pastSessions: ["forever", "month", "week", "day"],
        inactiveAfter: ["day", "week", "month", "never"],
      };
      const readSettings = (): Record<string, unknown> | null => {
        const raw = localStorage.getItem(settingsFile);
        return raw === null ? null : { ...settingsDefaults, ...JSON.parse(raw) };
      };
      // The teams in use: the file's own, else those a test gives. The
      // integrated fake reads a team's builder through `__teamOf`.
      const teamsInUse = (): { name: string; build?: string }[] => {
        const own = readSettings()?.teams as { name: string; build?: string }[] | undefined;
        return own ?? (window as unknown as { __teamsInUse?: { name: string; build?: string }[] }).__teamsInUse ?? [];
      };
      (window as unknown as Record<string, unknown>).__teamOf = (name: string) =>
        teamsInUse().find((team) => team.name === name);
      const settingsChanged = (next: unknown) => {
        const w = window as unknown as {
          __settingsChanged?: (settings: unknown) => void;
          __settingsWrites?: unknown[];
        };
        (w.__settingsWrites ??= []).push(next);
        w.__settingsChanged?.(next);
      };
      // The Chord account's overview and the window's handler for it. A
      // test sets an overview, or fields of one over the signed-out
      // default, with `__setAccountOverview`, the account's machines with
      // `__setAccountMachines`, whether a removal of one is signed with
      // `__setRemovalSigned`, and what the next sign-out answers with
      // `__setAccountSignOut`. How setting up and the account key answer
      // is set with `__setAccountKey`: the key, whether the system's check
      // passes, whether saving does, what typing a key answers, the code a
      // pairing shows, why starting one fails or until when pairing is
      // blocked, whether Not me suggests a new key, the machines a new key
      // goes to, whether making it finds them changed, whether a copy
      // waits for `__finishCopy`, and the computer's password where the
      // system cannot ask, as on Linux without polkit. The key copied stands in `__clipboard`
      // until the copy ends. What signing out everywhere, deleting and
      // exporting answer is set with `__setAccountLeaving`; a deletion
      // with `deleteWaits` true waits on its sign-in, signing in the while,
      // and with `"deleting"` waits past it, until `__finishDelete`, and
      // an export with `waits` set tells its progress with
      // `__exportProgress` and waits until `__finishExport` or a cancel.
      // The calls made are kept in `__accountCalls`.
      // Every overview told is stamped with the next sequence number, as the
      // core's are.
      const signedOut = (): Record<string, unknown> => ({
        loaded: true,
        noKeychain: false,
        unreadable: false,
        signedIn: false,
        signingIn: false,
        login: null,
        name: null,
        picture: null,
        machineName: "MacBook Air",
        keys: "unknown",
        keysError: null,
        signInRanOut: false,
        sync: { state: "off" },
        lastSynced: null,
        newerKinds: [],
        styleTooLarge: false,
        newKeysWanted: null,
        keyUnshown: false,
        joining: null,
        pairingBlockedUntil: null,
        requests: [],
        answers: [],
        phone: null,
        waiting: [],
        met: [],
        kept: [],
        offeredPlugins: [],
        projects: [],
        elsewhere: [],
        switches: { look: true, agentsAndPreferences: true, sessions: true },
        signedOutEverywhere: null,
        pages: "https://chord.elva.land/",
      });
      type AccountKey = {
        key: string;
        /** The system's check passes; otherwise the user cancelled it. */
        passes: boolean;
        saves: boolean;
        /** What typing a key answers: joined, or why it was refused. */
        join: string;
        code: string;
        /** Why starting a pairing fails; null when it starts. */
        pairFails: string | null;
        /** Pairing works again after this, in seconds; null when it works. */
        blockedUntil: number | null;
        suggestNewKey: boolean;
        plan: Record<string, unknown>[];
        /** The machines making a new key finds instead, once. */
        changed: Record<string, unknown>[] | null;
        /** A copy waits until `__finishCopy` is called. */
        copyWaits: boolean;
        /** The password the user signs in to the computer with, where the
            system cannot ask and Chord asks for it; null where it asks. */
        password: string | null;
        /** What the system says while it checks a password. */
        said: { words: string; error: boolean } | null;
      };
      type HeldAccount = {
        overview: Record<string, unknown>;
        machines: { id: string; current?: boolean }[];
        /** Whether a machine's removal is signed. */
        removalSigned: boolean;
        signOut: Record<string, unknown>;
        seq: number;
        /** The changes answered, by digest, so an answer can be taken back. */
        answered: Map<string, unknown>;
        /** Every listener, as the app tells each window's listeners. */
        handlers: Set<(overview: unknown) => void>;
        set: (overview: Record<string, unknown>) => void;
        key: AccountKey;
      };
      const heldAccount: HeldAccount = {
        overview: { ...signedOut(), seq: 0 },
        machines: [],
        removalSigned: true,
        signOut: { outcome: "signedOut", removed: true, revoked: true },
        seq: 0,
        answered: new Map(),
        handlers: new Set(),
        set(overview) {
          const before = heldAccount.overview;
          heldAccount.seq += 1;
          heldAccount.overview = { ...overview, seq: heldAccount.seq };
          if (before.login !== overview.login || before.signedIn !== overview.signedIn || before.signedOutEverywhere !== overview.signedOutEverywhere) {
            (window as unknown as { __hostingHeard?: () => void }).__hostingHeard?.();
          }
          for (const handler of heldAccount.handlers) handler(heldAccount.overview);
        },
        key: {
          key: "CHORD-7KQ2-M9XD-4TPH-W3NB-R8NC-5VJY-P6GA",
          passes: true,
          saves: true,
          join: "joined",
          code: "482 913",
          pairFails: null,
          blockedUntil: null,
          suggestNewKey: false,
          plan: [],
          changed: null,
          copyWaits: false,
          password: null,
          said: null,
        },
      };
      // As the core: without a password where the system cannot ask, the
      // call fails with needs-password and opens an ask; a password is
      // taken only while one is open, and one not the user's fails with
      // wrong-password, the third ending the ask with the system refusing.
      // Saving and copying ask only when the last answer is a minute old.
      let answeredAt = -Infinity;
      let openAsk: { wrong: number } | null = null;
      let said: ((told: { words: string; error: boolean }) => void) | null = null;
      const checkPassword = (password: string | undefined, always: boolean) => {
        const wanted = heldAccount.key.password;
        if (wanted === null) return;
        if (!always && Date.now() - answeredAt < 60_000) return;
        if (password === undefined || openAsk === null) {
          openAsk ??= { wrong: 0 };
          throw "needs-password";
        }
        if (heldAccount.key.said !== null) said?.(heldAccount.key.said);
        if (password !== wanted) {
          openAsk.wrong += 1;
          if (openAsk.wrong < 3) throw "wrong-password";
          openAsk = null;
          throw "too many wrong passwords. Try again later";
        }
        openAsk = null;
        answeredAt = Date.now();
      };
      const withPassword = (call: unknown[], password: string | undefined) =>
        password === undefined ? call : [...call, password];
      let finishCopy: (() => void) | null = null;
      (window as unknown as Record<string, unknown>).__finishCopy = () => finishCopy?.();
      (window as unknown as Record<string, unknown>).__setAccountOverview = (
        overview: Record<string, unknown>,
      ) => heldAccount.set({ ...signedOut(), ...overview });
      (window as unknown as Record<string, unknown>).__setAccountMachines = (
        machines: { id: string }[],
      ) => (heldAccount.machines = machines);
      let renameFails: string | null = null;
      (window as unknown as Record<string, unknown>).__setRenameFails = (text: string | null) => (renameFails = text);
      // `__holdRename` keeps the next renames on their way until
      // `__releaseRename`.
      let renameHeld: Promise<void> | null = null;
      let releaseRename = () => {};
      (window as unknown as Record<string, unknown>).__holdRename = () =>
        (renameHeld = new Promise((resolve) => (releaseRename = resolve)));
      (window as unknown as Record<string, unknown>).__releaseRename = () => {
        renameHeld = null;
        releaseRename();
      };
      (window as unknown as Record<string, unknown>).__setRemovalSigned = (signed: boolean) =>
        (heldAccount.removalSigned = signed);
      (window as unknown as Record<string, unknown>).__setAccountKey = (fields: Partial<AccountKey>) =>
        (heldAccount.key = { ...heldAccount.key, ...fields });
      // Adding a phone: `__phone` changes what is shown of it, as the core
      // does when a phone uses the code, finishes or goes. With
      // `noPhones` set the account's service takes none.
      const heldPhone = (fields: Record<string, unknown> | null) => {
        const before = heldAccount.overview.phone as Record<string, unknown> | null;
        heldAccount.set({ ...heldAccount.overview, phone: fields === null ? null : { ...before, ...fields } });
        return heldAccount.overview;
      };
      let noPhones = false;
      (window as unknown as Record<string, unknown>).__phone = heldPhone;
      (window as unknown as Record<string, unknown>).__noPhones = (none: boolean) => (noPhones = none);
      (window as unknown as Record<string, unknown>).__setAccountSignOut = (
        answer: Record<string, unknown>,
      ) => (heldAccount.signOut = answer);
      const accountCalls: unknown[][] = [];
      /** The sessions another machine took in, by token. */
      const takenThere = new Set<string>();
      (window as unknown as Record<string, unknown>).__accountCalls = accountCalls;
      type AccountLeaving = {
        everywhere: Record<string, unknown> | { fails: string };
        delete: Record<string, unknown> | { fails: string };
        deleteWaits: boolean | "deleting";
        exportWaits: boolean;
        exportBytes: number;
      };
      let accountLeaving: AccountLeaving = {
        everywhere: { outcome: "signedOut", cleared: true },
        delete: { outcome: "deleted", cleared: true },
        deleteWaits: false,
        exportWaits: false,
        exportBytes: 950_000_000,
      };
      (window as unknown as Record<string, unknown>).__setAccountLeaving = (fields: Partial<AccountLeaving>) =>
        (accountLeaving = { ...accountLeaving, ...fields });
      let finishDelete: ((cancelled?: boolean) => void) | null = null;
      (window as unknown as Record<string, unknown>).__finishDelete = () => finishDelete?.();
      let exportProgress: ((progress: unknown) => void) | null = null;
      let continueProgress: ((progress: unknown) => void) | null = null;
      // Attempts cancelled before their run was asked for.
      const continueCancelledAhead = new Set<string>();
      // This run of the app, which a reload of the window keeps, as the
      // core's process goes on under it, and a new page does not.
      const fakeRun = sessionStorage.getItem("fake.run") ?? `run-${Math.random().toString(36).slice(2)}`;
      sessionStorage.setItem("fake.run", fakeRun);
      // The runs that wait on the user, kept in the session's storage so a
      // reload reads them back as the core reads its state folder.
      const continueWaiting = (): Array<Record<string, unknown> & { token: string }> => {
        const kept = sessionStorage.getItem("fake.continueWaiting");
        if (kept !== null) return JSON.parse(kept);
        return (window as unknown as { __continueWaiting?: Array<Record<string, unknown> & { token: string }> })
          .__continueWaiting ?? [];
      };
      const setContinueWaiting = (runs: Array<Record<string, unknown> & { token: string }>) => {
        sessionStorage.setItem("fake.continueWaiting", JSON.stringify(runs));
      };
      (window as unknown as Record<string, unknown>).__exportProgress = (progress: unknown) =>
        exportProgress?.(progress);
      let finishExport: ((cancelled: boolean) => void) | null = null;
      (window as unknown as Record<string, unknown>).__finishExport = () => finishExport?.(false);

      (
        window as unknown as { __CHORD_CORE__: unknown }
      ).__CHORD_CORE__ = {
        ...window.__NOOP_CORE__,
        harnesses: async () => {
          const base = integrated().harnesses().map(harness => accountHomes && harness.id === "antigravity" ? { ...harness, dirVar: "HOME" } : harness);
          const rows = (window as unknown as { __manifests?: { id?: string; product?: string; binary?: string; running?: boolean; pending?: boolean; integrated?: boolean; heard?: boolean }[] }).__manifests ?? [];
          return [...base, ...rows.filter(row => row.pending != null && row.running && row.id).map(row => ({
            ...base[0], id: row.id!, product: row.product ?? row.id!, name: row.product ?? row.id!, binary: row.binary ?? row.id!,
            caps: { ...base[0].caps, integrated: row.integrated ?? false, heard: row.heard ?? false },
          }))];
        },
        detect: async (agent: string) => ({
          id: agent,
          path: agents.includes(agent) || ((window as unknown as { __manifests?: { id?: string; running?: boolean; pending?: boolean }[] }).__manifests ?? []).some(row => row.id === agent && row.running && row.pending != null) ? `/usr/local/bin/${agent}` : null,
          caps: { resumable: true, titles: true, acp: false, integrated: integrable.includes(agent) },
          fromLoginShell: true,
        }),
        // What the machine holds: what a test put in `__setup`, or Claude
        // Code, Codex and git found and Antigravity CLI not. Each read is counted
        // in `__setupReads` and whether it was fresh kept in `__setupFresh`;
        // `__setupFails` makes the read fail. Another machine, asked for by
        // a project there, holds the agents the test has.
        setupChecks: async (fresh?: boolean, project?: string) => {
          const w = window as unknown as {
            __setup?: unknown;
            __setupReads?: number;
            __setupFresh?: boolean[];
            __setupFails?: boolean;
          };
          w.__setupReads = (w.__setupReads ?? 0) + 1;
          (w.__setupFresh ??= []).push(fresh ?? false);
          if (w.__setupFails) throw new Error("the checks could not be made");
          const found = (id: string, name: string, binary: string, agent: boolean, version: string) => ({
            id,
            name,
            binary,
            agent,
            path: project !== undefined && agent && !agents.includes(id) ? null : `/usr/local/bin/${binary}`,
            version,
            signedIn: agent ? true : null,
            install: { command: `install ${binary}`, link: `https://example.com/${binary}` },
          });
          return (
            w.__setup ?? {
              checks: [
                found("claude-code", "Claude Code", "claude", true, "2.1.34"),
                found("codex", "Codex", "codex", true, "0.118.0"),
                {
                  ...found("antigravity", "Antigravity CLI", "agy", true, ""),
                  path: null,
                  version: null,
                  signedIn: null,
                },
                ...integrated().harnesses().filter(h => h.added !== undefined).map(h => found(h.id, h.name, h.binary, true, "1.0")),
                found("git", "git", "git", false, "2.51.0"),
              ],
              fromLoginShell: true,
            }
          );
        },
        // The harness files in `~/.chord/harnesses`: what a test put in
        // `__manifests`, or none. Each switch turned is kept in
        // `__manifestSets` and changes the file's row as the core would;
        // one turned on with a hash the file no longer has, or whose
        // program is not found, is refused, as the core refuses it. Each
        // removal is kept in `__manifestRemoves` and takes the file out of
        // the folder, where it still has the hash. Each ask for the folder
        // is counted in `__manifestFolders`.
        manifestHarnesses: async () => {
          const w = window as unknown as { __manifests?: unknown[] };
          return structuredClone(w.__manifests ?? []);
        },
        manifestHarnessSet: async (file: string, on: boolean, hash: string | null) => {
          const w = window as unknown as {
            __manifests?: {
              file: string;
              on: boolean;
              changed: boolean;
              running?: boolean;
              pending?: boolean;
              hash?: string | null;
              error?: string | null;
              found?: string | null;
              binary?: string | null;
            }[];
            __manifestSets?: { file: string; on: boolean; hash: string | null }[];
          };
          (w.__manifestSets ??= []).push({ file, on, hash });
          const row = (w.__manifests ?? []).find((candidate) => candidate.file === file);
          if (!row) throw new Error(`${file} is not in the folder`);
          if (on && row.error) throw new Error(`${file} cannot be turned on: ${row.error}`);
          if (on && (row.hash ?? null) !== hash) throw new Error("the file changed; check it again");
          if (on && !row.found)
            throw new Error(
              `\`${row.binary}\` is not on this machine's PATH, so there is nothing to turn on; install it, then check again`,
            );
          row.on = on;
          if (row.pending === false) row.running = on;
          row.changed = false;
        },
        manifestHarnessRemove: async (file: string, hash: string) => {
          const w = window as unknown as {
            __manifests?: { file: string; hash?: string | null }[];
            __manifestRemoves?: { file: string; hash: string }[];
          };
          (w.__manifestRemoves ??= []).push({ file, hash });
          const at = (w.__manifests ?? []).findIndex((candidate) => candidate.file === file);
          if (at < 0 || (w.__manifests![at].hash ?? null) !== hash) throw new Error("the file changed; check it again");
          w.__manifests!.splice(at, 1);
        },
        manifestFolder: async () => {
          const w = window as unknown as { __manifestFolders?: number };
          w.__manifestFolders = (w.__manifestFolders ?? 0) + 1;
          return "/Users/me/.chord/harnesses";
        },
        // A manifest an agent saves. The check writes the keys out as lines
        // of TOML, gives the commands from the terminal and conversation
        // keys, and refuses as the core does: a file already in
        // `__manifests` that the call does not name, a named one that is
        // not there, and whatever a test put in `__manifestRefusal`. A
        // file's text before a change is in `__manifestTexts`. Writes and
        // undos are kept in `__manifestWrites` and `__manifestUndos`, and
        // a write adds the file's row, off.
        manifestCheck: async (fields: Record<string, unknown>, replaces: string | null, today: string) => {
          const w = window as unknown as {
            __manifests?: { file: string; on: boolean }[];
            __manifestTexts?: Record<string, string>;
            __manifestFields?: Record<string, Record<string, unknown>>;
            __manifestRefusal?: string;
          };
          if (w.__manifestRefusal) throw new Error(w.__manifestRefusal);
          const id = String(fields.id ?? "");
          const file = `${id}.toml`;
          const there = (w.__manifests ?? []).find((row) => row.file === file);
          if (replaces === null && there) {
            throw new Error(`${file} is already in /Users/me/.chord/harnesses. Name it in replaces to change it, only when the user asked to change that harness.`);
          }
          if (replaces !== null && !there) {
            throw new Error(`${file} is not in /Users/me/.chord/harnesses, so there is nothing to change; leave out replaces to add it`);
          }
          const binary = String(fields.binary ?? "");
          // What a manifest's keys run, as the core's check shows them.
          const commandsOf = (keys: Record<string, unknown>) => {
            const shown = (args: unknown) =>
              [binary, ...((args as string[] | undefined) ?? [])].join(" ");
            const added = (args: unknown) => (args ? (args as string[]).join(" ") : null);
            const terminal = (keys.terminal ?? {}) as Record<string, unknown>;
            const conversation = keys.conversation as Record<string, unknown> | undefined;
            return {
              conversation: conversation ? shown(conversation.args) : null,
              terminal: shown(terminal.new),
              resume: terminal.resume ? shown(terminal.resume) : null,
              model: added(terminal.model),
              effort: added(terminal.effort),
              mode: added(terminal.mode),
              prompt: added(terminal.prompt),
              version: `${binary} --version`,
              signIn: binary,
              signInBrowser: null,
              status: null,
              hooksFile: null,
              env: null,
            };
          };
          const commands = commandsOf(fields);
          const lines = (object: Record<string, unknown>) =>
            Object.entries(object)
              .filter(([, value]) => typeof value !== "object" || Array.isArray(value))
              .map(([key, value]) => `${key} = ${JSON.stringify(value)}`);
          const tables = Object.entries(fields)
            .filter(([, value]) => typeof value === "object" && value !== null && !Array.isArray(value))
            .map(([key, value]) => `\n[${key}]\n${lines(value as Record<string, unknown>).join("\n")}`);
          const verb = replaces === null ? "Added" : "Changed";
          const text = [`# ${verb} by an agent in Chord on ${today}, allowed by you.`, ...lines(fields), ...tables].join("\n") + "\n";
          const old = w.__manifestTexts?.[file];
          const oldFields = w.__manifestFields?.[file];
          return {
            file,
            folder: "/Users/me/.chord/harnesses",
            path: `/Users/me/.chord/harnesses/${file}`,
            text,
            hash: `h-${text.length}`,
            product: String(fields.product ?? ""),
            binary,
            commands,
            previous:
              replaces === null
                ? null
                : {
                    text: old ?? "",
                    hash: "h-old",
                    commands: oldFields
                      ? commandsOf(oldFields)
                      : { ...commands, resume: `${binary} --resume {session}` },
                    on: there?.on ?? false,
                  },
          };
        },
        manifestWrite: async (file: string, text: string, hash: string, previous: string | null) => {
          const w = window as unknown as {
            __manifests?: Record<string, unknown>[];
            __manifestWrites?: unknown[];
          };
          (w.__manifestWrites ??= []).push({ file, text, hash, previous });
          const rows = (w.__manifests ??= []);
          const row = rows.find((candidate) => candidate.file === file);
          if (row) Object.assign(row, { on: false, changed: true, hash });
          else rows.push({ file, id: file.replace(/\.toml$/, ""), on: false, changed: false, running: false, hash, integrated: false, heard: false, error: null });
        },
        manifestUndo: async (file: string, hash: string, previous: string | null) => {
          const w = window as unknown as {
            __manifests?: { file: string }[];
            __manifestUndos?: unknown[];
          };
          (w.__manifestUndos ??= []).push({ file, hash, previous });
          if (previous === null) w.__manifests = (w.__manifests ?? []).filter((row) => row.file !== file);
        },
        // The window commands, in `__windowCommands` for a test to read.
        welcomeContinue: async (motion?: boolean, answered?: boolean) => {
          const w = window as unknown as { __windowCommands?: string[] };
          const command = motion ? "welcome_continue faded" : "welcome_continue";
          (w.__windowCommands ??= []).push(answered ? `${command} answered` : command);
        },
        welcomeShow: async () => {
          const w = window as unknown as { __windowCommands?: string[] };
          (w.__windowCommands ??= []).push("welcome_show");
        },
        aboutOpen: async () => {
          const w = window as unknown as { __windowCommands?: string[] };
          (w.__windowCommands ??= []).push("about_open");
        },
        aboutInfo: async () => ({
          version: "1.0.0-test",
          os: "macOS",
          arch: "arm64",
          commit: "abcd1234",
          osVersion: "27.2",
          run: fakeRun,
          // The run before this one that ended in order, as a test says.
          updateRun: localStorage.getItem("fake.updateRun"),
        }),
        pickProject: async () => localStorage.getItem("fake.pickedFolder"),
        createProject: async (place: string, name: string) => {
          const path = (place || "/home/user").replace(/\/$/, "") + "/" + name;
          remoteCalls().push(`create ${path}`);
          if (localStorage.getItem("fake.holdCreate")) {
            await new Promise<void>((done) => window.addEventListener("finish-create", () => done(), { once: true }));
          }
          const error = localStorage.getItem("fake.createError");
          if (error !== null) throw new Error(error);
          if (open.includes(path) || path in projectIdentities || path === localStorage.getItem("fake.taken")) {
            return { path, taken: true };
          }
          projectIdentities[path] = { isGit: false, identity: null, identityWhy: "noRemote" };
          return { path, taken: false };
        },
        // What the file picker hands back: what a test put in `__picked`,
        // once, or nothing, as when the user cancels.
        pickFiles: async () => {
          const w = window as unknown as { __picked?: string[] };
          const picked = w.__picked ?? [];
          w.__picked = [];
          return picked;
        },
        // A folder named in `__projectInfoFails` cannot be read, with the
        // reason given there, as a folder gone or a host unreachable.
        projectInfo: async (path: string) => {
          if (held.includes(path))
            await new Promise<void>((resolve) => answers.set(path, resolve));
          const fails = (window as unknown as { __projectInfoFails?: Record<string, string> }).__projectInfoFails?.[path];
          if (fails !== undefined) throw new Error(fails);
          const name = path.split("/").filter(Boolean).pop() ?? path;
          const given = projectIdentities[path];
          const isGit = given?.isGit ?? true;
          const identity = given !== undefined ? given.identity : { remote: `github.com/example/${name}` };
          const identityWhy =
            given !== undefined
              ? (given.identityWhy ?? (given.identity === null ? "noRemote" : null))
              : null;
          return {
            path,
            name,
            repository: isGit ? path : null,
            isGit,
            branch: isGit ? "main" : null,
            identity,
            identityWhy,
          };
        },
        setWindowTitle: async () => {},
        // Every address opened in the user's browser, for a test to read
        // back.
        openUrl: async (url: string) => {
          const w = window as unknown as { __openedUrls?: string[] };
          (w.__openedUrls ??= []).push(url);
        },
        // The window's close goes through the core's question while the
        // editor says it holds unsaved edits, a session works or a shell is
        // open, as the core's does.
        windowControl: async (action: string) => {
          const w = window as unknown as { __windowControls?: string[] };
          if (action === "close" && (leave.unsaved || leave.running) && !leave.allowed) {
            askToLeave("window");
            return;
          }
          (w.__windowControls ??= []).push(action);
        },
        openAppMenu: async () => {
          const w = window as unknown as { __windowControls?: string[] };
          (w.__windowControls ??= []).push("menu");
        },
        // Where the window said its header's middle is, for a test to read.
        controlsCentre: async (centre: number) => {
          (
            window as unknown as { __controlsCentre?: number }
          ).__controlsCentre = centre;
        },
        // How many times the window asked for the system's emoji palette.
        emojiPalette: async () => {
          const w = window as unknown as { __emojiPalette?: number };
          w.__emojiPalette = (w.__emojiPalette ?? 0) + 1;
        },
        // Where the window says the cursor is: what a test sets as
        // `__cursor`, where the page hears no move, or nothing.
        cursorInWindow: async () =>
          (window as unknown as { __cursor?: { x: number; y: number } }).__cursor ?? null,
        // The way a test takes the window into full screen and back: calling
        // the handler `onFullScreen` stored here.
        onFullScreen: async (handler: (fullScreen: boolean) => void) => {
          (window as unknown as Record<string, unknown>).__fullScreen = handler;
          return () => {};
        },
        setBadge: async () => {},
        // What the window asked the system to say and to take away, for a
        // test to read, and the click a test gives one of them.
        notify: async (title: string, body: string, id: string) => {
          const fake = window as unknown as { __notified?: { title: string; body: string; id: string }[] };
          (fake.__notified ??= []).push({ title, body, id });
        },
        unnotify: async (id: string) => {
          const fake = window as unknown as { __unnotified?: string[] };
          (fake.__unnotified ??= []).push(id);
        },
        onNoticeClicked: async (handler: (id: string) => void) => {
          (window as unknown as Record<string, unknown>).__noticeClicked = handler;
          return () => {};
        },
        // The system saying the window came to the front or left it.
        onWindowFocus: async (handler: (focused: boolean) => void) => {
          (window as unknown as Record<string, unknown>).__windowFocus = handler;
          return () => {};
        },
        chime: async () => {
          const fake = window as unknown as { __chimes?: number };
          fake.__chimes = (fake.__chimes ?? 0) + 1;
        },
        // A start never answers while a test sets `__startHeld`, waits for
        // `__startGate` while a test sets one, and is refused, as the core
        // refuses it, under a token in `__resumingElsewhere`: a session
        // another device is starting again.
        integratedStart: async (options: Parameters<FakeIntegrated["start"]>[0]) => {
          const w = window as unknown as {
            __startHeld?: boolean;
            __startGate?: Promise<void>;
            __resumingElsewhere?: string[];
          };
          guardTerminal(options.token);
          if (w.__startHeld) return new Promise<never>(() => {});
          if (w.__startGate !== undefined) await w.__startGate;
          if (options.token !== undefined && w.__resumingElsewhere?.includes(options.token))
            throw new Error(`the session ${options.token} is being started again on another device`);
          const started = integrated().start(options);
          const ready = integrated().events.findLast(
            (event) => event.id === started.id && event.type === "ready",
          );
          const id = started.sessionId ?? (ready?.type === "ready" ? ready.sessionId : null);
          if (id !== null && options.token !== undefined) tokens[id] = options.token;
          // The core keeps where a fork came from in the session store once
          // something is said in it.
          const forking = options.fork !== undefined || options.forked !== undefined;
          const forked = id === null || !forking ? undefined : integrated().forked.get(id);
          if (id !== null && forked !== undefined)
            unsaidForks.set(started.id, { project: options.project, id, ...forked, at: options.forked?.at ?? Date.now() });
          return started;
        },
        integratedTrustStatus: async ({ agent, cwd, project }: Parameters<FakeIntegrated["trust"]>[0]) => {
          const resolved = cwd ?? project;
          const foreign = integrated().everyStart.has(resolved) ? ["foreign"] : null;
          const target = integrated().trustTargets.get(resolved) ?? resolved;
          const scope = agent === "codex"
            ? "covers the whole repository and all its worktrees, including later ones. Folders and worktrees with their own records keep them."
            : agent === "antigravity"
              ? "covers the project and all its worktrees, including later ones."
              : "covers the repository, its current and future worktrees, and the folders inside them.";
          const worktree = target === resolved ? null : { inside: false, scope };
          return { resolved, target, worktree, foreign, trusted: !foreign && !integrated().untrusted.has(resolved) };
        },
        integratedTrust: async (options: Parameters<FakeIntegrated["trust"]>[0]) =>
          integrated().trust(options),
        signIn: (options: Parameters<FakeIntegrated["signIn"]>[0]) => integrated().signIn(options),
        signInCancel: async (id: string) => integrated().signInCancel(id),
        integratedSend: async (
          id: string,
          message: string,
          text: string,
          images?: Parameters<FakeIntegrated["send"]>[3],
          answering?: string[],
          _sender?: unknown,
          userRequest?: string,
        ) => {
          const sent = integrated().send(id, message, text, images, answering, userRequest);
          forkSaid(id);
          return sent;
        },
        integratedInterrupt: async (id: string) => integrated().interrupt(id),
        integratedSendNow: async (id: string) => integrated().sendNow(id),
        integratedWithdraw: async (id: string, message: string) => integrated().withdraw(id, message),
        integratedRun: async (id: string, command: string, text: string, offered?: boolean) => {
          const ran = integrated().run(id, command, text, offered);
          forkSaid(id);
          return ran;
        },
        integratedStopCommand: async (id: string, command: string) =>
          integrated().stopCommand(id, command),
        integratedCompact: async (id: string, instructions?: string) => integrated().compact(id, instructions),
        integratedReview: async (id: string, target: Parameters<FakeIntegrated["review"]>[1]) => {
          const asked = integrated().review(id, target);
          forkSaid(id);
          return asked;
        },
        integratedMcpApp: async () => { throw new Error('App unavailable'); },
        integratedSignIn: async (id: string, server: string) => integrated().serverSignIn(id, server),
        integratedAnswer: async (
          id: string,
          request: string,
          choice: Parameters<FakeIntegrated["answer"]>[2],
          message?: string,
          mark?: string,
        ) => integrated().answer(id, request, choice, message, mark),
        integratedReply: async (id: string, request: string, answers: string[][] | null, mark?: string) =>
          integrated().reply(id, request, answers, mark),
        integratedConfigure: async (
          id: string,
          settings: Parameters<FakeIntegrated["configure"]>[1],
        ) => integrated().configure(id, settings),
        // A test that sets `__snapshotsAsked` reads there the runs asked
        // for, those the core no longer runs among them, and one that sets
        // `__snapshotGate` holds the answers until it resolves. One that
        // sets `__afterSnapshot` has the session do that, once, after the
        // snapshot is taken and before it answers, as a core's session may.
        integratedSnapshot: async (id: string) => {
          const w = window as unknown as {
            __snapshotsAsked?: string[];
            __snapshotGate?: Promise<void>;
            __afterSnapshot?: (f: FakeIntegrated) => void;
          };
          w.__snapshotsAsked?.push(id);
          if (w.__snapshotGate !== undefined) await w.__snapshotGate;
          const unreached = unreachable();
          if (unreached !== null) throw new Error(unreached);
          const away = awayHost();
          if (away !== null) throw new Error(`Reconnecting to ${away}.`);
          const snapshot = integrated().snapshot(id);
          const after = w.__afterSnapshot;
          w.__afterSnapshot = undefined;
          after?.(integrated());
          return snapshot;
        },
        integratedHistory: async (options: Parameters<FakeIntegrated["history"]>[0]) =>
          integrated().history(options),
        historyImages: async (...args: Parameters<FakeIntegrated["historyImages"]>) => integrated().historyImages(...args),
        accountLimits: async (asked: { agent: string; configDir?: string; read: boolean; state?: boolean }) => {
          // A test puts the figures each machine holds in __accountLimits,
          // and where its reads stand in __limitsStates, each by agent and
          // directory, and reads what was asked in __limitsAsked. Figures
          // given with their state, as { limits, state }, stand for both.
          const w = window as unknown as {
            __accountLimits?: Record<string, unknown>;
            __limitsStates?: Record<string, unknown>;
            __limitsAsked?: unknown[];
          };
          (w.__limitsAsked ??= []).push(asked);
          const key = limitsKey(asked.agent, asked.configDir, { ...w.__accountLimits, ...w.__limitsStates });
          const held = (w.__accountLimits?.[key] ?? null) as { limits?: unknown; state?: unknown } | null;
          const told = held !== null && "state" in held ? held : null;
          const limits = told === null ? held : (told.limits ?? null);
          if (!asked.state) return limits;
          const state = w.__limitsStates?.[key] ??
            told?.state ?? { reading: false, failure: null, nextReadAt: null, refreshAt: null, waits: null };
          return { limits, state };
        },
        refreshLimits: async (asked: { agent: string; configDir?: string }) => {
          // A test puts what a read by hand comes to in __limitsRefreshed,
          // as { limits, state, refused }, by agent and directory, and may
          // hold the answer back until __releaseRefresh() is called. What
          // was asked is in __refreshAsked. The answer stands for what the
          // machine holds after.
          const w = window as unknown as {
            __accountLimits?: Record<string, unknown>;
            __limitsStates?: Record<string, unknown>;
            __limitsRefreshed?: Record<string, { limits: unknown; state: unknown; refused?: string }>;
            __refreshAsked?: unknown[];
            __holdRefresh?: boolean;
            __releaseRefresh?: () => void;
          };
          (w.__refreshAsked ??= []).push(asked);
          if (w.__holdRefresh) await new Promise<void>((done) => (w.__releaseRefresh = done));
          const key = limitsKey(asked.agent, asked.configDir, { ...w.__accountLimits, ...w.__limitsStates, ...w.__limitsRefreshed });
          const answer = w.__limitsRefreshed?.[key];
          if (answer === undefined) return null;
          (w.__accountLimits ??= {})[key] = answer.limits;
          (w.__limitsStates ??= {})[key] = answer.state;
          return answer;
        },
        installedAgents: async () => {
          // A test puts the agents installed for each harness in
          // __installedAgents. With none, nothing is installed.
          const w = window as unknown as { __installedAgents?: unknown[] };
          return w.__installedAgents ?? [];
        },
        harnessModels: async (agent: string, project: string, configDir?: string) => {
          if (agent === "antigravity") return antigravityModels(project);
          async function antigravityModels(project: string) {
            // A test puts the models Antigravity CLI lists in
            // __antigravityModels, and reads what was asked in
            // __antigravityModelsAsked. With none, it is not on the machine.
            const w = window as unknown as {
              __antigravityModels?: { value: string; name: string | null; efforts: string[] }[];
              __antigravityModelsAsked?: unknown[];
            };
            (w.__antigravityModelsAsked ??= []).push({ project });
            if (w.__antigravityModels === undefined) throw new Error("agy: command not found");
            return { models: w.__antigravityModels };
          }
          // A test puts the models Codex lists in __codexModels, and reads
          // what was asked in __codexModelsAsked. With none, Codex is not
          // on the machine.
          const w = window as unknown as {
            __codexModels?: { value: string; name: string }[];
            __codexModelsAsked?: unknown[];
          };
          (w.__codexModelsAsked ??= []).push({ project, configDir: configDir ?? null });
          if (w.__codexModels === undefined) throw new Error("codex: command not found");
          return { models: w.__codexModels };
        },
        harnessProfiles: async (agent: string, project: string, configDir?: string) => {
          // A test puts the profiles each Codex home holds in
          // __codexProfiles, by directory, and reads what was asked in
          // __codexProfilesAsked. With none, the home holds none.
          const w = window as unknown as {
            __codexProfiles?: Record<string, unknown[]>;
            __codexProfilesAsked?: unknown[];
          };
          (w.__codexProfilesAsked ??= []).push({ agent, project, configDir: configDir ?? null });
          if (!integrated().harnesses().some((harness) => harness.id === agent && harness.caps.hasProfiles)) return [];
          return w.__codexProfiles?.[configDir ?? ""] ?? [];
        },
        integratedRewindPoints: async (id: string) => integrated().rewindPoints(id),
        integratedRewindPreview: async (id: string, message: string) =>
          integrated().rewindPreview(id, message),
        integratedRewind: async (
          id: string,
          message: string,
          what: Parameters<FakeIntegrated["rewind"]>[2],
        ) => {
          // A test that puts a promise in __rewindGate holds the answer, as
          // a Claude Code starting again does, until it settles.
          await (window as unknown as { __rewindGate?: Promise<void> }).__rewindGate;
          return integrated().rewind(id, message, what);
        },
        integratedRewindUndo: async (id: string) => integrated().rewindUndo(id),
        integratedHeld: async (options: Parameters<FakeIntegrated["held"]>[0]) =>
          integrated().held(options),
        integratedStop: async (id: string) => integrated().stop(id),
        onIntegratedEvent: async (
          handler: Parameters<FakeIntegrated["subscribe"]>[0],
        ) => integrated().subscribe(handler),
        spawn: async (
          spawnOptions: { delegated?: boolean; cwd?: string; agent?: string; project?: string; session?: string; token?: string; bringBack?: boolean },
          onOutput: (bytes: Uint8Array) => void,
        ) => {
          guardTerminal(spawnOptions.token);
          const folder = spawnOptions.cwd ?? spawnOptions.project;
          if (spawnOptions.delegated && folder && integrated().untrusted.has(folder))
            throw new Error(`untrusted: ${folder} has not been trusted yet`);
          // A Claude Code conversation held where it went back is refused a
          // terminal unless the user agreed, as the core refuses it.
          if (spawnOptions.agent === "claude-code" && spawnOptions.session !== undefined)
            integrated().terminalResume(spawnOptions.session, spawnOptions.bringBack === true);
          const ptyId = ptyOn(spawnOptions.project, `pty-${++ptyCount}`);
          agentPtys.add(ptyId);
          keepRemote(ptyId);
          // Antigravity CLI mints its own id, which the core hands the row
          // only once the agent has told it, through `__identify`.
          const minted = spawnOptions.agent === "antigravity" && spawnOptions.session === undefined;
          const sessionId = spawnOptions.session ?? `session-${ptyCount}`;
          if (spawnOptions.token !== undefined) tokens[sessionId] = spawnOptions.token;
          // What each spawn asked for, and a way for a test to put bytes on
          // a session's terminal, __say.
          const w = window as unknown as {
            __spawns?: unknown[];
            __say?: (id: string, text: string) => void;
            __outputs?: Record<string, (bytes: Uint8Array) => void>;
          };
          (w.__spawns ??= []).push({ ...spawnOptions, ptyId });
          (w.__outputs ??= {})[ptyId] = onOutput;
          w.__say ??= (id, text) =>
            w.__outputs?.[id]?.(new TextEncoder().encode(text));
          return { ptyId, sessionId: minted ? null : sessionId };
        },
        ptyDetach: async (id: string) => {
          const w = window as unknown as { __outputs?: Record<string, unknown> };
          delete w.__outputs?.[id];
        },
        // A pty on another machine runs on there across a reload, in
        // `fake.remotePtys`, and is taken up again with what its ring
        // still holds; one not there is gone.
        // One whose machine is away is not reached; one in
        // `fake.endedPtys` ended there unheard, and comes with its end.
        ptyReattach: async (id: string, onOutput: (bytes: Uint8Array) => void) => {
          const kept: string[] = JSON.parse(localStorage.getItem("fake.remotePtys") ?? "[]");
          if (!kept.includes(id)) throw new Error(`no such session: ${id}`);
          const unreached = unreachable();
          if (unreached !== null) throw new Error(unreached);
          const away = awayHost();
          if (away !== null) throw new Error(`Reconnecting to ${away}.`);
          const w = window as unknown as { __outputs?: Record<string, (bytes: Uint8Array) => void>; __reattached?: string[] };
          (w.__outputs ??= {})[id] = onOutput;
          (w.__reattached ??= []).push(id);
          setTimeout(() => onOutput(new TextEncoder().encode(`kept on the machine: ${id}\r\n$ `)), 20);
          const ended: Record<string, { code: number | null; clean: boolean }> = JSON.parse(
            localStorage.getItem("fake.endedPtys") ?? "{}",
          );
          return ended[id] ?? null;
        },
        // A shell draws its prompt a moment after it is up.
        spawnShell: async (
          options: { project?: string },
          onOutput: (bytes: Uint8Array) => void,
        ) => {
          setTimeout(() => onOutput(new TextEncoder().encode("$ ")), 20);
          const ptyId = ptyOn(options.project, `pty-${++ptyCount}`);
          keepRemote(ptyId);
          const w = window as unknown as { __outputs?: Record<string, (bytes: Uint8Array) => void> };
          (w.__outputs ??= {})[ptyId] = onOutput;
          return ptyId;
        },
        // What was written to a pty, for a test to read back.
        write: async (id: string, data: string) => {
          const w = window as unknown as { __written?: [string, string][] };
          (w.__written ??= []).push([id, data]);
          // An agent quits on a second Ctrl+C at its prompt, as Claude Code
          // does.
          if (data === "\x03" && agentPtys.has(id)) {
            const presses = (quitPresses.get(id) ?? 0) + 1;
            quitPresses.set(id, presses);
            if (presses === 2) endAgent(id);
          }
        },
        // Every size a pty is told, for a test to count the layouts its
        // terminal was measured in: a fit that changes nothing sends nothing.
        // What a resize answers comes from `__ptyRuns` by pty id, as a
        // machine other computers reach answers the size it runs at; the
        // ones a click or a key sent are kept in `__sizedHere`.
        resize: async (id: string, cols: number, rows: number, active?: boolean) => {
          const w = window as unknown as {
            __resizes?: { id: string; cols: number; rows: number }[];
            __sizedHere?: { id: string; cols: number; rows: number }[];
            __ptyRuns?: Record<string, unknown>;
          };
          (w.__resizes ??= []).push({ id, cols, rows });
          if (active) (w.__sizedHere ??= []).push({ id, cols, rows });
          return w.__ptyRuns?.[id] ?? null;
        },
        onPtySized: async (handler: (sized: unknown) => void) => {
          (window as unknown as Record<string, unknown>).__ptySized = handler;
          return () => {};
        },
        kill: async (id: string) => {
          const w = window as unknown as { __killed?: string[] };
          if (agentPtys.has(id)) (w.__killed ??= []).push(id);
          endAgent(id);
        },
        // Where a session's process is working, when a test has said so in
        // __cwds by pty id; the changes pane follows it into a worktree.
        ptyCwd: async (id: string) => {
          const w = window as unknown as { __cwds?: Record<string, string> };
          return w.__cwds?.[id] ?? null;
        },
        // Plugin sources, kept here. The list the app ships offers one
        // source, unfetched, with its plugins named; a URL with "good" in
        // it adds a source of the user's own, anything else is refused.
        pluginSources: async () => {
          return sources();
        },
        pluginAdd: async (location: string, reference: string | null) => {
          if (!location.includes("good"))
            throw new Error("could not clone: repository not found");
          const own = sources().filter((s) => s.known !== true).length;
          const source = {
            id: `src-${own + 1}`,
            kind: location.startsWith("/") ? "dir" : "git",
            location,
            reference,
            commit: "0123456789abcdef",
            newer: null,
            error: null,
            known: false,
            plugins: [
              {
                name: "github",
                path: "github",
                description: "Pull requests, checks and review comments.",
                version: "0.2.0",
                run: ["node", "dist/main.js"],
                build: ["npm", "run", "build"],
                tools: ["pr", "checks"],
                sections: ["Pull request"],
                commands: ["gh pr create", "gh pr merge"],
                // A source with "tells" in its address writes to sessions.
                ...(location.includes("tells")
                  ? { tells: "heard", tellsWhy: "Writes to those sessions when a pull request they watch changes" }
                  : {}),
                view: "wide",
                enabled: false,
                state: "off",
                detail: null,
                hello: null,
              },
            ],
          };
          sources().push(source);
          return source;
        },
        // Fetching an offered source clones it: the manifest's word takes
        // the list's place, and its plugins are still off.
        pluginFetch: async (id: string) => {
          const source = sources().find((s) => s.id === id)!;
          source.commit = "0123456789abcdef";
          source.plugins = [
            {
              name: "todos",
              path: "plugins/todos",
              description:
                "The TODOs in the code, and notes to self, per project.",
              version: "0.1.0",
              run: ["node", "dist/main.js"],
              build: ["npm", "run", "build"],
              tools: ["list", "add", "finish"],
              sections: ["Todos", "Notes"],
              commands: [],
              view: null,
              enabled: false,
              state: "off",
              detail: null,
              hello: null,
            },
            {
              name: "git",
              path: "plugins/git",
              description:
                "The branch, what changed, the stashes and a graph of the log.",
              version: "0.1.0",
              run: ["node", "dist/main.js"],
              build: ["npm", "run", "build"],
              tools: ["status", "commit", "log"],
              sections: ["Git", "Branches"],
              commands: [],
              view: "full",
              enabled: false,
              state: "off",
              detail: null,
              hello: null,
            },
          ];
          return source;
        },
        // A source the list names is offered again once its clone is gone.
        pluginRemove: async (id: string) => {
          const w = window as unknown as { __pluginSources?: FakeSource[] };
          w.__pluginSources = sources().flatMap((s) =>
            s.id !== id ? [s] : s.known ? [offered()] : [],
          );
        },
        pluginCheck: async () => "fedcba9876543210",
        pluginUpdate: async (id: string) => {
          const source = sources().find((s) => s.id === id)!;
          source.commit = "fedcba9876543210";
          source.newer = null;
          return source;
        },
        pluginEnable: async (id: string, name: string, on: boolean) => {
          const source = sources().find((s) => s.id === id)!;
          const plugin = source.plugins.find((p) => p.name === name)!;
          plugin.enabled = on;
          plugin.state = on ? "starting" : "off";
          // Turned on, it is allowed what it declares; turned off, it keeps it.
          if (on) (plugin as { tellsAllowed?: boolean }).tellsAllowed = (plugin as { tells?: unknown }).tells != null;
          return source;
        },
        // Every set of open projects the window sent, for a test to read
        // back.
        pluginProjects: async (paths: string[]) => {
          const w = window as unknown as { __pluginProjects?: string[][] };
          (w.__pluginProjects ??= []).push(paths);
        },
        onPluginState: async (handler: (event: unknown) => void) => {
          (window as unknown as Record<string, unknown>).__pluginState =
            handler;
          return () => {};
        },
        onPluginSection: async (handler: (event: unknown) => void) => {
          // A test says as much of a section as it cares about; the rest
          // is what a plugin that says nothing gets.
          (window as unknown as Record<string, unknown>).__pluginSection = (
            sent: Record<string, unknown>,
          ) =>
            handler({
              detail: null,
              folded: false,
              order: 0,
              session: null,
              ...sent,
            });
          return () => {};
        },
        onPluginMark: async (handler: (event: unknown) => void) => {
          (window as unknown as Record<string, unknown>).__pluginMark = (
            sent: Record<string, unknown>,
          ) => handler({ count: null, state: null, label: null, ...sent });
          return () => {};
        },
        onPluginOpenUrl: async (handler: (event: unknown) => void) => {
          (window as unknown as Record<string, unknown>).__pluginOpenUrl =
            handler;
          return () => {};
        },
        onPluginStart: async (handler: (event: unknown) => void) => {
          (window as unknown as Record<string, unknown>).__pluginStart = (
            asked: Record<string, unknown>,
          ) =>
            handler({ name: null, worktree: false, purpose: null, agent: null, ...asked });
          return () => {};
        },
        onPluginSend: async (handler: (event: unknown) => void) => {
          (window as unknown as Record<string, unknown>).__pluginSend =
            handler;
          return () => {};
        },
        // Every outcome of a plugin's send, for a test to read back.
        pluginSent: async (project: string, request: string, outcome: string) => {
          const w = window as unknown as { __pluginSent?: unknown[] };
          (w.__pluginSent ??= []).push({ project, request, outcome });
        },
        onPluginTell: async (handler: (event: unknown) => void) => {
          (window as unknown as Record<string, unknown>).__pluginTell = handler;
          return () => {};
        },
        onPluginHeard: async (handler: (event: unknown) => void) => {
          (window as unknown as Record<string, unknown>).__pluginHeard = handler;
          return () => {};
        },
        // Every outcome of a plugin's tell, for a test to read back.
        pluginTold: async (project: string, request: string, outcome: string) => {
          const w = window as unknown as { __pluginTold?: unknown[] };
          (w.__pluginTold ??= []).push({ project, request, outcome });
        },
        // What the window says of sessions for the plugins, for a test to
        // read back.
        pluginSessionsTold: async (project: string, sessions: { id: string }[]) => {
          const w = window as unknown as { __pluginSessionsTold?: unknown[] };
          (w.__pluginSessionsTold ??= []).push({ project, sessions });
          return sessions.map((session) => session.id);
        },
        // How each plugin's start came out, for a test to read back.
        pluginStartSettled: async (project: string, request: string, started: boolean) => {
          const w = window as unknown as { __pluginStartSettled?: unknown[] };
          (w.__pluginStartSettled ??= []).push({ project, request, started });
        },
        onPluginHears: async (handler: (event: unknown) => void) => {
          (window as unknown as Record<string, unknown>).__pluginHears =
            handler;
          return () => {};
        },
        onPluginNotice: async (handler: (event: unknown) => void) => {
          (window as unknown as Record<string, unknown>).__pluginNotice =
            handler;
          return () => {};
        },
        onPluginNotify: async (handler: (event: unknown) => void) => {
          (window as unknown as Record<string, unknown>).__pluginNotify =
            handler;
          return () => {};
        },
        onPluginView: async (handler: (event: unknown) => void) => {
          (window as unknown as Record<string, unknown>).__pluginView = handler;
          return () => {};
        },
        onPluginViewData: async (handler: (event: unknown) => void) => {
          (window as unknown as Record<string, unknown>).__pluginViewData =
            handler;
          return () => {};
        },
        // Every message a plugin's page sent, for a test to read back.
        pluginViewMessage: async (request: unknown) => {
          const w = window as unknown as { __pluginViewMessages?: unknown[] };
          (w.__pluginViewMessages ??= []).push(request);
        },
        // Every action taken, for a test to read back. "explode" is the one
        // a plugin is never running for.
        pluginAction: async (request: { action: string }) => {
          const w = window as unknown as { __pluginActions?: unknown[] };
          (w.__pluginActions ??= []).push(request);
          if (request.action === "explode")
            throw new Error("the plugin is not running");
        },
        onPluginPalette: async (handler: (event: unknown) => void) => {
          (window as unknown as Record<string, unknown>).__pluginPalette =
            handler;
          return () => {};
        },
        // Every palette command picked, for a test to read back. "explode"
        // is the plugin that is never running.
        pluginPalettePick: async (request: { plugin: string }) => {
          const w = window as unknown as { __pluginPicks?: unknown[] };
          (w.__pluginPicks ??= []).push(request);
          // The core rejects with the reason as a string.
          if (request.plugin === "explode")
            return Promise.reject("the explode plugin is not running");
        },
        // What runs under a pty: whatever a test put there.
        ptyProcesses: async (id: string) => {
          const w = window as unknown as {
            __processes?: Record<string, unknown[]>;
          };
          return w.__processes?.[id] ?? [];
        },
        stopProcess: async (id: string, pid: number) => {
          const w = window as unknown as {
            __processes?: Record<string, { pid: number }[]>;
            __stopped?: [string, number][];
          };
          (w.__stopped ??= []).push([id, pid]);
          if (w.__processes?.[id])
            w.__processes[id] = w.__processes[id].filter((p) => p.pid !== pid);
        },
        onSessionEnded: async (handler: (event: { id: string; code: number | null; clean: boolean }) => void) => {
          endedHandlers.add(handler);
          // A test ends a shell the way it says through `__endPty`.
          (window as unknown as { __endPty?: typeof handler }).__endPty = (event) => {
            for (const told of endedHandlers) told(event);
          };
          return () => endedHandlers.delete(handler);
        },
        // A test tells the window an agent's minted id through `__identify`.
        onSessionIdentified: async (
          handler: (identified: { ptyId: string; sessionId: string; title: string | null }) => void,
        ) => {
          (window as unknown as { __identify?: typeof handler }).__identify = handler;
          return () => {};
        },
        onSessionEvent: async (
          handler: (event: { sessionId: string; kind: string }) => void,
        ) => {
          (
            window as unknown as {
              __sessionEvent?: (event: {
                sessionId: string;
                kind: string;
              }) => void;
            }
          ).__sessionEvent = handler;
          return () => {};
        },
        onShowRequest: async (handler: (request: unknown) => void) => {
          (window as unknown as Record<string, unknown>).__showRequest = (
            request: { session?: string | null },
          ) => handler(named(request));
          return () => {};
        },
        onPresentRequest: async (handler: (request: unknown) => void) => {
          (window as unknown as Record<string, unknown>).__presentRequest = (
            request: { session?: string | null },
          ) => handler(named(request));
          return () => {};
        },
        onDiffRequest: async (handler: (request: unknown) => void) => {
          (window as unknown as Record<string, unknown>).__diffRequest = (
            request: { session?: string | null },
          ) => handler(named(request));
          return () => {};
        },
        onTerminalRequest: async (handler: (request: unknown) => void) => {
          (window as unknown as Record<string, unknown>).__terminalRequest = (
            request: { session?: string | null },
          ) => handler(named(request));
          return () => {};
        },
        onNotifyRequest: async (handler: (request: unknown) => void) => {
          (window as unknown as Record<string, unknown>).__notifyRequest = (
            request: { session?: string | null },
          ) => handler(named(request));
          return () => {};
        },
        onNameRequest: async (handler: (request: unknown) => void) => {
          (window as unknown as Record<string, unknown>).__nameRequest = (
            request: { session?: string | null },
          ) => handler(named(request));
          return () => {};
        },
        // The conductor's calls, pushed by a test through the handler, and
        // the window's answers, read back from the list.
        // A start by the lead of a run in `__runs` that names an agent its
        // team does not have in the settings now is refused before it
        // reaches the window, as the core's tool server does.
        onConductRequest: async (handler: (request: unknown) => void) => {
          (window as unknown as Record<string, unknown>).__conductRequest = (given: {
            id: string;
            tool?: string;
            cwd: string;
            arguments?: { agent?: string };
            session?: string | null;
          }) => {
            const request = named(given);
            const w = window as unknown as {
              __runs?: Record<string, { run: { team: { name: string; members?: { agent: string }[] } } }>;
              __conductAnswers?: unknown[];
            };
            const agent = request.arguments?.agent;
            const led = request.session ? w.__runs?.[request.session]?.run.team : undefined;
            if (request.tool === "start" && agent !== undefined && led !== undefined) {
              const current = teamsInUse().find((team) => team.name === led.name) as typeof led | undefined;
              if (current !== undefined) led.members = current.members;
              const titles = (led.members ?? []).map((member) => member.agent);
              if (!titles.some((title) => title.toLowerCase() === agent.toLowerCase())) {
                (w.__conductAnswers ??= []).push({
                  id: request.id,
                  cwd: request.cwd,
                  content: null,
                  error: `${agent} is not one of ${led.name}'s agents; this session is in that team's run, which starts only the agents the team has now: ${titles.join(", ")}. Once the user adds ${agent} to the team in the settings, this run can start it.`,
                });
                return;
              }
            }
            handler(request);
          };
          return () => {};
        },
        onConductReceipt: async (handler: (receipt: unknown) => void) => {
          (window as unknown as Record<string, unknown>).__conductReceipt = handler;
          return () => {};
        },
        onConductCancel: async (handler: (request: unknown) => void) => {
          (window as unknown as Record<string, unknown>).__conductCancel =
            handler;
          return () => {};
        },
        // A question this window puts up for a call it carries out, told
        // to the other computers, kept for the test; and theirs, pushed by
        // the test through `__conductAsking`.
        conductAsking: async (id: string, cwd: string, asking: boolean, question?: unknown) => {
          const w = window as unknown as { __conductAskings?: unknown[] };
          (w.__conductAskings ??= []).push({ id, cwd, asking, question });
          return true;
        },
        onConductAsking: async (handler: (news: unknown) => void) => {
          (window as unknown as Record<string, unknown>).__conductAsking = handler;
          return () => {};
        },
        conductAnswer: async (
          id: string,
          cwd: string,
          content: string | null,
          error: string | null,
        ) => {
          const w = window as unknown as { __conductAnswers?: unknown[] };
          (w.__conductAnswers ??= []).push({ id, cwd, content, error });
        },
        // The browser's own calls, pushed by a test through the handler,
        // and the window's answers, read back from the list.
        onBrowserRequest: async (handler: (request: unknown) => void) => {
          (window as unknown as Record<string, unknown>).__browserRequest = (
            request: { session?: string | null },
          ) => handler(named(request));
          return () => {};
        },
        browserAnswer: async (
          id: string,
          cwd: string,
          content: string | null,
          error: string | null,
        ) => {
          const w = window as unknown as { __browserAnswers?: unknown[] };
          (w.__browserAnswers ??= []).push({ id, cwd, content, error });
        },
        // The settings tools' calls, pushed by a test through the handler,
        // and the window's answers, read back from the list.
        onSettingsRequest: async (handler: (request: unknown) => void) => {
          (window as unknown as Record<string, unknown>).__settingsRequest = (
            request: { session?: string | null },
          ) => handler(named(request));
          return () => {};
        },
        settingsAnswer: async (
          id: string,
          cwd: string,
          content: string | null,
          error: string | null,
        ) => {
          const w = window as unknown as { __settingsAnswers?: unknown[] };
          (w.__settingsAnswers ??= []).push({ id, cwd, content, error });
        },
        // An agent's asks for a secret, pushed by a test through the
        // handler, and what the window gives, forgets and swaps, read back
        // from the lists. The fake holds the values as the core does, and
        // answers by the contract's rules.
        onSecretRequest: async (handler: (request: unknown) => void) => {
          (window as unknown as Record<string, unknown>).__secretRequest = (
            request: { id: string; name: string; session?: string | null },
          ) => {
            const asked = { ...request, session: secretToken(request.session ?? "") };
            secretAsks.set(asked.id, { session: asked.session ?? "", name: asked.name });
            handler(asked);
          };
          return () => {};
        },
        onSecretCancel: async (handler: (request: { id: string }) => void) => {
          secretCancelTo = handler;
          (window as unknown as Record<string, unknown>).__secretCancel = (id: string) => {
            secretAsks.delete(id);
            handler({ id });
          };
          return () => {};
        },
        onSecretsChanged: async (handler: (change: { session: string; names: string[] }) => void) => {
          secretsChangedTo = handler;
          (window as unknown as Record<string, unknown>).__secretsChanged = (change: {
            session: string;
            names: string[];
          }) => handler({ ...change, session: secretToken(change.session) });
          return () => {};
        },
        secretGive: async (id: string, cwd: string, value: string | null) => {
          const w = window as unknown as { __secretGives?: unknown[] };
          (w.__secretGives ??= []).push({
            id,
            cwd,
            given: value !== null,
            length: value?.length ?? 0,
            value,
          });
          const ask = secretAsks.get(id);
          if (ask === undefined) throw new Error("This ask has ended.");
          if (value !== null && value.length < 4) throw new Error("A secret needs at least four characters.");
          secretAsks.delete(id);
          if (value === null) return;
          (secretValues[ask.session] ??= {})[ask.name] = value;
          secretsTell(ask.session);
        },
        secretForget: async (cwd: string, session: string, name: string) => {
          const w = window as unknown as { __secretForgets?: unknown[] };
          (w.__secretForgets ??= []).push({ cwd, session, name });
          delete secretValues[session]?.[name];
          for (const [id, ask] of secretAsks)
            if (ask.session === session && ask.name === name) {
              secretAsks.delete(id);
              secretCancelTo?.({ id });
            }
          secretsTell(session);
        },
        secretNames: async () =>
          Object.fromEntries(
            Object.entries(secretValues)
              .map(([session, values]) => [session, Object.keys(values).sort()] as const)
              .filter(([, names]) => names.length > 0),
          ),
        secretSwap: async (cwd: string, session: string, text: string) => {
          // A test sets __secretSwapPlan to hold the answer until it calls
          // __secretSwapRelease, never to answer, or to fail with a message.
          const w = window as unknown as {
            __secretSwaps?: unknown[];
            __secretSwapPlan?: { hold?: boolean; never?: boolean; fail?: string };
            __secretSwapRelease?: () => void;
          };
          (w.__secretSwaps ??= []).push({ cwd, session, text });
          const plan = w.__secretSwapPlan ?? {};
          if (plan.fail !== undefined) throw new Error(plan.fail);
          if (plan.never === true) await new Promise(() => {});
          if (plan.hold === true)
            await new Promise<void>((resolve) => {
              w.__secretSwapRelease = resolve;
            });
          const values = Object.entries(secretValues[session] ?? {}).sort((a, b) => b[1].length - a[1].length);
          let out = text;
          const swapped = new Set<string>();
          for (const [name, value] of values) {
            if (!out.includes(value)) continue;
            out = out.split(value).join(`{{secret:${name}}}`);
            swapped.add(name);
          }
          return { text: out, names: [...swapped].sort() };
        },
        worktreeAdd: async (project: string, name: string) =>
          `${project}/.claude/worktrees/${name}`,
        takeWork: async () => {
          throw new Error("The fake core takes no work");
        },
        orchestratorDir: async () => orchestratorFolder,
        chatsDir: async () => {
          if (chatsError !== null) throw chatsError;
          return { dir: chatsFolder, foreign: chatsForeign };
        },
        // The worktrees a test has put under a project, in __worktrees by
        // project, and what was asked for, in __worktreeReads; removing one
        // takes it out of the list.
        worktrees: async (project: string, names: string[]) => {
          const w = window as unknown as {
            __worktrees?: Record<string, { name: string }[]>;
            __worktreeReads?: string[][];
          };
          (w.__worktreeReads ??= []).push(names);
          return (w.__worktrees?.[project] ?? []).filter((tree) => names.includes(tree.name));
        },
        worktreeRemove: async (project: string, name: string) => {
          const w = window as unknown as {
            __worktrees?: Record<
              string,
              { name: string; merged: boolean; dirty: boolean }[]
            >;
          };
          const list = w.__worktrees?.[project] ?? [];
          const tree = list.find((t) => t.name === name);
          if (tree === undefined) throw new Error(`no worktree ${name}`);
          if (tree.dirty || !tree.merged)
            throw new Error(`${name} has work in it`);
          w.__worktrees![project] = list.filter((t) => t.name !== name);
        },
        // The record of what is on screen, for a test to read back.
        setSelection: async (project: string, selection: unknown) => {
          (window as unknown as Record<string, unknown>).__selection = {
            project,
            selection,
          };
        },
        // A file's size from `__sizes` by path, 2 KB for any other; a path
        // ending in a slash is a folder; one with "missing" in it is not
        // there.
        fileInfo: async (path: string) => {
          if (path.includes("missing"))
            throw new Error(`could not read ${path}: No such file`);
          const sizes = (window as unknown as { __sizes?: Record<string, number> }).__sizes ?? {};
          if (path.endsWith("/")) return { size: 0, dir: true };
          return { size: sizes[path] ?? 2048, dir: false };
        },
        // The notes a test gives a session's token, written out as a
        // page under the fake home when asked for; the tokens let go of
        // are kept for the test to read.
        notesKept: async (_project: string, token: string, page: boolean) => {
          // A test names the session by its agent's id, as the tools' calls do.
          const id = Object.keys(tokens).find((key) => tokens[key] === token) ?? token;
          const kept = (
            window as unknown as { __notes?: Record<string, { standing: number; brief: boolean; open?: number }> }
          ).__notes?.[id];
          if (kept === undefined) return { standing: 0, brief: false, open: 0, page: null };
          return { open: 0, ...kept, page: page ? `/home/.workbench/notes/${token}/Notes.md` : null };
        },
        notesBriefing: async (_project: string, token: string) =>
          (window as unknown as { __briefings?: Record<string, string> }).__briefings?.[token] ?? null,
        // How a conversation is taken up again: whole unless a test says
        // it goes on from its notes.
        goingOn: async () =>
          (window as unknown as { __goingOn?: unknown }).__goingOn ?? {
            context: null,
            idle: null,
            goesOn: false,
            briefing: null,
          },
        usageTokens: async () => JSON.parse(localStorage.getItem("fake.usageTokens") ?? "{}"),
        usageLog: async () => {},
        notesForget: async (project: string, tokens: string[]) => {
          const w = window as unknown as { __notesForgotten?: { project: string; tokens: string[] }[] };
          (w.__notesForgotten ??= []).push({ project, tokens });
        },
        // Teams and their runs: the file's own teams, else those a test
        // gives as the file's workflows would, and the runs a test gives by
        // session token. A run's end is kept for the test to read, and
        // `__runChanged` tells the window a run moved, as the core would.
        // Teams made from workflows are the core's to make and to test; the
        // fake gives only the teams a test hands it.
        teamsInUse: async () => teamsInUse(),
        // A draft's problems in the core's order, for the cases the specs
        // try: its name, a name taken, no room, no agents, a gate without
        // its agent, a path outside the project, then a quiet hint for a path no file in
        // `__projectFiles` matches. The core's own tests hold the rest.
        teamCheck: async (
          _project: string,
          draft: {
            name: string;
            lead?: { agent?: string; models?: { harness: string; model: string }[] };
            plan?: string;
            build?: string;
            members: { agent: string }[];
            gates: { who: string; when?: "plan" | "change"; touches?: string[] }[];
          },
          editing: string | null,
          folders: string[],
        ) => {
          const problems: { text: string; quiet: boolean; step?: "plan" | "build" }[] = [];
          const refused = (text: string, step?: "plan" | "build") =>
            problems.push(step === undefined ? { text, quiet: false } : { text, quiet: false, step });
          const name = draft.name.trim();
          if (name === "") refused("A team needs a name.");
          else if ([...name].length > 40) refused("A team's name is 40 characters at most.");
          else if (/["\u0000-\u001f\u007f]/.test(name))
            refused("A team's name has no quotation marks and nothing unprintable.");
          const others = teamsInUse().filter(
            (team) => editing === null || team.name.toLowerCase() !== editing.trim().toLowerCase(),
          );
          if (name !== "" && others.some((team) => team.name.toLowerCase() === name.toLowerCase()))
            refused(`There is already a team called ${name}.`);
          if (others.length >= 16) refused("The settings hold 16 teams at most.");
          const called = name === "" ? "the team" : name;
          if (draft.members.length === 0)
            refused(`${called[0].toUpperCase()}${called.slice(1)} needs at least one agent.`);
          const hasMember = (who: string) =>
            draft.members.some((member) => member.agent.toLowerCase() === who.toLowerCase());
          const readsOnlyShipped = new Set(["researcher", "reviewer", "security reviewer", "cloud architect"]);
          const ownAgents = (readSettings()?.agents ?? []) as {
            shipped?: string;
            title: string;
            readsOnly?: boolean;
          }[];
          const isReadOnly = (title: string) => {
            const lower = title.trim().toLowerCase();
            const own = ownAgents.find((a) => a.shipped === undefined && a.title.trim().toLowerCase() === lower);
            if (own !== undefined) return own.readsOnly === true;
            const changed = ownAgents.find(
              (a) =>
                a.shipped !== undefined &&
                (a.shipped.trim().toLowerCase() === lower || a.title.trim().toLowerCase() === lower),
            );
            if (changed !== undefined) return changed.readsOnly === true;
            return readsOnlyShipped.has(lower);
          };
          if (draft.plan !== undefined && !hasMember(draft.plan.trim()))
            refused(
              `${called[0].toUpperCase()}${called.slice(1)} names "${draft.plan.trim()}" to plan, which is not one of its agents.`,
              "plan",
            );
          if (draft.build !== undefined) {
            const build = draft.build.trim();
            if (!hasMember(build))
              refused(
                `${called[0].toUpperCase()}${called.slice(1)} names "${build}" to build, which is not one of its agents.`,
                "build",
              );
            else if (isReadOnly(build)) refused(`${build} only reads and cannot build for ${called}.`, "build");
          } else if (draft.lead?.agent !== undefined && draft.lead.agent.trim() !== "" && isReadOnly(draft.lead.agent)) {
            const leadAgent = draft.lead.agent.trim();
            refused(
              `The lead of ${called} works as ${leadAgent}, which only reads, so ${called} needs another agent to build.`,
              "build",
            );
          }
          for (const gate of draft.gates)
            if (!hasMember(gate.who))
              refused(`A gate of ${called} waits for "${gate.who}", which is not one of its agents.`);
          const fits = (glob: string) =>
            glob.trim() !== "" &&
            !/[`\u0000-\u001f]/.test(glob) &&
            glob.split("/").every((part) => part !== "" && part !== "." && part !== "..");
          for (const gate of draft.gates)
            for (const bad of (gate.touches ?? []).filter((glob) => !fits(glob)))
              refused(
                `The gate of ${gate.who} in ${called} holds for paths in the project, such as infra/**, not "${bad}".`,
              );
          const leadAgent = draft.lead?.agent?.trim() || undefined;
          const planner = draft.plan?.trim() || leadAgent;
          const builder = draft.build?.trim() || leadAgent;
          for (const gate of draft.gates) {
            if (!hasMember(gate.who)) continue;
            if (gate.when === "plan" && planner !== undefined && planner.toLowerCase() === gate.who.trim().toLowerCase())
              problems.push({ text: `${gate.who.trim()} both plans and approves the plan.`, quiet: true, step: "plan" });
            if (gate.when === "change" && builder !== undefined && builder.toLowerCase() === gate.who.trim().toLowerCase())
              problems.push({ text: `${gate.who.trim()} both builds and approves the change.`, quiet: true, step: "build" });
          }
          if (
            draft.build === undefined &&
            draft.members.length > 0 &&
            draft.members.every((member) => member.agent.trim() === "" || isReadOnly(member.agent))
          )
            problems.push({
              text: "The lead builds: no other agent of the team can change files.",
              quiet: true,
              step: "build",
            });
          if (folders.length > 0) {
            const files = (window as unknown as { __projectFiles?: string[] }).__projectFiles ?? [
              "src/main.ts",
              "infra/main.tf",
            ];
            const matches = (glob: string, path: string) =>
              new RegExp(
                `^${glob
                  .replace(/[.+^${}()|[\]\\]/g, "\\$&")
                  .replace(/\*\*/g, "\u0000")
                  .replace(/\*/g, "[^/]*")
                  .replace(/\u0000/g, ".*")}$`,
              ).test(path);
            const hinted = new Set<string>();
            for (const glob of draft.gates.flatMap((gate) => (gate.touches ?? []).filter(fits)))
              if (!hinted.has(glob) && !files.some((path) => matches(glob, path))) {
                hinted.add(glob);
                problems.push({ text: `No file in the open projects matches ${glob} yet.`, quiet: true });
              }
          }
          return problems;
        },
        // A run is read whole each time; `__runReads` counts the reads by
        // token, for a spec to see how often the window asks. A read fails
        // while a test sets `__runStateFails` to why.
        reviewNext: async (_project: string, token: string, held = false) => {
          const w=window as unknown as { __reviewNext?:Record<string,unknown>; __reviewHolds?:string[] };
          if (held) { (w.__reviewHolds ??=[]).push(token); return null; }
          return w.__reviewNext?.[token] ?? null;
        },
        runState: async (_project: string, token: string) => {
          const w = window as unknown as {
            __runs?: Record<string, unknown>;
            __runReads?: Record<string, number>;
            __runStateFails?: string;
            __runStateTakes?: number;
            __runReply?: Promise<void>;
          };
          (w.__runReads ??= {})[token] = (w.__runReads[token] ?? 0) + 1;
          if (w.__runStateFails !== undefined) throw new Error(w.__runStateFails);
          const run = w.__runs?.[token] as { run?: { team?: { name: string; members?: unknown } } } | undefined;
          if (run === undefined) return null;
          if (w.__runReply) await w.__runReply;
          // A read takes `__runStateTakes` milliseconds, and answers what
          // the run was when it began, as a long read of a large run does.
          if (w.__runStateTakes !== undefined) {
            const began = structuredClone(run);
            await new Promise((done) => setTimeout(done, w.__runStateTakes));
            return { reasonMost: 500, ...began };
          }
          // Its agents are those the team has in the settings now.
          const led = run.run?.team;
          const current = teamsInUse().find((team) => team.name === led?.name) as typeof led;
          if (led !== undefined && current?.members !== undefined) led.members = current.members;
          return { reasonMost: 500, ...run };
        },
        // A run's end fails while a test sets `__runEndFails` to why, and
        // never answers while it sets `__runEndHeld`.
        runEnd: async (project: string, token: string) => {
          const w = window as unknown as {
            __runs?: Record<string, unknown>;
            __runsEnded?: { project: string; token: string }[];
            __runEndFails?: string;
            __runEndHeld?: boolean;
          };
          if (w.__runEndHeld) return new Promise<never>(() => {});
          if (w.__runEndFails !== undefined) throw new Error(w.__runEndFails);
          (w.__runsEnded ??= []).push({ project, token });
          const led = w.__runs?.[token] !== undefined;
          if (led) delete w.__runs![token];
          return led;
        },
        runWaive: async (_project: string, token: string, gate: number, reason: string, seen: unknown) => {
          const w = window as unknown as {
            __runs?: Record<string, unknown>;
            __waivers?: { token: string; gate: number; reason: string }[];
            __waiveTakes?: number;
            __runReply?: Promise<void>;
          };
          if (w.__runReply) await w.__runReply;
          if (w.__waiveTakes !== undefined) await new Promise((done) => setTimeout(done, w.__waiveTakes));
          if (w.__runs?.[token] === undefined) throw new Error("That session is in no run.");
          if (reason.trim() === "") throw new Error("A waiver says why.");
          if ([...reason.trim()].length > 500) throw new Error("A waiver's reason is 500 characters at most.");
          // Refused, as the core refuses it, when the run moved on from
          // what the window showed.
          type Shown = {
            plan: { hash: string } | null;
            places: { folder: string; base: string | null; change: { ok: string } | { error: string } }[];
          };
          const now = w.__runs[token] as Shown;
          const showing = {
            plan: now.plan?.hash ?? null,
            changes: now.places.map((place) => ({
              folder: place.folder,
              change: "ok" in place.change ? place.change.ok : null,
              base: place.base,
            })),
          };
          if (JSON.stringify(showing) !== JSON.stringify(seen))
            throw new Error(
              "The work changed since the gates were read, so the gate is not waived. Look at it again, and waive it again if it still should pass.",
            );
          (w.__waivers ??= []).push({ token, gate, reason: reason.trim() });
          const waiver = { gate, reason: reason.trim(), at: Math.floor(Date.now() / 1000) };
          // The run stands as the core would have it: the gate waived, and
          // the line counting it, with the next that holds and why.
          type Held = { gate: { id: number }; standing: string; reason: string | null; waiver: unknown };
          const run = w.__runs![token] as { gates: Held[]; line: string };
          const held = run.gates.find((one) => one.gate.id === gate);
          if (held !== undefined) Object.assign(held, { standing: "waived", reason: null, waiver });
          const needed = run.gates.filter((one) => one.standing !== "notNeeded");
          const open = needed.filter((one) => one.standing === "waiting" || one.standing === "outOfDate");
          const count = `Gates ${needed.length - open.length} of ${needed.length}`;
          run.line = open.length === 0 ? count : `${count} · ${open[0].reason}`;
          return waiver;
        },
        runAllowRound: async (_project: string, token: string, gate: number, seen: unknown) => {
          const w = window as unknown as {
            __runs?: Record<string, unknown>;
            __allowed?: { token: string; gate: number }[];
            __allowRoundFails?: string;
            __allowRoundTakes?: number;
            __runReply?: Promise<void>;
          };
          if (w.__runReply) await w.__runReply;
          if (w.__allowRoundTakes !== undefined) await new Promise((done) => setTimeout(done, w.__allowRoundTakes));
          if (w.__runs?.[token] === undefined) throw new Error("That session is in no run.");
          if (w.__allowRoundFails !== undefined) throw new Error(w.__allowRoundFails);
          type Shown = {
            plan: { hash: string } | null;
            places: { folder: string; base: string | null; change: { ok: string } | { error: string } }[];
          };
          const now = w.__runs[token] as Shown;
          const showing = {
            plan: now.plan?.hash ?? null,
            changes: now.places.map((place) => ({
              folder: place.folder,
              change: "ok" in place.change ? place.change.ok : null,
              base: place.base,
            })),
          };
          if (JSON.stringify(showing) !== JSON.stringify(seen))
            throw new Error(
              "The work changed since the gates were read, so no round is allowed. Look at the gate again, and allow the round again if it still should go ahead.",
            );
          // The gate stands as the core would have it: its limit raised by
          // one, so it takes a verdict again.
          type Held = {
            gate: { id: number; who: string; when: string; rounds: number };
            atLimit: boolean;
            asks: number;
            allowed?: number;
            allowances?: { gate: number; folder: string | null; at: number }[];
            reason: string;
          };
          const run = w.__runs[token] as { gates: Held[]; waitsForTheUser: boolean };
          const held = run.gates.find((one) => one.gate.id === gate);
          if (held === undefined) throw new Error(`The run has no gate ${gate}.`);
          if (!held.atLimit) throw new Error(`${held.gate.who}'s gate does not wait for the user, so it needs no other round: ${held.reason}.`);
          (w.__allowed ??= []).push({ token, gate });
          const allowance = { gate, folder: held.gate.when === "plan" ? null : now.places[0]?.folder ?? null, at: Math.floor(Date.now() / 1000) };
          const next = held.asks + 1;
          const nth = `${next}${next % 10 === 1 && next % 100 !== 11 ? "st" : next % 10 === 2 && next % 100 !== 12 ? "nd" : next % 10 === 3 && next % 100 !== 13 ? "rd" : "th"}`;
          Object.assign(held, {
            atLimit: false,
            allowed: (held.allowed ?? 0) + 1,
            allowedAt: allowance.at,
            allowances: [...(held.allowances ?? []), allowance],
            reason: `the user allowed ${held.gate.who} a ${nth} round on the ${held.gate.when}`,
          });
          run.waitsForTheUser = false;
          return [allowance];
        },
        onRunChanged: async (handler: (changed: { lead: string }) => void) => {
          (window as unknown as Record<string, unknown>).__runChanged = handler;
          return () => {};
        },
        // One pixel of PNG for any image asked for; a PDF as itself; a
        // path with "missing" in it, or one a test put in `__gone`, is not
        // there.
        readMedia: async (path: string) => {
          const away = (window as unknown as { __gone?: string[] }).__gone ?? [];
          if (path.includes("missing") || away.includes(path)) throw "this file is gone";
          if (path.endsWith(".pdf"))
            return { mime: "application/pdf", data: "JVBERi0=", size: 5 };
          if (path.endsWith(".md")) {
            // What the document says now: a test edits it behind the viewer.
            const text =
              (window as unknown as { __markdown?: string }).__markdown ??
              "# Draft\n\nHello *there*, <b>plain</b>.\n";
            return { mime: "text/markdown", data: btoa(text), size: text.length };
          }
          const pages = (window as unknown as { __pages?: Record<string, string> }).__pages;
          if (pages?.[path] !== undefined)
            return { mime: "text/html", data: btoa(pages[path]), size: pages[path].length };
          if (path.endsWith(".html"))
            return {
              mime: "text/html",
              data: btoa(
                "<h1 id='page'>A page</h1><script>document.body.appendChild(Object.assign(document.createElement('p'),{id:'ran',textContent:'ran'}))</script>",
              ),
              size: 100,
            };
          // A diagram a test wrote, by its path.
          const diagrams = (window as unknown as { __diagrams?: Record<string, string> }).__diagrams;
          if (diagrams?.[path] !== undefined)
            return { mime: "text/vnd.mermaid", data: btoa(diagrams[path]), size: diagrams[path].length };
          if (path.endsWith(".mmd"))
            return {
              mime: "text/vnd.mermaid",
              data: btoa("graph TD; A[Start] --> B[End]"),
              size: 28,
            };
          return {
            mime: "image/png",
            data: "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC",
            size: 70,
          };
        },
        // Each file asked for outside the project is kept as
        // `/kept/<n>/<name>`; the paths forgotten are listed in
        // `__forgotten`.
        keepMedia: async (files: string[], project: string) => {
          const w = window as unknown as { __copies?: number };
          return files.map((file) => {
            const inside = file.startsWith(`${project}/`) && !file.includes("/worktrees/");
            if (inside) return null;
            w.__copies = (w.__copies ?? 0) + 1;
            return `/kept/${w.__copies}/${file.split("/").pop()}`;
          });
        },
        forgetMedia: async (files: string[]) => {
          const w = window as unknown as { __forgotten?: string[] };
          (w.__forgotten ??= []).push(...files);
        },
        mediaGone: async (files: string[]) => {
          const away = (window as unknown as { __gone?: string[] }).__gone ?? [];
          return files.map((file) => file.includes("missing") || away.includes(file));
        },
        // A document's image is one a test put in `__images` by the path the
        // document names it by, and is not there otherwise. Each read is
        // kept in `__imageReads`.
        readDocumentImage: async (root: string, document: string, file: string) => {
          const w = window as unknown as {
            __images?: Record<string, { mime: string; data: string; size: number }>;
            __imageReads?: { root: string; document: string; file: string }[];
          };
          (w.__imageReads ??= []).push({ root, document, file });
          const found = w.__images?.[file];
          if (found === undefined) throw new Error(`${file} is not there`);
          return found;
        },

        // An image on the web, fetched by the core: each address asked for
        // is kept in `__webFetches`, and every one is a red pixel.
        fetchWebImage: async (address: string) => {
          const w = window as unknown as { __webFetches?: string[] };
          (w.__webFetches ??= []).push(address);
          return {
            mime: "image/png",
            data: "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC",
            size: 70,
          };
        },

        // A page's folder at an address of its own for each drawing, as the
        // app serves it on Windows, so a test can answer for its files with
        // a route: the page's path in base64, then the drawing's number.
        pageFilesBase: async (page: string) => {
          const w = window as unknown as { __drawings?: number };
          w.__drawings = (w.__drawings ?? 0) + 1;
          return `http://chord-page.localhost/${btoa(page).replace(/[^a-z0-9]/gi, "")}-${w.__drawings}/`;
        },
        // What a page could load anyhow, from `__pageAnyhow` by the page's
        // path; nothing when it is not there. Each ask is counted in
        // `__pageAnyhowAsked`.
        pageAnyhow: async (page: string) => {
          const w = window as unknown as {
            __pageAnyhow?: Record<string, { folder: string[]; files: { file: string; refused: string | null }[] }>;
            __pageAnyhowAsked?: number;
          };
          w.__pageAnyhowAsked = (w.__pageAnyhowAsked ?? 0) + 1;
          return w.__pageAnyhow?.[page] ?? { folder: [], files: [] };
        },
        // A drawing loaded anyhow, at a base of the form the app gives one:
        // the drawing's address, then the folders from the project's down
        // to the page's. The script files allowed are kept by the base, so
        // the frame drawn for it may run them, as the app's would. Each base
        // given is kept in `__anyhowBases`; while `__pageAnyhowHeld` is set,
        // the answer waits for it.
        pageFilesAnyhow: async (page: string, _root: string | null, shown: string[]) => {
          const w = window as unknown as {
            __drawings?: number;
            __anyhowBases?: string[];
            __pageAnyhowHeld?: Promise<void>;
            __pageAnyhow?: Record<string, { folder: string[]; files: { file: string; refused: string | null }[] }>;
            __anyhowScripts?: Record<string, string[]>;
          };
          await w.__pageAnyhowHeld;
          const known = w.__pageAnyhow?.[page] ?? { folder: [], files: [] };
          // Only what the user was shown is allowed, as the app does.
          const found = {
            folder: known.folder,
            files: known.files.map((one) =>
              one.refused === null && !shown.includes(one.file)
                ? { ...one, refused: "was not on the list when Load anyhow was clicked" }
                : one,
            ),
          };
          w.__drawings = (w.__drawings ?? 0) + 1;
          const folders = found.folder.map((name) => `${encodeURIComponent(name)}/`).join("");
          const base = `http://chord-page.localhost/${btoa(page).replace(/[^a-z0-9]/gi, "")}-${w.__drawings}/${folders}`;
          (w.__anyhowScripts ??= {})[base] = found.files
            .filter((one) => one.refused === null && /\.m?js$/.test(one.file))
            .map((one) => new URL(one.file, base).href);
          (w.__anyhowBases ??= []).push(base);
          return { base, files: found.files };
        },
        // A frame's document at an address of its own, as the app serves it
        // on Windows, answered by the route `installFakeCore` sets up.
        // `__pageFrameRefused` makes it refuse, as an app that cannot keep
        // the document would.
        pageWatch: async (_id: string, _revision: number, live: string[], snapshot: string, images?: string) => {
          const w = window as unknown as { __livePages?: [string[], string, string?] };
          w.__livePages = [live, snapshot, images ?? w.__livePages?.[2]];
        },
        pageRecovery: async () => {
          const saved = sessionStorage.getItem("fake.pageRecovery");
          sessionStorage.removeItem("fake.pageRecovery");
          return ["fake", saved ? JSON.parse(saved) : null];
        },
        pageFrame: async (html: string, drawing?: string) => {
          const w = window as unknown as {
            __frames?: number;
            __pageFrameRefused?: boolean;
            __anyhowScripts?: Record<string, string[]>;
            __frameDocument: (id: string, html: string, scripts: string[]) => Promise<void>;
          };
          if (w.__pageFrameRefused) throw new Error("the document could not be kept");
          w.__frames = (w.__frames ?? 0) + 1;
          const id = `${Date.now().toString(36)}-${w.__frames}`;
          await w.__frameDocument(id, html, (drawing && w.__anyhowScripts?.[drawing]) || []);
          return `http://chord-page.localhost/frame/${id}`;
        },
        forgetPageFrame: async () => {},
        // Each drawing let go, by its base, in `__forgottenDrawings`.
        forgetPageFiles: async (base: string) => {
          const w = window as unknown as { __forgottenDrawings?: string[] };
          (w.__forgottenDrawings ??= []).push(base);
        },
        // Why a page may not load a file, from `__pageRefusals` by the path
        // the page gave; any other is there.
        checkPageFile: async (_page: string, file: string) => {
          const refusals =
            (window as unknown as { __pageRefusals?: Record<string, string> }).__pageRefusals ?? {};
          if (refusals[file] !== undefined) throw new Error(refusals[file]);
          return { mime: "image/png", size: 70 };
        },

        // The relay, as the account has it for a test: on, with the machines
        // of the projects open, each named by its id, or off where none is
        // on another machine, unless a test puts `{ relay, machines }` in `fake.relay` before the window
        // loads, or changes it later with `__setRelay`. Each look is
        // counted in `__relayLooks`, and each opening in `__remoteCalls`.
        machineLists: async () => ({ seq: listSeq, known: localStorage.getItem("fake.machineLists") !== null && localStorage.getItem("fake.machinesUnknown") !== "true", machines: machineLists() }),
        onMachineListsChanged: async (handler: (change: MachineChanges) => void) => {
          const fake = window as unknown as { __setMachineLists?: (next: MachineList[]) => void };
          fake.__setMachineLists = (machines) => {
            const removed = machineLists().map(m => m.device).filter(id => !machines.some(m => m.device === id));
            localStorage.setItem("fake.machineLists", JSON.stringify(machines));
            handler({ seq: ++listSeq, known: true, machines, removed });
          };
          return () => { delete fake.__setMachineLists; };
        },
        relayMachines: async () => relayRead(),
        relayLook: async () => {
          const w = window as unknown as { __relayLooks?: number };
          w.__relayLooks = (w.__relayLooks ?? 0) + 1;
        },
        relayOpen: async (device: string) => {
          const machine = relayRead().machines.find((m: { device: string }) => m.device === device);
          if (machine === undefined || !machine.choosable) throw new Error(`${device} is not there to open`);
          const host = `chord://${machine.machine}`;
          remoteCalls().push(`relay open ${device}`);
          // A test holds the opening with `__relayOpenHold`.
          await (window as unknown as { __relayOpenHold?: Promise<void> }).__relayOpenHold;
          // A machine that stops answering as it is opened, as a test says
          // in `fake.relayOpenFails`.
          const fails = localStorage.getItem("fake.relayOpenFails");
          if (fails !== null) throw new Error(fails);
          // A machine whose Chord is too old for this app: its daemon
          // refuses the hello, and the app says what it heard first.
          const old = (window as unknown as { __openTooOld?: Record<string, unknown> }).__openTooOld;
          if (old !== undefined) {
            const heard = (window as unknown as { __remoteDaemon?: (seen: unknown) => void }).__remoteDaemon;
            heard?.({ host, waiting: null, installed: null, running: null, refused: "daemon", at: Date.now(), ...old });
            throw new Error(`${host}: the daemon speaks protocol 1, this app 2 to 3`);
          }
          return { host, version: machine.chordVersion, canCreateProject: machine.canCreateProject ?? true };
        },
        // A machine asked to update answers as `fake.relayUpdate` says, by
        // device: `{ updated }`, `{ current }`, `{ desktop: true }` or
        // `{ error }`, and updated to 1.0.0 where it says nothing. Each ask is in `__remoteCalls`.
        relayUpdate: async (device: string) => {
          remoteCalls().push(`relay update ${device}`);
          const said = JSON.parse(localStorage.getItem("fake.relayUpdate") ?? "{}")[device] ?? { updated: "1.0.0" };
          await new Promise((settle) => setTimeout(settle, 50));
          if (said.error !== undefined) throw new Error(said.error);
          return said;
        },
        onRelayChanged: async (handler: () => void) => {
          (window as unknown as Record<string, unknown>).__setRelay = (read: unknown) => {
            localStorage.setItem("fake.relay", JSON.stringify(read));
            handler();
          };
          return () => {};
        },
        // This machine as a host, as a test puts `{ open, keepAwake,
        // heldAwake, attached }` in `fake.hosting` before the window loads,
        // or changes it later with `__setHosting`: closed to other machines
        // unless it says otherwise. Each change the window asks for is
        // counted in `__hostingCalls`, and told back as the app tells it.
        ...(() => {
          const owner = () => heldAccount.overview.signedIn && !heldAccount.overview.signedOutEverywhere
            ? heldAccount.overview.login ?? "account" : null;
          const key = () => "fake.hosting." + owner();
          const read = () => {
            const seed = localStorage.getItem("fake.hosting");
            if (owner() && seed) {
              localStorage.setItem(key(), seed);
              localStorage.removeItem("fake.hosting");
            }
            return {
              open: false, keepAwake: false, heldAwake: false, attached: [], answered: false,
              ...JSON.parse(localStorage.getItem(key()) ?? "{}"),
              owner: owner(),
            };
          };
          const w = window as unknown as { __hostingCalls?: string[]; __hostingHeard?: () => void };
          const change = (call: string, edit: (state: Record<string, unknown>) => void) => {
            (w.__hostingCalls ??= []).push(call);
            const state = read();
            edit(state);
            localStorage.setItem(key(), JSON.stringify(state));
            w.__hostingHeard?.();
          };
          return {
            hostingState: async () => read(),
            hostingSet: async (open: boolean | null) =>
              change(`open ${open}`, (state) => {
                state.answered = true;
                if (open === null) return;
                state.open = open;
                if (!open) state.attached = [];
              }),
            hostingKeepAwake: async (on: boolean) => change(`keep awake ${on}`, (state) => (state.keepAwake = on)),
            hostingDisconnect: async (device: string) =>
              change(`disconnect ${device}`, (state) => {
                state.attached = (state.attached as { device: string }[]).filter((one) => one.device !== device);
              }),
            onHostingChanged: async (handler: () => void) => {
              w.__hostingHeard = handler;
              (window as unknown as Record<string, unknown>).__setHosting = (state: unknown) => {
                localStorage.setItem(key(), JSON.stringify(state));
                handler();
              };
              return () => {};
            },
          };
        })(),
        cloneHome: async () => "/home/user",
        cloneAvailable: async () => ({ supported: !localStorage.getItem("fake.oldClone"), version: null }),
        cloneKnown: async (host: string, projects: CloneSource[]) =>
          projects.filter(p => p.machine !== host && p.identity.remote.startsWith("github.com/"))
            .map(p => ({ ...p, address: addressOf("https://" + p.identity.remote) })),
        cloneParse: async (_: string, text: string) => addressOf(text),
        cloneCheck: async (_: string, source: string | CloneSource["identity"], parent: string) => {
          remoteCalls().push("check " + parent);
          await (window as unknown as { __checkHold?: Promise<void> }).__checkHold;
          const answer = localStorage.getItem("fake.check");
          if (answer) return JSON.parse(answer);
          if (typeof source !== "string") return { state: "readable", url: "https://" + source.remote };
          const address = addressOf(source);
          return { state: "readable", url: address.first === "ssh" ? address.ssh : address.https };
        },
        cloneTrust: async (_: string, _key: unknown, parent: string) => {
          remoteCalls().push("trust " + parent);
          localStorage.removeItem("fake.check");
        },
        cloneTarget: async (_: string, name: string) => {
          if (localStorage.getItem("fake.existing") === name || name === "existing") return "same";
          return localStorage.getItem("fake.occupied") === name || name === "taken" ? "other" : "absent";
        },
        cloneStart: async (parent: string, name: string, url: string, subpath: string | null) => {
          const path = parent + "/" + name;
          const destination = subpath ? path + "/" + subpath : path;
          projectIdentities[destination] = { identity: { remote: addressOf(url).remote, subpath } };
          return sendClone({ id: crypto.randomUUID(), path, project: subpath ? path + "/" + subpath : path,
            remote: addressOf(url).remote, percent: 24, state: "running", message: null });
        },
        cloneJobs: async (host: string) => cloneJobs().filter(job => (hostFromProject(job.path) ?? "") === host),
        cloneCancel: async (_: string, id: string) => sendClone({ ...cloneJobs().find(job => job.id === id)!, state: "cancelled" }),
        clonePublicKey: async () => JSON.parse(localStorage.getItem("fake.public") ?? "null"),
        cloneMakeKey: async () => "ssh-ed25519 ExampleOnly desktop",
        onCloneProgress: async (handler: typeof progress) => {
          progress = handler;
          return () => { progress = undefined; };
        },
        remoteDirs: async (target: string, path: string) => {
          if (path === localStorage.getItem("fake.missingDir")) throw new Error("Missing folder");
          const base = path === "" ? `${target}/home/ada` : path;
          const names = base.endsWith("/home/ada")
            ? ["dev", "notes"]
            : base.endsWith("/dev")
              ? ["demo", "tools"]
              : [];
          return {
            path: base,
            dirs: names.map((name) => ({ name, path: `${base}/${name}` })),
          };
        },
        // A machine's connection, as the app tells where it stands: a test
        // drops it, brings it back with a tail or a resync, and sees what
        // the window asked, through `__remoteState` and `__remoteCalls`.
        remoteDisconnect: async (host: string) => {
          remoteCalls().push(`disconnect ${host}`);
          remoteState()?.({ host, state: "disconnected" });
        },
        remoteRetry: async (host: string) => {
          remoteCalls().push(`retry ${host}`);
          remoteState()?.({
            host,
            state: "reconnecting",
            kept: true,
            tries: 1,
            trying: true,
            nextIn: null,
            offline: false,
          });
        },
        // A restart drops the connection, as the app's does, and the test
        // brings the host back; a retire steps aside where `__retires` says.
        remoteRestart: async (host: string) => {
          remoteCalls().push(`restart ${host}`);
          remoteState()?.({
            host,
            state: "reconnecting",
            kept: true,
            tries: 0,
            trying: true,
            nextIn: null,
            offline: false,
            reason: "restarting",
          });
        },
        remoteRetire: async (host: string) => {
          remoteCalls().push(`retire ${host}`);
          return (window as unknown as { __retires?: boolean }).__retires === true;
        },
        // What each machine's daemon said this run, for a window loaded
        // after: a test puts it in `fake.remoteDaemons` before it loads.
        remoteDaemons: async () => JSON.parse(localStorage.getItem("fake.remoteDaemons") ?? "[]"),
        onRemoteDaemon: async (handler: (seen: unknown) => void) => {
          (window as unknown as Record<string, unknown>).__remoteDaemon = handler;
          return () => {};
        },
        remoteStopSessions: async (host: string) => {
          remoteCalls().push(`stop ${host}`);
          if ((window as unknown as { __stopFails?: boolean }).__stopFails === true)
            throw new Error(`Reconnecting to ${host}.`);
        },
        // Where each machine stands as the window starts, for a window
        // loaded while one is away: a test puts it in `fake.remoteStates`
        // before it loads.
        remoteStates: async () => JSON.parse(localStorage.getItem("fake.remoteStates") ?? "[]"),
        // Every listener hears each change, as with the app's events.
        onRemoteState: async (handler: (state: unknown) => void) => {
          const w = window as unknown as { __remoteState?: unknown; __remoteStateHandlers?: ((news: unknown) => void)[] };
          const handlers = (w.__remoteStateHandlers ??= []);
          handlers.push(handler);
          w.__remoteState = (news: Standing) => {
            stood(news);
            for (const each of handlers) each(news);
          };
          return () => {
            const at = handlers.indexOf(handler);
            if (at >= 0) handlers.splice(at, 1);
          };
        },
        onIdleStopped: async (handler: (stopped: unknown) => void) => {
          (window as unknown as Record<string, unknown>).__idleStopped =
            handler;
          return () => {};
        },
        onPtyTruncated: async (handler: (id: string) => void) => {
          (window as unknown as Record<string, unknown>).__ptyTruncated =
            handler;
          return () => {};
        },
        // What runs on a machine as `running` lists it: a test puts the
        // entries in `__running`. This computer is "laptop"; a test tells
        // the window of another's start through `__started`, and of who
        // is connected through `__clients`.
        remoteRunning: async () =>
          (window as unknown as { __running?: unknown[] }).__running ?? [],
        remoteClient: async () => ({ client: "c-laptop", label: "laptop" }),
        onStarted: async (handler: (entry: unknown) => void) => {
          (window as unknown as Record<string, unknown>).__started = handler;
          return () => {};
        },
        onClients: async (handler: (news: unknown) => void) => {
          (window as unknown as Record<string, unknown>).__clients = handler;
          return () => {};
        },
        onOpenSettings: async (handler: () => void) => {
          (window as unknown as Record<string, unknown>).__openSettings =
            handler;
          return () => {};
        },
        // Folders handed to the app from outside the window: the ones it
        // started with, and any a test hands over through
        // `__openRequested` while it runs.
        takeOpened: async () => state.opened.splice(0),
        onOpenRequested: async (handler: () => void) => {
          (window as unknown as Record<string, unknown>).__openRequested = (
            paths: string[],
          ) => {
            state.opened.push(...paths);
            handler();
          };
          return () => {};
        },
        onFileDrag: async (handler: (drag: unknown) => void) => {
          (window as unknown as Record<string, unknown>).__fileDrag = handler;
          return () => {};
        },

        // The embedded browser: tabs kept in memory, with the address rules
        // and the history stack a real tab would have.
        browserOpen: async (
          url: string | null,
          owner: FakeOwner,
          agent = false,
        ) => {
          const home = url === null ? null : normalizeBrowserAddress(url);
          const id = browserState.nextId++;
          const tab: FakeBrowserTab = {
            id,
            url: "about:blank",
            title: "",
            home,
            opener: agent ? { kind: "agent" } : { kind: "user" },
            owner,
            front: false,
            loading: false,
            canGoBack: false,
            canGoForward: false,
            error: null,
          };
          browserState.tabs.push(tab);
          browserState.histories.set(id, { stack: [], index: -1 });
          if (home !== null) browserNavigated(tab, home);
          browserState.fronts.set(ownerKey(owner), id);
          emitBrowserTabs();
          return browserSnapshot();
        },
        browserClose: async (id: number) => {
          const index = browserState.tabs.findIndex((tab) => tab.id === id);
          if (index !== -1) {
            const [gone] = browserState.tabs.splice(index, 1);
            browserState.histories.delete(id);
            if (browserState.fronts.get(ownerKey(gone.owner)) === id) {
              refront(gone.owner, index);
            }
          }
          emitBrowserTabs();
          return browserSnapshot();
        },
        browserFocus: async (owner: FakeOwner | null) => {
          browserState.shown = owner;
          emitBrowserTabs();
          return browserSnapshot();
        },
        browserCloseOwner: async (owner: FakeOwner) => {
          const key = ownerKey(owner);
          for (const tab of browserState.tabs) {
            if (ownerKey(tab.owner) === key) browserState.histories.delete(tab.id);
          }
          browserState.tabs = browserState.tabs.filter(
            (tab) => ownerKey(tab.owner) !== key,
          );
          browserState.fronts.delete(key);
          emitBrowserTabs();
          return browserSnapshot();
        },
        browserActivate: async (id: number) => {
          const tab = browserState.tabs.find((candidate) => candidate.id === id);
          if (tab !== undefined) {
            browserState.fronts.set(ownerKey(tab.owner), id);
          }
          emitBrowserTabs();
          return browserSnapshot();
        },
        browserNavigate: async (id: number, address: string) => {
          const tab = browserState.tabs.find((candidate) => candidate.id === id);
          if (tab === undefined) throw new Error("no such tab");
          const url = normalizeBrowserAddress(address);
          browserNavigated(tab, url);
          emitBrowserTabs();
        },
        browserBack: async (id: number) => {
          const tab = browserState.tabs.find((candidate) => candidate.id === id);
          if (tab === undefined) throw new Error("no such tab");
          const history = browserState.histories.get(id);
          if (history !== undefined && history.index > 0) {
            history.index -= 1;
            tab.url = history.stack[history.index];
            tab.title = hostOf(tab.url);
            tab.error = null;
            tab.canGoBack = history.index > 0;
            tab.canGoForward = true;
          }
          emitBrowserTabs();
        },
        browserForward: async (id: number) => {
          const tab = browserState.tabs.find((candidate) => candidate.id === id);
          if (tab === undefined) throw new Error("no such tab");
          const history = browserState.histories.get(id);
          if (history !== undefined && history.index < history.stack.length - 1) {
            history.index += 1;
            tab.url = history.stack[history.index];
            tab.title = hostOf(tab.url);
            tab.error = null;
            tab.canGoBack = true;
            tab.canGoForward = history.index < history.stack.length - 1;
          }
          emitBrowserTabs();
        },
        browserReload: async (id: number) => {
          const tab = browserState.tabs.find((candidate) => candidate.id === id);
          if (tab === undefined) throw new Error("no such tab");
          tab.error = null;
          emitBrowserTabs();
        },
        browserHome: async (id: number) => {
          const tab = browserState.tabs.find((candidate) => candidate.id === id);
          if (tab === undefined) throw new Error("no such tab");
          if (tab.home !== null) browserNavigated(tab, tab.home);
          emitBrowserTabs();
        },
        // Where the browser was last told to sit, and whether it is
        // showing, for a test to read back.
        browserPlace: async (
          x: number,
          y: number,
          width: number,
          height: number,
        ) => {
          (
            window as unknown as {
              __browser?: { rect: unknown; showing: boolean };
            }
          ).__browser = { rect: { x, y, width, height }, showing: true };
        },
        browserHide: async () => {
          const w = window as unknown as {
            __browser?: { rect: unknown; showing: boolean };
          };
          w.__browser = { rect: w.__browser?.rect ?? null, showing: false };
        },
        browserTabs: async () => browserSnapshot(),
        onBrowserTabs: async (handler: (snapshot: unknown) => void) => {
          (window as unknown as Record<string, unknown>).__browserTabs =
            handler;
          return () => {};
        },
        // The chords the app currently claims, as the frontend last handed
        // them over, and the way a test fires a click landing in a tab's
        // webview: calling the handler `onBrowserFocused` stored here.
        browserKeys: async (chords: unknown) => {
          (window as unknown as Record<string, unknown>).__browserKeys =
            chords;
        },
        onBrowserFocused: async (handler: () => void) => {
          (window as unknown as Record<string, unknown>).__browserFocused =
            handler;
          return () => {};
        },
        // The page tools: there is no real page behind a fake tab, so each
        // answers with simple canned data keyed off the tab it was asked
        // about, enough to exercise the wiring from a browser tool's call
        // to its answer.
        browserSnapshot: async (id: number | null) => {
          const tab = resolveFakeTab(id);
          if (tab === undefined) throw new Error("no such tab");
          return `page ${tab.url}\n- link "Example" [ref=e1]`;
        },
        browserClick: async (id: number | null, ref: string) => {
          const tab = resolveFakeTab(id);
          if (tab === undefined) throw new Error("no such tab");
          if (ref !== "e1") throw new Error("no such element; take a new snapshot");
        },
        browserType: async (
          id: number | null,
          ref: string,
          _text: string,
          _submit: boolean,
        ) => {
          const tab = resolveFakeTab(id);
          if (tab === undefined) throw new Error("no such tab");
          if (ref !== "e1") throw new Error("no such element; take a new snapshot");
        },
        browserConsole: async (id: number | null) => {
          const tab = resolveFakeTab(id);
          if (tab === undefined) throw new Error("no such tab");
          return [
            { level: "log", text: `console for ${tab.url}`, time: Date.now(), url: tab.url },
          ];
        },
        browserScreenshot: async (id: number | null) => {
          const tab = resolveFakeTab(id);
          if (tab === undefined) throw new Error("no such tab");
          return `/tmp/workbench-browser/${tab.id}-fake.png`;
        },
        browserEval: async (id: number | null, script: string) => {
          const tab = resolveFakeTab(id);
          if (tab === undefined) throw new Error("no such tab");
          return JSON.stringify({ ran: script.length > 0, url: tab.url });
        },

        transcripts: async (project: string, agent: string, configDir?: string) =>
          pastIn(project).filter(
            (transcript) => normalizedDirectory(agent, transcript.configDir) === normalizedDirectory(agent, configDir) && (transcript.agent ?? "claude-code") === agent,
          ),
        transcriptsMany: async (
          projects: string[],
          agent: string,
          configDir?: string,
        ) => {
          // A test holds the answer back with a promise in `__historyHeld`,
          // as a core slow to list a folder's transcripts does.
          const w = window as unknown as { __historyReads?: string[][]; __historyHeld?: Promise<void>; __historyUnread?: string[] };
          (w.__historyReads ??= []).push(projects);
          await w.__historyHeld;
          const manifest = integrated().harnesses().some(h => h.id === agent && h.added !== undefined);
          return projects.map((project) => {
            const rows = pastIn(project).filter(
              (transcript) => normalizedDirectory(agent, transcript.configDir) === normalizedDirectory(agent, configDir) && (transcript.agent ?? "claude-code") === agent,
            );
            if (w.__historyUnread?.includes(agent)) return { unread: rows };
            return manifest ? { complete: rows } : rows;
          });
        },
        sessionTitle: async () => null,
        // What is on disk, as a test sets it in `__hookStatus`; none by
        // default.
        hookStatus: async () =>
          (window as unknown as { __hookStatus?: unknown }).__hookStatus ?? {
            installed: false,
            settings: "",
            events: "",
          },
        hookStatusMany: async (projects: string[]) =>
          projects.map(
            () =>
              (window as unknown as { __hookStatus?: unknown }).__hookStatus ?? {
                installed: false,
                settings: "",
                events: "",
              },
          ),
        // What the window asked of the hooks, by project, in order.
        hookInstall: async (project: string) => {
          const w = window as unknown as { __hookCalls?: { kind: string; project: string }[] };
          (w.__hookCalls ??= []).push({ kind: "install", project });
          return { installed: true, settings: "", events: "" };
        },
        hookUninstall: async (project: string) => {
          const w = window as unknown as { __hookCalls?: { kind: string; project: string }[] };
          (w.__hookCalls ??= []).push({ kind: "uninstall", project });
          return { installed: false, settings: "", events: "" };
        },
        gitStatus: async () => state.fixture.status,
        // The branches and commits a review can look at: a feature branch
        // three commits on top of main, unless a test sets its own in
        // `__reviewTargets`.
        gitReviewTargets: async () => {
          const set = (window as unknown as { __reviewTargets?: unknown }).__reviewTargets;
          if (set !== undefined) return set;
          const now = Math.floor(Date.now() / 1000);
          return {
            branch: "invoice-csv",
            defaultBranch: "main",
            branches: [
              { name: "main", ahead: 3 },
              { name: "release/2.4", ahead: 11 },
              { name: "date-picker-tz", ahead: 5 },
            ],
            commits: [
              { sha: "4e1a9c2b7d0f3e5a6c8b9d1e2f3a4b5c6d7e8f90", subject: "Write filtered invoice rows as CSV", time: now - 22 * 60 },
              { sha: "b07d3f1a2c4e6b8d0f1a3c5e7b9d1f3a5c7e9b1d", subject: "Add the export button to the invoices toolbar", time: now - 3600 },
              { sha: "9c52e80d1f3b5d7f9a1c3e5b7d9f1b3d5f7a9c1e", subject: "Share the invoice filter with the export", time: now - 3 * 3600 },
            ],
          };
        },
        // As the core does: the index and what is untracked, so a file
        // deleted from the tree but not from the index is still listed.
        gitFiles: async () =>
          [
            ...new Set([
              ...state.fixture.files,
              ...state.fixture.status.filter((file) => file.status === "D").map((file) => file.path),
            ]),
          ].sort(),
        // As the core does: what changed since the versions the window
        // holds, or everything when it holds another. The entries sent are
        // counted, for a spec to see what a refresh carried.
        gitTree: async (
          _root: string,
          statusSince: number | null,
          filesSince: number | null,
          all: boolean,
        ) => {
          type Part = { version: number; full: unknown[] | null; added: unknown[]; removed: string[] };
          const w = window as unknown as {
            __treeKept?: Record<string, { version: number; entries: Map<string, string> }>;
            __treeVersion?: number;
            __treeSent?: number;
          };
          const kept = (w.__treeKept ??= {});
          const part = (
            name: string,
            since: number | null,
            now: unknown[],
            path: (entry: unknown) => string,
          ): Part => {
            // Kept as text, so an entry a spec changes in place is seen to.
            const before = kept[name];
            const entries = new Map(now.map((entry) => [path(entry), JSON.stringify(entry)]));
            const next = () => (w.__treeVersion = (w.__treeVersion ?? 0) + 1);
            if (before === undefined || before.version !== since) {
              kept[name] = { version: next(), entries };
              w.__treeSent = (w.__treeSent ?? 0) + now.length;
              return { version: kept[name].version, full: now, added: [], removed: [] };
            }
            const added = now.filter((entry) => before.entries.get(path(entry)) !== entries.get(path(entry)));
            const removed = [...before.entries.keys()].filter((gone) => !entries.has(gone));
            w.__treeSent = (w.__treeSent ?? 0) + added.length + removed.length;
            if (added.length === 0 && removed.length === 0)
              return { version: before.version, full: null, added, removed };
            kept[name] = { version: next(), entries };
            return { version: kept[name].version, full: null, added, removed };
          };
          const status = part(
            "status",
            statusSince,
            state.fixture.status,
            (entry) => (entry as { path: string }).path,
          );
          const listed = [
            ...new Set([
              ...state.fixture.files,
              ...state.fixture.status.filter((file) => file.status === "D").map((file) => file.path),
            ]),
          ].sort();
          const files = all ? part("files", filesSince, listed, (entry) => entry as string) : null;
          return { status, files };
        },
        // A search over what the fixture's viewer shows: every listed file
        // "contains" the shared header line, and the cache module a struct.
        gitGrep: async (_root: string, query: string, scope: string) => {
          const q = query.toLowerCase();
          const paths =
            scope === "changed"
              ? state.fixture.status.map((f) => f.path)
              : state.fixture.files;
          const hits: { path: string; line: number; text: string }[] = [];
          for (const path of paths) {
            if ("use std::collections::hashmap;".includes(q)) {
              hits.push({
                path,
                line: 1,
                text: "use std::collections::HashMap;",
              });
            }
            if (
              path === "src/cache/mod.rs" &&
              "pub struct cache {".includes(q)
            ) {
              hits.push({ path, line: 3, text: "pub struct Cache {" });
            }
          }
          return { hits, truncated: q === "flood" };
        },
        gitDiff: async (_root: string, file: string) => ({
          lines: [
            { kind: "hunk", text: "@@ -1,9 +1,12 @@", old: null, new: null },
            {
              kind: "ctx",
              text: "use std::collections::HashMap;",
              old: 1,
              new: 1,
            },
            { kind: "del", text: "pub struct TokenCache {", old: 4, new: null },
            { kind: "add", text: "pub struct Cache {", old: null, new: 5 },
            { kind: "add", text: `// ${file}`, old: null, new: 6 },
          ],
          binary: false,
          truncated: false,
        }),
        // A range of commits: a branch's own changes touch the export and
        // its download, a commit only the export. Each diff names the file
        // and the range it is of.
        gitRangeStatus: async (_root: string, range: { type: string; branch?: string; sha?: string }) =>
          range.type === "base"
            ? [
                { path: "src/export/csv.ts", status: "M", add: 42, del: 3, binary: false },
                { path: "src/export/download.ts", status: "A", add: 18, del: 0, binary: false },
              ]
            : [{ path: "src/export/csv.ts", status: "M", add: 12, del: 2, binary: false }],
        gitRangeDiff: async (_root: string, range: { type: string; branch?: string; sha?: string }, file: string) => ({
          lines: [
            { kind: "hunk", text: "@@ -40,3 +40,4 @@", old: null, new: null },
            { kind: "ctx", text: "export function toCsv(rows) {", old: 40, new: 40 },
            { kind: "del", text: "  return rows.join(',');", old: 41, new: null },
            { kind: "add", text: "  return rows.map(quote).join(',');", old: null, new: 41 },
            {
              kind: "add",
              text: `// ${file} in ${range.type === "base" ? `${range.branch}...HEAD` : range.sha?.slice(0, 7)}`,
              old: null,
              new: 42,
            },
          ],
          binary: false,
          truncated: false,
        }),
        gitContent: async (_root: string, file: string) => {
          const text = disk.get(file);
          return {
            lines: file.endsWith(".png")
              ? []
              : text !== undefined
                ? text.replace(/\n$/, "").split("\n")
                : ["use std::collections::HashMap;", "", `// ${file}`],
            binary: file.endsWith(".png"),
            truncated: false,
          };
        },
        gitWatch: async () => {},
        onGitChanged: async (handler: () => void) => {
          (window as unknown as Record<string, unknown>).__gitChanged = handler;
          return () => {};
        },
        watchShown: async (_project: string, files: string[]) => {
          (window as unknown as Record<string, unknown>).__shownFiles = files;
        },
        onShownChanged: async (handler: (files: string[]) => void) => {
          (window as unknown as Record<string, unknown>).__shownChanged =
            handler;
          return () => {};
        },
        // The editor's reads and writes go to the working tree the fake
        // keeps, held to the rules the core keeps: a stamp names exact
        // content, and a write that expected other content is refused.
        fileRead: async (_root: string, file: string) => {
          if (file.endsWith(".png") || binaryNow.has(file))
            throw new Error(`${file} is a binary file`);
          if (file.includes("huge"))
            throw new Error(`${file} is larger than 4 MB`);
          const text = textOf(file);
          if (text === undefined) throw new Error(`${file} does not exist`);
          return { text, stamp: stampOf(text) };
        },
        fileWrite: async (
          root: string,
          file: string,
          text: string,
          stamp: string | null,
          overwrite = false,
        ) => {
          const refusal = (window as unknown as { __refuseWrites?: string }).__refuseWrites;
          if (refusal !== undefined) throw new Error(refusal);
          if (inGit(file)) throw new Error(`${file} is in .git, which is not changed from here`);
          if (readOnly.has(file)) throw new Error(`${file} is read-only`);
          const current = textOf(file);
          if (!overwrite) {
            if (stamp === null && current !== undefined)
              return { written: false, stamp: stampOf(current) };
            if (stamp !== null && current === undefined)
              return { written: false, stamp: null };
            if (stamp !== null && current !== undefined && stampOf(current) !== stamp)
              return { written: false, stamp: stampOf(current) };
          }
          writeFile(file, text);
          const w = window as unknown as { __writes?: unknown[]; __writeRoots?: string[] };
          (w.__writes ??= []).push({ file, text, stamp, overwrite });
          // The tree each write went to, for a test of which project a file
          // landed in: the fake keeps one tree for every project.
          (w.__writeRoots ??= []).push(root);
          treeMoved();
          return { written: true, stamp: stampOf(text) };
        },
        pathRename: async (_root: string, from: string, to: string) => {
          const under = (path: string, base: string) =>
            path === base || path.startsWith(`${base}/`);
          if (inGit(from)) throw new Error(`${from} is in .git, which is not changed from here`);
          if (inGit(to)) throw new Error(`${to} is in .git, which is not changed from here`);
          if (holdsRepository(from))
            throw new Error(
              `${from} holds another repository or a worktree, with a .git inside, and is not moved from here`,
            );
          const moving = listedPaths().filter((path) => under(path, from));
          if (moving.length === 0) throw new Error(`${from} does not exist`);
          // A rename that changes only the case of the name is allowed.
          const caseOnly = from.toLowerCase() === to.toLowerCase();
          if (!caseOnly && listedPaths().some((path) => under(path, to)))
            throw new Error(`${to} already exists`);
          for (const path of moving) {
            const text = textOf(path) ?? "";
            removeFile(path);
            writeFile(`${to}${path.slice(from.length)}`, text);
          }
          const w = window as unknown as { __renames?: unknown[] };
          (w.__renames ??= []).push({ from, to });
          treeMoved();
        },
        pathDelete: async (_root: string, path: string) => {
          if (inGit(path)) throw new Error(`${path} is in .git, which is not changed from here`);
          if (holdsRepository(path))
            throw new Error(
              `${path} holds another repository or a worktree, with a .git inside, and is not deleted from here`,
            );
          const going = listedPaths().filter(
            (candidate) => candidate === path || candidate.startsWith(`${path}/`),
          );
          if (going.length === 0) throw new Error(`${path} does not exist`);
          for (const candidate of going) removeFile(candidate);
          const w = window as unknown as { __deletes?: string[] };
          (w.__deletes ??= []).push(path);
          treeMoved();
        },
        revealPath: async (path: string) => {
          const w = window as unknown as { __revealed?: string[] };
          (w.__revealed ??= []).push(path);
        },
        // The path the save dialog hands back: what a test put in
        // `__savePath`, once, or nothing, as when the user cancels. The name
        // asked for is kept in `__saveAsked`.
        pickSavePath: async (name: string) => {
          const w = window as unknown as { __savePath?: string | null; __saveAsked?: string[] };
          (w.__saveAsked ??= []).push(name);
          const chosen = w.__savePath ?? null;
          w.__savePath = null;
          return chosen;
        },
        copyFile: async (from: string, to: string) => {
          const w = window as unknown as { __copiedFiles?: string[][]; __copyFileFails?: string };
          if (w.__copyFileFails) throw w.__copyFileFails;
          (w.__copiedFiles ??= []).push([from, to]);
        },
        copyImage: async (rgba: Uint8Array, width: number, height: number) => {
          const w = window as unknown as { __copiedImages?: number[][] };
          (w.__copiedImages ??= []).push([rgba.length, width, height]);
        },
        copyText: async (text: string) => {
          const w = window as unknown as { __copied?: string[] };
          (w.__copied ??= []).push(text);
        },
        setUnsaved: async (unsaved: boolean) => {
          leave.unsaved = unsaved;
        },
        setRunning: async (running: boolean) => {
          leave.running = running;
        },
        onLeaveRequested: async (handler: (ask: { kind: string; generation: number }) => void) => {
          leave.handler = handler;
          return () => {};
        },
        leaveHeard: async (generation: number) => {
          leave.heard = Math.max(leave.heard, generation);
        },
        onAppEnding: async (handler: () => void) => {
          (window as unknown as { __appEnding?: () => void }).__appEnding = handler;
          return () => {};
        },
        leaveConfirmed: async (kind: string) => {
          leave.allowed = true;
          const w = window as unknown as { __windowControls?: string[] };
          (w.__windowControls ??= []).push(kind === "quit" ? "quit" : "close");
        },
        onMenuAction: async (handler: (action: string) => void) => {
          (window as unknown as Record<string, unknown>).__menuAction = handler;
          return () => {};
        },
        menuKeys: async (table: Record<string, unknown>) => {
          (window as unknown as Record<string, unknown>).__menuKeys = table;
        },
        menuEnabled: async (state: Record<string, boolean>) => {
          (window as unknown as Record<string, unknown>).__menuEnabled = state;
        },
        menuText: async (state: Record<string, string>) => {
          (window as unknown as Record<string, unknown>).__menuText = state;
        },
        settingsGet: async () => {
          const found = readSettings();
          return found === null
            ? { stored: false, settings: settingsDefaults }
            : { stored: true, settings: found };
        },
        settingsSet: async (change: Record<string, unknown>) => {
          // A test can have the core refuse the next changes, as a full disk would.
          const refusal = (window as unknown as { __refuseSettings?: string }).__refuseSettings;
          if (refusal !== undefined) throw new Error(refusal);
          const before = readSettings() ?? settingsDefaults;
          const themes = (change.themes ?? before.themes ?? {}) as Record<string, unknown>;
          for (const [field, value] of Object.entries(change)) {
            if (field === "palette") {
              if (!allowed.palette.includes(value as string) && !(value as string in themes))
                throw new Error(`palette is one of ${[...allowed.palette, ...Object.keys(themes)].join(", ")}`);
            } else if (field in allowed) {
              if (!allowed[field].includes(value as string))
                throw new Error(`${field} is one of ${allowed[field].join(", ")}`);
            } else if (field === "integrated") {
              if (!Array.isArray(value) || value.some((agent) => !integrable.includes(agent)))
                throw new Error(`only ${integrable.join(", ")} can run integrated, not ${JSON.stringify(value)}`);
            } else if (["userStyles", "notifications", "chime", "askEveryStart", "notesOn", "agentsOn", "stepTools", "compact", "autoResume", "wordWrap"].includes(field)) {
              if (typeof value !== "boolean") throw new Error(`${field} is true or false`);
            } else if (field === "ownCompactAt" || field === "startedCompactAt") {
              if (value !== null && value !== "none" && (!Number.isInteger(value) || (value as number) < 100_000 || (value as number) > 1_000_000))
                throw new Error(`${field} is a whole number of tokens from 100000 to 1000000, "none" for the harness's own limit, or null`);
            } else if (field === "backgrounds") {
              if (typeof value !== "object" || value === null || Array.isArray(value))
                throw new Error("backgrounds is a table of backgrounds by palette or theme");
            } else if (field === "lastChosen") {
              if (
                typeof value !== "object" ||
                value === null ||
                Array.isArray(value) ||
                Object.values(value).some(
                  (entry) =>
                    typeof entry !== "object" ||
                    entry === null ||
                    Object.entries(entry).some(([name, one]) =>
                      name === "agentSettings"
                        ? typeof one !== "object" ||
                          one === null ||
                          Array.isArray(one) ||
                          Object.values(one).some((setting) => typeof setting !== "string")
                        : one !== null && typeof one !== "string",
                    ),
                )
              )
                throw new Error("lastChosen is a table by harness of the model, the effort and the mode last chosen");
            } else if (field === "cards") {
              if (
                typeof value !== "object" ||
                value === null ||
                Array.isArray(value) ||
                Object.values(value).some((share) => typeof share !== "number" || share < 0 || share > 0.25)
              )
                throw new Error("cards is a table of shares by palette or theme, each from 0 to 0.25");
            } else if (!["startEdit", "keys", "hooks", "accounts", "workflows", "agents", "teams", "themes"].includes(field)) {
              throw new Error(`there is no setting called ${field}`);
            }
          }
          const next: Record<string, unknown> = { ...before, ...change };
          const edit = change.startEdit as StartEdit | undefined;
          const list = (next.accounts as { list: Record<string, StoredAccount> }).list;
          if (edit) {
            delete next.startEdit;
            const answers = (next.startAnswers ?? []) as StartAnswer[];
            if ("allow" in edit) {
              const { name, answer } = edit.allow;
              if (name && answer.account) list[name].startId = answer.account;
              next.startAnswers = [...answers, answer];
            } else {
              next.startAnswers = answers.filter(a => {
                if ("remove" in edit) return JSON.stringify(a) !== JSON.stringify(edit.remove);
                if ("forget" in edit) return a.from !== edit.forget && a.to !== edit.forget;
                return a.from !== edit.revoke.from || a.to !== edit.revoke.to;
              });
            }
          }
          if (change.accounts && next.startAnswers)
            next.startAnswers = (next.startAnswers as StartAnswer[]).filter(a =>
              a.account === null || Object.values(list).some(account => account.startId === a.account));
          if (!allowed.palette.includes(next.palette as string) && !((next.palette as string) in themes))
            next.palette = "teal";
          localStorage.setItem(settingsFile, JSON.stringify(next));
          settingsChanged(next);
          return next;
        },
        // Written only while there is no file; a file that is there stands.
        settingsHandOver: async (held: Record<string, unknown>) => {
          const found = readSettings();
          if (found !== null) return { stored: true, settings: found };
          const { unreadEntries: _unread, ...settings } = held;
          const next = { ...settingsDefaults, ...settings };
          localStorage.setItem(settingsFile, JSON.stringify(next));
          settingsChanged(next);
          return { stored: true, settings: next };
        },
        // The user's stylesheet, kept in the page's storage like the
        // settings file, held to the core's rules in brief.
        stylesGet: async () => {
          const css = localStorage.getItem(stylesFile) ?? "";
          return /@import|url\((?!\s*['"]?data:)|\\/i.test(css)
            ? { css: "", problem: "the stylesheet has a url() that is not a data: url. It may load nothing from anywhere" }
            : { css, problem: null };
        },
        stylesSet: async (css: string) => {
          if (/@import|url\((?!\s*['"]?data:)|\\/i.test(css))
            throw new Error("the stylesheet has a url() that is not a data: url. It may load nothing from anywhere");
          if (css.trim() === "") localStorage.removeItem(stylesFile);
          else localStorage.setItem(stylesFile, css);
          const styles = { css: css.trim() === "" ? "" : css, problem: null };
          const w = window as unknown as { __stylesChanged?: (styles: unknown) => void };
          w.__stylesChanged?.(styles);
          return styles;
        },
        onStylesChanged: async (handler: (styles: unknown) => void) => {
          (window as unknown as Record<string, unknown>).__stylesChanged = handler;
          return () => {};
        },
        // The Chord account: signed out, until a test sets an overview
        // with `window.__setAccountOverview`, which tells the window too.
        accountOverview: async () => heldAccount.overview,
        // With `__signInWaits` set, a sign-in waits on the browser until
        // `__finishSignIn` ends it: signed in, cancelled, or failing with
        // the words given. A cancel ends it as cancelled.
        accountSignIn: async () => {
          accountCalls.push(["signIn"]);
          const w = window as unknown as {
            __signInWaits?: boolean;
            __finishSignIn?: (end: "signedIn" | "cancelled" | { fails: string }) => void;
          };
          if (!w.__signInWaits) return heldAccount.overview;
          heldAccount.set({ ...heldAccount.overview, signingIn: true });
          return new Promise((resolve, reject) => {
            w.__finishSignIn = (end) => {
              w.__finishSignIn = undefined;
              const signedIn = end === "signedIn";
              heldAccount.set({
                ...heldAccount.overview,
                signingIn: false,
                ...(signedIn ? { signedIn: true, login: "octo", name: "Octo Cat", keys: "none" } : {}),
              });
              if (typeof end === "object") reject(end.fails);
              else resolve(heldAccount.overview);
            };
          });
        },
        accountSignInCancel: async () => {
          accountCalls.push(["signInCancel"]);
          finishDelete?.(true);
          (window as unknown as { __finishSignIn?: (end: "cancelled") => void }).__finishSignIn?.("cancelled");
        },
        accountSignOut: async () => {
          accountCalls.push(["signOut"]);
          if (heldAccount.signOut.outcome === "signedOut") heldAccount.set(signedOut());
          return heldAccount.signOut;
        },
        accountSignOutEverywhere: async () => {
          accountCalls.push(["signOutEverywhere"]);
          const answer = accountLeaving.everywhere;
          if ("fails" in answer) throw answer.fails;
          if (answer.outcome === "signedOut")
            heldAccount.set({ ...heldAccount.overview, signedOutEverywhere: "thisMachine", sync: { state: "off" } });
          if (answer.outcome === "removed")
            heldAccount.set({ ...heldAccount.overview, signInRanOut: true, sync: { state: "off" } });
          return answer;
        },
        accountDelete: async (login: string) => {
          accountCalls.push(["delete", login]);
          if (accountLeaving.deleteWaits) {
            const signingIn = accountLeaving.deleteWaits === true;
            if (signingIn) heldAccount.set({ ...heldAccount.overview, signingIn: true });
            const cancelled = await new Promise<boolean>((resolve) => {
              finishDelete = (cancelled = false) => {
                if (!signingIn && cancelled) return;
                finishDelete = null;
                resolve(cancelled);
              };
            });
            if (signingIn) heldAccount.set({ ...heldAccount.overview, signingIn: false });
            if (cancelled) return { outcome: "cancelled" };
          }
          const answer = accountLeaving.delete;
          if ("fails" in answer) throw answer.fails;
          if (answer.outcome === "deleted") heldAccount.set(signedOut());
          return answer;
        },
        accountExport: async (day: string) => {
          accountCalls.push(["export", day]);
          const name = `chord-export-${day}.zip`;
          const written = { path: `/Users/me/Downloads/${name}`, name, bytes: accountLeaving.exportBytes };
          if (!accountLeaving.exportWaits) return written;
          const cancelled = await new Promise<boolean>((resolve) => {
            finishExport = (cancelled) => {
              finishExport = null;
              resolve(cancelled);
            };
          });
          return cancelled ? null : written;
        },
        accountExportCancel: async () => {
          accountCalls.push(["exportCancel"]);
          finishExport?.(true);
        },
        onAccountExportProgress: async (handler: (progress: unknown) => void) => {
          exportProgress = handler;
          return () => {
            if (exportProgress === handler) exportProgress = null;
          };
        },
        accountMachines: async () => heldAccount.machines,
        accountMachineRemove: async (id: string) => {
          accountCalls.push(["machineRemove", id]);
          if (heldAccount.machines.some((machine) => machine.id === id && machine.current === true))
            throw new Error("this machine cannot be removed from here");
          heldAccount.machines = heldAccount.machines.filter((machine) => machine.id !== id);
          return { machines: heldAccount.machines, signed: heldAccount.removalSigned };
        },
        // As the core: the name is taken trimmed and refused where it is
        // empty, over 63 bytes or holds a control character; otherwise
        // the machine takes it, this one in the list and the overview, and
        // another, named by its device id, in the list and in the machines
        // the relay lists, as the core reads them from the account. A
        // device neither holds is gone. A failure set with
        // `__setRenameFails` is thrown instead, after any hold.
        accountMachineRename: async (name: string, id?: string) => {
          accountCalls.push(id === undefined ? ["machineRename", name] : ["machineRename", name, id]);
          const trimmed = name.trim();
          if (trimmed === "") throw new Error("a machine needs a name");
          if (new TextEncoder().encode(trimmed).length > 63) throw new Error("that name is too long");
          if (/\p{Cc}/u.test(trimmed)) throw new Error("a name can't hold line breaks or tabs");
          if (renameHeld !== null) await renameHeld;
          if (renameFails !== null) throw new Error(renameFails);
          if (id === undefined) {
            heldAccount.machines = heldAccount.machines.map((machine) =>
              machine.current === true ? { ...machine, label: trimmed } : machine,
            );
            heldAccount.set({ ...heldAccount.overview, machineName: trimmed });
            return heldAccount.machines;
          }
          const read = relayRead();
          const listed = read.machines.some((machine: { device: string }) => machine.device === id);
          if (!listed && !heldAccount.machines.some((machine) => machine.id === id))
            throw new Error("that machine is no longer in the account");
          heldAccount.machines = heldAccount.machines.map((machine) =>
            machine.id === id ? { ...machine, label: trimmed } : machine,
          );
          if (listed) {
            const machines = read.machines.map((machine: { device: string }) =>
              machine.device === id ? { ...machine, name: trimmed } : machine,
            );
            localStorage.setItem("fake.relay", JSON.stringify({ ...read, machines }));
          }
          return heldAccount.machines;
        },
        accountSwitch: async (part: "look" | "agentsAndPreferences" | "sessions", on: boolean) => {
          accountCalls.push(["switch", part, on]);
          const held = heldAccount;
          held.set({ ...held.overview, switches: { ...(held.overview.switches as object), [part]: on } });
          return held.overview;
        },
        // The sessions told are kept in `__sessionsHere`; the briefing for
        // going on from another machine's notes is `__elsewhereBriefing`,
        // or fails with `__elsewhereBriefingFails`.
        accountSessionsHere: async (rows: unknown[]) => {
          const w = window as unknown as { __sessionsHere?: unknown[][] };
          (w.__sessionsHere ??= []).push(rows);
        },
        notificationPresent: async (_project: string) => true,
        sessionsHeld: async (host: string) => {
          remoteCalls().push(`sessions_held ${host}`);
          const rows = heldRows();
          if (!rows) throw new Error("no such method: sessions_held");
          return { rows: structuredClone(rows.filter((one) => hostFromProject(one.project) === host)) };
        },
        sessionsHeldResume: async (project: string, token: string) => {
          remoteCalls().push(`sessions_held_resume ${token}`);
          const row = heldRows()?.find((one) => one.project === project && one.token === token);
          if (!row?.conversation || row.run) throw new Error("no stopped conversation");
          const started = integrated().start(
            { project, token, agent: row.harness, session: row.conversation },
            hostFromProject(project) ?? undefined,
          );
          row.run = started.id;
          row.terminal = false;
          return started;
        },
        sessionsHeldOpen: async (_project: string, token: string, open: boolean) => {
          const w = window as unknown as { __presence?: unknown[]; __wait?: unknown };
          (w.__presence ??= []).push({ token, open });
          return open ? w.__wait ?? null : null;
        },
        sessionsHeldSeen: async (_project: string, token: string, turn: number | null, requests: string[]) => {
          const w = window as unknown as { __seen?: unknown[] };
          (w.__seen ??= []).push({ token, turn, requests });
        },
        // The read marks sent to the machine a session runs on are kept in
        // `__readMarksSent`.
        sessionsHeldUnread: async (project: string, token: string) => changeMark(project, token, true),
        sessionsHeldRead: async (project: string, token: string, turn: number | null) => {
          const w = window as unknown as { __readMarksSent?: unknown[] };
          changeMark(project, token, false, turn);
          (w.__readMarksSent ??= []).push({ project, token, turn });
        },
        // Another device's read mark is heard through `__sessionsHeldRead`.
        onSessionsHeldUnread: async () => () => {},
        onSessionsHeldRead: async (handler: (event: { token: string; host?: string }) => void) => {
          (window as unknown as Record<string, unknown>).__sessionsHeldRead = handler;
          return () => {};
        },
        // What another machine says changed among the sessions it holds is
        // heard through `__sessionsHeld`.
        onSessionsHeld: async (handler: (event: { rows: unknown[]; gone: string[]; host?: string }) => void) => {
          (window as unknown as Record<string, unknown>).__sessionsHeld = handler;
          return () => {};
        },
        // The tokens of sessions archived or closed for good are kept in
        // `__sessionsGone`.
        accountSessionsGone: async (tokens: string[]) => {
          const w = window as unknown as { __sessionsGone?: string[] };
          (w.__sessionsGone ??= []).push(...tokens);
        },
        accountElsewhereBriefing: async (token: string) => {
          accountCalls.push(["elsewhereBriefing", token]);
          const w = window as unknown as { __elsewhereBriefing?: string; __elsewhereBriefingFails?: string | null };
          const fail = w.__elsewhereBriefingFails;
          if (fail !== undefined && fail !== null) throw new Error(fail);
          return w.__elsewhereBriefing ?? `Going on from ${token}.`;
        },
        // The copy the account holds of a session is what `__lastCopy` says
        // for its token; one held back waits in `__lastCopyHeld` until the
        // test calls it.
        accountLastCopy: async (id: string, token: string, project: string | null) => {
          accountCalls.push(["lastCopy", id, token, project]);
          const w = window as unknown as {
            __lastCopy?: Record<string, unknown>;
            __lastCopyHold?: boolean;
            __lastCopyHeld?: (() => void)[];
          };
          if (w.__lastCopyHold === true) await new Promise<void>((go) => (w.__lastCopyHeld ??= []).push(go));
          return (w.__lastCopy?.[token] ?? { state: "none", why: "notSynced", reason: null }) as never;
        },
        accountLastCopyDone: async (id: string) => {
          accountCalls.push(["lastCopyDone", id]);
        },
        accountContinueChecks: async (
          token: string,
          folders: string[],
          into: string | null,
          account: string | null,
          now?: boolean,
        ) => {
          accountCalls.push(["continueChecks", token, folders, into, account, now === true]);
          // The checks are `__continueChecks`, or by where the work goes in
          // `__continueChecksInto` (`auto` for none asked); a test holds a
          // read in `__continueChecksHold`, by the same key, to answer reads
          // out of order.
          const w = window as unknown as {
            __continueChecks?: Record<string, unknown>;
            __continueChecksInto?: Record<string, Record<string, unknown>>;
            __continueChecksHold?: Record<string, Promise<void>>;
          };
          const key = into ?? "auto";
          const hold = w.__continueChecksHold?.[key];
          if (hold !== undefined) await hold;
          const checks = w.__continueChecksInto?.[token]?.[key] ?? w.__continueChecks?.[token];
          if (!checks) throw new Error("That session is not on another machine");
          return checks;
        },
        accountContinue: async (choice: { token: string }, attempt: string) => {
          accountCalls.push(["continue", choice, attempt]);
          const w = window as unknown as {
            __continueOutcome?: Record<string, unknown>;
            __continueProgress?: Array<Record<string, unknown>>;
          };
          // A cancel that came before the run is honoured at once, as the
          // app holds it.
          if (continueCancelledAhead.delete(attempt))
            return { outcome: "cancelled", step: "conversation", left: null };
          for (const progress of w.__continueProgress ?? []) continueProgress?.({ token: choice.token, ...progress });
          // A test holds the run here to see it under way, and lets it go.
          const held = (window as unknown as { __continueHold?: Promise<void> }).__continueHold;
          if (held !== undefined) await held;
          const outcome = w.__continueOutcome?.[choice.token] as Record<string, unknown> | undefined;
          if (!outcome) throw new Error("That session is not on another machine");
          if (outcome.outcome === "unsure") {
            const { outcome: _, ...waiting } = outcome;
            const run = (w as unknown as { __continueWaitingRun?: Record<string, Record<string, unknown>> })
              .__continueWaitingRun?.[choice.token];
            setContinueWaiting([
              ...continueWaiting().filter((one) => one.token !== choice.token),
              { project: null, title: null, harness: null, harnessAccount: null, machineId: null, machine: null, ...run, token: choice.token, waiting },
            ]);
          }
          // `__movesHere` is what a move that ends lists as here.
          const moves = w as unknown as { __movesHere?: unknown[]; __movedHere?: unknown[] };
          if (outcome.outcome === "continued" && moves.__movesHere !== undefined) moves.__movedHere = moves.__movesHere;
          return outcome;
        },
        accountContinueCancel: async (attempt: string) => {
          accountCalls.push(["continueCancel", attempt]);
          if (!accountCalls.some((call) => call[0] === "continue" && call[2] === attempt))
            continueCancelledAhead.add(attempt);
        },
        onAccountContinueProgress: async (handler: (progress: unknown) => void) => {
          // A test holds the listening in `__continueListenHold`, or has it
          // fail with `__continueListenFails`.
          const w = window as unknown as { __continueListenHold?: Promise<void>; __continueListenFails?: string };
          if (w.__continueListenHold !== undefined) await w.__continueListenHold;
          if (w.__continueListenFails !== undefined) throw new Error(w.__continueListenFails);
          continueProgress = handler;
          return () => {
            if (continueProgress === handler) continueProgress = null;
          };
        },
        // The runs that wait are kept as the core keeps them, through a
        // reload of the page: `__continueWaiting` seeds them.
        accountContinueClaim: async (token: string) => {
          accountCalls.push(["continueClaim", token]);
          const w = window as unknown as { __continueClaim?: Record<string, Record<string, unknown>> };
          const outcome = w.__continueClaim?.[token] ?? {
            outcome: "unsure",
            reason: "offline",
            checkout: "",
            kept: null,
            whole: true,
            onlyForget: false,
            worktree: false,
            backOn: null,
          };
          if (outcome.outcome !== "unsure") setContinueWaiting(continueWaiting().filter((one) => one.token !== token));
          return outcome;
        },
        accountContinueUndo: async (token: string) => {
          accountCalls.push(["continueUndo", token]);
          // An undo that stops leaves the run waiting as
          // `__continueUndoWaiting` says, by token: a partial undo by
          // default, or one the core refused before it changed anything.
          const w = window as unknown as {
            __continueUndo?: Record<string, Record<string, unknown>>;
            __continueUndoWaiting?: Record<string, Record<string, unknown>>;
          };
          const was = continueWaiting().find((one) => one.token === token)?.waiting as
            | { worktree?: boolean; backOn?: string | null }
            | undefined;
          const undone = w.__continueUndo?.[token] ?? {
            left: null,
            worktree: was?.worktree ?? false,
            backOn: was?.backOn ?? null,
          };
          if (undone.left === null) setContinueWaiting(continueWaiting().filter((one) => one.token !== token));
          else
            setContinueWaiting(
              continueWaiting().map((one) =>
                one.token === token
                  ? { ...one, waiting: { ...(one.waiting as object), whole: false, ...w.__continueUndoWaiting?.[token] } }
                  : one,
              ),
            );
          return undone;
        },
        accountContinueForget: async (token: string) => {
          accountCalls.push(["continueForget", token]);
          setContinueWaiting(continueWaiting().filter((one) => one.token !== token));
        },
        // The sessions that moved here and can move back are `__movedHere`;
        // `__moveBackLeft` is what one leaves here, its files unless
        // `__moveBackStays` says otherwise, `__moveBackFails` why it could
        // not go, and `__moveBackUnsure` why the account's answer is out,
        // with `__moveBackAnyway` why it cannot be asked.
        accountMovedHere: async () => (window as unknown as { __movedHere?: unknown[] }).__movedHere ?? [],
        accountMoveBack: async (token: string) => {
          accountCalls.push(["moveBack", token]);
          const w = window as unknown as { __movedHere?: { token: string }[]; __moveBackLeft?: string; __moveBackStays?: { files: boolean; conversation: boolean }; __moveBackFails?: string; __moveBackUnsure?: string };
          if (w.__moveBackFails !== undefined) throw new Error(w.__moveBackFails);
          if (w.__moveBackUnsure !== undefined) {
            w.__movedHere = (w.__movedHere ?? []).map((one) => (one.token === token ? { ...one, returning: true, undo: false } : one));
            const anyway = (window as unknown as { __moveBackAnyway?: string }).__moveBackAnyway ?? null;
            return { outcome: "unsure", reason: w.__moveBackUnsure, anyway };
          }
          w.__movedHere = (w.__movedHere ?? []).filter((one) => one.token !== token);
          const left = w.__moveBackLeft ?? null;
          const stays = w.__moveBackStays ?? { files: left !== null, conversation: false };
          return { outcome: "back", machine: null, left, ...stays };
        },
        accountMovedBackTold: async (token: string) => void accountCalls.push(["movedBackTold", token]),
        accountStayHere: async (token: string) => {
          accountCalls.push(["stayHere", token]);
          const w = window as unknown as { __movedHere?: { token: string }[] };
          w.__movedHere = (w.__movedHere ?? []).filter((one) => one.token !== token);
        },
        sessionHold: async (project: string, request: { token: string; claim: string; target?: string; now?: boolean; cancel?: boolean }) => {
          accountCalls.push(["sessionHold", project, request]);
          const sends = window as unknown as { __goesTo?: { row: object; held: SessionHereRow } | null };
          const listing = (heldAccount.overview.moving ?? []) as string[];
          if (request.cancel && request.target !== undefined) {
            // `__goesTo` is the row of a session taken in there, and how that
            // machine holds it; without one the session stays.
            const to = takenThere.delete(request.token) ? sends.__goesTo : null;
            const moving = listing.filter((one) => one !== request.token);
            if (!to) {
              heldAccount.set({ ...heldAccount.overview, moving });
              return { state: "released" };
            }
            const w = window as unknown as { __heldRows?: SessionHereRow[] };
            w.__heldRows = [...(w.__heldRows ?? []), to.held];
            const row = to.row as { machineId: string; machine: string };
            heldAccount.set({
              ...heldAccount.overview,
              moving,
              elsewhere: [...((heldAccount.overview.elsewhere ?? []) as object[]), row],
              movedAway: [{ token: request.token, machineId: row.machineId, machine: row.machine, at: Date.now(), stage: "done", kept: null, laid: true, laidThere: false, offer: false, why: null }],
            });
            return { state: "moved" };
          }
          if (request.cancel) return { state: "released" };
          // `__holdLegacy` answers as a Chord that knows no hold does.
          if ((window as unknown as { __holdLegacy?: boolean }).__holdLegacy) return { state: "legacy" };
          const polling = window as unknown as { __loseMoveNow?: boolean };
          if (request.now && polling.__loseMoveNow) {
            polling.__loseMoveNow = false;
            throw new Error("Lost hold reply");
          }
          if ((window as unknown as { __waitForMove?: boolean }).__waitForMove && !request.now)
            return { state: "waiting" };
          // A held session's run there has ended.
          for (const row of heldRows() ?? []) if (row.token === request.token) row.run = null;
          if (request.target !== undefined) {
            for (const call of [...integrated().calls])
              if (call.method === "start" && call.options.token === request.token && integrated().holds(call.id)) integrated().stop(call.id);
            heldAccount.set({ ...heldAccount.overview, moving: [...listing, request.token] });
          }
          return { state: "held" };
        },
        // A machine a session is sent to answers its checks with the lines of
        // `__takeIn`, by its host, or the `state` there; and under a claim with
        // `__taking` while that is set, then `__takenIn`, or that it took it.
        // It answers no checks while `__checksWait` is set.
        sessionTakeIn: async (host: string, request: { token: string; folder?: string; claim?: string; cancel?: boolean; arrival?: boolean }) => {
          accountCalls.push(["takeIn", host, request]);
          const w = window as unknown as {
            __takeIn?: Record<string, { state?: string; lines?: unknown[]; unlisted?: boolean }>;
            __taking?: unknown;
            __checksWait?: boolean;
            __takenIn?: { outcome: { outcome: string } };
          };
          if (request.arrival)
            return { state: "arrival", moved: { undo: true, returning: false, checkout: "/Users/ada/chord", worktree: false, branch: "main", kept: null } };
          while (request.claim === undefined && w.__checksWait) await new Promise((resolve) => setTimeout(resolve, 20));
          const there = w.__takeIn?.[host];
          if (there?.state !== undefined) return { state: there.state };
          if (request.claim === undefined)
            return { state: "checks", device: `id-${host}`, checks: there?.unlisted ? null : {
              token: request.token, project: request.folder,
              lines: request.folder ? there?.lines?.filter(line => (line as {kind: string}).kind !== "noProject") ?? [] : there?.lines ?? [],
            } };
          if (request.cancel) return { state: "ended", outcome: { outcome: "cancelled", step: "files", left: null } };
          if (w.__taking) return w.__taking;
          const ended = w.__takenIn ?? {
            state: "ended",
            outcome: { outcome: "continued", checkout: "/Users/ada/chord", worktree: false, branch: "main", kept: null },
          };
          if (ended.outcome.outcome === "continued") takenThere.add(request.token);
          return ended;
        },
        // It gives the session back unless `__givesBack` says how else that
        // ends.
        sessionMoveBack: async (host: string, token: string, claim: string) => {
          accountCalls.push(["sentBack", host, token, claim]);
          const answer = (window as unknown as { __givesBack?: { outcome: string } }).__givesBack ?? {
            outcome: "back", machine: null, left: null, conversation: false, files: false,
          };
          if (answer.outcome === "back") {
            const others = (key: string) =>
              ((heldAccount.overview[key] ?? []) as { token: string }[]).filter((one) => one.token !== token);
            heldAccount.set({ ...heldAccount.overview, elsewhere: others("elsewhere"), movedAway: others("movedAway") });
          }
          return answer;
        },
        sessionTakeBack: async (token: string) => {
          accountCalls.push(["takeBack", token]);
          const moving = (heldAccount.overview.moving ?? []) as string[];
          heldAccount.set({ ...heldAccount.overview, moving: moving.filter((id) => id !== token) });
          return { state: "released" };
        },
        sessionStartHereAnyway: async (token: string) => {
          accountCalls.push(["startHereAnyway", token]);
          // `__startAnywayFails` is why the core refuses it.
          const refused = (window as unknown as { __startAnywayFails?: string }).__startAnywayFails;
          if (refused !== undefined) throw new Error(refused);
          const moving = (heldAccount.overview.moving ?? []) as string[];
          const moved = (heldAccount.overview.movedAway ?? []) as { token: string }[];
          heldAccount.set({
            ...heldAccount.overview,
            moving: moving.filter((id) => id !== token),
            movedAway: moved.filter((one) => one.token !== token),
          });
          return { state: "released" };
        },
        // Taking the newer work of a session that went on elsewhere
        // answers `__takeNewerWork` for its token, or fails with
        // `__takeNewerWorkFails`; the overview then lists the answer.
        accountTakeNewerWork: async (token: string) => {
          accountCalls.push(["takeNewerWork", token]);
          const w = window as unknown as {
            __takeNewerWork?: Record<string, Record<string, unknown>>;
            __takeNewerWorkFails?: string | null;
          };
          if (w.__takeNewerWorkFails) throw new Error(w.__takeNewerWorkFails);
          const taken = w.__takeNewerWork?.[token];
          if (!taken) throw new Error("That session did not go on on another machine");
          const moved = (heldAccount.overview.movedAway ?? []) as Array<{ token: string }>;
          heldAccount.set({
            ...heldAccount.overview,
            movedAway: moved.map((one) => (one.token === token ? taken : one)),
          });
          return taken;
        },
        accountContinueWaiting: async () => {
          return continueWaiting();
        },
        accountProjectSync: async (
          identity: { remote: string; subpath?: string | null },
          name: string,
          on: boolean,
        ) => {
          accountCalls.push(["projectSync", identity, name, on]);
          const w = window as unknown as {
            __projectSyncFails?: string | null;
            __projectSyncDefer?: boolean;
            __projectSyncPending?: {
              identity: { remote: string; subpath?: string | null };
              name: string;
              on: boolean;
              resolve: () => void;
              reject: (reason: string) => void;
            }[];
          };
          const apply = () => {
            const fail = w.__projectSyncFails;
            if (fail !== undefined && fail !== null) throw new Error(fail);
            const held = heldAccount;
            type SyncedProj = {
              id: string;
              identity: { remote: string; subpath?: string | null };
              display?: string;
              name: string;
              sync: boolean;
              never: string[];
            };
            const sameId = (
              a: { remote: string; subpath?: string | null },
              b: { remote: string; subpath?: string | null },
            ) => a.remote === b.remote && (a.subpath ?? null) === (b.subpath ?? null);
            const displayOf = (id: { remote: string; subpath?: string | null }) =>
              id.subpath ? `${id.remote} · ${id.subpath}` : id.remote;
            const existing = (held.overview.projects as SyncedProj[]) ?? [];
            const has = existing.some((project) => sameId(project.identity, identity));
            const next = has
              ? existing.map((project) => (sameId(project.identity, identity) ? { ...project, sync: on } : project))
              : on
                ? [
                    ...existing,
                    {
                      id: `proj-${identity.remote}-${identity.subpath ?? ""}`,
                      identity,
                      display: displayOf(identity),
                      name,
                      sync: true,
                      never: [],
                    },
                  ]
                : existing;
            held.set({ ...held.overview, projects: next });
            return held.overview;
          };
          if (w.__projectSyncDefer) {
            return new Promise((resolve, reject) => {
              (w.__projectSyncPending ??= []).push({
                identity,
                name,
                on,
                resolve: () => {
                  try {
                    resolve(apply());
                  } catch (error) {
                    reject(error);
                  }
                },
                reject: (reason: string) => reject(new Error(reason)),
              });
            });
          }
          return apply();
        },
        accountProjectNever: async (
          identity: { remote: string; subpath?: string | null },
          never: string[],
        ) => {
          accountCalls.push(["projectNever", identity, never]);
          type SyncedProj = {
            id: string;
            identity: { remote: string; subpath?: string | null };
            display?: string;
            name: string;
            sync: boolean;
            never: string[];
          };
          const sameId = (
            a: { remote: string; subpath?: string | null },
            b: { remote: string; subpath?: string | null },
          ) => a.remote === b.remote && (a.subpath ?? null) === (b.subpath ?? null);
          const existing = (heldAccount.overview.projects as SyncedProj[]) ?? [];
          const next = existing.map((project) =>
            sameId(project.identity, identity) ? { ...project, never } : project,
          );
          heldAccount.set({ ...heldAccount.overview, projects: next });
          return heldAccount.overview;
        },
        accountStorage: async (_includeStreams?: boolean) => {
          const current = heldAccount.overview.storage as
            | {
                usedBytes: number;
                limitBytes: number;
                retentionDays: number | null;
                streams: { id: string; bytes: number; lastUpload: number; removedAt: number | null }[];
              }
            | null
            | undefined;
          const view = current ?? {
            usedBytes: 0,
            limitBytes: 1024 * 1024 * 1024,
            retentionDays: null,
            streams: [],
          };
          heldAccount.set({ ...heldAccount.overview, storage: view });
          return view;
        },
        accountStorageRetention: async (days: number | null) => {
          accountCalls.push(["storageRetention", days]);
          const current = (heldAccount.overview.storage as {
            usedBytes: number;
            limitBytes: number;
            retentionDays: number | null;
            streams: { id: string; bytes: number; lastUpload: number; removedAt: number | null }[];
          } | null) ?? {
            usedBytes: 0,
            limitBytes: 1024 * 1024 * 1024,
            retentionDays: null,
            streams: [],
          };
          const view = { ...current, retentionDays: days };
          heldAccount.set({ ...heldAccount.overview, storage: view });
          return view;
        },
        accountStorageEvict: async (olderThan: number) => {
          accountCalls.push(["storageEvict", olderThan]);
          const current = (heldAccount.overview.storage as {
            usedBytes: number;
            limitBytes: number;
            retentionDays: number | null;
            streams: { id: string; bytes: number; lastUpload: number; removedAt: number | null }[];
          } | null) ?? {
            usedBytes: 0,
            limitBytes: 1024 * 1024 * 1024,
            retentionDays: null,
            streams: [],
          };
          const nowSec = Math.floor(Date.now() / 1000);
          let usedBytes = 0;
          const streams = current.streams.map((stream) => {
            if (stream.removedAt === null && stream.lastUpload < olderThan) {
              return { ...stream, bytes: 0, removedAt: nowSec };
            }
            if (stream.removedAt === null) usedBytes += stream.bytes;
            return stream;
          });
          const view = { ...current, usedBytes, streams };
          heldAccount.set({ ...heldAccount.overview, storage: view });
          return view;
        },
        // The joining choice starts the sync, as the core does.
        accountChoose: async (side: string, kept: unknown[]) => {
          accountCalls.push(["choose", side, kept]);
          heldAccount.set({ ...heldAccount.overview, sync: { state: "running" } });
          return heldAccount.overview;
        },
        // An answer takes the change out of the list, as the core does,
        // and an approval says whether the change still waited.
        accountApprove: async (kind: string, id: string, digest: string) => {
          accountCalls.push(["approve", kind, id, digest]);
          const waiting = heldAccount.overview.waiting as { kind: string; id: string; digest: string }[];
          const found = waiting.find((item) => item.digest === digest);
          if (found !== undefined) heldAccount.answered.set(digest, found);
          heldAccount.set({
            ...heldAccount.overview,
            waiting: waiting.filter((item) => item.kind !== kind || item.id !== id),
          });
          return { applied: found !== undefined, overview: heldAccount.overview };
        },
        accountDecline: async (kind: string, id: string, digest: string) => {
          accountCalls.push(["decline", kind, id, digest]);
          const waiting = heldAccount.overview.waiting as { kind: string; id: string; digest: string }[];
          const found = waiting.find((item) => item.digest === digest);
          if (found !== undefined) heldAccount.answered.set(digest, found);
          heldAccount.set({
            ...heldAccount.overview,
            waiting: waiting.filter((item) => item.kind !== kind || item.id !== id),
          });
          return heldAccount.overview;
        },
        // Taking an answer back puts the change back in the list.
        accountReopen: async (kind: string, id: string, digest: string) => {
          accountCalls.push(["reopen", kind, id, digest]);
          const found = heldAccount.answered.get(digest);
          if (found === undefined) throw new Error("no answer to take back");
          heldAccount.answered.delete(digest);
          heldAccount.set({
            ...heldAccount.overview,
            waiting: [...(heldAccount.overview.waiting as unknown[]), found],
          });
          return heldAccount.overview;
        },
        // A kept thing answered leaves the list.
        accountKeptRemove: async (kind: string, id: string) => {
          accountCalls.push(["keptRemove", kind, id]);
          const kept = heldAccount.overview.kept as { kind: string; id: string }[];
          heldAccount.set({
            ...heldAccount.overview,
            kept: kept.filter((item) => item.kind !== kind || item.id !== id),
          });
          return heldAccount.overview;
        },
        accountKeptWriteBack: async (kind: string, id: string) => {
          accountCalls.push(["keptWriteBack", kind, id]);
          const kept = heldAccount.overview.kept as { kind: string; id: string }[];
          heldAccount.set({
            ...heldAccount.overview,
            kept: kept.filter((item) => item.kind !== kind || item.id !== id),
          });
          return heldAccount.overview;
        },
        accountMetDismiss: async (kind: string, id: string) => {
          accountCalls.push(["metDismiss", kind, id]);
          const met = heldAccount.overview.met as { kind: string; id: string }[];
          heldAccount.set({
            ...heldAccount.overview,
            met: met.filter((item) => item.kind !== kind || item.id !== id),
          });
          return heldAccount.overview;
        },
        accountKeyShow: async (password?: string) => {
          accountCalls.push(withPassword(["keyShow"], password));
          checkPassword(password, true);
          return heldAccount.key.passes ? heldAccount.key.key : null;
        },
        // The key made here shows and saves through the first calls only
        // until it is kept, as the core's mark of it says.
        accountKeyFirstShow: async (password?: string) => {
          accountCalls.push(withPassword(["keyFirstShow"], password));
          checkPassword(password, true);
          return heldAccount.key.passes && heldAccount.overview.keyUnshown === true ? heldAccount.key.key : null;
        },
        accountKeySave: async (first: boolean, password?: string) => {
          accountCalls.push(withPassword(["keySave", first], password));
          checkPassword(password, false);
          if (first && heldAccount.overview.keyUnshown !== true) return false;
          return heldAccount.key.saves;
        },
        accountKeyCopy: async (password?: string) => {
          accountCalls.push(withPassword(["keyCopy"], password));
          checkPassword(password, false);
          if (heldAccount.key.copyWaits) await new Promise<void>((done) => (finishCopy = done));
          (window as unknown as { __clipboard?: string | null }).__clipboard = heldAccount.key.key;
          return true;
        },
        onAccountKeySaid: async (handler: (told: { words: string; error: boolean }) => void) => {
          said = handler;
          return () => {
            if (said === handler) said = null;
          };
        },
        accountKeyCopyEnd: async () => {
          accountCalls.push(["keyCopyEnd"]);
          const w = window as unknown as { __clipboard?: string | null };
          if (w.__clipboard === heldAccount.key.key) w.__clipboard = null;
        },
        accountKeyKept: async () => {
          accountCalls.push(["keyKept"]);
          heldAccount.set({ ...heldAccount.overview, keyUnshown: false });
          return heldAccount.overview;
        },
        // A key typed joins, as the core's does, unless the test says why
        // it is refused.
        accountJoinKey: async (key: string) => {
          accountCalls.push(["joinKey", key]);
          if (heldAccount.key.join !== "joined") return { result: "refused", why: heldAccount.key.join };
          heldAccount.set({ ...heldAccount.overview, keys: "held", joining: null, sync: { state: "starting" } });
          return { result: "joined", overview: heldAccount.overview };
        },
        accountPairStart: async () => {
          accountCalls.push(["pairStart"]);
          if (heldAccount.key.pairFails !== null) throw new Error(heldAccount.key.pairFails);
          const blocked = heldAccount.key.blockedUntil;
          heldAccount.set({
            ...heldAccount.overview,
            joining:
              blocked === null
                ? { status: "waiting", code: heldAccount.key.code, expires: Math.floor(Date.now() / 1000) + 600 }
                : null,
            pairingBlockedUntil: blocked,
          });
          return heldAccount.overview;
        },
        accountPairCancel: async () => {
          accountCalls.push(["pairCancel"]);
          heldAccount.set({ ...heldAccount.overview, joining: null });
          return heldAccount.overview;
        },
        accountReset: async () => {
          accountCalls.push(["reset"]);
          heldAccount.set({ ...heldAccount.overview, keys: "held", keyUnshown: true, joining: null });
          return heldAccount.overview;
        },
        accountRequestApprove: async (pairing: string, code: string) => {
          accountCalls.push(["requestApprove", pairing, code]);
          const requests = heldAccount.overview.requests as { pairing: string }[];
          heldAccount.set({
            ...heldAccount.overview,
            requests: requests.filter((request) => request.pairing !== pairing),
            answers: [
              ...(heldAccount.overview.answers as unknown[]),
              { pairing, state: "waiting", label: null, suggestNewKey: false },
            ],
          });
          return heldAccount.overview;
        },
        accountRequestNotMe: async (pairing: string) => {
          accountCalls.push(["requestNotMe", pairing]);
          const requests = heldAccount.overview.requests as { pairing: string }[];
          heldAccount.set({
            ...heldAccount.overview,
            requests: requests.filter((request) => request.pairing !== pairing),
            answers: [
              ...(heldAccount.overview.answers as unknown[]),
              { pairing, state: "notMe", label: null, suggestNewKey: heldAccount.key.suggestNewKey },
            ],
          });
          return heldAccount.overview;
        },
        accountAnswerDismiss: async (pairing: string) => {
          accountCalls.push(["answerDismiss", pairing]);
          const answers = heldAccount.overview.answers as { pairing: string }[];
          heldAccount.set({ ...heldAccount.overview, answers: answers.filter((answer) => answer.pairing !== pairing) });
          return heldAccount.overview;
        },
        accountPhoneStart: async () => {
          accountCalls.push(["phoneStart"]);
          return heldPhone({
            status: noPhones ? "unsupported" : "open",
            pairing: noPhones ? "" : "pair-1",
            code: noPhones ? null : "HX4F 9KQ2",
            qr: noPhones ? null : { size: 25, path: "M0 0h7v7h-7zM18 0h7v7h-7zM0 18h7v7h-7zM9 9h7v7h-7z" },
            expires: Math.floor(Date.now() / 1000) + 300,
            name: null,
            platform: null,
            version: null,
            digits: null,
            asked: null,
            device: null,
            suggestNewKey: false,
            error: null,
          });
        },
        accountPhoneCancel: async (pairing: string) => {
          accountCalls.push(["phoneCancel", pairing]);
          return heldPhone(null);
        },
        accountPhoneAdd: async (pairing: string, password?: string) => {
          accountCalls.push(withPassword(["phoneAdd", pairing], password));
          checkPassword(password, true);
          if (!heldAccount.key.passes) return null;
          return heldPhone({ status: "adding" });
        },
        accountPhoneNotMe: async (pairing: string) => {
          accountCalls.push(["phoneNotMe", pairing]);
          return heldPhone({ status: "notMe" });
        },
        accountNewKeyPlan: async () => {
          accountCalls.push(["newKeyPlan"]);
          return heldAccount.key.plan;
        },
        // Making a new key finds the machines changed once when the test
        // says so, and otherwise makes it, to be shown.
        accountNewKeyMake: async (takeOut: string[]) => {
          accountCalls.push(["newKeyMake", takeOut]);
          const changed = heldAccount.key.changed;
          if (changed !== null) {
            heldAccount.key = { ...heldAccount.key, changed: null, plan: changed };
            return { result: "changed", machines: changed };
          }
          heldAccount.set({ ...heldAccount.overview, keyUnshown: true });
          return { result: "made", overview: heldAccount.overview };
        },
        onAccountChanged: async (handler: (overview: unknown) => void) => {
          heldAccount.handlers.add(handler);
          return () => heldAccount.handlers.delete(handler);
        },
        // A test edits the file behind the window's back through this.
        onSettingsChanged: async (handler: (settings: unknown) => void) => {
          (window as unknown as Record<string, unknown>).__settingsChanged =
            handler;
          return () => {};
        },
        sessionLogin: async (project: string, request: import("../../src/lib/coreTypes").SessionLoginRequest) => {
          const res = readSessionStore(project);
          const data = res.data as ReturnType<typeof emptySessions> & { sessionLogins?: Record<string, import("../../src/lib/coreTypes").SessionLogin> };
          const defaultFolder = `/home/ada/${request.harness === "codex" ? ".codex" : request.harness === "antigravity" ? ".gemini" : ".claude"}`;
          const directory = request.directory ?? null;
          const folder = directory?.replace(/^~(?=\/|$)/, "/home/ada") || defaultFolder;
          const proposed = { harness: request.harness, directory, folder, defaultFolder, account: request.account ?? null };
          const key = request.id ? `${request.harness}:${request.id}` : request.token ? `token:${request.token}` : null;
          if (key === null) return proposed;
          const table = data.sessionLogins ??= {};
          const login = table[key] ?? (request.token ? table[`token:${request.token}`] : undefined) ?? proposed;
          table[key] = login;
          if (request.token) table[`token:${request.token}`] = login;
          localStorage.setItem(sessionKeyFor(project), JSON.stringify(data));
          return login;
        },
        sessionLoginsCapture: async () => {},
        sessionStoreGet: async (project: string) => {
          const res = readSessionStore(project);
          return res.unreadable
            ? { stored: true, unreadable: true, data: emptySessions() }
            : { stored: res.found, data: res.data };
        },
        sessionStoreHandOver: async (
          project: string,
          heldData: ReturnType<typeof emptySessions>,
        ) => {
          const res = readSessionStore(project);
          if (res.unreadable) return { stored: true, unreadable: true, data: emptySessions() };
          const incoming = {
            ...emptySessions(),
            ...heldData,
            versions: {} as Record<string, number>,
            tokenVersions: {} as Record<string, number>,
            tombstones: {} as Record<string, Record<string, number>>,
            revision: 0,
          };
          if (!res.found) {
            incoming.revision = 1;
            const ids = new Set<string>();
            for (const list of Object.values(incoming.mine)) for (const id of list) ids.add(id);
            for (const id of Object.keys(incoming.names)) ids.add(id);
            for (const id of incoming.ownNames) ids.add(id);
            for (const id of incoming.placeholderNames) ids.add(id);
            for (const id of ids) incoming.versions[id] = 1;
            for (const id of Object.keys(incoming.tokens)) incoming.tokenVersions[id] = 1;
            localStorage.setItem(sessionKeyFor(project), JSON.stringify(incoming));
            emitSessionStore(project, incoming);
            return { stored: true, data: incoming };
          }
          const data = res.data;
          const existingVersions = { ...data.versions };
          const existingTokenVersions = { ...data.tokenVersions };
          const touchedTokens = new Set<string>();
          const hadNames = new Set(Object.keys(data.names));
          const touched = new Set<string>();
          let changed = false;
          for (const [p, ids] of Object.entries(incoming.mine)) {
            const list = data.mine[p] ?? [];
            for (const id of ids) {
              if (data.tombstones[p]?.[id] !== undefined) continue;
              if ((existingVersions[id] ?? 0) > 0) continue;
              if (!list.includes(id)) {
                list.push(id);
                touched.add(id);
                changed = true;
              }
            }
            if (list.length > 0) data.mine[p] = list;
          }
          for (const [id, name] of Object.entries(incoming.names)) {
            if ((existingVersions[id] ?? 0) > 0) continue;
            if (!(id in data.names)) {
              data.names[id] = name;
              touched.add(id);
              changed = true;
            }
          }
          for (const id of incoming.ownNames) {
            if ((existingVersions[id] ?? 0) > 0) continue;
            if (!hadNames.has(id) && !data.ownNames.includes(id)) {
              data.ownNames.push(id);
              touched.add(id);
              changed = true;
            }
          }
          for (const id of incoming.placeholderNames) {
            if ((existingVersions[id] ?? 0) > 0) continue;
            if (!hadNames.has(id) && !data.ownNames.includes(id) && !data.placeholderNames.includes(id)) {
              data.placeholderNames.push(id);
              touched.add(id);
              changed = true;
            }
          }
          for (const [id, kept] of Object.entries(incoming.tokens)) {
            if ((existingTokenVersions[id] ?? 0) > 0) continue;
            if (!(id in data.tokens)) {
              data.tokens[id] = kept;
              touchedTokens.add(id);
              changed = true;
            }
          }
          for (const id of touched) {
            if ((data.versions[id] ?? 0) === 0) data.versions[id] = 1;
          }
          for (const id of touchedTokens) {
            if ((data.tokenVersions[id] ?? 0) === 0) data.tokenVersions[id] = 1;
          }
          if (changed) {
            data.revision = (data.revision ?? 0) + 1;
            localStorage.setItem(sessionKeyFor(project), JSON.stringify(data));
            emitSessionStore(project, data);
          }
          return { stored: true, data };
        },
        sessionStoreUpdate: async (
          project: string,
          change: Record<string, unknown>,
          baseVersion?: number,
        ) => {
          const res = readSessionStore(project);
          if (res.unreadable) throw new Error("session store is unreadable");
          if (!res.found) throw new Error("session store has not been initialized; hand over first");
          const data = res.data;
          const targets: string[] =
            change.op === "removeTokens"
              ? (change.ids as string[])
              : [change.id as string];
          const staleToken =
            change.op === "setToken" &&
            baseVersion !== undefined &&
            tokenVersionOf(data, change.id as string) !== baseVersion;
          const conflicted =
            change.op === "setToken"
              ? data.quarantined.includes(change.id as string) ||
                (data.tokens[change.id as string] !== undefined &&
                  data.tokens[change.id as string].token !== change.token) ||
                (change.guarded === true && staleToken)
              : change.op === "quarantine" || change.op === "continuation" ? false
              : change.op === "rebind"
                ? !data.quarantined.includes(change.id as string) ||
                  baseVersion !== tokenVersionOf(data, change.id as string)
              : baseVersion !== undefined &&
                targets.some(
                  (id) =>
                    id !== "" &&
                    (change.op === "removeTokens"
                      ? tokenVersionOf(data, id)
                      : versionOf(data, id)) !== baseVersion,
                );
          if (conflicted) {
            const entries = targets.filter((id) => id !== "").map((id) => entryOf(data, id));
            return {
              conflict: true,
              revision: data.revision ?? 0,
              entry: entries[0],
              ...(entries.length > 1 ? { entries } : {}),
            };
          }
          const toggle = (list: string[], id: string, on: boolean) =>
            on ? (list.includes(id) ? list : [...list, id]) : list.filter((x) => x !== id);
          let changed = false;
          if (change.op === "desktop") {
            type Marks = Record<string, Record<string, string>>;
            const previous = data.desktop as { remoteDetached?: Marks } | undefined;
            const remoteDetached = previous?.remoteDetached ?? {};
            const snapshot = change.snapshot as { rows: { open: { project: string; id: string | null; detached?: boolean; token?: string }[] } };
            for (const { project, id, detached, token } of snapshot.rows.open) {
              if (!hostFromProject(project) || !id || !token || detached === undefined) continue;
              const marks = remoteDetached[project] ??= {};
              if (detached) marks[id] = token;
              else if (marks[id] === token) delete marks[id];
            }
            data.desktop = Object.keys(remoteDetached).length ? { ...snapshot, remoteDetached } : snapshot;
            changed = true;
          } else if (change.op === "continuation") {
            const entries = { ...(change.also as typeof data.continuations ?? {}), [change.id as string]: { from: change.from as string | null, back: change.back as string | null, took: change.took as string | null } };
            for (const [id, entry] of Object.entries(entries)) {
              if (change.legacy && data.continuations[id] !== undefined) continue;
              if (JSON.stringify(data.continuations[id]) !== JSON.stringify(entry)) {
                data.continuations[id] = entry;
                changed = true;
              }
            }
          } else if (change.op === "adopt") {
            const p = change.project as string;
            const id = change.id as string;
            let removedTomb = false;
            if (data.tombstones[p]?.[id] !== undefined) {
              delete data.tombstones[p][id];
              if (Object.keys(data.tombstones[p]).length === 0) delete data.tombstones[p];
              removedTomb = true;
            }
            const list = data.mine[p] ?? [];
            const added = !list.includes(id);
            if (added) data.mine[p] = [...list, id];
            if (added || removedTomb) {
              bumpVersion(data, id);
              changed = true;
            }
          } else if (change.op === "disown") {
            const p = change.project as string;
            const id = change.id as string;
            if (!(id in data.tokens) && data.quarantined.includes(id)) {
              data.quarantined = data.quarantined.filter((item) => item !== id);
              bumpTokenVersion(data, id);
              changed = true;
            }
            const before = data.mine[p] ?? [];
            const next = before.filter((x) => x !== id);
            const removed = next.length !== before.length;
            if (removed || data.tombstones[p]?.[id] === undefined) {
              if (next.length === 0) delete data.mine[p];
              else data.mine[p] = next;
              const ver = bumpVersion(data, id);
              data.tombstones[p] = { ...(data.tombstones[p] ?? {}), [id]: ver };
              changed = true;
            }
          } else if (change.op === "setName") {
            const id = change.id as string;
            let localChanged = false;
            if (data.names[id] !== (change.name as string)) {
              data.names[id] = change.name as string;
              localChanged = true;
            }
            if (typeof change.own === "boolean") {
              const next = toggle(data.ownNames, id, change.own);
              if (next.length !== data.ownNames.length) {
                data.ownNames = next;
                localChanged = true;
              }
            }
            if (typeof change.placeholder === "boolean") {
              const next = toggle(data.placeholderNames, id, change.placeholder);
              if (next.length !== data.placeholderNames.length) {
                data.placeholderNames = next;
                localChanged = true;
              }
            }
            if (localChanged) {
              bumpVersion(data, id);
              changed = true;
            }
          } else if (change.op === "quarantine") {
            const id = change.id as string;
            if (id !== "" && !data.quarantined.includes(id)) {
              data.quarantined.push(id);
              bumpTokenVersion(data, id);
              changed = true;
            }
          } else if (change.op === "setToken" || change.op === "rebind") {
            const id = change.id as string;
            const team = typeof change.team === "string" ? change.team : undefined;
            const next =
              team === undefined
                ? { token: change.token as string, project: change.project as string }
                : { token: change.token as string, project: change.project as string, team };
            const prev = data.tokens[id];
            const resolved = change.op === "rebind" && data.quarantined.includes(id);
            if (resolved) data.quarantined = data.quarantined.filter((item) => item !== id);
            if (prev !== undefined && staleToken) {
              // The same token on a stale version: acknowledged, metadata unchanged.
            } else if (
              resolved ||
              prev === undefined ||
              prev.token !== next.token ||
              prev.project !== next.project ||
              prev.team !== next.team
            ) {
              data.tokens[id] = next;
              bumpTokenVersion(data, id);
              changed = true;
            }
          } else if (change.op === "removeTokens") {
            for (const id of change.ids as string[]) {
              const quarantined = data.quarantined.includes(id);
              if (id in data.tokens || quarantined) {
                delete data.tokens[id];
                data.quarantined = data.quarantined.filter((item) => item !== id);
                bumpTokenVersion(data, id);
                changed = true;
              }
            }
          }
          if (changed) {
            data.revision = (data.revision ?? 0) + 1;
            localStorage.setItem(sessionKeyFor(project), JSON.stringify(data));
            emitSessionStore(project, data);
          }
          return { conflict: false, revision: data.revision ?? 0, data };
        },
        onSessionStoreChanged: async (handler: (event: unknown) => void) => {
          (window as unknown as Record<string, unknown>).__sessionStoreChanged = handler;
          return () => {};
        },
        // Goals are kept in the fake store as the core keeps them, and each
        // request is recorded in `__goalAsks`, as the core's stub engine
        // records it, for a test to read.
        goalSet: async (target: GoalTarget, objective: string, budget?: number | null) => {
          const harness = goalHarness(target);
          if (budget != null && !harness.caps.goalBudget) {
            throw new Error(`${harness.product} keeps no budget for a goal`);
          }
          const trimmed = objective.trim();
          if (trimmed === "") throw new Error("a goal needs an objective");
          if ([...trimmed].length > 4000) throw new Error("a goal's objective is at most 4000 characters");
          if (budget === 0) throw new Error("a goal's budget is more than no tokens");
          const now = Math.floor(Date.now() / 1000);
          const goal = {
            objective: trimmed,
            generation: crypto.randomUUID(),
            status: "active",
            origin: "user",
            engine: harness.caps.goals,
            ...(budget != null ? { budget } : {}),
            tokensUsed: 0,
            secondsUsed: 0,
            tries: 0,
            paused: false,
            setAt: now,
            updatedAt: now,
          };
          return keepGoal(target, "set", () => goal);
        },
        goalClear: async (target: GoalTarget, generation: string) => {
          goalHarness(target);
          const res = readSessionStore(target.project);
          if (res.unreadable || !res.found) throw new Error("the session store is not there to keep a goal in");
          const kept = goalsOf(target.project)[target.conversation];
          if (kept === undefined) return false;
          keepGoal(target, "clear", () => null, generation);
          return true;
        },
        goalPause: async (target: GoalTarget, generation: string) =>
          keepGoal(
            target,
            "pause",
            (goal) => (goal.paused ? goal : { ...goal, paused: true, updatedAt: Math.floor(Date.now() / 1000) }),
            generation,
          ),
        goalResume: async (target: GoalTarget, generation: string) =>
          keepGoal(target, "resume", (goal) =>
            !goal.paused && goal.status !== "stopped" && goal.tries === 0
              ? goal
              : {
                  ...goal,
                  paused: false,
                  tries: 0,
                  status: goal.status === "stopped" ? "active" : goal.status,
                  updatedAt: Math.floor(Date.now() / 1000),
                },
            generation,
          ),
        goalBudget: async (target: GoalTarget, generation: string, budget: number | null) => {
          const harness = goalHarness(target);
          if (!harness.caps.goalBudget) throw new Error(`${harness.product} keeps no budget for a goal`);
          return keepGoal(
            target,
            "budget",
            (goal) => {
              const used = goal.tokensUsed as number;
              if (budget !== null && budget <= used) {
                throw new Error(`a budget of ${budget} tokens is not more than the ${used} spent on the goal`);
              }
              if ((goal.budget ?? null) === budget) return goal;
              const { budget: _was, ...rest } = goal;
              return {
                ...rest,
                ...(budget === null ? {} : { budget }),
                status: goal.status === "budgetSpent" ? "active" : goal.status,
                updatedAt: Math.floor(Date.now() / 1000),
              };
            },
            generation,
          );
        },
        onGoalChanged: async (handler: (event: unknown) => void) => {
          (window as unknown as Record<string, unknown>).__goalChanged = handler;
          return () => {};
        },
        onGoalCleared: async (handler: (event: unknown) => void) => {
          (window as unknown as Record<string, unknown>).__goalCleared = handler;
          return () => {};
        },
      };
    },
    {
      open: options.open ?? [PROJECT],
      keepWorkspace: options.keepWorkspace,
      opened: options.opened ?? [],
      fixture: options.fixture ?? DEFAULT_FIXTURE,
      settings: options.settings ?? null,
      settingsFile: SETTINGS_FILE,
      styles: options.styles ?? null,
      stylesFile: STYLES_FILE,
      sessionStoreFile: SESSION_STORE_FILE,
      transcripts: options.transcripts ?? [],
      agents: options.agents ?? ["claude-code"],
      integrable: options.integrable ?? ["claude-code"],
      active: options.active ?? null,
      used: options.used ?? null,
      held: options.held ?? [],
      buildAndReview: BUILD_AND_REVIEW,
      direct: DIRECT,
      orchestratorFolder: ORCHESTRATOR_FOLDER,
      orchestratorTranscripts: options.orchestratorTranscripts ?? [],
      chatsFolder: CHATS_FOLDER,
      chatsForeign: options.chatsForeign ?? [],
      chatsError: options.chatsError ?? null,
      chatTranscripts: options.chatTranscripts ?? [],
      projectIdentities: options.projectIdentities ?? {},
      accountHomes: options.accountHomes ?? false,
    },
  );
  // The scripted integrated session, as `window.__integrated`, for a test
  // to drive with `page.evaluate`. It comes after `__teamOf`, which the
  // kept calls it replays read a team's builder through.
  const integratedOptions = {
    policies: options.policies,
    ...(options.keepIntegrated ? { keep: "fake.integrated" } : {}),
    ...(options.defaultMode === undefined ? {} : { defaultMode: options.defaultMode }),
  };
  await page.addInitScript(
    `window.__integrated = (${fakeIntegrated.toString()})(${JSON.stringify(integratedOptions)});`,
  );
}

/** Says the agent in a session has begun a turn, as its hook would, so the
    row reads as working. */
export async function beginTurn(page: Page, sessionId = "session-1") {
  await page.evaluate(
    (id) =>
      (
        window as unknown as { __sessionEvent?: (event: { sessionId: string; kind: string }) => void }
      ).__sessionEvent?.({ sessionId: id, kind: "prompt" }),
    sessionId,
  );
  await expect(page.locator(".session .dot.working")).toHaveCount(1);
}
