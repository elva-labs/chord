import { expect, test, type Page } from "@playwright/test";
import { relaySnapshot } from "../conversations";
import { end, finish, text } from "../../src/demo/sample";
import type { Presentation } from "../../src/presentations";
import type { SessionsList } from "../../src/phone";
import { machine, session, STUDIO, NOW } from "../lists";
import { drawTextSize, heard, installFakePhone, moveInsets, setConversation, setSessions, tellEvent } from "./fake";

function list(online = true, supported = true): SessionsList {
  return { inAccount: true, relay: { state: "connected" },
    machines: [machine(STUDIO, "Studio", { phonePresentations: supported,
      follows: online ? "held" : "synced", state: online ? "online" : "asleep" })],
    sessions: [session("ferry", "Ferry timetable", { projectName: "harbor-map", held: online })] };
}
const times = ["07:15", "08:40", "10:05", "11:30", "13:10", "15:00", "16:45", "18:20", "19:50"];
function drawing(below: boolean) {
  return `<svg xmlns="http://www.w3.org/2000/svg" width="300" height="500">
    <rect width="300" height="500" fill="#fbfaf7"/>
    <svg width="${below ? 300 : 150}" height="${below ? 210 : 500}">
      <rect width="100%" height="100%" fill="#cfe2e8"/>
      <ellipse cx="27%" cy="92%" rx="39%" ry="48%" fill="#e4dfc8"/>
      <circle cx="60%" cy="32%" r="5" fill="#c2502f" stroke="#c2502f33" stroke-width="5"/>
    </svg>
    <g transform="translate(${below ? "14 234" : "159 24"})" font-family="Georgia" fill="#23302f">
      <text font-weight="bold" font-size="15">Ferries${below ? " to Vinga" : ""}</text>
      ${times.map((time,i) => `<g transform="translate(0 ${22+i*28})" font-size="12">
        <path d="M0 -16h${below ? 272 : 130}" stroke="#e2dccb"/>
        <text>${time}</text><text x="${below ? 235 : 94}">Pier ${i%3 ? 2 : 4}</text></g>`).join("")}
    </g></svg>`;
}
const code = "flowchart TD\nA(Harbour office) --> B(Nightly import) --> C(Timetable)";
const markdown = `# Where the times come from

The harbour office posts a new file each night, a little after two.

## What happens to it

\`\`\`mermaid
${code}
\`\`\`

If the file is late, yesterday's times stay, marked with their date.

## Still open

Holidays come in a separate file, and nobody has said who posts it.`;
function copy(source: string, mime = "image/svg+xml") {
  return { data: Buffer.from(source).toString("base64"), mime, digest: source.slice(-12), changed: false };
}
const rows: Presentation[] = [
  { id: "two", caption: "Two layouts for the timetable", at: NOW, files: [0,1].map(index => ({ index, name: index + ".svg", size: 2000, kind: "image" })) },
  { id: "doc", caption: "Where the times come from", at: NOW-60000, files: [{ index: 0, name: "times.md", size: 400, kind: "document" }] },
  { id: "flow", caption: "The nightly import", at: NOW-120000, files: [{ index: 0, name: "flow.mmd", size: 100, kind: "diagram" }] },
  { id: "video", caption: "Scrolling the timetable", at: NOW-180000, files: [{ index: 0, name: "demo.mov", size: 100, kind: "unsupported" }] },
  { id: "page", caption: "The timetable on a computer", at: NOW-240000, files: [{ index: 0, name: "demo.html", size: 100, kind: "page" }] },
];
async function open(page: Page, look = "modern", appearance = "light", supported = true, doc = markdown, wide = false) {
  await installFakePhone(page, { sessions: list(true, supported), appearance: { look: { look, appearance }, themes: [] },
    conversations: { ferry: { snapshot: null, media: rows, presented: {
      "two/0": copy(wide ? drawing(false).replace('height="500"', 'height="188" viewBox="0 0 300 188"') : drawing(false)), "two/1": copy(drawing(true)), "doc/0": copy(doc, "text/markdown"),
      "flow/0": { ...copy(code, "text/vnd.mermaid"), changed: true }, "doc/0/map.svg": copy(drawing(true)),
    }, history: { cut: false, presentations: rows.slice(0,1), items: [
      { at: NOW-2000, event: { type: "turnStarted", messages: [] } },
      { at: NOW-1000, model: "opus", event: text("words", "The timetable can sit in two places. Here is how each looks on a phone.") },
      { at: NOW, event: { type: "toolStarted", call: "tool", parent: null, name: "mcp__chord__present", kind: "mcp" } },
      { at: NOW, event: { type: "toolInput", call: "tool", parent: null, delta: null, truncated: false,
        input: { files: ["shots/0.svg", "shots/1.svg"], caption: rows[0].caption } } },
      { at: NOW, event: finish("tool") }, { at: NOW, event: end() },
    ] } } } });
  await page.goto("/");
  await page.getByTestId("session-row").first().click();
  await expect(page.getByTestId("agent-text")).toBeVisible();
}
async function media(page: Page) {
  await page.getByTestId("top-menu").click();
  await page.getByTestId("menu-media").click();
  await expect(page.getByTestId("media-row")).toHaveCount(5);
}
const folder = process.env.CHORD_PHONE_SHOTS;
for (const width of folder ? [320,412] : [320]) for (const look of folder ? ["modern","terminal"] : ["modern"])
  for (const theme of folder ? ["light","dark"] : ["light"]) {
    test(`presentation card, viewer and Media ${width} ${look} ${theme}`, async ({page}) => {
      await page.setViewportSize({ width, height: width === 320 ? 690 : 890 });
      const shot = async (name: string) => {
        if (folder) await page.screenshot({ scale: "css", path: `${folder}/${width}-${look}-${theme}-${name}.png` });
      };
      await open(page, look, theme);
      const card = page.getByTestId("presentation-card");
      await expect(card.locator("img")).toHaveCount(2);
      await expect(card).toBeInViewport();
      await expect(page.getByTestId("work")).toHaveCount(0);
      await shot("card");
      await setSessions(page, list(false));
      await card.click();
      const viewer = page.getByTestId("presentation-viewer");
      await expect(viewer.getByText("Studio is asleep")).toBeVisible();
      await shot("away");
      await setSessions(page, list());
      await expect(viewer.getByText("1 of 2")).toBeVisible();
      await expect(viewer.locator("img")).toBeVisible();
      expect((await viewer.boundingBox())!.width).toBe(width);
      await page.mouse.move(260, 310);
      await page.mouse.down();
      await page.mouse.move(48, 310);
      await page.mouse.up();
      await expect(viewer.getByText("2 of 2")).toBeVisible();
      await expect(viewer.locator("img")).toBeVisible();
      await shot("viewer");
      if (page.context().browser()?.browserType().name() === "chromium") {
        const cdp = await page.context().newCDPSession(page);
        for (const [type, gap] of [["touchStart", 30], ["touchMove", 80], ["touchEnd", 0]] as const) {
          await cdp.send("Input.dispatchTouchEvent", { type, touchPoints: gap ?
            [{ x: width/2-gap, y: 310 }, { x: width/2+gap, y: 310 }] : [] });
        }
        await expect.poll(async () => (await viewer.locator("img").boundingBox())!.width).toBeGreaterThan(width*1.5);
        await page.mouse.move(260, 310);
        await page.mouse.down();
        await page.mouse.move(48, 310);
        await page.mouse.up();
        await expect(viewer.getByText("2 of 2")).toBeVisible();
      }
      await page.goBack();
      await expect(viewer).toHaveCount(0);
      await media(page);
      const items = page.getByTestId("media-row");
      await expect(items.first()).toContainText("Two layouts");
      await expect(items.first().locator("small")).toHaveText(/^2 images · /);
      await expect(items.nth(3).locator("small")).toHaveText(/^Video · Open on the computer · /);
      await expect(items.nth(3)).toBeDisabled();
      await expect(items.first().locator("img")).toBeVisible();
      await expect(items.nth(2).getByTestId("presented-diagram")).toBeVisible();
      await shot("media");
      await items.nth(1).click();
      await expect(viewer.getByTestId("presented-diagram")).toBeVisible();
      expect((await viewer.getByTestId("presented-diagram").boundingBox())!.height).toBeLessThan(260);
      await shot("document");
      await viewer.getByTestId("media-close").click();
      await items.nth(2).click();
      await expect(viewer.getByText(/has changed/)).toBeVisible();
      await expect(viewer.getByTestId("presented-diagram")).toBeVisible();
      await viewer.getByTestId("media-close").click();
      await items.last().click();
      await expect(viewer.getByText(/can’t be shown yet/)).toBeVisible();
    });
  }

