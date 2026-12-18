import { test, expect, type Page } from "@playwright/test";
import { mkdir, readFile } from "node:fs/promises";
import path from "node:path";
import { installFakeCore, startNew, NO_WORKFLOW, CHATS_FOLDER } from "../../tests/e2e/fake";

const OUT = process.env.QC_BUILD_DIR;
const APPROVED = process.env.QC_APPROVED_DIR;
const scenes = process.env.QC_CAPTURE_SCENES?.split(",");
if (!OUT || !APPROVED) throw new Error("Set QC_BUILD_DIR and QC_APPROVED_DIR for the capture.");
const API = "/projects/billing-api";
const WEB = "/projects/storefront";
const TITLE = "Why rebase --exec ran the tests twice";
const QUESTION = "Why did git rebase --exec run my tests twice per commit?";
const ANSWER = "Because the command is in the todo list twice. `--exec` adds a line after **every** pick, and your `rb` alias already passes `-x`, so each commit gets two.\n\nCount them:\n\n```sh\nGIT_SEQUENCE_EDITOR=cat git rebase -i --exec 'cargo test -p core' origin/main | grep -c '^exec'\n```\n\nIf that is twice your commits, drop the alias's `-x`.";
const EARLIER = ["Advisory locks or SKIP LOCKED", "Name for the retry flag", "jq: group by day and sum", "Explain this flamegraph", "Semver for a renamed crate", "Draft the incident note", "Regex for ISO week dates"];

async function runId(page: Page, project: string) {
  await expect.poll(() => page.evaluate(project => (window as any).__integrated.calls.filter((c: any) => c.method === "start" && c.options.project === project).length, project)).toBeGreaterThan(0);
  return page.evaluate(project => (window as any).__integrated.calls.filter((c: any) => c.method === "start" && c.options.project === project).at(-1).id as string, project);
}
async function name(page: Page, id: string, title: string) {
  await page.evaluate(({ id, title }) => {
    const w = window as any, session = w.__integrated.events.find((event: any) => event.id === id && event.type === "ready").sessionId;
    w.__nameRequest({ session, cwd: w.__integrated.calls.find((call: any) => call.method === "start" && call.id === id).options.project, name: title });
  }, { id, title });
  await expect(page.getByTestId("quick-chats-title")).toHaveText(title);
}
async function answer(page: Page, id: string, text: string, tools = false) {
  await page.evaluate(({ id, text, tools }) => {
    const f = (window as any).__integrated;
    if (tools) { f.startTurn(id); f.tool(id, "Bash", { command: "git config --get-regexp '^alias\\.rb'" }, "ok"); }
    f.turn(id, text); f.context(id, 21000, 200000);
  }, { id, text, tools });
}

