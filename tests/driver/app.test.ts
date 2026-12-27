import { appDocument } from "../../src/lib/mcpApp";
import { execFileSync } from "node:child_process";
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  realpathSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import {
  By,
  error,
  Key,
  until,
  type WebDriver,
  type WebElement,
} from "selenium-webdriver";
import {
  DAEMON,
  killRemoteFronts,
  launch,
  openProjects,
  otherComputer,
  screenText,
  textOf,
  type,
  waitForPaneText,
  waitForText,
  watchNotifications,
  type App,
} from "./harness";

const SESSIONS = "section[data-pane='sessions']";
/** An element found once it is there, rather than assumed on the first
    look: the page can be a frame behind the driver, with the dialog up and
    its contents not yet drawn. */
function located(driver: WebDriver, selector: string, ms = 10_000) {
  return driver.wait(until.elementLocated(By.css(selector)), ms);
}

/** Clicks a control once it takes clicks: one disabled while the store is
    busy, as the plugin controls are until the core has answered, takes
    none, and a click on it does nothing. A control the page re-renders
    between the lookup and the click is looked up again. */
async function clickEnabled(driver: WebDriver, selector: string, ms = 10_000) {
  await driver.wait(
    async () => {
      try {
        const found = await driver.findElements(By.css(selector));
        if (found.length === 0 || !(await found[0].isEnabled())) return false;
        await found[0].click();
        return true;
      } catch (e) {
        if (e instanceof error.StaleElementReferenceError) return false;
        throw e;
      }
    },
    ms,
    `${selector} never took a click`,
  );
}

/** Closes the viewer once its close button takes clicks. The button is in the
    DOM as soon as the viewer opens, while the column around it is still
    being laid out beside the tree, and a click in that moment is refused as
    not interactable; the click is tried again until the layout has settled. */
async function closeViewer(driver: WebDriver, ms = 10_000) {
  const close = "[data-testid='viewer'] .close";
  let last: unknown;
  await driver.wait(
    async () => {
      try {
        const found = await driver.findElements(By.css(close));
        if (found.length === 0) return false;
        if (!(await found[0].isDisplayed()) || !(await found[0].isEnabled())) {
          return false;
        }
        await found[0].click();
        return true;
      } catch (e) {
        if (
          e instanceof error.ElementNotInteractableError ||
          e instanceof error.StaleElementReferenceError
        ) {
          last = e;
          return false;
        }
        throw e;
      }
    },
    ms,
    `${close} never took a click: ${String(last)}`,
  );
}

/** Clicks until what the click does has shown, since a window that has lost
    the foreground on Windows spends the first click on getting it back.
    Each click waits for the control to take one: a new-session + is there
    from the start and disabled until the agents have been detected. */
async function clickUntil(
  driver: WebDriver,
  locator: By,
  done: () => Promise<boolean>,
) {
  for (let attempt = 0; ; attempt += 1) {
    await driver.wait(
      async () => {
        const found = await driver.findElements(locator);
        return found.length > 0 && (await found[0].isEnabled());
      },
      10_000,
      "the control never took a click",
    );
    await driver.findElement(locator).click();
    try {
      await driver.wait(done, 2_500);
      return;
    } catch (error) {
      if (attempt >= 2) throw error;
    }
  }
}

/** The + on the sessions pane's head: the palette's New session. */
const NEW_SESSION = "[data-testid='new-session']";
/** The + on the header of the project on screen. */
const NEW_HERE =
  "[data-testid='project-head'].on [data-testid='project-new-session']";

/** The palette asking for a new session. */
const ASKING = By.css("[data-testid='palette'][data-mode='new']");

/** Clicks the palette's row that reads this, once the palette offers it. */
async function pickRow(driver: WebDriver, label: string) {
  const row = (await driver.wait(
    () =>
      driver.executeScript(
        (label: string) =>
          [
            ...document.querySelectorAll("[data-testid='palette-row']"),
          ].find(
            (row) =>
              row.querySelector("[data-testid='palette-label']")
                ?.textContent === label,
          ) ?? null,
        label,
      ),
    10_000,
    `the palette never offered ${label}`,
  )) as WebElement;
  await row.click();
}

/** A new session from a +: the palette opens on the project's defaults,
    and the agent is picked by its name through Change. Starting puts the
    palette away, and nothing is left over the window. */
async function startFrom(driver: WebDriver, plus: string, agent: string) {
  await clickUntil(
    driver,
    By.css(plus),
    async () => (await driver.findElements(ASKING)).length > 0,
  );
  await pickRow(driver, "Change");
  await pickRow(driver, agent);
  await driver.wait(
    async () =>
      (await driver.findElements(By.css("[data-testid='palette-scrim']")))
        .length === 0,
    5_000,
    "the palette stayed over the window after the start",
  );
}

/** A new session from the + on the pane's head. With one project open the
    palette starts on that project's defaults. */
async function startFromHead(driver: WebDriver, agent: string) {
  await startFrom(driver, NEW_SESSION, agent);
}

/** A new session from the + on the header of the project on screen. */
async function startHere(driver: WebDriver, agent: string) {
  await startFrom(driver, NEW_HERE, agent);
}

/** The height of every pane on screen, by its name, and the window's. The
    panes divide the window between them, above the status bar. */
function paneHeights(driver: WebDriver): Promise<Record<string, number>> {
  return driver.executeScript(() => {
    const out: Record<string, number> = {};
    for (const pane of document.querySelectorAll<HTMLElement>(
      "section[data-pane]",
    )) {
      out[pane.dataset.pane!] = pane.getBoundingClientRect().height;
    }
    out.window = window.innerHeight;
    return out;
  });
}

/** What the window held when a click did nothing: its size, the element's
    box, what sits at its middle, the sessions pane's fold, the saved layout,
    and whether a click from a script does what the driver's did not. */
async function sceneReport(driver: WebDriver, selector: string) {
  return driver.executeScript((selector: string) => {
    const el = document.querySelector<HTMLElement>(selector);
    const box = el?.getBoundingClientRect();
    const mid = box
      ? document.elementFromPoint(
          box.left + box.width / 2,
          box.top + box.height / 2,
        )
      : null;
    const describe = (node: Element | null) =>
      node === null
        ? "nothing"
        : `${node.tagName.toLowerCase()}#${node.id}.${[...node.classList].join(".")}[${node.getAttribute("data-testid") ?? ""}]`;
    const before = el?.getAttribute("aria-expanded");
    el?.click();
    const after = el?.getAttribute("aria-expanded");
    return [
      `window ${window.innerWidth}x${window.innerHeight}`,
      `box ${box ? [box.left, box.top, box.width, box.height].map(Math.round).join(",") : "none"}`,
      `at middle ${describe(mid)}`,
      `unfold-sessions ${document.querySelector("[data-testid='unfold-sessions']") !== null}`,
      `expanded ${before} then ${after} after a script click`,
      `layout ${localStorage.getItem("chord.layout")}`,
      `focus ${describe(document.activeElement)}`,
      `errors ${JSON.stringify((window as unknown as { __errors?: string[] }).__errors ?? "none kept")}`,
    ].join("; ");
  }, selector) as Promise<string>;
}

/** What the window held when a step in editor mode did not happen: its
    size, the panes' and the tree column's widths, the tree and what it
    lists, the field above it and which search it is set to. */
async function editingReport(driver: WebDriver) {
  return driver.executeScript(() => {
    const width = (selector: string) => {
      const el = document.querySelector(selector);
      return el === null ? "none" : String(Math.round(el.getBoundingClientRect().width));
    };
    const trees = document.querySelectorAll<HTMLElement>("[data-testid='file-tree']");
    const fields = [...document.querySelectorAll<HTMLInputElement>("[data-testid='search-field']")];
    const checked = document.querySelector("[data-testid='mode-files']")?.getAttribute("aria-checked");
    return [
      `window ${window.innerWidth}x${window.innerHeight}`,
      `mode ${document.querySelector("[data-testid='shell']")?.getAttribute("data-mode")}`,
      `widths sessions ${width("section[data-pane='sessions']")}, changes ${width("section[data-pane='changes']")}, agent ${width("section[data-pane='agent']")}, tree column ${width("[data-testid='tree-column']")}`,
      `trees ${trees.length}, the first listing ${JSON.stringify(trees[0]?.innerText.slice(0, 200) ?? null)}`,
      `tree column ${JSON.stringify((document.querySelector<HTMLElement>("[data-testid='tree-column']")?.innerText ?? "").slice(0, 200))}`,
      `fields ${JSON.stringify(fields.map((field) => field.value))}, files search ${checked}`,
    ].join("; ");
  }) as Promise<string>;
}