test("a wide image fits between the screen edges", async ({ page }) => {
  await open(page, "modern", "light", true, markdown, true);
  await page.getByTestId("presentation-card").click();
  const picture = page.getByTestId("presentation-viewer").locator("img");
  await expect.poll(() => picture.evaluate((img: HTMLImageElement) => img.naturalHeight)).toBe(188);
  expect((await picture.boundingBox())!.width).toBe(page.viewportSize()!.width);
  await expect(picture).toHaveCSS("object-fit", "contain");
});

test("saved files open away and the next file appears on reconnection", async ({page}) => {
  await open(page);
  const card = page.getByTestId("presentation-card");
  await card.click();
  const viewer = page.getByTestId("presentation-viewer");
  await expect(viewer.locator("img")).toBeVisible();
  await viewer.getByTestId("media-close").click();
  await setSessions(page, list(false));
  await card.click();
  await expect(viewer.locator("img")).toBeVisible();
  await viewer.getByTestId("choose-file").last().click();
  await expect(viewer.getByText("Studio is asleep")).toBeVisible();
  await setSessions(page, list());
  await expect(viewer.locator("img")).toBeVisible();
  await viewer.getByTestId("choose-file").first().click();
  await expect.poll(async () => (await heard(page)).calls.some(c => c.method === "phone_presented_file" && c.params.knownDigest)).toBeTruthy();
});

test("older computers explain the update in the session menu", async ({page}) => {
  await open(page, "modern", "light", false);
  await expect(page.getByTestId("presentation-card")).toHaveCount(0);
  await page.getByTestId("top-menu").click();
  await expect(page.getByTestId("menu-media")).toBeDisabled();
  await expect(page.getByTestId("menu-media")).toContainText("Update Chord");
});

test("the app policy allows diagrams, and only the host supplies relative images", async ({ page }) => {
  const requests: string[] = [];
  page.on("request", r => { if (r.url().includes("invalid.example")) requests.push(r.url()); });
  await open(page, "terminal", "light", true, markdown + "\n\n![Map](map.svg) ![Hidden](../denied.svg) ![Web](https://invalid.example/map.png)\n\n<script>alert(1)</script>");
  await page.evaluate(() => {
    const policy = document.createElement("meta");
    policy.httpEquiv = "Content-Security-Policy";
    policy.content = "default-src 'self'; script-src 'self'; frame-src 'none'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:";
    document.head.append(policy);
  });
  await media(page);
  await page.getByTestId("media-row").nth(1).click();
  const doc = page.getByTestId("presented-document");
  await expect(doc.getByAltText("Map", {exact:true})).toBeVisible();
  await expect(doc.getByTestId("presented-diagram")).toBeVisible();
  await expect(doc.locator("script")).toHaveCount(0);
  expect(requests).toEqual([]);
});

