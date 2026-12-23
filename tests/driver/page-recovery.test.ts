import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { setTimeout } from "node:timers/promises";
import { expect, it } from "vitest";
import { DAEMON, launch, openProjects, waitForPaneText } from "./harness";

/** The process that runs the window's page, "" while there is none. */
function webProcess(app: string): string {
  const all = execFileSync("ps", ["-eo", "pid=,ppid=,stat=,args="], { encoding: "utf8" }).split("\n");
  const row = all.map(line => line.trim().split(/\s+/))
    .find(([, parent, state, command]) => parent === app && !state.startsWith("Z") && command?.endsWith("WebKitWebProcess"));
  return row?.[0] ?? "";
}

/** The processor time a process has had, in seconds. */
function cpuSeconds(process: string): number {
  // What follows the name in brackets, which may hold spaces itself.
  const fields = readFileSync(`/proc/${process}/stat`, "utf8").split(") ")[1].split(" ");
  return (Number(fields[11]) + Number(fields[12])) / 100;
}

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
    const stuck = webProcess(pid);
    x("windowactivate", "--sync", question, "key", "space");
    // The WebDriver session ends with the process that was stuck, so the
    // rest is read from the processes: the window gets a new one, and it
    // rests, which the page would not let it do if it ran again unasked.
    let fresh = "";
    for (const until = Date.now() + 30_000; fresh === "" && Date.now() < until; await setTimeout(250)) {
      fresh = [webProcess(pid)].find(found => found !== stuck && found !== "") ?? "";
    }
    expect(fresh, "the window never got a new web process").not.toBe("");
    await setTimeout(10_000);
    const before = cpuSeconds(fresh);
    await setTimeout(5_000);
    expect(cpuSeconds(fresh) - before, "the page runs again though nobody asked").toBeLessThan(2.5);
    expect(webProcess(pid)).toBe(fresh);
  } finally {
    await app.stop();
  }
}, 120_000);
