import { expect, test, type Locator, type Page } from "@playwright/test";
import { PROJECT, installFakeCore, startNew } from "./fake";

// An MCP server Codex uses can ask the user to open a page, which docks
// as a permission does, and can need signing in to again, which a note in
// the thread offers. Both open the browser only on a click. The fake's
// first integrated session is int-1.

const URL = "https://linear.app/oauth/authorize?client_id=8f2c&scope=read&state=c1a9";

function agent(page: Page, script: string) {
  return page.evaluate(`(() => { const f = window.__integrated; ${script} })()`);
}

const shown = (page: Page): Locator => page.locator("[data-testid='conversation'].active");
const input = (page: Page) => shown(page).getByTestId("composer-input");
const dock = (page: Page) => shown(page).getByTestId("permission-dock");
const note = (page: Page) => shown(page).locator("[data-testid='note'][data-sign-in]");
const opened = (page: Page) => page.evaluate(() => (window as unknown as { __openedUrls?: string[] }).__openedUrls ?? []);

/** A Codex session on screen in `project`, sent a message and at work
    on it. */
async function working(page: Page, project = PROJECT) {
  await installFakeCore(page, { open: [project], agents: ["codex"], integrable: ["codex"], settings: { integrated: ["codex"] } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await expect(input(page)).toBeEnabled();
  await input(page).fill("Pull the open bugs from Linear and sort them by area");
  await input(page).press("Enter");
  await agent(page, `f.startTurn("int-1");`);
}

/** The linear server asking for its page to be opened, as Codex asks. */
function askPage(page: Page, server = "linear", url = URL) {
  return agent(
    page,
    `f.emit("int-1", { type: "permissionAsked", request: "page-1", call: null, parent: null, tool: ${JSON.stringify(server)},
       input: { url: ${JSON.stringify(url)} }, truncated: false, description: "Sign in to Linear to let Codex read your workspace's issues.",
       path: null, readsOnly: false, page: ${JSON.stringify(url)},
       choices: [{ choice: "allow", remembers: null, message: false }, { choice: "deny", remembers: null, message: false }] });`,
  );
}

function answers(page: Page) {
  return agent(page, `return f.calls.filter((call) => call.method === "answer" || call.method === "serverSignIn");`);
}

test.describe("A page an MCP server asks Codex's user to open", () => {
  test("shows the address whole with its host, and opens it only on Open page", async ({ page }) => {
    await working(page);
    await askPage(page);
    await expect(dock(page)).toContainText("Codex asks you to open a page for the linear MCP server");
    await expect(dock(page).getByTestId("page-words")).toHaveText("Sign in to Linear to let Codex read your workspace's issues.");
    await expect(dock(page).getByTestId("page-url")).toHaveText(URL);
    await expect(dock(page).getByTestId("permission-host")).toHaveText("on linear.app");
    await expect(dock(page).getByTestId("choice-allow")).toContainText("Open page");
    await expect(dock(page).getByTestId("choice-deny")).toContainText("Skip");
    await expect(dock(page).getByTestId("choice-means")).toHaveText("Opens the page in your browser. Codex goes on once you finish there.");
    expect(await opened(page)).toEqual([]);

    await dock(page).getByTestId("choice-allow").click();
    await expect(dock(page)).toHaveCount(0);
    expect(await opened(page)).toEqual([URL]);
    expect(await answers(page)).toEqual([{ method: "answer", id: "int-1", request: "page-1", choice: "allow", message: null }]);
  });

  test("Skip turns the page down without opening it", async ({ page }) => {
    await working(page);
    await askPage(page);
    await dock(page).getByTestId("choice-deny").hover();
    await expect(dock(page).getByTestId("choice-means")).toHaveText("Leaves the page unopened. Codex goes on without it.");
    await dock(page).getByTestId("choice-deny").click();
    await expect(dock(page)).toHaveCount(0);
    expect(await opened(page)).toEqual([]);
    expect(await answers(page)).toEqual([{ method: "answer", id: "int-1", request: "page-1", choice: "deny", message: null }]);
  });

  test("is left unopened by a message the user sends instead", async ({ page }) => {
    await working(page);
    await askPage(page);
    await expect(dock(page)).toBeVisible();
    await input(page).fill("Skip Linear, use the bugs in the repo");
    await input(page).press("Enter");
    await expect(dock(page)).toHaveCount(0);
    expect(await opened(page)).toEqual([]);
    const sent = await agent(page, `return f.calls.filter((call) => call.method === "send").at(-1);`);
    expect(sent).toMatchObject({ text: "Skip Linear, use the bugs in the repo", answering: ["page-1"] });
    expect(await answers(page)).toEqual([]);
  });

  test("warns of an address whose host could mislead", async ({ page }) => {
    await working(page);
    await askPage(page, "linear", "https://linear.app@evil.example/oauth");
    await expect(dock(page).getByTestId("permission-host")).toHaveText("on evil.example");
  });

  test("names a server that gives no name as an MCP server", async ({ page }) => {
    await working(page);
    await askPage(page, "");
    await expect(dock(page)).toContainText("Codex asks you to open a page for an MCP server");
  });
});

test.describe("An MCP server Codex's user needs to sign in to again", () => {
  test("is offered from its note, which tells how signing in goes", async ({ page }) => {
    await working(page);
    await agent(page, `f.emit("int-1", { type: "mcpSignIn", server: "linear", state: "needed" });`);
    await expect(note(page)).toHaveText(/The linear MCP server needs you to sign in again\.\s*Sign in/);
    expect(await opened(page)).toEqual([]);

    await note(page).getByTestId("sign-in").click();
    await expect(note(page)).toHaveAttribute("data-sign-in", "signingIn");
    await expect(note(page)).toHaveText("Signing in to linear in your browser");
    expect(await opened(page)).toEqual(["https://linear.app/oauth/authorize?client_id=8f2c"]);
    expect(await answers(page)).toEqual([{ method: "serverSignIn", id: "int-1", server: "linear" }]);

    await agent(page, `f.emit("int-1", { type: "mcpSignIn", server: "linear", state: "done" });`);
    await expect(note(page)).toHaveCount(1);
    await expect(note(page)).toHaveText("Signed in to linear. Its tools are there from the next message.");
    await expect(note(page).getByTestId("sign-in")).toHaveCount(0);
  });

  test("says why it failed and offers to try again", async ({ page }) => {
    await working(page);
    await agent(page, `f.emit("int-1", { type: "mcpSignIn", server: "linear", state: "needed" });`);
    await note(page).getByTestId("sign-in").click();
    await agent(page, `f.emit("int-1", { type: "mcpSignIn", server: "linear", state: "failed", error: "the page was closed" });`);
    await expect(note(page)).toHaveText(/Signing in to linear failed: the page was closed\.\s*Try again/);
    await note(page).getByTestId("sign-in").click();
    await expect(note(page)).toHaveAttribute("data-sign-in", "signingIn");
    expect(await opened(page)).toHaveLength(2);
  });

  test("on another machine says the command to sign in there, the name quoted", async ({ page }) => {
    await working(page, "chord://lab/home/ada/dev/demo");
    await agent(page, `f.emit("int-1", { type: "mcpSignIn", server: "my docs", state: "needed", login: "codex mcp login 'my docs'" });`);
    await expect(note(page)).toHaveText(
      "The my docs MCP server needs you to sign in again. Run codex mcp login 'my docs' in a terminal on the machine Codex runs on.",
    );
    await expect(note(page).locator("code")).toHaveText("codex mcp login 'my docs'");
    await expect(note(page).getByTestId("sign-in")).toHaveCount(0);
  });

  test("that cannot begin says why on the same note", async ({ page }) => {
    await working(page);
    await agent(page, `f.emit("int-1", { type: "mcpSignIn", server: "linear", state: "needed" }); f.serverSignInRefusal = "Codex is not ready yet";`);
    await note(page).getByTestId("sign-in").click();
    await expect(note(page)).toHaveText(/Signing in to linear failed: Codex is not ready yet\.\s*Try again/);
    await expect(note(page)).toHaveCount(1);
    expect(await opened(page)).toEqual([]);
  });
});