test("the demo has two previews and keeps Leave accessible in the viewer", async ({ page }) => {
  await installFakePhone(page, { insets: { top: 36, left: 0, right: 0, bottom: 20 } });
  await page.goto("/");
  await page.getByTestId("try-demo").click();
  await page.locator('[data-testid="session-row"][data-token="theme"]').click();
  const card = page.getByTestId("presentation-card");
  await expect(card.locator("img")).toHaveCount(2);
  await card.click();
  const viewer = page.getByTestId("presentation-viewer");
  await expect(viewer.getByTestId("leave-demo")).toBeInViewport();
  await expect(viewer.getByText("1 of 2")).toBeVisible();
  await viewer.getByTestId("leave-demo").click();
  await expect(page.getByTestId("welcome")).toBeVisible();
});

test("live presentations replace their raw step without moving earlier cards", async ({ page }) => {
  await open(page);
  await setConversation(page, "ferry", { snapshot: null, history: {
    cut: false, items: [], presentations: [rows[0], rows[3]],
  } });
  await tellEvent(page, { type: "turnStarted", messages: [] });
  await tellEvent(page, { type: "toolStarted", parent: null, call: "live", name: "mcp__agent-workbench__present", kind: "mcp" });
  await tellEvent(page, { type: "toolInput", call: "live", parent: null, delta: null, truncated: false,
    input: { files: ["demo.mov"], caption: rows[3].caption } });
  await tellEvent(page, finish("live"));
  const cards = page.getByTestId("presentation-card");
  await expect(cards).toHaveCount(2);
  await expect(cards.first()).toContainText("Two layouts");
  await expect(cards.last()).toContainText("Open on the computer");
  await expect(cards.last()).toBeDisabled();
  await expect(page.getByTestId("work")).toHaveCount(0);
});

test("Media explains a failed read and can retry to an empty list", async ({ page }) => {
  await open(page);
  await setConversation(page, "ferry", { snapshot: null, history: null, mediaError: true });
  await page.getByTestId("top-menu").click();
  await page.getByTestId("menu-media").click();
  const screen = page.getByTestId("media");
  await expect(screen.getByRole("alert")).toContainText("Couldn’t load Media.");
  await setConversation(page, "ferry", { snapshot: null, history: null, media: [] });
  await screen.getByRole("button", { name: "Try again" }).click();
  await expect(screen.getByText("Nothing presented yet.")).toBeVisible();
  await page.goBack();
  await expect(screen).toHaveCount(0);
  await expect(page.getByTestId("conversation")).toBeVisible();
});

test("large text and safe areas leave Media and its close button in reach", async ({ page }) => {
  await page.setViewportSize({width:320,height:568});
  await open(page, "terminal");
  await moveInsets(page, {top: 36, left: 0, right: 0, bottom: 24});
  await page.evaluate(() => document.documentElement.style.setProperty("--text-size","135%"));
  await drawTextSize(page);
  await media(page);
  const screen = page.getByTestId("media");
  expect(await screen.evaluate(node => node.scrollWidth)).toBeLessThanOrEqual(320);
  await page.getByTestId("media-row").first().click();
  const viewer = page.getByTestId("presentation-viewer");
  const button = viewer.getByTestId("media-close");
  await expect(button).toBeInViewport({ratio:1});
  expect((await button.boundingBox())!.y).toBeGreaterThanOrEqual(36);
  expect(await viewer.evaluate(node => node.scrollWidth)).toBeLessThanOrEqual(320);
  await page.goBack();
  await expect(viewer).toHaveCount(0);
  await expect(screen).toBeVisible();
});

test("an unmatched call stays a step and the unpaired file stays in Media", async ({ page }) => {
  await open(page);
  await setConversation(page, "ferry", { snapshot: null, media: rows, history: {
    cut: false, items: [], presentations: [rows[0], rows[3]],
  } });
  await tellEvent(page, { type: "turnStarted", messages: [] });
  await tellEvent(page, { type: "toolStarted", parent: null, call: "other", name: "mcp__chord__present", kind: "mcp" });
  await tellEvent(page, { type: "toolInput", call: "other", parent: null, delta: null, truncated: false,
    input: { files: ["demo.mov"], caption: "Another recording" } });
  await tellEvent(page, finish("other"));
  await expect(page.getByTestId("work-line")).toBeVisible();
  await expect(page.getByTestId("presentation-card")).toHaveCount(1);
  await media(page);
  await expect(page.getByTestId("media-row").nth(3)).toContainText("Scrolling the timetable");
});