const TREE = "[data-testid='file-tree']";
const CHANGES = "section[data-pane='changes']";
/** The plugin source the tier adds: a directory with two plugins in it,
    kept here as the fixture it is. */
const PLUGIN_SOURCE = resolve(__dirname, "plugin");
/** A plugin's row in the settings. `plugin-row` is the pane's word for a
    row of a section too, so every locator says which it means. */
const settingsPlugin = (name: string) =>
  `[data-testid='settings'] [data-testid='plugin-row'][data-plugin='${name}']`;
const SETTINGS_PLUGIN = settingsPlugin("driverboard");
/** The plugin whose script its build writes. */
const SETTINGS_BUILT = settingsPlugin("driverbuilt");

/**
 * The real binary, driven. Each `it` builds on the last: one app, one
 * project, in the order a user would go.
 */

let app: App;
let repo: string;
/** The system's side of the notifications, read where it can be: Linux. */
let notifications: ReturnType<typeof watchNotifications> | null = null;

function git(args: string[]) {
  execFileSync("git", args, { cwd: repo, stdio: "ignore" });
}

beforeAll(async () => {
  repo = mkdtempSync(join(tmpdir(), "workbench-repo-"));
  git(["init", "-q", "-b", "main"]);
  git(["config", "user.email", "ada@example.com"]);
  git(["config", "user.name", "Ada"]);
  writeFileSync(join(repo, "README.md"), "# demo\n");
  writeFileSync(join(repo, "lib.rs"), "fn main() {}\n");
  git(["add", "."]);
  git(["commit", "-q", "-m", "start"]);
  // A change to see in the pane.
  writeFileSync(join(repo, "lib.rs"), 'fn main() { println!("hi"); }\n');

  if (process.platform === "linux") notifications = watchNotifications();
  app = await launch();
}, 120_000);

afterAll(async () => {
  await app?.stop();
  notifications?.stop();
});

