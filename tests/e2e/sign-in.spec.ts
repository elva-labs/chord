import { expect, test, type Page } from "@playwright/test";
import { PROJECT, installFakeCore, startNew } from "./fake";

// The card in place of a conversation whose account is not signed in: Sign
// in runs the agent's own sign-in in the fake core, which waits until the
// test ends it, as the real one waits on the browser.

const H = "int-1";
const WORK = { list: { Work: { directories: { "claude-code": "~/.claude-work" } } }, everywhere: "Work", overrides: {} };

function agent(page: Page, script: string) {
  return page.evaluate(`(() => { const f = window.__integrated; ${script} })()`);
}

function calls(page: Page): Promise<{ method: string; [field: string]: unknown }[]> {
  return page.evaluate(
    () => (window as unknown as { __integrated: { calls: { method: string }[] } }).__integrated.calls,
  );
}

/** A session of `harness` in `project` that says it is not signed in. */
async function signedOut(
  page: Page,
  options: { harness?: string; project?: string; accounts?: typeof WORK } = {},
) {
  const harness = options.harness ?? "claude-code";
  const project = options.project ?? PROJECT;
  await installFakeCore(page, {
    open: [project],
    agents: [harness],
    integrable: [harness],
    settings: { integrated: [harness], ...(options.accounts === undefined ? {} : { accounts: options.accounts }) },
  });
  await page.goto("/");
  await page.getByTestId("new-session").click();
  await startNew(page);
  await expect(page.getByTestId("conversation")).toBeVisible();
  await agent(page, `f.emit("${H}", { type: "error", kind: "notLoggedIn", message: "Not logged in" });`);
  return page.getByTestId("login-gate");
}