test("Markdown shows alt text while waiting, keeps refused text and opens sealed images offline", async ({ page }) => {
  await open(page);
  const doc = copy("![Map](./images/ferry%20map.svg) ![Refused](missing.png)", "text/markdown");
  const path = "images/ferry map.svg";
  const host = { snapshot: null, history: null, media: rows, presented: {
    "doc/0": doc, ["doc/0/" + path]: copy(drawing(false)),
  } };
  await setConversation(page, "ferry", { ...host, holdResource: path });
  await media(page);
  const documentRow = page.getByTestId("media-row").nth(1);
  await documentRow.click();
  const article = page.getByTestId("presented-document");
  const map = article.getByAltText("Map");
  const requests = async () => (await heard(page)).calls.filter(c => c.method === "phone_presented_file" && c.params.path === path);
  await expect.poll(async () => (await requests()).length).toBe(1);
  await expect(article).toContainText("Map");
  await expect(map).toHaveCount(0);
  await page.evaluate(() => window.dispatchEvent(new Event("release-resource")));
  await expect(map).toBeVisible();
  await expect(article).toContainText("Refused");
  await page.getByTestId("presentation-viewer").getByTestId("media-close").click();
  await setSessions(page, list(false));
  await documentRow.click();
  await expect(map).toBeVisible();
  expect(await requests()).toHaveLength(1);
  const beforeReconnect = (await heard(page)).calls.length;
  await setConversation(page, "ferry", host);
  await setSessions(page, list());
  await expect.poll(async () => (await requests()).at(-1)?.params.knownDigest).toBe(host.presented["doc/0/" + path].digest);
  const checks = (await heard(page)).calls.slice(beforeReconnect).filter(c => c.method === "phone_presented_file" && c.params.knownDigest);
  expect(checks.filter(c => c.params.id === "doc").map(c => c.params.path)).toEqual([undefined, path]);
});


const closing = "Delays are in red, next to the planned time. Is that clear enough, or should the row stand out more?";
async function tap(page: Page, theme: string, mode: "ask" | "plain" | "away" | "answered" | "long", sessions = list(mode !== "away")) {
  const row = rows[0];
  const question = { question: "Which layout should I build?", header: null, multiple: false, other: true, secret: false,
    options: ["Beside the map", "Below the map"].map(label => ({ label, description: null })) };
  const asked = { type: "questionAsked" as const, request: "r", parent: null, call: null, mark: "mark",
    questions: mode === "long" ? [question, { ...question, question: "Which ferry?", options: times.map(label => ({ label, description: null })) }] : [question] };
  const plain = mode === "plain";
  const presentation = { id: row.id, row, ...(plain ? { closing } : { asked, mark: "mark", instance: "boot", run: "run-2" }) };
  await installFakePhone(page, {
    sessions, mail: "waiting", appearance: { look: { look: "modern", appearance: theme }, themes: [] },
    ...(mode === "ask" ? { gate: "locked", unlocks: ["cancelled"] } : {}),
    resolutions: [{ machine: STUDIO, token: "ferry", title: "Ferry timetable", project: "harbor-map", name: "Studio", request: plain ? null : "r", presentation }],
    conversations: { ferry: {
      snapshot: plain || mode === "answered" ? relaySnapshot(false) : { ...relaySnapshot(), state: "asking", instance: "boot", requests: [asked] },
      presented: { "two/0": copy(drawing(false)), "two/1": copy(drawing(true)) },
      history: { cut: false, presentations: [row], items: [
        { at: NOW-2000, event: { type: "turnStarted", messages: [] } },
        { at: NOW-1000, model: "opus", event: text("words", "The timetable can sit in two places. Here is how each looks on a phone.") },
        { at: NOW, event: { type: "toolStarted", call: "tool", parent: null, name: "mcp__chord__present", kind: "mcp" } },
        { at: NOW, event: { type: "toolInput", call: "tool", parent: null, delta: null, truncated: false,
          input: { files: ["shots/0.svg", "shots/1.svg"], caption: row.caption } } },
        { at: NOW, event: finish("tool") },
      ] },
    } },
  });
  await page.goto("/");
  if (mode === "ask") {
    await expect(page.getByTestId("locked")).toBeVisible();
    await page.getByTestId("unlock").click();
  }
  const viewer = page.getByTestId("presentation-viewer");
  await expect(viewer).toBeVisible();
  if (mode !== "away") await expect(viewer.locator("img")).toBeVisible();
  return viewer;
}

