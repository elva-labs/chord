import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { setTimeout } from "node:timers/promises";
import { By } from "selenium-webdriver";
import { expect, it } from "vitest";
import { DAEMON, launch, openProjects, waitForPaneText } from "./harness";

// WebDriver cannot answer while the sandbox blocks the main document.
// X11 can still see the native GTK question and press its first button.
it.runIf(process.platform === "linux")("recovers a window blocked by a presented page", async () => {
  const app = await launch();
  try {
    const { driver, home } = app;
    const project = join(home, "recovery-project");
    mkdirSync(project);
    execFileSync("git", ["init", "-q"], { cwd: project });
    writeFileSync(join(project, "loop.html"), "<!doctype html><script>for(;;);</script>");
    await openProjects(driver, [project]);
    await waitForPaneText(driver, "section[data-pane=sessions]", "recovery-project");
    const x = (...args: string[]) => execFileSync("xdotool", args, {
      encoding: "utf8", timeout: 45_000,
      env: { ...process.env, DISPLAY: process.env.DISPLAY ?? ":99" },
    }).trim();
    const main = x("getactivewindow");
    expect(x("getwindowname", main)).toContain("Chord");
    const pid = x("getwindowpid", main);
    const messages = [
      { jsonrpc: "2.0", id: 1, method: "initialize", params: {
        protocolVersion: "2024-11-05", capabilities: {}, clientInfo: { name: "test", version: "0" },
      } },
      { jsonrpc: "2.0", method: "notifications/initialized" },
      { jsonrpc: "2.0", id: 2, method: "tools/call", params: {
        name: "present", arguments: { files: ["loop.html"], caption: "Loop" },
      } },
    ];
    const result = execFileSync(DAEMON, ["mcp"], {
      cwd: project, env: { ...process.env, HOME: home },
      input: messages.map(message => JSON.stringify(message)).join("\n") + "\n",
    });
    expect(result.toString()).toContain("Presented 1 file.");
    // xdotool matches bytes, so the title with its curly apostrophe is
    // compared here.
    let titles: string[] = [];
    let question = "";
    for (const until = Date.now() + 45_000; question === "" && Date.now() < until; await setTimeout(500)) {
      try {
        const windows = x("search", "--onlyvisible", "--all", "--pid", pid, "--name", ".").split("\n");
        titles = windows.map(window => x("getwindowname", window));
        question = windows[titles.indexOf("This window isn’t answering")] ?? "";
      } catch {
        // A window that closed between the two calls has no name to give.
      }
    }
    expect(question, `the question never came; the windows were ${JSON.stringify(titles)}`).not.toBe("");
    x("windowactivate", "--sync", question, "key", "space");
    let seen = "";
    const retry = async () => {
      try {
        const found = await driver.findElements(By.css("[data-testid='media-page-retry']"));
        seen = await driver.executeScript("return `${document.readyState} ${location.href}: ${document.body?.innerText.slice(0, 600)}`");
        return found.length > 0 && await found[0].isDisplayed();
      } catch (error) {
        seen = String(error);
        return false;
      }
    };
    for (const until = Date.now() + 30_000; !(await retry());) {
      if (Date.now() < until) {
        await setTimeout(500);
        continue;
      }
      const windows = x("search", "--onlyvisible", "--all", "--pid", pid, "--name", ".").split("\n");
      const processes = execFileSync("ps", ["-eo", "pid,ppid,etimes,pcpu,args"], { encoding: "utf8" })
        .split("\n").filter(line => line.includes("WebKit"));
      throw new Error(`the new document never offered Run again; the window said ${seen}; the windows were ${
        JSON.stringify(windows.map(window => x("getwindowname", window)))}; ${processes.join("\n")}`);
    }
    expect(await driver.findElements(By.css("[data-testid='media-page']"))).toHaveLength(0);
  } finally {
    await app.stop();
  }
}, 120_000);