test.describe("a session whose account is not signed in", () => {
  test("signs in with the agent's own command and starts by itself", async ({ page }) => {
    const gate = await signedOut(page, { accounts: WORK });
    await expect(gate).toHaveAttribute("data-state", "out");
    await expect(gate.locator("h2")).toHaveText("Claude Code is not signed inWork");
    await expect(gate.getByTestId("login-account")).toHaveText("Work");
    await expect(gate).toContainText("Sign in opens your browser to sign this account in.");
    await expect(gate.getByTestId("login-command")).toHaveCount(0);

    await gate.getByTestId("login-sign-in").click();
    await expect(gate).toHaveAttribute("data-state", "waiting");
    await expect(gate.locator("h2")).toContainText("Waiting for the browser");
    await expect(gate).toContainText("Finish signing in to Claude Code in the browser window that opened.");
    await expect(gate.locator(".runs")).toHaveText("Running claude auth login");
    await expect(gate.getByTestId("login-cancel")).toBeFocused();
    const signIn = (await calls(page)).find((call) => call.method === "signIn");
    expect(signIn).toMatchObject({ options: { agent: "claude-code", configDir: "~/.claude-work" } });

    await agent(page, "f.signedIn();");
    await expect(page.getByTestId("login-gate")).toHaveCount(0);
    await expect(page.getByTestId("composer-input")).toBeFocused();
    const methods = (await calls(page)).map((call) => call.method);
    expect(methods.filter((method) => method === "start")).toHaveLength(2);
    expect(methods.indexOf("signIn")).toBeLessThan(methods.lastIndexOf("start"));
  });

  test("says why a sign-in failed, and gives the command to copy", async ({ page }) => {
    const gate = await signedOut(page, { accounts: WORK });
    await gate.getByTestId("login-sign-in").click();
    await agent(page, `f.signedIn(undefined, { outcome: "failed", reason: "The browser sign-in timed out." });`);
    await expect(gate).toHaveAttribute("data-state", "failed");
    await expect(gate.locator("h2")).toContainText("Sign-in did not finish");
    await expect(gate.getByTestId("login-reason")).toHaveText("The browser sign-in timed out.");
    await expect(gate.getByTestId("login-sign-in")).toBeFocused();
    await expect(gate.getByTestId("login-command")).toHaveText("CLAUDE_CONFIG_DIR=~/.claude-work claude auth login");
    await gate.getByTestId("login-copy").click();
    await expect(gate.locator(".copied")).toHaveText("Copied");
    await expect(gate.getByTestId("login-sign-in")).toBeVisible();
    await expect(gate.getByTestId("login-retry")).toBeVisible();
  });

  test("cancels a sign-in, which ends the agent's command", async ({ page }) => {
    const gate = await signedOut(page);
    await gate.getByTestId("login-sign-in").click();
    await gate.getByTestId("login-cancel").click();
    await expect(gate).toHaveAttribute("data-state", "out");
    await expect(gate.getByTestId("login-sign-in")).toBeFocused();
    expect((await calls(page)).map((call) => call.method)).toContain("signInCancel");
  });

  test("names no account for the agent's own directory, Codex among them", async ({ page }) => {
    const gate = await signedOut(page, { harness: "codex" });
    await expect(gate.locator("h2")).toHaveText("Codex is not signed in");
    await expect(gate.getByTestId("login-account")).toHaveCount(0);
    await expect(gate).toContainText("Sign in opens your browser to sign Codex in.");
    await gate.getByTestId("login-sign-in").click();
    await agent(page, `f.signedIn(undefined, { outcome: "failed", reason: "It ended still signed out." });`);
    await expect(gate.getByTestId("login-command")).toHaveText("codex login");
  });

  test("starts again for an account signed in some other way", async ({ page }) => {
    const gate = await signedOut(page);
    await gate.getByTestId("login-retry").click();
    await expect(page.getByTestId("login-gate")).toHaveCount(0);
    const methods = (await calls(page)).map((call) => call.method);
    expect(methods.filter((method) => method === "start")).toHaveLength(2);
    expect(methods).not.toContain("signIn");
  });

  test("opens Antigravity CLI in a terminal, which signs in from its own prompt", async ({ page }) => {
    const gate = await signedOut(page, { harness: "antigravity" });
    await expect(gate).toHaveAttribute("data-state", "terminal");
    await expect(gate.locator("h2")).toHaveText("Antigravity CLI is not signed in");
    await expect(gate).toContainText("It signs in from its own prompt.");
    await expect(gate.getByTestId("login-sign-in")).toHaveCount(0);
    await gate.getByTestId("login-terminal").click();
    // agy runs at the prompt, as the user asked: typed and entered.
    await expect
      .poll(() => page.evaluate(() => (window as unknown as { __written?: [string, string][] }).__written ?? []))
      .toContainEqual([expect.stringMatching(/^pty-/), "agy\r"]);
    expect((await calls(page)).map((call) => call.method)).not.toContain("signIn");
    // Closing the terminal once signed in there starts the session again.
    await page.getByTestId("close-terminal").first().click();
    await expect(page.getByTestId("login-gate")).toHaveCount(0);
    expect((await calls(page)).filter((call) => call.method === "start")).toHaveLength(2);
  });

  const THERE = "chord://devbox/home/ada/dev/demo";

  test("signs in from a terminal on another machine, and starts afresh once it is closed", async ({ page }) => {
    const gate = await signedOut(page, { project: THERE, accounts: WORK });
    await expect(gate).toHaveAttribute("data-state", "remote");
    await expect(gate.locator("h2")).toHaveText("Claude Code is not signed in on devboxWork");
    await expect(gate.getByTestId("login-sign-in")).toHaveCount(0);
    const command = "CLAUDE_CONFIG_DIR=~/.claude-work claude auth login";
    await expect(gate.getByTestId("login-command")).toHaveText(command);
    // The terminal comes first, Try again beside it, the command under both.
    const open = (await gate.getByTestId("login-terminal").boundingBox())!;
    const retry = (await gate.getByTestId("login-retry").boundingBox())!;
    const own = (await gate.getByTestId("login-command").boundingBox())!;
    expect(open.x + open.width).toBeLessThanOrEqual(retry.x);
    expect(retry.y).toBe(open.y);
    expect(own.y).toBeGreaterThan(open.y + open.height);

    await gate.getByTestId("login-terminal").click();
    // Its shell is the machine's own, and the command runs at its prompt.
    const written = () => page.evaluate(() => (window as unknown as { __written?: [string, string][] }).__written ?? []);
    await expect.poll(written).toContainEqual([expect.stringMatching(/^chord:\/\/devbox#/), `${command}\r`]);
    await expect(gate).toBeVisible();
    expect((await calls(page)).filter((call) => call.method === "start")).toHaveLength(1);
    // What is pasted there goes to it, as the code a sign-in asks for.
    await page.evaluate(() => {
      const data = new DataTransfer();
      data.setData("text/plain", "code-from-the-browser");
      document.activeElement?.dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true }));
    });
    await expect.poll(async () => (await written()).map(([, data]) => data).join("")).toContain("code-from-the-browser");

    await page.getByTestId("close-terminal").first().click();
    await expect(page.getByTestId("login-gate")).toHaveCount(0);
    const starts = (await calls(page)).filter((call) => call.method === "start");
    expect(starts).toHaveLength(2);
    expect((starts[1].options as { session?: string }).session).toBeUndefined();
    expect((await calls(page)).map((call) => call.method)).not.toContain("signIn");
  });

  test("starts again when the sign-in's shell ends with an error, and opens a new one after that", async ({ page }) => {
    const gate = await signedOut(page, { project: THERE });
    const ran = () =>
      page.evaluate(() =>
        ((window as unknown as { __written?: [string, string][] }).__written ?? [])
          .filter(([, data]) => data === "claude auth login\r")
          .map(([id]) => id),
      );
    const starts = async () => (await calls(page)).filter((call) => call.method === "start");
    await gate.getByTestId("login-terminal").click();
    await expect.poll(async () => (await ran()).length).toBe(1);
    const [first] = await ran();
    await page.evaluate(
      (id) => (window as unknown as { __endPty: (event: unknown) => void }).__endPty({ id, code: 1, clean: false }),
      first,
    );
    await expect.poll(async () => (await starts()).length).toBe(2);
    await expect(gate).toHaveCount(0);

    // Still not signed in: the button opens a shell that can be typed in.
    const again = (await starts())[1].id as string;
    await agent(page, `f.emit("${again}", { type: "error", kind: "notLoggedIn", message: "Not logged in" });`);
    await gate.getByTestId("login-terminal").click();
    await expect.poll(async () => (await ran()).length).toBe(2);
    expect((await ran())[1]).not.toBe(first);
    await expect(page.getByTestId("close-terminal")).toHaveCount(1);
  });

  test("puts back what was sent before another machine was signed in", async ({ page }) => {
    const gate = await signedOut(page, { project: THERE });
    await expect(gate.getByTestId("login-command")).toHaveText("claude auth login");
    await gate.getByTestId("login-retry").click();
    const composer = page.getByTestId("composer-input");
    await composer.fill("Count the files");
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("thread")).toContainText("Count the files");
    const again = (await calls(page)).findLast((call) => call.method === "start")!.id as string;
    await agent(page, `f.startTurn("${again}"); f.emit("${again}", { type: "error", kind: "notLoggedIn", message: "Not logged in" }); f.endTurn("${again}", "failed", "Not logged in");`);
    await page.getByTestId("login-retry").click();
    await expect(composer).toHaveValue("Count the files");
    await expect(page.getByTestId("thread")).not.toContainText("Count the files");
    const starts = (await calls(page)).filter((call) => call.method === "start");
    expect(starts.map((call) => (call.options as { session?: string }).session)).toEqual([undefined, undefined, undefined]);
  });
});