const shots = process.env.CHORD_ASK_SHOTS;
for (const width of shots ? [320, 412] : [320]) for (const theme of shots ? ["light","dark"] : ["light"]) {
  const height = width === 320 ? 690 : 890;
  async function capture(page: Page, name: string) {
    if (shots) await page.screenshot({ scale: "css", path: `${shots}/${width}-${theme}-${name}.png` });
  }
  test(`presentation tap through unlock, fold, close, reopen and send ${width} ${theme}`, async ({page}) => {
    await page.setViewportSize({ width, height });
    const viewer = await tap(page, theme, "ask");
    const options = viewer.getByTestId("question-option");
    await expect(options.first()).toHaveAttribute("aria-checked","false");
    await expect(options.last()).toHaveAttribute("aria-checked","false");
    await expect(viewer.getByTestId("question-send")).toBeDisabled();
    await expect(options.first()).not.toHaveAttribute("aria-disabled","true");
    await capture(page,"opened");
    const toggle = viewer.getByTestId("sheet-toggle");
    await toggle.press("ArrowDown");
    await expect(options.first()).toBeHidden();
    await viewer.getByTestId("choose-file").last().click();
    await expect(viewer.getByText("2 of 2")).toBeVisible();
    await capture(page,"folded");
    await toggle.press("Enter");
    await viewer.getByTestId("media-close").click();
    await expect(page.getByTestId("conversation-ask")).toBeVisible();
    await page.getByTestId("presentation-card").click();
    const words = viewer.getByTestId("question-words");
    await words.fill("Below the map");
    await moveInsets(page, { top: 24, right: 0, bottom: 24, left: 0, keyboard: 300 });
    const send = viewer.getByTestId("question-send");
    await expect(send).toBeEnabled();
    await expect.poll(() => send.evaluate(el => el.getBoundingClientRect().bottom)).toBeLessThanOrEqual(height-300);
    expect((await viewer.locator(".stage").boundingBox())!.height).toBeGreaterThan(70);
    await expect(words).toBeInViewport({ratio: 0.95});
    await expect(viewer.getByTestId("focused-question")).toBeInViewport();
    await expect(viewer.getByTestId("question").locator(".ask")).toBeHidden();
    await capture(page,"keyboard");
    await send.click();
    await expect(viewer).toBeHidden();
    await moveInsets(page, { top: 24, right: 0, bottom: 24, left: 0, keyboard: 0 });
    await expect(page.getByTestId("composer")).toBeInViewport();
    await capture(page,"answered");
  });
  test(`presentation tap with closing words ${width} ${theme}`, async ({page}) => {
    await page.setViewportSize({ width, height });
    const viewer = await tap(page, theme, "plain");
    await expect(viewer.getByText(closing)).toBeVisible();
    await capture(page,"plain");
    const field = viewer.getByTestId("composer-field");
    await field.fill("Make the row stand out");
    await moveInsets(page, { top: 24, right: 0, bottom: 24, left: 0, keyboard: 300 });
    await expect.poll(() => field.evaluate(el => el.getBoundingClientRect().bottom)).toBeLessThanOrEqual(height-300);
    await capture(page,"plain-keyboard");
    await viewer.getByTestId("send").click();
    await expect(viewer).toBeHidden();
    await expect(page.getByText("Make the row stand out", { exact: true })).toBeVisible();
  });
  test(`presentation tap asleep, unseen then saved ${width} ${theme}`, async ({page}) => {
    await page.setViewportSize({ width, height });
    const viewer = await tap(page, theme, "away");
    await expect(viewer.getByText("Studio is asleep", { exact: true })).toBeVisible();
    await expect(viewer.getByTestId("question-words")).toBeVisible();
    await expect(viewer.getByTestId("question-decline")).toBeEnabled();
    await capture(page,"missing");
    await setSessions(page,list());
    await expect(viewer.locator("img")).toBeVisible();
    await expect(page.getByTestId("presentation-card")).toBeAttached();
    await setSessions(page,list(false));
    await viewer.getByTestId("media-close").click();
    await page.getByTestId("presentation-card").click();
    await expect(viewer.locator("img")).toBeVisible();
    await expect(viewer.getByText(/answer is sent when/)).toBeVisible();
    await viewer.getByTestId("question-option").last().click();
    await expect(viewer.getByTestId("question-send")).toBeEnabled();
    await capture(page,"saved");
    await viewer.getByTestId("question-send").click();
    await expect(page.getByTestId("answer-standing")).toContainText("waits for Studio");
  });
}

test("presentation tap after a remote answer leaves the file alone", async ({page}) => {
  const viewer = await tap(page, "light", "answered");
  await expect(page.getByTestId("presentation-card")).toBeAttached();
  await expect(viewer.getByTestId("presentation-sheet")).toHaveCount(0);
  await expect(viewer).toBeVisible();
});

test("presentation tap scrolls a long set of questions inside the sheet", async ({page}) => {
  await page.setViewportSize({ width: 320, height: 620 });
  const viewer = await tap(page, "light", "long");
  const options = viewer.getByTestId("question-option");
  await options.first().click();
  await options.last().click();
  await expect(viewer.getByTestId("question-send")).toBeEnabled();
  await expect(viewer.locator("img")).toBeInViewport();
  await viewer.getByTestId("question-decline").click();
  await expect(viewer).toBeHidden();
});

test("presentation tap can be answered before the first connection", async ({page}) => {
  const viewer = await tap(page, "light", "away");
  await viewer.getByTestId("question-words").fill("Keep both");
  await viewer.getByTestId("question-send").click();
  await expect(page.getByTestId("answer-standing")).toContainText("waits for Studio");
  expect((await heard(page)).mail.filter(m => m.ask === "seal")).toMatchObject([
    { answer: { request: "r", asked: "mark", instance: "boot" } },
  ]);
});

test("presentation tap keeps a draft while pulling the handle down and up", async ({ page }) => {
  await page.emulateMedia({reducedMotion:"reduce"});
  const viewer = await tap(page, "light", "ask");
  const handle = viewer.getByTestId("sheet-toggle");
  const words = viewer.getByTestId("question-words");
  await words.fill("Stack them");
  await expect(viewer.getByTestId("question").locator(".ask")).toBeHidden();
  for (const distance of [42, -42]) {
    const box = (await handle.boundingBox())!;
    await page.mouse.move(box.x + box.width/2, box.y + 8);
    await page.mouse.down();
    await page.mouse.move(box.x + box.width/2, box.y + 8 + distance);
    await expect.poll(async () => Math.sign(distance)*((await handle.boundingBox())!.y-box.y)).toBeGreaterThan(20);
    await page.mouse.up();
    await expect(handle).toHaveAttribute("aria-expanded", String(distance < 0));
  }
  await expect(words).toHaveValue("Stack them");
});