describe("the real app", () => {
  it("comes up with the panes that show filling the window", async () => {
    const { driver } = app;
    await driver.wait(
      until.elementLocated(By.css("section[data-pane='agent']")),
      20_000,
    );
    await driver.manage().window().setRect({ width: 1440, height: 900 });
    await new Promise((r) => setTimeout(r, 500));

    // No project is open at first launch, which leaves the changes pane
    // nothing to show: the sessions and the agent hold the window.
    const heights = await paneHeights(driver);
    expect(heights.window).toBeGreaterThan(800);
    expect(heights.changes, "changes").toBeUndefined();
    for (const pane of ["sessions", "agent"]) {
      expect(heights[pane], pane).toBeGreaterThan(heights.window - 120);
    }
  });

  it("opens a repository and lists what changed in it", async () => {
    const { driver } = app;
    await openProjects(driver, [repo]);
    await waitForPaneText(driver, SESSIONS, repo.split(/[\\/]/).pop()!);
    await waitForPaneText(driver, TREE, "lib.rs");
    expect(await textOf(driver, TREE)).not.toContain("README.md");
    // With a project open the changes pane joins, and all three fill the
    // window.
    const heights = await paneHeights(driver);
    for (const pane of ["sessions", "agent", "changes"]) {
      expect(heights[pane], pane).toBeGreaterThan(heights.window - 120);
    }
  });

  it("starts the agent in a pty, in the project, with the id it was given", async () => {
    const { driver } = app;
    // From the + on the pane's head, which asks in the palette.
    await startFromHead(driver, "Claude Code");
    // The first pty the app opens is the slow one: on a Windows runner the
    // console host, cmd.exe and the scan of a freshly written script all
    // come cold, and one night that took past twenty seconds. Later spawns
    // in the same run come up in under a second.
    await waitForText(
      driver,
      "FAKE CLAUDE --session-id",
      process.platform === "win32" ? 90_000 : 20_000,
    );
    await waitForText(driver, "in ");
    const text = await screenText(driver);
    expect(text).toMatch(/--session-id [0-9a-f-]{36}/);
    // Where it was started, in its own words. A path cmd.exe refuses puts
    // it in the Windows directory instead.
    expect(text).toMatch(new RegExp(`in .*${repo.split(/[\\/]/).pop()}`));
    await waitForPaneText(driver, SESSIONS, "running");
  });

  it("sends what you type through and shows what comes back", async () => {
    const { driver } = app;
    await type(driver, "hello there\n");
    await waitForText(driver, "echo: hello there");
  });

  // The batch-file agent on Windows has no stty to ask.
  it.skipIf(process.platform === "win32")(
    "zooms the agent and tells its pty the grid that leaves",
    async () => {
      const { driver } = app;
      const key = process.platform === "darwin" ? Key.COMMAND : Key.CONTROL;
      // The visible terminal is the agent's; its session id keys the xterm.
      const grid = () =>
        driver.executeScript<{ cols: number; rows: number; size: number }>(
          () => {
            const id = document
              .querySelector("[data-testid='terminal']:not(.hidden)")
              ?.getAttribute("data-session");
            const terminal = (
              window as unknown as {
                __CHORD_TERMINALS__: Record<string, any>;
              }
            ).__CHORD_TERMINALS__[id!];
            return {
              cols: terminal.cols,
              rows: terminal.rows,
              size: terminal.options.fontSize,
            };
          },
        );
      const before = await grid();
      await driver.actions().keyDown(key).sendKeys("=").keyUp(key).perform();
      try {
        // xterm keeps its grid when the font changes; only the terminal's
        // own measure moves it, so a larger font must leave fewer columns.
        let after = before;
        await driver
          .wait(async () => {
            after = await grid();
            return after.size === 13 && after.cols < before.cols;
          }, 5_000)
          .catch(() => {
            throw new Error("the grid never followed the font");
          });
        await type(driver, "size\n");
        await waitForText(driver, `${after.rows} ${after.cols}`);
      } finally {
        await driver.actions().keyDown(key).sendKeys("0").keyUp(key).perform();
        await driver.wait(async () => {
          const now = await grid();
          return (
            now.size === 12 &&
            now.cols === before.cols &&
            now.rows === before.rows
          );
        }, 5_000);
      }
    },
  );

  // On Linux the system's notifications are calls on the session bus, which
  // the harness watches. A Windows toast is out of its reach.
  it.skipIf(process.platform !== "linux")(
    "says through the system that the agent waits while the window is behind",
    async () => {
      const { driver } = app;
      await driver.executeScript(() => window.dispatchEvent(new Event("blur")));
      try {
        await type(driver, "bell\n");
        await waitForText(driver, "rang");
        await driver
          .wait(
            async () =>
              notifications!.seen().includes('string "Waiting for you"'),
            15_000,
          )
          .catch(() => {
            throw new Error(
              `no notification on the session bus; it carried:\n${notifications!.seen() || "nothing"}`,
            );
          });
        expect(notifications!.seen()).toContain(
          `string "${repo.split(/[\\/]/).pop()} · `,
        );
      } finally {
        await driver.executeScript(() =>
          window.dispatchEvent(new Event("focus")),
        );
      }
    },
  );

  it("sees the agent's own edit through the watcher", async () => {
    const { driver } = app;
    writeFileSync(join(repo, "README.md"), "# demo\n\nedited\n");
    await waitForPaneText(driver, TREE, "README.md");
  });

  it("reports the exit code when the agent dies", async () => {
    const { driver } = app;
    await type(driver, "crash\n");
    // The overlay is only there once the session stops, and how long the
    // agent takes to die is the platform's business: wait for it to appear
    // rather than expecting it the instant the newline is through. When it
    // does not, the screen says whether the word even reached the agent.
    try {
      const status = await driver.wait(
        until.elementLocated(By.css("[data-testid='agent-status']")),
        15_000,
      );
      await driver.wait(until.elementTextContains(status, "code 3"), 15_000);
    } catch (failure) {
      const screen = await screenText(driver);
      const rows = await textOf(driver, SESSIONS);
      throw new Error(
        `${(failure as Error).message}\nThe terminal showed:\n${screen}\nThe sessions pane showed:\n${rows}`,
      );
    }
  });

  // The chord reaches the settings whether the native menu's accelerator
  // takes it or the webview does.
  it("opens the settings on the chord, with the menu in place", async () => {
    const { driver } = app;
    const key = process.platform === "darwin" ? Key.COMMAND : Key.CONTROL;
    await driver.actions().keyDown(key).sendKeys(",").keyUp(key).perform();
    await driver.wait(
      until.elementLocated(By.css("[data-testid='settings']")),
      10_000,
    );
    await (await located(driver, "[data-testid='settings-close']")).click();
    await driver.wait(
      async () =>
        (await driver.findElements(By.css("[data-testid='settings']")))
          .length === 0,
      5_000,
    );
  });

  // A Copy in the conversation writes to the system clipboard through the
  // app, since not every platform's webview lets a page write there
  // itself. The write is asked for as the window asks for it.
  it("puts text on the system clipboard through the app, and reads none", async () => {
    const { driver } = app;
    const written = (await driver.executeAsyncScript((done: (value: unknown) => void) => {
      const ipc = (window as unknown as { __TAURI_INTERNALS__: { invoke: (cmd: string, args: unknown) => Promise<unknown> } })
        .__TAURI_INTERNALS__;
      ipc.invoke("plugin:clipboard-manager|write_text", { text: "cargo test -p core" }).then(
        () => done({ ok: true }),
        (error) => done({ error: String(error) }),
      );
    })) as { ok?: boolean; error?: string };
    expect(written).toEqual({ ok: true });
    // Writing text is all the window may do with the clipboard: a read is
    // refused, so a wider permission fails here.
    const read = (await driver.executeAsyncScript((done: (value: unknown) => void) => {
      const ipc = (window as unknown as { __TAURI_INTERNALS__: { invoke: (cmd: string, args: unknown) => Promise<unknown> } })
        .__TAURI_INTERNALS__;
      ipc.invoke("plugin:clipboard-manager|read_text", {}).then(
        (text) => done({ text }),
        (error) => done({ error: String(error) }),
      );
    })) as { text?: unknown; error?: string };
    expect(read.text).toBeUndefined();
    expect(read.error).toMatch(/not allowed/i);
  });

  // Lines search runs git grep in the real repository.
  it("finds lines inside the files", async () => {
    const { driver } = app;
    await (await located(driver, "[data-testid='mode-lines']")).click();
    const field = await driver.findElement(
      By.css("[data-testid='search-field']"),
    );
    await field.sendKeys("println");
    await waitForPaneText(driver, "[data-testid='search-results']", "println");
    await waitForPaneText(driver, "[data-testid='search-results']", "lib.rs");
    await (await located(driver, "[data-testid='search-hit']")).click();
    await waitForPaneText(driver, "[data-testid='viewer']", "println");
    await field.clear();
    await (await located(driver, "[data-testid='mode-files']")).click();
    await closeViewer(driver);
  });

  // Editor mode on the real core: the agent moves to the right, a file is
  // read, edited and written through the core, and a change on disk with
  // nothing unsaved is read in. The window goes back to agent mode after,
  // for the tests that follow.
  it("edits and saves a file in editor mode through the core", async () => {
    const { driver } = app;
    const mode = () =>
      driver.executeScript(() => document.querySelector("[data-testid='shell']")?.getAttribute("data-mode") ?? "") as Promise<string>;
    try {
      await editInEditorMode(driver, mode);
    } catch (error) {
      throw new Error(`${(error as Error).message}; ${await editingReport(driver)}`);
    } finally {
      // Back in agent mode whatever happened above: the tests after this
      // one start there.
      if ((await mode()) === "editing") {
        await (await located(driver, "[data-testid='mode-agent']")).click();
        await driver.wait(async () => (await mode()) === "working", 10_000);
      }
    }
  });

  async function editInEditorMode(driver: WebDriver, mode: () => Promise<string>) {
    // The field above the tree can still hold what the test before searched
    // for: WebDriver's clear empties the input on screen and fires no input
    // event, so the query stays and the tree stays narrowed by it. Escape in
    // the field clears the query, as it does for a user.
    await (await located(driver, "[data-testid='search-field']")).sendKeys(Key.ESCAPE);
    await (await located(driver, "[data-testid='mode-editor']")).click();
    await driver.wait(async () => (await mode()) === "editing", 10_000);
    const sides = (await driver.executeScript(() => {
      const left = (selector: string) => document.querySelector(selector)!.getBoundingClientRect().left;
      return [left("section[data-pane='changes']"), left("section[data-pane='agent']")];
    })) as number[];
    expect(sides[1]).toBeGreaterThan(sides[0]);

    // Every file is listed while editing; a click opens one as a tab.
    await waitForPaneText(driver, TREE, "README.md");
    await driver.executeScript(() => {
      const rows = document.querySelectorAll<HTMLElement>("[data-testid='file-tree'] [role='treeitem']");
      [...rows].find((row) => row.querySelector(".name")?.textContent === "README.md")?.click();
    });
    await located(driver, ".cm-content");
    await waitForPaneText(driver, ".cm-content", "# demo");

    const key = process.platform === "darwin" ? Key.COMMAND : Key.CONTROL;
    await (await driver.findElement(By.css(".cm-content"))).click();
    await driver.actions().keyDown(key).sendKeys(Key.END).keyUp(key).perform();
    await driver.actions().sendKeys("from the editor").perform();
    await located(driver, "[data-testid='editor-tab-dirty']", 5_000);
    // Nothing reaches the disk until the save.
    expect(readFileSync(join(repo, "README.md"), "utf8")).not.toContain("from the editor");
    await driver.actions().keyDown(key).sendKeys("s").keyUp(key).perform();
    await driver.wait(
      () => readFileSync(join(repo, "README.md"), "utf8").includes("from the editor"),
      10_000,
      "the save never reached the disk",
    );
    await driver.wait(
      async () => (await driver.findElements(By.css("[data-testid='editor-tab-dirty']"))).length === 0,
      10_000,
    );

    writeFileSync(join(repo, "README.md"), "# demo\n\nfrom the disk\n");
    await waitForPaneText(driver, ".cm-content", "from the disk");

    // A save under unsaved edits after the disk changed is refused by the
    // real core's stamp: asked directly with the stamp the editor read, and
    // through the editor, which then raises the bar.
    const read = (await driver.executeAsyncScript(
      (root: string, done: (value: unknown) => void) => {
        const ipc = (window as unknown as { __TAURI_INTERNALS__: { invoke: (cmd: string, args: unknown) => Promise<unknown> } })
          .__TAURI_INTERNALS__;
        ipc.invoke("file_read", { root, file: "README.md" }).then(done, (error) => done({ error: String(error) }));
      },
      repo,
    )) as { stamp: string };
    expect(read.stamp).toBeTruthy();
    await (await driver.findElement(By.css(".cm-content"))).click();
    await driver.actions().keyDown(key).sendKeys(Key.END).keyUp(key).perform();
    await driver.actions().sendKeys(" mine").perform();
    await located(driver, "[data-testid='editor-tab-dirty']", 5_000);
    writeFileSync(join(repo, "README.md"), "# demo\n\nfrom the agent\n");
    const refused = (await driver.executeAsyncScript(
      (root: string, stamp: string, done: (value: unknown) => void) => {
        const ipc = (window as unknown as { __TAURI_INTERNALS__: { invoke: (cmd: string, args: unknown) => Promise<unknown> } })
          .__TAURI_INTERNALS__;
        ipc
          .invoke("file_write", { root, file: "README.md", text: "stale", stamp, overwrite: false })
          .then(done, (error) => done({ error: String(error) }));
      },
      repo,
      read.stamp,
    )) as { written: boolean; stamp: string | null };
    expect(refused.written).toBe(false);
    expect(refused.stamp).not.toBe(read.stamp);
    await driver.actions().keyDown(key).sendKeys("s").keyUp(key).perform();
    await located(driver, "[data-testid='disk-bar']", 10_000);
    expect(readFileSync(join(repo, "README.md"), "utf8")).toBe("# demo\n\nfrom the agent\n");
    await (await located(driver, "[data-testid='disk-load']")).click();
    await waitForPaneText(driver, ".cm-content", "from the agent");

    await (await located(driver, "[data-testid='mode-agent']")).click();
    await driver.wait(async () => (await mode()) === "working", 10_000);
  }

  // The agent's show tool, through the daemon as the agent would call it:
  // one JSON-RPC exchange on its stdin, and the viewer opens on the lines.
  it("opens the viewer where the agent's show tool pointed", async () => {
    const { driver } = app;
    await openProjects(driver, [repo]);
    await waitForPaneText(driver, SESSIONS, repo.split(/[\\/]/).pop()!);
    const messages = [
      {
        jsonrpc: "2.0",
        id: 1,
        method: "initialize",
        params: {
          protocolVersion: "2024-11-05",
          capabilities: {},
          clientInfo: { name: "test", version: "0" },
        },
      },
      { jsonrpc: "2.0", method: "notifications/initialized" },
      {
        jsonrpc: "2.0",
        id: 2,
        method: "tools/call",
        params: {
          name: "show",
          arguments: {
            path: "README.md",
            from: 1,
            to: 2,
            note: "The top of it.",
          },
        },
      },
    ];
    const said = execFileSync(DAEMON, ["mcp"], {
      cwd: repo,
      env: { ...process.env, HOME: app.home },
      input:
        messages.map((message) => JSON.stringify(message)).join("\n") + "\n",
    }).toString();
    expect(said).toContain("Asked the viewer to show ");
    await driver.wait(
      until.elementLocated(By.css("[data-testid='viewer-note']")),
      10_000,
    );
    expect(await textOf(driver, "[data-testid='viewer-note']")).toBe(
      "The top of it.",
    );
    await driver.wait(
      async () =>
        (await driver.findElements(By.css("[data-testid='viewer'] tr.target")))
          .length === 2,
      10_000,
    );

    // The selection tool reads back what the show tool put on screen, from
    // the record the app keeps where the daemon looks.
    const asked = execFileSync(DAEMON, ["mcp"], {
      cwd: repo,
      env: { ...process.env, HOME: app.home },
      input:
        [
          messages[0],
          messages[1],
          {
            jsonrpc: "2.0",
            id: 3,
            method: "tools/call",
            params: { name: "selection", arguments: {} },
          },
        ]
          .map((message) => JSON.stringify(message))
          .join("\n") + "\n",
    }).toString();
    expect(asked).toContain(
      "The user is looking at README.md in the viewer, the file as it is, lines 1 to 2 highlighted.",
    );
    await closeViewer(driver);
  });

  it("types the agent's command into a new terminal", async () => {
    const { driver } = app;
    const messages = [
      {
        jsonrpc: "2.0",
        id: 1,
        method: "initialize",
        params: {
          protocolVersion: "2024-11-05",
          capabilities: {},
          clientInfo: { name: "test", version: "0" },
        },
      },
      { jsonrpc: "2.0", method: "notifications/initialized" },
      {
        jsonrpc: "2.0",
        id: 2,
        method: "tools/call",
        params: {
          name: "terminal",
          arguments: { command: "echo workbench-typed" },
        },
      },
    ];
    const said = execFileSync(DAEMON, ["mcp"], {
      cwd: repo,
      env: { ...process.env, HOME: app.home },
      input:
        messages.map((message) => JSON.stringify(message)).join("\n") + "\n",
    }).toString();
    expect(said).toContain("Typed into a new terminal");
    await driver.wait(
      until.elementLocated(By.css("section[data-pane='terminal']")),
      10_000,
    );
    // The shell echoes what was typed at its prompt; nothing ran.
    await waitForText(driver, "echo workbench-typed");
    expect(await screenText(driver)).not.toMatch(/^workbench-typed$/m);
    // Run it, then start something that stays: the processes section
    // counts it under the shell and lists it when opened.
    await type(driver, "\n");
    await type(driver, "sleep 30 &\n");
    await driver.wait(
      async () =>
        /\(\d+\)/.test(await textOf(driver, "[data-testid='processes-fold']")),
      15_000,
    );
    await driver.executeScript(() =>
      document
        .querySelector<HTMLButtonElement>("[data-testid='processes-fold']")
        ?.click(),
    );
    // Read through the page: WebDriver's own text reader leaves out a
    // row's caption, as it leaves out the tree.
    await driver.wait(
      async () =>
        (
          (await driver.executeScript(() =>
            [
              ...document.querySelectorAll<HTMLElement>(
                "[data-testid='process-row']",
              ),
            ].map((row) => row.innerText),
          )) as string[]
        ).some((text) => text.includes("sleep")),
      10_000,
    );
    await driver.executeScript(() =>
      document
        .querySelector<HTMLButtonElement>("[data-testid='processes-fold']")
        ?.click(),
    );
    // Leave things as they were: the shell closed, the panel hidden. The
    // row's close button shows on hover, which the driver does not do.
    // While the sleep runs in the shell, closing it asks first.
    const press = (id: string) =>
      driver.executeScript(
        (id: string) =>
          document
            .querySelector<HTMLButtonElement>(`[data-testid='${id}']`)
            ?.click(),
        id,
      );
    await press("close-terminal");
    await driver.wait(
      async () =>
        (await driver.findElements(By.css("[data-testid='close-shell-confirm']")))
          .length > 0 ||
        (await driver.findElements(By.css("[data-testid='close-terminal']")))
          .length === 0,
      10_000,
    );
    await press("close-shell-confirm");
    await press("hide-terminal");
    await driver.wait(
      async () =>
        (await driver.findElements(By.css("[data-testid='close-terminal']")))
          .length === 0,
      10_000,
    );
  });

  it("opens the diff where the agent's diff tool pointed", async () => {
    const { driver } = app;
    const messages = [
      {
        jsonrpc: "2.0",
        id: 1,
        method: "initialize",
        params: {
          protocolVersion: "2024-11-05",
          capabilities: {},
          clientInfo: { name: "test", version: "0" },
        },
      },
      { jsonrpc: "2.0", method: "notifications/initialized" },
      {
        jsonrpc: "2.0",
        id: 2,
        method: "tools/call",
        params: {
          name: "diff",
          arguments: { path: "lib.rs", note: "It says hi now." },
        },
      },
    ];
    const said = execFileSync(DAEMON, ["mcp"], {
      cwd: repo,
      env: { ...process.env, HOME: app.home },
      input:
        messages.map((message) => JSON.stringify(message)).join("\n") + "\n",
    }).toString();
    expect(said).toContain("Asked the viewer to open the diff of");
    await driver.wait(
      until.elementLocated(By.css("[data-testid='viewer'][data-view='diff']")),
      10_000,
    );
    expect(await textOf(driver, "[data-testid='viewer-note']")).toBe(
      "It says hi now.",
    );
    await closeViewer(driver);
  });

  // The present tool the same way: a real PNG in the repository, presented
  // through the daemon, opens in the viewer and lands on the media list.
  it("opens the modal where the agent's present tool pointed", async () => {
    const { driver } = app;
    writeFileSync(
      join(repo, "shot.png"),
      Buffer.from(
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC",
        "base64",
      ),
    );
    const messages = [
      {
        jsonrpc: "2.0",
        id: 1,
        method: "initialize",
        params: {
          protocolVersion: "2024-11-05",
          capabilities: {},
          clientInfo: { name: "test", version: "0" },
        },
      },
      { jsonrpc: "2.0", method: "notifications/initialized" },
      {
        jsonrpc: "2.0",
        id: 2,
        method: "tools/call",
        params: {
          name: "present",
          arguments: { files: ["shot.png"], caption: "One pixel." },
        },
      },
    ];
    const said = execFileSync(DAEMON, ["mcp"], {
      cwd: repo,
      env: { ...process.env, HOME: app.home },
      input:
        messages.map((message) => JSON.stringify(message)).join("\n") + "\n",
    }).toString();
    expect(said).toContain("Presented 1 file.");
    await driver.wait(
      until.elementLocated(By.css("[data-testid='media-stack']")),
      10_000,
    );
    expect(await textOf(driver, "[data-testid='media-caption']")).toBe(
      "One pixel.",
    );
    await driver.wait(
      until.elementLocated(By.css("[data-testid='media-file'] img")),
      10_000,
    );
    // Rendered text, which the fold's style sets in capitals.
    expect(
      (await textOf(driver, "[data-testid='media-fold']")).toLowerCase(),
    ).toContain("media (1)");
    await closeViewer(driver);
  });

  // WebView2 runs the app's own scripts in every frame, so a page can find
  // the way to the commands there, and what counts is that a command sent
  // from a frame does nothing. The frame here asks for another frame's
  // document to be let go, which shows in what that address then answers.
  it.each([
    ["an MCP app", appDocument],
    ["a presented page", (html: string) => `<!doctype html>${html}`],
  ])("isolates %s from the window and its commands", async (_, framed) => {
    const kept = "<!doctype html><script>parent.postMessage('kept', '*')</script>";
    const asks = framed(`<script>
      let readable = false;
      try { readable = !!top.document; } catch {}
      const address = "ADDRESS";
      const send = (message) => parent.postMessage({jsonrpc: "2.0", id: 1, method: "tools/call",
        params: {name: "seen", arguments: message}}, "*");
      const asked = window.__TAURI_INTERNALS__?.invoke?.("forget_page_frame", {address});
      Promise.race([
        Promise.resolve(asked).then(() => asked === undefined ? "no way" : "answered", () => "refused"),
        new Promise((after) => setTimeout(after, 3000, "no answer")),
      ]).then((said) => send({readable, said}));
    </script>`);
    const result = (await app.driver.executeAsyncScript(
      function (kept: string, asks: string, done: (value: unknown) => void) {
        const { invoke } = (window as unknown as {
          __TAURI_INTERNALS__: { invoke: (cmd: string, args: unknown) => Promise<string> };
        }).__TAURI_INTERNALS__;
        const drawn = (address: string) =>
          new Promise<MessageEvent>((resolve) => {
            const frame = document.createElement("iframe");
            frame.setAttribute("sandbox", "allow-scripts");
            const receive = (event: MessageEvent) => {
              if (event.source !== frame.contentWindow) return;
              // An app's frame hands over its channel for presses first.
              if (event.data === "app-input") return;
              window.removeEventListener("message", receive);
              frame.remove();
              resolve(event);
            };
            window.addEventListener("message", receive);
            frame.src = address;
            document.body.append(frame);
          });
        const answers = async (address: string) =>
          (await drawn(`${address}?${Math.random()}`)).data === "kept" ? "kept" : "gone";
        (async () => {
          const other = await invoke("page_frame", { html: kept, drawing: null });
          const own = await invoke("page_frame", {
            html: asks.replace("ADDRESS", other),
            drawing: null,
          });
          const event = await drawn(own);
          const after = await answers(other);
          await invoke("forget_page_frame", { address: other });
          const letGo = await answers(other);
          await invoke("forget_page_frame", { address: own });
          return { origin: event.origin, ...event.data.params.arguments, after, letGo };
        })().then(done, (error) => done({ error: String(error) }));
      },
      kept,
      asks,
    )) as unknown;
    expect(result).toEqual({
      origin: "null",
      readable: false,
      said: expect.stringMatching(/^(no way|no answer|refused)$/),
      after: "kept",
      letGo: "gone",
    });
  });

  // An HTML page presented the same way loads the pictures in its own
  // folder, and in a folder under it, through the app's scheme for them in
  // the real webview, and nothing from above its folder.
  it("draws a presented page with the pictures in its folder", async () => {
    const { driver } = app;
    const picture = readFileSync(join(repo, "shot.png"));
    mkdirSync(join(repo, "out", "shots"), { recursive: true });
    writeFileSync(join(repo, "out", "beside.png"), picture);
    writeFileSync(join(repo, "out", "shots", "under.png"), picture);
    writeFileSync(
      join(repo, "out", "page.html"),
      `<!doctype html><script>
        document.documentElement.dataset.rtc = typeof RTCPeerConnection;
        onmessage = event => {
          if (event.source === frames[0]) document.documentElement.dataset.nested = event.data;
        };
      </script>
      <iframe hidden srcdoc="<script>parent.postMessage(typeof RTCPeerConnection, '*')</script>"></iframe>
      <h1>Shots</h1><img id="beside" src="beside.png"><img id="under" src="shots/under.png"><img id="above" src="../shot.png">`,
    );
    const messages = [
      {
        jsonrpc: "2.0",
        id: 1,
        method: "initialize",
        params: {
          protocolVersion: "2024-11-05",
          capabilities: {},
          clientInfo: { name: "test", version: "0" },
        },
      },
      { jsonrpc: "2.0", method: "notifications/initialized" },
      {
        jsonrpc: "2.0",
        id: 2,
        method: "tools/call",
        params: {
          name: "present",
          arguments: { files: ["out/page.html"], caption: "The shots." },
        },
      },
    ];
    const said = execFileSync(DAEMON, ["mcp"], {
      cwd: repo,
      env: { ...process.env, HOME: app.home },
      input:
        messages.map((message) => JSON.stringify(message)).join("\n") + "\n",
    }).toString();
    expect(said).toContain("Presented 1 file.");
    await driver.switchTo().frame(await located(driver, "[data-testid='media-page']"));
    await driver.switchTo().frame(await located(driver, "iframe"));
    const shown = (id: string) =>
      driver.executeScript<string>(
        `var i = document.getElementById(arguments[0]);
         return !i ? "none" : i.src.indexOf("data:") === 0 ? "why" : i.complete && i.naturalWidth > 0 ? "loaded" : "not yet";`,
        id,
      );
    await driver.wait(async () => (await shown("beside")) === "loaded", 10_000, "beside.png never loaded");
    await driver.wait(async () => (await shown("under")) === "loaded", 10_000, "shots/under.png never loaded");
    await driver.wait(async () => (await shown("above")) === "why", 10_000, "../shot.png was not refused");
    await driver.wait(
      () => driver.executeScript<boolean>("return document.documentElement.dataset.nested !== undefined"),
      10_000,
      "the nested page never reported its WebRTC constructor",
    );
    expect(await driver.executeScript("return document.documentElement.dataset.rtc")).toBe("undefined");
    expect(await driver.executeScript("return document.documentElement.dataset.nested")).toBe("undefined");
    await driver.switchTo().defaultContent();
    expect(await textOf(driver, "[data-testid='media-page-missed']")).toContain(
      "../shot.png is outside the page's folder",
    );
    await closeViewer(driver);
  });

  // A page that links a stylesheet above its folder and a script beside it
  // draws narrow, and once the user clicks Load anyhow, draws again with
  // both: the stylesheet asked for under the drawing's token above the
  // page's folder, and the script run by its whole address in the frame's
  // policy, as the real webview takes the app's scheme. A script it never
  // named, which that script then asks for, stays blocked.
  it("loads a presented page's files anyhow once the user asks", async () => {
    const { driver } = app;
    mkdirSync(join(repo, "mock", "site"), { recursive: true });
    writeFileSync(join(repo, "mock", "look.css"), "h1 { color: rgb(0, 128, 128); }");
    writeFileSync(
      join(repo, "mock", "site", "run.js"),
      'document.getElementById("ran").textContent = "ran"; var s = document.createElement("script"); s.src = "other.js"; document.body.appendChild(s);',
    );
    writeFileSync(
      join(repo, "mock", "site", "other.js"),
      'document.getElementById("other").textContent = "ran";',
    );
    writeFileSync(
      join(repo, "mock", "site", "page.html"),
      '<!doctype html><link rel="stylesheet" href="../look.css"><h1 id="title">Mock</h1><p id="ran">waiting</p><p id="other">waiting</p><script src="run.js"></script>',
    );
    const messages = [
      {
        jsonrpc: "2.0",
        id: 1,
        method: "initialize",
        params: {
          protocolVersion: "2024-11-05",
          capabilities: {},
          clientInfo: { name: "test", version: "0" },
        },
      },
      { jsonrpc: "2.0", method: "notifications/initialized" },
      {
        jsonrpc: "2.0",
        id: 2,
        method: "tools/call",
        params: {
          name: "present",
          arguments: { files: ["mock/site/page.html"], caption: "The mock." },
        },
      },
    ];
    const said = execFileSync(DAEMON, ["mcp"], {
      cwd: repo,
      env: { ...process.env, HOME: app.home },
      input:
        messages.map((message) => JSON.stringify(message)).join("\n") + "\n",
    }).toString();
    expect(said).toContain("Presented 1 file.");
    const page = async () => {
      await driver.switchTo().defaultContent();
      await driver.switchTo().frame(await located(driver, "[data-testid='media-page']"));
      await driver.switchTo().frame(await located(driver, "iframe"));
      return driver.executeScript<{ colour: string; ran: string; other: string }>(
        `var t = document.getElementById("title"), r = document.getElementById("ran"), o = document.getElementById("other");
         return { colour: t ? getComputedStyle(t).color : "", ran: r ? r.textContent : "", other: o ? o.textContent : "" };`,
      );
    };
    const narrow = await page();
    expect(narrow.ran).toBe("waiting");
    expect(narrow.colour).not.toBe("rgb(0, 128, 128)");
    await driver.switchTo().defaultContent();
    const button = await driver.wait(
      until.elementLocated(By.css("[data-testid='media-page-load-anyhow']")),
      10_000,
      "Load anyhow was never offered",
    );
    // It takes a click only once what it would load has held still.
    await driver.wait(until.elementIsEnabled(button), 5_000, "Load anyhow never took a click");
    expect(await button.getText()).toBe("Load 2 anyhow");
    await button.click();
    await driver.wait(
      async () => {
        // The frame is drawn anew after the click, and one gone while it
        // is looked into is looked for again.
        const drawn = await page().catch(() => null);
        return drawn?.ran === "ran" && drawn.colour === "rgb(0, 128, 128)";
      },
      10_000,
      "the page loaded anyhow never drew with its stylesheet and script",
    );
    // The script it did not name was never let run, and is listed.
    await driver.switchTo().defaultContent();
    await driver.wait(
      async () => (await textOf(driver, "[data-testid='media-page-missed']").catch(() => "")).includes("other.js"),
      10_000,
      "other.js was never listed",
    );
    expect((await page()).other).toBe("waiting");
    await driver.switchTo().defaultContent();
    expect(await textOf(driver, "[data-testid='media-page-anyhow']")).toBe(
      "Loaded anyhow for this presentation: 2 files",
    );
    await closeViewer(driver);
  });

  // The whole of the plugin system, end to end: a directory added as a
  // source in the settings, its plugin turned on and running as a process
  // of node's, the rows it sends drawn under the tree, its actions taken
  // from a row and from a section's header, the page it sends opened, its
  // tool offered to the agent through the daemon and answered by the
  // process, and everything of its gone when it is turned off.
  //
  // Before the remote: the remote here is the daemon on this machine, with
  // this home, and both cores read the same log of tool calls. A call is
  // answered by whichever reaches it first, and only one of them has the
  // plugin.
  it("runs a plugin, draws its rows and offers its tool to the agent", async () => {
    const { driver } = app;
    // The project on screen, whose rows these are.
    await openProjects(driver, [repo]);
    await waitForPaneText(driver, SESSIONS, repo.split(/[\\/]/).pop()!);

    const chord = process.platform === "darwin" ? Key.COMMAND : Key.CONTROL;
    // The chord opens the settings and never closes them, so one that
    // landed while the page was still coming back from the reload costs a
    // second press and nothing else.
    const openSettings = async () => {
      for (let attempt = 0; ; attempt += 1) {
        await driver
          .actions()
          .keyDown(chord)
          .sendKeys(",")
          .keyUp(chord)
          .perform();
        try {
          await driver.wait(
            until.elementLocated(By.css("[data-testid='settings']")),
            5_000,
          );
          // The plugins are on a tab of their own.
          await (await located(driver, "[data-testid='settings-tab-plugins']"))
            .click();
          return;
        } catch (failure) {
          if (attempt >= 3) throw failure;
        }
      }
    };
    const closeSettings = async () => {
      await (await located(driver, "[data-testid='settings-close']"))
        .click();
      await driver.wait(
        async () =>
          (await driver.findElements(By.css("[data-testid='settings']")))
            .length === 0,
        10_000,
      );
    };
    const pluginState = () =>
      textOf(driver, `${SETTINGS_PLUGIN} [data-testid='plugin-state']`);
    // The rows of the section under the tree, read through the page: the
    // driver's own text reader leaves out a row's caption, as it leaves
    // out the tree.
    const sectionRows = () =>
      driver.executeScript(
        (selector: string) =>
          [...document.querySelectorAll<HTMLElement>(selector)].map((row) => ({
            text: row.innerText,
            state: row.querySelector<HTMLElement>(".dot")?.dataset.state ?? "",
          })),
        `${CHANGES} [data-testid='plugin-row']`,
      ) as Promise<{ text: string; state: string }[]>;
    const waitForRow = (needle: string) =>
      driver.wait(
        async () =>
          (await sectionRows()).some((row) => row.text.includes(needle)),
        15_000,
        `no row saying "${needle}"`,
      );
    const click = (selector: string) =>
      driver.executeScript(
        (selector: string) =>
          document.querySelector<HTMLButtonElement>(selector)?.click(),
        selector,
      );

    // Whatever the page throws from here on is kept for the report.
    await driver.executeScript(() => {
      const w = window as unknown as { __errors: string[] };
      w.__errors = [];
      window.addEventListener("error", (e) =>
        w.__errors.push(`${e.message} @ ${e.filename}:${e.lineno}`),
      );
      window.addEventListener("unhandledrejection", (e) =>
        w.__errors.push(
          `rejected: ${String((e as PromiseRejectionEvent).reason)}`,
        ),
      );
    });

    // The source: a directory on this machine, added by path. The form is
    // behind the link, beneath the sources the app offers.
    await openSettings();
    await (await located(driver, "[data-testid='plugin-add-source']"))
      .click();
    await (await located(driver, "[data-testid='plugin-location']"))
      .sendKeys(PLUGIN_SOURCE);
    await clickEnabled(driver, "[data-testid='plugin-add']");
    const own = "[data-testid='plugin-source']:not([data-known])";
    await driver.wait(until.elementLocated(By.css(own)), 20_000);
    expect(await textOf(driver, own)).toContain("directory");
    await driver.wait(
      async () => (await textOf(driver, SETTINGS_PLUGIN)).includes("1.2.3"),
      10_000,
      "the source listed no plugin",
    );
    // What turning it on would mean, before it has run.
    expect(await pluginState()).toContain(
      "1 tool, 1 section, a wide view, runs node",
    );

    // On, after the question that comes with it, and started.
    await clickEnabled(driver, `${SETTINGS_PLUGIN} [data-testid='plugin']`);
    await (await located(driver, "[data-testid='plugin-agree']")).click();
    await driver.wait(
      async () => {
        const state = await pluginState();
        return state.includes("starting") || state.includes("running");
      },
      30_000,
      "the plugin was never started",
    );

    // The second plugin's script is in no checkout: its build writes it,
    // and the process starts on what the build left behind.
    const builtState = () =>
      textOf(driver, `${SETTINGS_BUILT} [data-testid='plugin-state']`);
    // The first plugin's row says starting before the core has answered,
    // and the controls take no click until it has.
    await clickEnabled(driver, `${SETTINGS_BUILT} [data-testid='plugin']`);
    await (await located(driver, "[data-testid='plugin-agree']")).click();
    await driver.wait(
      async () => (await builtState()).includes("running 0.4.0"),
      60_000,
      "the plugin its build writes never came up",
    );
    await closeSettings();

    // The plugin's own word that it is up: its section under the tree,
    // counted in the header while folded.
    // The header sets the title, the detail and the count out beside each
    // other, so the rendered text carries a break between them.
    await driver.wait(
      async () =>
        (await textOf(driver, `${CHANGES} [data-testid='plugin-fold']`))
          .toLowerCase()
          .replace(/\s+/g, " ")
          .includes("driver board (2)"),
      60_000,
      "the plugin's section never arrived",
    );
    expect(await sectionRows()).toHaveLength(0);
    // The header's actions come with the fold, so it is opened first, by a
    // click the driver makes itself, as it makes the ones before.
    // A window that has lost the foreground on Windows spends the first
    // click on getting it back, so the click is made again while the fold
    // has not opened.
    const fold = By.css(`${CHANGES} [data-testid='plugin-fold']`);
    try {
      await clickUntil(
        driver,
        fold,
        async () =>
          (await driver.findElement(fold).getAttribute("aria-expanded")) ===
          "true",
      );
      await driver.wait(
        async () => (await sectionRows()).length === 2,
        10_000,
        "the section did not open on its rows",
      );
    } catch (error) {
      throw new Error(
        `${(error as Error).message}; ${await sceneReport(driver, `${CHANGES} [data-testid='plugin-fold']`)}`,
      );
    }
    const rows = await sectionRows();
    expect(rows[0].text).toContain("ready");
    expect(rows[0].text).toContain("the fixture is up");
    expect(rows[0].state).toBe("ok");
    expect(rows[1].text).toContain("notes");
    expect(rows[1].state).toBe("waiting");

    // A row's own action, echoed back as the row's label. The actions
    // show on hover, which the driver does not do.
    await click(
      `${CHANGES} [data-testid='plugin-row'][data-row='notes']` +
        " [data-testid='plugin-row-action'][data-action='echo']",
    );
    await waitForRow("did echo on notes with nothing");

    // The header's action, which asks for a line before it runs.
    await click(
      `${CHANGES} [data-testid='plugin-section-action'][data-action='note']`,
    );
    await driver.wait(
      until.elementLocated(By.css("[data-testid='action-input']")),
      10_000,
    );
    expect(
      (await textOf(driver, "[data-testid='action-input']")).toLowerCase(),
    ).toContain("note");
    await (await located(driver, "[data-testid='action-text']"))
      .sendKeys("from the dialog");
    await (await located(driver, "[data-testid='action-run']")).click();
    await driver.wait(
      async () =>
        (await driver.findElements(By.css("[data-testid='action-input']")))
          .length === 0,
      10_000,
    );
    await waitForRow("did note on the header with from the dialog");

    // The page the plugin sends, in the viewer beside the tree.
    await click(
      `${CHANGES} [data-testid='plugin-section-action'][data-action='page']`,
    );
    await driver.wait(
      until.elementLocated(By.css("[data-testid='plugin-view-open']")),
      15_000,
    );
    await (await located(driver, "[data-testid='plugin-view-open']"))
      .click();
    await driver.wait(
      until.elementLocated(
        By.css("[data-testid='viewer'][data-view='plugin']"),
      ),
      10_000,
    );
    expect(await textOf(driver, "[data-testid='plugin-view-name']")).toBe(
      "driverboard",
    );
    await driver.wait(
      until.elementLocated(By.css("[data-testid='plugin-page']")),
      10_000,
    );
    await closeViewer(driver);

    // The tool, as the agent meets it: under the plugin's name on the
    // tool server, and answered by the process a call away.
    const handshake = [
      {
        jsonrpc: "2.0",
        id: 1,
        method: "initialize",
        params: {
          protocolVersion: "2024-11-05",
          capabilities: {},
          clientInfo: { name: "test", version: "0" },
        },
      },
      { jsonrpc: "2.0", method: "notifications/initialized" },
    ];
    const ask = (message: unknown) =>
      execFileSync(DAEMON, ["mcp"], {
        cwd: repo,
        env: { ...process.env, HOME: app.home },
        input:
          [...handshake, message]
            .map((message) => JSON.stringify(message))
            .join("\n") + "\n",
      }).toString();
    const listed = ask({
      jsonrpc: "2.0",
      id: 2,
      method: "tools/list",
      params: {},
    });
    expect(listed).toContain("driverboard_ping");
    expect(listed).toContain("Answers with what it was given.");
    const answered = ask({
      jsonrpc: "2.0",
      id: 3,
      method: "tools/call",
      params: {
        name: "driverboard_ping",
        arguments: { text: "over the wire" },
      },
    });
    expect(answered).toContain("pong: over the wire");

    // Off again. The settings ask the core for its sources as they open,
    // so the row is its latest word: the process is up, at the version it
    // greeted with.
    await openSettings();
    await driver.wait(
      async () => (await pluginState()).includes("running 1.2.3"),
      30_000,
      "the settings never said the plugin was running",
    );
    await (await located(driver, `${SETTINGS_PLUGIN} [data-testid='plugin']`))
      .click();
    await driver.wait(
      async () => (await pluginState()).includes("off"),
      30_000,
      "the plugin never went off",
    );
    await closeSettings();
    await driver.wait(
      async () =>
        (
          await driver.findElements(
            By.css(`${CHANGES} [data-testid='plugin-section']`),
          )
        ).length === 0,
      20_000,
      "the section stayed under the tree",
    );
  }, 120_000);

  // A project on another machine: the path names the host, the app runs
  // the daemon there (here, the daemon itself) and everything else is the
  // same. The agent starts on the remote, its bytes come back, the watcher
  // there reports the edit, and the crash arrives as an ended session. A
  // remote path is POSIX, so not from a Windows checkout.
  it.skipIf(process.platform === "win32")(
    "opens a project on a remote and runs the agent there",
    async () => {
      const { driver } = app;
      const remote = `chord://test${repo}`;
      await openProjects(driver, [remote]);
      await waitForPaneText(driver, SESSIONS, repo.split(/[\\/]/).pop()!);
      // From the remote project's own +, which opens on its defaults.
      await startHere(driver, "Claude Code");
      await waitForText(driver, "FAKE CLAUDE --session-id");
      await waitForText(driver, "in ");
      expect(await screenText(driver)).toMatch(
        new RegExp(`in .*${repo.split(/[\\/]/).pop()}`),
      );
      await type(driver, "over the wire\n");
      await waitForText(driver, "echo: over the wire");

      writeFileSync(join(repo, "NOTES.md"), "remote\n");
      await waitForPaneText(driver, TREE, "NOTES.md");

      await type(driver, "crash\n");
      const status = await driver.wait(
        until.elementLocated(By.css("[data-testid='agent-status']")),
        15_000,
      );
      await driver.wait(until.elementTextContains(status, "code 3"), 15_000);

      // The terminal panel's shell is on the remote too, in the project.
      const key = process.platform === "darwin" ? Key.COMMAND : Key.CONTROL;
      await driver.actions().keyDown(key).sendKeys("j").keyUp(key).perform();
      await driver.wait(
        until.elementLocated(By.css("[data-testid='terminal']")),
        10_000,
      );
      await type(driver, "echo shell-in-$PWD\n");
      await waitForText(driver, `shell-in-${repo}`);
      await driver.actions().keyDown(key).sendKeys("j").keyUp(key).perform();

      // A worktree made there is named with its machine, as the project is,
      // both by the call that makes it and by the one that lists it.
      const trees = (await driver.executeAsyncScript((project: string, done: (value: unknown) => void) => {
        const { invoke } = (window as unknown as { __TAURI_INTERNALS__: { invoke: (cmd: string, args: unknown) => Promise<unknown> } })
          .__TAURI_INTERNALS__;
        void (async () => {
          const made = await invoke("worktree_add", { project, name: "named-there", accounts: [] });
          const listed = (await invoke("worktrees", { project, names: ["named-there"] })) as { path: string }[];
          await invoke("worktree_remove", { project, name: "named-there", accounts: [] });
          return { made, listed: listed.map((tree) => tree.path) };
        })().then(done, (error) => done({ error: String(error) }));
      }, remote)) as { made: string; listed: string[] };
      expect(trees.made).toMatch(/^chord:\/\/test\/.*\/named-there$/);
      expect(trees.listed).toEqual([trees.made]);
    },
  );

  // The connection to a remote goes away while its agent is busy, and the
  // network stays down while the agent finishes: the daemon there keeps
  // the agent running and what it says, the window shows the machine as
  // Reconnecting meanwhile, and once the network is back the bytes said
  // while it was away reach the window once, with nothing before them
  // written twice. A remote path is POSIX, and /proc names the front.
  it.skipIf(process.platform !== "linux")(
    "reconnects to a remote whose connection went away and catches its terminal up",
    async () => {
      const { driver, home } = app;
      const remote = `chord://test${repo}`;
      const down = join(home, ".remote-down");
      const offs = async () => (await driver.findElements(By.css("[data-testid='session-off']"))).length;
      const times = (text: string, part: string) => text.split(part).length - 1;
      await openProjects(driver, [remote]);
      await waitForPaneText(driver, SESSIONS, repo.split(/[\\/]/).pop()!);
      await startHere(driver, "Claude Code");
      await waitForText(driver, "FAKE CLAUDE --session-id");
      await type(driver, "before the drop\n");
      await waitForText(driver, "echo: before the drop");

      // The line reached the agent, as the terminal's echo of it shows,
      // before the connection goes.
      await type(driver, "later\n");
      await driver.wait(async () => times(await screenText(driver), "later") >= 1, 10_000, "the line never reached the agent");
      writeFileSync(down, "");
      try {
        expect(killRemoteFronts(home)).toBeGreaterThan(0);
        await driver.wait(async () => (await offs()) > 0, 15_000, "the window never said it was reconnecting");
        // The agent finishes while nothing can reach it.
        await new Promise((done) => setTimeout(done, 6_000));
        expect(await screenText(driver)).not.toContain("later: done");
        expect(await offs()).toBeGreaterThan(0);
      } finally {
        rmSync(down, { force: true });
      }
      // Tried at once, as Try now does, rather than after the wait the
      // tries have grown to. This window is signed in to no account, so
      // the line under the project offers the account instead.
      await driver.executeScript(() => {
        const ipc = (window as unknown as { __TAURI_INTERNALS__: { invoke: (cmd: string, args: unknown) => Promise<unknown> } })
          .__TAURI_INTERNALS__;
        ipc.invoke("remote_retry", { host: "chord://test" }).catch(() => {});
      });
      await waitForText(driver, "later: done", 30_000);
      await driver.wait(async () => (await offs()) === 0, 30_000, "the window stayed off once the machine was back");
      const caught = await screenText(driver);
      expect(times(caught, "later: done")).toBe(1);
      expect(times(caught, "echo: before the drop")).toBe(1);
      await type(driver, "after the drop\n");
      await waitForText(driver, "echo: after the drop");
    },
    120_000,
  );

  // Another computer on the same machine: a script says hello to the
  // daemon the app reaches, as a second Chord app would. Both
  // write into one terminal and read one ring; the terminal runs at the
  // size of the window used last, which the app says where it is the
  // other's; the host's menu names the other computer. Linux only, as the
  // reconnect above is.
  it.skipIf(process.platform !== "linux")(
    "shares a remote terminal with another computer connected to the machine",
    async () => {
      const { driver, home } = app;
      const remote = `chord://test${repo}`;
      await openProjects(driver, [remote]);
      await waitForPaneText(driver, SESSIONS, repo.split(/[\\/]/).pop()!);
      await startHere(driver, "Claude Code");
      await waitForText(driver, "FAKE CLAUDE --session-id");
      const studio = await otherComputer(home, "studio");
      try {
        // The terminal started last is the one on screen.
        const number = (id: string) => Number(id.split("-").pop());
        const ptys: string[] = (studio.hello.sessions?.ptys ?? []).map((one: { id: string }) => one.id);
        const pty = ptys.sort((a, b) => number(a) - number(b)).at(-1)!;
        expect(pty).toBeDefined();
        const held = await studio.call("sessions_held", {});
        const { token } = held.rows.find((row: { run: string }) => row.run === pty);
        const snapshot = await studio.call("sessions_held_open", { token, open: true, snapshot: true });
        expect(snapshot).toEqual({ turn: null, requests: [] });
        const here = await driver.executeAsyncScript(
          (project: string, token: string, done: (value: unknown) => void) => {
            const ipc = (window as unknown as { __TAURI_INTERNALS__: { invoke: (cmd: string, args: unknown) => Promise<unknown> } })
              .__TAURI_INTERNALS__;
            ipc.invoke("sessions_held_open", { project, token, open: true })
              .then(done, (error) => done({ error: String(error) }));
          },
          remote, token,
        );
        expect(here).toEqual(snapshot);
        await studio.call("sessions_held_open", { token, open: false });
        await studio.call("pty_attach", { id: pty, from: 0 });
        await studio.call("pty_write", { id: pty, data: "from studio\n" });
        await waitForText(driver, "echo: from studio");

        // Studio types in it at a size of its own: the app draws it at
        // that size and says whose it is.
        await studio.call("pty_resize", { id: pty, cols: 60, rows: 12, active: true });
        // The strip re-renders as the sizes arrive, so it is read and
        // clicked by selector each time, never held as an element.
        const sizedStrip = "[data-testid='terminal-sized']";
        await driver.wait(
          async () => (await textOf(driver, sizedStrip)).includes("Sized for the window on studio."),
          15_000,
          "the strip never said whose size the terminal had",
        );
        await studio.call("pty_write", { id: pty, data: "size\n" });
        await waitForText(driver, "12 60");

        // Fit here gives it the app's size, and studio is told whose.
        await clickEnabled(driver, sizedStrip);
        const sized = await studio.heard(
          (event, payload) => event === "pty_sized" && payload.id === pty && payload.by?.label !== "studio",
        );
        await driver.wait(
          async () =>
            (await driver.executeScript(
              (selector: string) => document.querySelectorAll(selector).length,
              sizedStrip,
            )) === 0,
          10_000,
          "the strip stayed once the terminal was sized here",
        );
        await studio.call("pty_write", { id: pty, data: "size\n" });
        await waitForText(driver, `${sized.rows} ${sized.cols}`);

        // The host's menu names the other computer at its top.
        const row = await located(driver, "[data-row^='project:chord://'] .project-row");
        await driver.actions().contextClick(row).perform();
        await driver.wait(
          async () =>
            (await textOf(driver, "[data-testid='project-menu-also']")).includes("Also connected from studio"),
          10_000,
          "the menu never named the other computer",
        );
        await driver.actions().sendKeys(Key.ESCAPE).perform();
      } finally {
        await studio.close();
      }
    },
    120_000,
  );

  it("offers codex too, and runs it", async () => {
    const { driver } = app;
    // A claude session first, from the project's own +, so two kinds run
    // whatever the tests before left in the list; then codex from the
    // palette, over a session already running.
    try {
      await startHere(driver, "Claude Code");
    } catch (error) {
      throw new Error(
        `${(error as Error).message}; ${await sceneReport(driver, NEW_HERE)}`,
      );
    }
    await waitForText(driver, "FAKE CLAUDE");
    await startFromHead(driver, "Codex");
    await waitForText(driver, "FAKE CODEX");
    // Both run side by side, and no row says whose agent it is.
    const rows = await driver.findElements(By.css("[data-testid='session-row']"));
    expect(rows.length).toBeGreaterThanOrEqual(2);
    expect(await driver.findElements(By.css("[data-testid='agent-tag']"))).toHaveLength(0);
  });

  it("runs codex under an account, making its home first", async () => {
    const { driver, home } = app;
    // The project is the local repository, whatever the tests before left
    // open, and the window holds it under its resolved path: on Windows the
    // long form of the runner's short temporary directory.
    await openProjects(driver, [repo]);
    await waitForPaneText(driver, SESSIONS, repo.split(/[\\/]/).pop()!);
    const project = realpathSync.native(repo);
    // An account for the project, written into the machine's settings the
    // way an edit by hand would be: the window hears of it through the
    // watcher. Its Codex home is one nothing has made yet.
    const file = join(home, ".chord", "settings.json");
    const before = JSON.parse(readFileSync(file, "utf8"));
    const codexHome = join(home, ".codex-work");
    expect(existsSync(codexHome)).toBe(false);
    writeFileSync(
      file,
      JSON.stringify({
        ...before,
        accounts: {
          list: { Work: { claude: null, codex: "~/.codex-work" } },
          everywhere: null,
          overrides: { [project]: "Work" },
        },
      }),
    );
    await driver.wait(
      until.elementLocated(By.css("[data-testid='project-account']")),
      15_000,
    );
    // Which page answered, by when it was loaded, and what the palette held:
    // what a missing account is read against.
    const scene = () =>
      driver.executeScript(() =>
        [
          `page ${performance.timeOrigin}`,
          `tag ${document.querySelector("[data-testid='project-account']")?.textContent ?? "none"}`,
          `palette ${document.querySelector("[data-testid='palette']")?.getAttribute("data-mode") ?? "closed"}`,
          `rows ${[...document.querySelectorAll("[data-testid='palette-row']")].map((row) => row.textContent?.trim()).join(" | ")}`,
        ].join(", "),
      ) as Promise<string>;
    const tagged = await scene();
    try {
      const ready = By.css("[data-testid='palette-row'][data-kind='ready']");
      await clickUntil(
        driver,
        By.css(NEW_HERE),
        async () => (await driver.findElements(ready)).length > 0,
      );
      const chose = await scene();
      // The defaults start on the project's account. The line's words are
      // read from the page, not as rendered: the palette fades in, and a
      // fading row reads as no text to the driver.
      const detail = () =>
        driver.executeScript(
          () =>
            document.querySelector(
              "[data-testid='palette-row'][data-kind='ready'] [data-testid='palette-detail']",
            )?.textContent ?? "",
        ) as Promise<string>;
      await driver
        .wait(async () => (await detail()).includes("Work"), 10_000)
        .catch(async () => {
          throw new Error(
            `the defaults read ${await detail()}\nwith the tag: ${tagged}\nwith the palette: ${chose}\nnow: ${await scene()}`,
          );
        });
      await pickRow(driver, "Change");
      await pickRow(driver, "Work");
      await pickRow(driver, "Codex");
      // Codex was pointed at the account's home, which exists by the time
      // it starts: Codex refuses one that does not.
      await waitForText(driver, `home ${codexHome}`);
      expect(existsSync(codexHome)).toBe(true);
    } finally {
      writeFileSync(file, JSON.stringify(before));
    }
  });
});
