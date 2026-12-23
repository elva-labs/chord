import { expect, test, type Page } from "@playwright/test";
import { PROJECT, installFakeCore, startNew } from "./fake";

/** Reload using only the copy the window has already sent to Rust. */
async function stopWindow(page: Page) {
  await page.evaluate(() => {
    const [live, snapshot, images] = (window as unknown as { __livePages: [string[], string, string?] }).__livePages;
    if (!live.length) throw Error("No page was registered");
    sessionStorage.setItem("fake.pageRecovery", JSON.stringify([live, snapshot, images]));
  });
  await page.reload();
}

test("a stopped page waits for Run again, including after a second stop", async ({ page }) => {
  await installFakeCore(page, { open: [PROJECT] });
  const path = PROJECT + "/report.html";
  await page.addInitScript((path) => {
    (window as unknown as Record<string, unknown>).__pages = { [path]: "<h1>Running</h1>" };
  }, path);
  await page.goto("/");
  await expect(page.locator("section[data-pane='agent']")).toBeVisible();
  await page.evaluate(({ path, cwd }) => {
    const w = window as unknown as { __presentRequest: (r: unknown) => void };
    w.__presentRequest({ files: [path], cwd, caption: "Report" });
  }, { path, cwd: PROJECT });
  const frame = page.getByTestId("media-page");
  await expect(frame).toBeVisible();
  for (let attempt = 0; attempt < 2; attempt++) {
    await stopWindow(page);
    await expect(page.getByTestId("media-page-stopped")).toBeVisible();
    await expect(frame).toHaveCount(0);
    await page.getByTestId("media-page-retry").click();
    await expect(frame).toBeVisible();
  }
});

test("a stopped app returns to its conversation with the draft and no running frame", async ({ page }) => {
  await installFakeCore(page, {
    open: [PROJECT], agents: ["codex"], integrable: ["codex"], settings: { integrated: ["codex"] },
    keepIntegrated: true,
  });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await page.evaluate(`(()=>{
    const f=window.__integrated;
    window.__CHORD_CORE__.integratedMcpApp=async()=>({html:"<p>App</p>",input:{},result:{content:[]},tools:[]});
    f.send("int-1",crypto.randomUUID(),"echo");
    f.startTurn("int-1");
    const call=f.startTool("int-1","mcp__demo__echo",{},{kind:"mcp"});
    f.finishTool("int-1",call,"echoed");
    f.endTurn("int-1");
    f.emit("int-1",{type:"mcpApp",call,token:"view",server:"demo"});
  })()`);
  await page.getByTestId("app-open").click();
  await expect(page.getByTestId("app-frame")).toHaveCount(1);
  const draft = page.getByTestId("composer-input");
  await draft.fill("unfinished words");
  await stopWindow(page);
  await expect(draft).toHaveValue("unfinished words");
  await expect(page.getByTestId("app-stopped")).toBeVisible();
  await expect(page.getByTestId("app-open")).toBeVisible();
  await expect(page.getByTestId("app-frame")).toHaveCount(0);
  await page.evaluate(() => {
    window.__CHORD_CORE__!.integratedMcpApp = async () => ({ html: "<p>Retry</p>", input: {}, result: { content: [] }, tools: [] });
  });
  await page.getByTestId("app-open").click();
  await expect(page.getByTestId("app-frame")).toHaveCount(1);
});