test("a leading diagram and the reading position survive image delivery, zoom and reconnect", async ({page}) => {
  await open(page);
  const doc = "\x60\x60\x60mermaid\n"+code+"\n\x60\x60\x60\n\n# Once\n\n![Map](map.svg)\n\n"+"Paragraph.\n\n".repeat(90);
  await setConversation(page,"ferry",{ snapshot:null, history:null, media:rows, holdResource:"map.svg",
    presented:{"doc/0":copy(doc,"text/markdown"),"doc/0/map.svg":copy(drawing(false))} });
  await media(page);
  await page.getByTestId("media-row").nth(1).click();
  const article = page.getByTestId("presented-document");
  const diagram = article.getByTestId("presented-diagram");
  await expect(diagram).toBeVisible();
  await expect.poll(async () => (await heard(page)).calls.some(c => c.params.path === "map.svg")).toBeTruthy();
  await page.evaluate(() => window.dispatchEvent(new Event("release-resource")));
  const map = article.getByAltText("Map");
  await expect(map).toBeVisible();
  await expect(article.locator("h1")).toHaveCount(1);
  await expect(diagram).toBeVisible();
  for (const target of [diagram,map]) {
    await target.scrollIntoViewIfNeeded();
    const before = await article.evaluate(node => node.scrollTop);
    await target.click();
    await expect(page.getByTestId("presentation-viewer").last().locator("[data-zoom] img")).toBeVisible();
    await page.goBack();
    await expect(page.getByTestId("presentation-viewer")).toHaveCount(1);
    expect(await article.evaluate(node => node.scrollTop)).toBe(before);
  }
  const end = await article.evaluate(node => { node.scrollTop = node.scrollHeight; return node.scrollTop; });
  const image = await map.elementHandle();
  await setSessions(page,list(false));
  await expect(page.getByTestId("presentation-viewer")).toHaveCount(1);
  await setSessions(page,list());
  await expect.poll(async () => (await heard(page)).calls.filter(c => c.params.path === "map.svg").length).toBeGreaterThan(1);
  expect(await image!.evaluate(node => node.isConnected)).toBeTruthy();
  expect(await article.evaluate(node => node.scrollTop)).toBe(end);
});

test("touch paging follows the finger on Markdown and diagrams, pinch stays on the diagram", async ({page,browserName}) => {
  test.skip(browserName !== "chromium");
  await open(page);
  const mixed = { ...rows[1], files:[rows[1].files[0],{...rows[2].files[0],index:1}, {...rows[0].files[0],index:2}] };
  await setConversation(page,"ferry",{snapshot:null,history:null,media:[mixed,rows[0],...rows.slice(2)],
    presented:{"doc/0":copy("# Document","text/markdown"),"doc/1":copy(code,"text/vnd.mermaid"),"doc/2":copy(drawing(true))}});
  await media(page);
  await page.getByTestId("media-row").first().click();
  const viewer = page.getByTestId("presentation-viewer");
  const pager = viewer.locator(".page");
  await pager.evaluate(node => {
    const animate = node.animate.bind(node);
    node.animate = (...args) => {
      node.dataset.settles = String(Number(node.dataset.settles ?? 0) + 1);
      return animate(...args);
    };
  });
  const cdp = await page.context().newCDPSession(page);
  const touch = (type:"touchStart"|"touchMove"|"touchEnd", ...xs:number[]) =>
    cdp.send("Input.dispatchTouchEvent",{type,touchPoints:xs.map(x=>({x,y:310}))});
  await expect(viewer.getByTestId("presented-document")).toBeVisible();
  for (const n of [2,3]) {
    if (n === 3) {
      await expect(viewer.locator("[data-zoom] img")).toBeVisible();
      await page.emulateMedia({ reducedMotion:"reduce" });
    }
    await touch("touchStart",310);
    await touch("touchMove",150);
    await expect.poll(async () => (await viewer.locator(".page").boundingBox())!.x).toBeLessThan(-80);
    await touch("touchEnd");
    await expect(viewer.getByText(n+" of 3")).toBeVisible();
    // Only the first swipe animates. The second uses reduced motion.
    await expect(pager).toHaveAttribute("data-settles","1");
    await expect.poll(async () => (await viewer.locator(".page").boundingBox())!.x).toBe(0);
  }
  await viewer.getByTestId("choose-file").nth(1).click();
  const picture = viewer.locator("[data-zoom] img");
  await expect(picture).toBeVisible();
  await touch("touchStart",175,235);
  await touch("touchMove",90,320);
  await touch("touchEnd");
  await expect.poll(async () => (await picture.boundingBox())!.width).toBeGreaterThan(600);
  await touch("touchStart",300);
  await touch("touchMove",100);
  await touch("touchEnd");
  await expect(viewer.getByText("2 of 3")).toBeVisible();
});

test("Media dates older rows, expands the caption and returns focus through both screens", async ({page}) => {
  await open(page);
  const card = page.getByTestId("presentation-card");
  await card.press("Enter");
  await page.keyboard.press("Escape");
  await expect(card).toBeFocused();
  const day = new Date(2020,1,7);
  const caption = "Full description ".repeat(18);
  await setConversation(page,"ferry",{snapshot:null,history:null,media:[{...rows[0],caption,at:+day},...rows.slice(1)]});
  await media(page);
  const row = page.getByTestId("media-row").first();
  await expect(row.locator("small")).toContainText(day.toLocaleString([], {month:"short",day:"numeric"}));
  await row.press("Enter");
  const title = page.getByTestId("presentation-viewer").locator("header b");
  await title.click();
  expect((await title.boundingBox())!.height).toBeGreaterThan(48);
  await page.keyboard.press("Escape");
  await expect(row).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("top-menu")).toBeFocused();
});

test("unreachable presentations distinguish the phone from the computer",async ({page})=>{
  await open(page);
  await setSessions(page,{...list(false),relay:{state:"waiting"}});
  await page.getByTestId("presentation-card").click();
  const viewer = page.getByTestId("presentation-viewer");
  await expect(viewer).toContainText("This phone is offline.");
  for (const [state,reason] of [["looking","Looking for Studio"],["offline","Studio is offline"],["closed","doesn't let other machines"]] as const) {
    await setSessions(page,{...list(false),machines:[machine(STUDIO,"Studio",{state,follows:"synced",phonePresentations:true})]});
    await expect(viewer).toContainText(reason);
  }
});