for (const look of ["modern", "terminal"]) for (const theme of ["light", "dark", "rose"]) {
  test(`${look} ${theme}`, async ({ page, context, browser }) => {
    await mkdir(OUT!, { recursive: true });
    const now = Math.floor(Date.now() / 1000);
    await installFakeCore(page, { open: [API, WEB], agents: ["claude-code", "codex"], settings: {
      ...NO_WORKFLOW, integrated: ["claude-code"], look, appearance: theme === "light" ? "light" : "dark", palette: theme === "rose" ? "rose" : "teal",
      accounts: { list: { Work: { directories: { "claude-code": "/accounts/work" } }, Personal: { directories: { "claude-code": "/accounts/personal" } } }, everywhere: "Work", overrides: { [CHATS_FOLDER]: "Personal" } },
    }, chatTranscripts: Array.from({ length: 45 }, (_, i) => ({ id: `chat-${i}`, title: i === 0 ? TITLE : EARLIER[i - 1] ?? `Chat ${i}`, modified: now - ([0, 3600, 10800, 86400, 86460, 172800, 259200, 345600][i] ?? 86400 * (i - 3)), size: 2048, configDir: i === 3 || i === 6 ? "/accounts/work" : "/accounts/personal" })) });
    await page.goto("/");
    await page.getByTestId("start-agent").first().click();
    await startNew(page);
    const main = page.locator("section[data-pane=agent] [data-testid=composer-input]:visible");
    await main.fill("Make invoice export idempotent so a retried job never sends twice");
    await main.press("Enter");
    const mainId = await runId(page, API);
    await page.evaluate(id => {
      const f = (window as any).__integrated;
      f.startTurn(id); f.tool(id, "Read", { file_path: "/projects/billing-api/src/export/job.rs" }, "ok");
      f.tool(id, "Grep", { pattern: "send_invoice", path: "/projects/billing-api/src" }, "ok");
      f.turn(id, "The job has no key of its own, so a retry sends again. Two things make it safe:\n\n1. An **idempotency key** from the invoice id and the export run, stored with a unique index.\n2. The mailer checks the key before it sends, inside the same transaction that marks the row.\n\nI've added the key and the index in `src/cache/mod.rs` and `src/lib.rs`, and removed `token_cache.rs`, which only the old path used. The tests for a retried job pass.\n\nNext I would move the check into the mailer. Shall I go on?");
      f.context(id, 84000, 200000);
    }, mainId);
    const panel = page.getByTestId("quick-chats-window");
    await page.getByTestId("quick-chats-bubble").click();
    await expect(panel.getByTestId("composer-input")).toBeFocused();
    const chat = await runId(page, CHATS_FOLDER);
    await panel.getByTestId("composer-input").fill(QUESTION);
    await panel.getByTestId("composer-input").press("Enter");
    await answer(page, chat, ANSWER, true);
    await name(page, chat, TITLE);

    const capture = async (scene: string, approved: string) => {
      if (scenes && !scenes.includes(scene)) return;
      if (scene !== "newmenu") await page.mouse.move(1200, 20);
      await page.evaluate(async () => { await document.fonts.ready; await Promise.all(document.getAnimations().map(a => a.finished)); });
      const stem = `${look}-${theme}-${scene}`;
      const app = await page.screenshot({ path: path.join(OUT!, `${stem}-app.png`) });
      const box = scene === "fullsize" ? null : (await panel.boundingBox())!;
      const image = box === null ? app : await page.screenshot({ path: path.join(OUT!, `${stem}.png`), clip: { x: Math.max(0, box.x - 8), y: Math.max(0, box.y - 14), width: 422, height: 548 } });
      let reference = await readFile(path.join(APPROVED!, `${approved}.png`));
      if (theme !== "rose" && (scene === "chat" || scene === "history")) {
        const source = await readFile(path.join(APPROVED!, `${scene === "chat" ? "open" : "history"}-${theme}.png`));
        const crop = await browser.newPage({ viewport: { width: 844, height: 1096 }, deviceScaleFactor: 1 });
        await crop.setContent(`<body style="margin:0"><img style="position:absolute;left:0;top:-264px" src="data:image/png;base64,${source.toString("base64")}">`);
        reference = await crop.screenshot({ path: path.join(OUT!, `approved-${theme}-${scene}.png`) });
        await crop.close();
      }
      const refWidth = reference.readUInt32BE(16), refHeight = reference.readUInt32BE(20);
      const actualWidth = image.readUInt32BE(16), actualHeight = image.readUInt32BE(20);
      const compare = await browser.newPage({ viewport: { width: refWidth + actualWidth + 24, height: Math.max(refHeight, actualHeight) + 32 }, deviceScaleFactor: 1 });
      await compare.setContent(`<body style="margin:0;background:#111;color:#ddd;font:14px sans-serif;display:flex;gap:12px"><div>Approved ${approved}<br><img src="data:image/png;base64,${reference.toString("base64")}"></div><div>Built ${look} ${theme} ${scene}<br><img src="data:image/png;base64,${image.toString("base64")}"></div>`);
      await compare.screenshot({ path: path.join(OUT!, `${stem}-compare.png`), fullPage: true });
      await compare.close();
    };
    await expect(panel).toContainText("Count them:");
    await capture("chat", "inside-chat");

    await page.getByTestId("quick-chat-new").click();
    const asks = await runId(page, CHATS_FOLDER);
    await name(page, asks, "Is left-pad still published");
    await page.evaluate(id => { const f = (window as any).__integrated; f.startTurn(id); f.ask(id, "Bash", { command: "npm view left-pad version time.modified" }); }, asks);
    await page.getByTestId("quick-chat-new").click();
    const cron = await runId(page, CHATS_FOLDER);
    await name(page, cron, "Cron for every other Tuesday");
    await page.evaluate(id => {
      const clock = Date.now;
      try { Date.now = () => clock() - 130000; (window as any).__integrated.turn(id, "Use a weekly trigger and check the ISO week's parity."); }
      finally { Date.now = clock; }
    }, cron);
    await page.getByTestId("quick-chats-title").click();
    await page.getByTestId("quick-chat-row").filter({ hasText: TITLE }).click();
    await page.getByTestId("quick-chats-title").click();
    await expect(panel.getByRole("textbox", { name: "Search chats" })).toBeFocused();
    await expect(panel.getByRole("textbox", { name: "Search chats" })).toHaveAttribute("placeholder", "Search 47 chats");
    await expect(page.getByTestId("quick-chats-older")).toHaveText("37 older. Type to search them all.");
    await capture("history", "inside-history");
    await page.evaluate(id => (window as any).__integrated.endTurn(id), asks);
    await page.getByTestId("quick-chat-new").click();
    await page.getByTestId("chat-account-chip").click();
    await expect(page.getByTestId("chat-account-menu")).toBeVisible();
    await page.getByTestId("chat-account-menu").getByRole("menuitemradio", { name: "Work", exact: true }).hover();
    await capture("newmenu", "inside-newmenu");
    await page.keyboard.press("Escape");
    await panel.getByTestId("composer-input").fill("Draw the three retries of job 8841 on a timeline");
    await panel.getByTestId("composer-input").press("Enter");
    const presentation = await runId(page, CHATS_FOLDER);
    await answer(page, presentation, "Here is the timeline. The second retry started before the first had marked the row, which is the window the key closes.", true);
    await name(page, presentation, "Three retries on a timeline");
    await page.evaluate(({ id, folder }) => {
      const w = window as any, file = folder + "/retry-timeline.html";
      w.__integrated.context(id, 30000, 200000);
      w.__pages = { [file]: '<style>body{margin:0;background:#1b1618;padding:37.5px 35px}i{display:block;height:25px;border-radius:20px;background:#ec8fb3;margin:25px 0;width:170px}i+i{margin-left:80px;width:130px;opacity:.7}i+i+i{margin-left:180px;width:110px;background:#80b88b;opacity:1}</style><i></i><i></i><i></i>' };
      const session = w.__integrated.events.find((event: any) => event.id === id && event.type === "ready").sessionId;
      w.__presentRequest({ session, cwd: folder, files: [file], caption: null });
    }, { id: presentation, folder: CHATS_FOLDER });
    await expect(panel.getByTestId("presented-card")).toBeVisible();
    await expect(panel.getByTestId("presented-card").locator("iframe")).toBeAttached();
    await capture("present", "inside-present");
    await page.evaluate(id => (window as any).__integrated.end(id, true), chat);
    await page.getByTestId("quick-chat-new").click();
    const fullsize = await runId(page, CHATS_FOLDER);
    await panel.getByTestId("composer-input").fill(QUESTION);
    await panel.getByTestId("composer-input").press("Enter");
    await answer(page, fullsize, ANSWER, true);
    await name(page, fullsize, TITLE);
    await panel.getByRole("button", { name: "Open in the middle" }).click();
    await expect(page.getByTestId("float-chat")).toBeVisible();
    await capture("fullsize", "fullsize-rose");
  });
}