test("deep Markdown opens as plain text",async ({page})=>{
  await open(page,"modern","light",true,">".repeat(20000)+" bottom");
  await media(page);
  await page.getByTestId("media-row").nth(1).click();
  await expect(page.getByTestId("presented-document").locator("pre")).toContainText("bottom");
});

test("local headings scroll and email links use the system opener",async ({page})=>{
  await open(page,"modern","light",true,"[Mail](mailto:a@example.com) [Contents](#the-end)\n\n"+"Words.\n\n".repeat(100)+"# The End");
  await media(page);
  await page.getByTestId("media-row").nth(1).click();
  const article = page.getByTestId("presented-document");
  await article.getByText("Mail").click();
  await expect.poll(async () => (await heard(page)).opened).toContain("mailto:a@example.com");
  await article.getByText("Contents").click();
  await expect(article.locator("h1")).toBeInViewport();
});

test("opening a row pauses pending previews and takes the next read", async ({page}) => {
  await open(page);
  await expect(page.getByTestId("presentation-card").locator("img")).toHaveCount(2);
  const pictures = rows.map((row,i) => ({...row,id:"large"+i,files:[{...rows[0].files[0],size:2_000_000}]}));
  await setConversation(page,"ferry",{snapshot:null,history:null,media:pictures,holdPreview:true,
    presented:Object.fromEntries(pictures.map(row=>[row.id+"/0",copy(drawing(true))]))});
  await media(page);
  const reads = async () => (await heard(page)).calls.filter(c=>String(c.params.id).startsWith("large"));
  await expect.poll(async () => (await reads()).length).toBe(1);
  await page.getByTestId("media-row").nth(2).click();
  await expect(page.getByTestId("presentation-viewer")).toBeVisible();
  await page.evaluate(()=>window.dispatchEvent(new Event("release-preview")));
  await expect(page.getByTestId("presentation-viewer").locator("img")).toBeVisible();
  const calls = await reads();
  expect(calls).toHaveLength(2);
  expect(calls[0].params.preview).toBe(true);
  expect(calls[1].params.id).toBe("large2");
  expect(calls[1].params.preview).toBeUndefined();
});

test("the dock keeps the answer and names what is away", async ({page}) => {
  await page.setViewportSize({width:320,height:690});
  const viewer = await tap(page,"light","away");
  await page.evaluate(() => document.documentElement.style.setProperty("--text-size","135%"));
  await drawTextSize(page);
  const sheet = viewer.getByTestId("presentation-sheet");
  const words = sheet.getByTestId("question-words");
  await words.fill("Stack them");
  await setSessions(page,{...list(false),relay:{state:"waiting"}});
  await expect(sheet).toContainText("This phone is offline.");
  for (const [state,follows,reason] of [
    ["looking","synced","Looking for Studio"],
    ["offline","synced","Studio is offline."],
    ["closed","synced","doesn't let other machines"],
    ["online","connecting","is online but isn’t answering"],
    ["app_update","synced","This app is too old"],
    ["online","update","Chord on Studio is too old"],
  ] as const) {
    await setSessions(page,{...list(false),machines:[machine(STUDIO,"Studio",{state,follows,phonePresentations:true})]});
    await expect(sheet).toContainText(reason);
    await expect(viewer).not.toContainText("asleep");
    await expect(words).toHaveValue("Stack them");
    await expect(sheet.getByTestId("question-send")).toBeInViewport();
    await expect(viewer.getByRole("status").first()).toBeInViewport();
  }
  await setSessions(page,list());
  await expect(viewer.locator("img")).toBeVisible();
  await expect(sheet).not.toContainText("too old");
  await expect(words).toHaveValue("Stack them");
});

test("swiping the file and pulling the sheet use independent touch gestures", async ({page,browserName}) => {
  test.skip(browserName !== "chromium");
  const viewer = await tap(page,"light","ask");
  const handle = viewer.getByTestId("sheet-toggle");
  const cdp = await page.context().newCDPSession(page);
  const touch = (type:"touchStart"|"touchMove"|"touchEnd", x = 0, y = 0) =>
    cdp.send("Input.dispatchTouchEvent",{type,touchPoints:type === "touchEnd" ? [] : [{x,y}]});
  await touch("touchStart",300,180);
  await touch("touchMove",110,180);
  await expect.poll(async () => (await viewer.locator(".page").boundingBox())!.x).toBeLessThan(-80);
  await touch("touchEnd");
  await expect(viewer.getByText("2 of 2")).toBeVisible();
  for (const delta of [64,-64]) {
    const box = (await handle.boundingBox())!;
    await touch("touchStart",160,box.y+10);
    await touch("touchMove",160,box.y+10+delta);
    await touch("touchEnd");
    await expect(handle).toHaveAttribute("aria-expanded",String(delta < 0));
    await expect.poll(() => viewer.getByTestId("presentation-sheet").evaluate(el => el.getAnimations().length)).toBe(0);
    await expect(viewer.getByText("2 of 2")).toBeVisible();
  }
});

test("a plain reply keeps its draft while the computer and phone change state", async ({page}) => {
  const viewer = await tap(page,"dark","plain");
  const sheet = viewer.getByTestId("presentation-sheet");
  const field = sheet.getByTestId("composer-field");
  await field.fill("Make the row stand out");
  await setSessions(page,list(false));
  await expect(sheet).toContainText("Studio is asleep.");
  await setSessions(page,{...list(false),relay:{state:"waiting"}});
  await expect(sheet).toContainText("This phone is offline.");
  await expect(sheet).not.toContainText("asleep");
  await expect(field).toHaveValue("Make the row stand out");
});

async function finishedTap(page: Page, words: string, preview?: string, fail = false, terminal = false) {
  const sessions = list();
  sessions.sessions[0].terminal = terminal;
  await installFakePhone(page, { sessions, mail:"waiting",
    resolutions:[{ machine: STUDIO, token:"ferry", title:"Ferry timetable", project:"harbor-map", name:"Studio",
      request:null, presentation:{ id:"two", closing:preview } }],
    conversations:{ ferry:{ snapshot:relaySnapshot(false), mediaError:fail, presented:{"two/0":copy(drawing(false))},
      history:{cut:false, presentations:fail ? [] : [rows[0]], items:[
        {at:NOW-2000,event:{type:"turnStarted",messages:[]}},
        {at:NOW-1000,model:"opus",event:text("words",words)}, {at:NOW,event:end()}
      ]} } } });
  await page.goto("/");
  return page.getByTestId("presentation-viewer");
}

for (const preview of [undefined, "…Which?"]) test("finished notice restores full words with preview " + preview, async ({page}) => {
  const words = "Beginning " + "時".repeat(3000) + " Which?";
  const viewer = await finishedTap(page, words, preview);
  await expect(viewer.locator(".closing")).toHaveText(words);
});

test("finished notice renders Markdown and folds to plain words", async ({page}) => {
  const words = "Choose **two layouts** from [here](https://example.com).";
  const viewer = await finishedTap(page, words, words);
  await expect(viewer.locator(".closing strong")).toHaveText("two layouts");
  const handle = viewer.getByTestId("sheet-toggle");
  await handle.click();
  await expect(handle).toHaveAccessibleName(/Answer.*Choose two layouts from here/);
});

test("finished notice does not ask again on reopening after a reply", async ({page}) => {
  const viewer = await tap(page,"light","plain");
  await viewer.getByTestId("composer-field").fill("Below");
  await viewer.getByTestId("send").click();
  await page.getByTestId("presentation-card").click();
  await expect(viewer).toBeVisible();
  await expect(viewer.getByTestId("presentation-sheet")).toHaveCount(0);
});

test("finished notice retires the sheet on a desktop reply or new turn", async ({page}) => {
  const viewer = await tap(page,"light","plain");
  await expect(viewer.getByTestId("presentation-sheet")).toBeVisible();
  await tellEvent(page,{type:"message",message:"desk",state:"sent",error:null,text:"Answered at the desk",images:[]});
  await expect(viewer.getByTestId("presentation-sheet")).toHaveCount(0);
  await tellEvent(page,{type:"turnStarted",messages:["desk"]});
  await expect(viewer.getByTestId("presentation-sheet")).toHaveCount(0);
  await expect(viewer.getByTestId("stop")).toHaveCount(0);
  await expect(viewer).toBeVisible();
});

test("finished notice in a terminal has a way back", async ({page}) => {
  await finishedTap(page,closing,closing,false,true);
  await expect(page.getByTestId("conversation-terminal")).toBeVisible();
  await expect(page.getByTestId("back")).toBeVisible();
});

test("finished notice retries a failed card read in place", async ({page}) => {
  const viewer = await finishedTap(page,closing,undefined,true);
  const retry = viewer.getByText("Try again");
  await expect(retry).toBeVisible();
  await setConversation(page,"ferry",{snapshot:null,history:{cut:false,items:[],presentations:[rows[0]]},presented:{"two/0":copy(drawing(false))}});
  await retry.click();
  await expect(viewer.locator("img")).toBeVisible();
});

test("finished notice keeps Close clear at large text sizes", async ({page}) => {
  await page.setViewportSize({width:320,height:690});
  const viewer = await tap(page,"light","plain");
  await page.evaluate(() => document.documentElement.style.setProperty("--text-size","135%"));
  await drawTextSize(page);
  const title = (await viewer.locator(".caption b").boundingBox())!;
  const close = (await viewer.getByTestId("media-close").boundingBox())!;
  expect(title.x).toBeGreaterThanOrEqual(close.x+close.width);
  expect(title.x+title.width).toBeLessThanOrEqual((await viewer.getByText("1 of 2").boundingBox())!.x);
});

test("a question tap survives a partial list and preserves the earlier read mark", async ({page}) => {
  const sessions = list();
  Object.assign(sessions.sessions[0],{unread:true,lastTurn:NOW-5000});
  const viewer = await tap(page,"light","ask",sessions);
  const field = viewer.getByTestId("question-words");
  await field.fill("Keep this");
  expect((await heard(page)).calls.filter(c=>c.method==="sessions_held_read")).toHaveLength(0);
  await setSessions(page,{...sessions,sessions:[]});
  await setSessions(page,sessions);
  await expect(field).toHaveValue("Keep this");
  await setSessions(page,{...sessions,sessions:[]});
  await expect(page.getByTestId("conversation-gone")).toBeVisible({timeout:10000});
  await expect(viewer).toBeHidden();
});

test("the active question and its whole field fit above the keyboard at double text size", async ({page}) => {
  await page.setViewportSize({width:320,height:568});
  const viewer = await tap(page,"light","long");
  await page.evaluate(() => document.documentElement.style.setProperty("--text-size","200%"));
  await drawTextSize(page);
  const field = viewer.getByTestId("question-words").first();
  await field.fill("Stack them");
  await moveInsets(page,{top:24,right:0,left:0,bottom:24,keyboard:260});
  await expect(viewer.getByTestId("focused-question")).toHaveText("Which layout should I build?");
  await expect(field).toBeInViewport({ratio:0.99});
  await expect.poll(async () => field.evaluate(el => el.getBoundingClientRect().bottom)).toBeLessThanOrEqual(308);
});
