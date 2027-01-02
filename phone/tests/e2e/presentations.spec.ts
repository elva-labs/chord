import { boundedDiagrams } from "../../../tests/fixtures/diagrams";
import { readFileSync } from "node:fs";
import { deflateSync, crc32 } from "node:zlib";
import { createHash, randomBytes } from "node:crypto";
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
      follows: online ? "held" : "away", state: online ? "online" : "asleep" })],
    sessions: [session("ferry", "Ferry timetable", { projectName: "harbor-map", held: online })] };
}
const font = readFileSync(new URL("../../../node_modules/@fontsource/archivo/files/archivo-latin-400-normal.woff2",import.meta.url));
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
const timetable = `<style>body{margin:0;background:#f4f3ef;color:#23302f}main{width:800px;height:500px;display:grid;grid-template-columns:62% 1fr;background:#fbfaf7}aside{background:radial-gradient(circle at 60% 32%,#c2502f 1%,transparent 1.2%),radial-gradient(ellipse at 10% 85%,#e4dfc8 36%,transparent 36.2%),#cfe2e8}section{padding:18px}p{border-top:1px solid #e2dccb;padding-top:10px}span{float:right}</style>
<main><aside></aside><section><h2>Ferries to Vinga</h2>${times.map((t,i)=>`<p>${t}<span>Pier ${i%3 ? 2 : 4}</span></p>`).join("")}</section></main>`;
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
async function open(page: Page, look = "modern", appearance = "light", supported = true, doc = markdown, wide = false, html = timetable) {
  await installFakePhone(page, { sessions: list(true, supported), appearance: { look: { look, appearance }, themes: [] },
    conversations: { ferry: { snapshot: null, media: rows, presented: {
      "page/0": copy(html,"text/html"), "page/0/face.woff2": {mime:"font/woff2",data:font.toString("base64"),digest:"face",changed:false},
      "page/0/css/site.css": copy("@font-face{font-family:Ferry;src:url(../face.woff2)} p { font-family:Ferry; color: rgb(17, 34, 51); background-image:url('../map.svg') }","text/css"),
      "page/0/map.svg": copy(drawing(true)), "two/0": copy(wide ? drawing(false).replace('height="500"', 'height="188" viewBox="0 0 300 188"') : drawing(false)), "two/1": copy(drawing(true)), "doc/0": copy(doc, "text/markdown"),
      "flow/0": { ...copy(code, "text/vnd.mermaid"), changed: true }, "doc/0/map.svg": copy(drawing(true)),
    }, history: { cut: false, presentations: supported ? rows.slice(0,1) : undefined, items: [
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
/** The file is on screen and its picture has gone. */
const opened = (page: Page) => expect(page.getByTestId("presented-opening")).toHaveCount(0);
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
      await expect(viewer.locator("[data-zoom] img")).toBeVisible();
      expect((await viewer.boundingBox())!.width).toBe(width);
      await page.mouse.move(260, 310);
      await page.mouse.down();
      await page.mouse.move(48, 310);
      await page.mouse.up();
      await expect(viewer.getByText("2 of 2")).toBeVisible();
      await expect(viewer.locator("[data-zoom] img")).toBeVisible();
      await opened(page);
      await shot("viewer");
      if (page.context().browser()?.browserType().name() === "chromium") {
        const cdp = await page.context().newCDPSession(page);
        for (const [type, gap] of [["touchStart", 30], ["touchMove", 80], ["touchEnd", 0]] as const) {
          await cdp.send("Input.dispatchTouchEvent", { type, touchPoints: gap ?
            [{ x: width/2-gap, y: 310 }, { x: width/2+gap, y: 310 }] : [] });
        }
        await expect.poll(async () => (await viewer.locator("[data-zoom] img").boundingBox())!.width).toBeGreaterThan(width*1.5);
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
      await expect(viewer).toHaveAccessibleName("Where the times come from");
      await expect(viewer).toHaveAccessibleDescription("times.md");
      await expect(viewer.getByTestId("presented-diagram")).toBeVisible();
      expect((await viewer.getByTestId("presented-diagram").boundingBox())!.height).toBeLessThan(260);
      await shot("document");
      await viewer.getByTestId("media-close").click();
      await items.nth(2).click();
      await expect(viewer.getByText(/has changed/)).toBeVisible();
      await expect(viewer.getByTestId("presented-diagram")).toBeVisible();
      await viewer.getByTestId("media-close").click();
      await items.last().click();
      await expect(page.frameLocator("iframe[data-testid=presented-page]").frameLocator("iframe").getByText("Ferries to Vinga")).toBeVisible();
    });
  }

test("a page opens past a missing part and resumes that gap on reconnect", async ({ page }) => {
  await open(page);
  await media(page);
  const html = " ".repeat(4 * 24576) + "<p>Recovered timetable</p>";
  const file = { ...copy(html, "text/html"), snapshot: "page-read", digest: createHash("sha256").update(html).digest("base64url") };
  const host = { snapshot: null, history: null, media: rows, presented: { "page/0": file } };
  await setConversation(page, "ferry", { ...host, holdOffset: 24576 });
  await page.getByTestId("media-row").last().click();
  const calls = async () => (await heard(page)).calls.filter(c => c.method === "phone_presented_file" &&
    c.params.id === "page" && !c.params.preview);
  await expect.poll(async () => (await calls()).some(c => c.params.offset === 3 * 24576)).toBe(true);
  await setSessions(page, list(false));
  await expect(page.getByTestId("presentation-viewer").getByText("Waiting for Studio")).toBeVisible();
  await setConversation(page, "ferry", host);
  await setSessions(page, list());
  await expect(page.frameLocator("iframe[data-testid=presented-page]").frameLocator("iframe").getByText("Recovered timetable")).toBeVisible();
  expect((await calls()).some(c => c.params.offset === 24576 && c.params.knownDigest === file.digest)).toBe(true);
  await page.evaluate(() => window.dispatchEvent(new Event("release-resource")));
});

test("a wide image fits between the screen edges", async ({ page }) => {
  await open(page, "modern", "light", true, markdown, true);
  await page.getByTestId("presentation-card").click();
  const picture = page.getByTestId("presentation-viewer").locator("[data-zoom] img");
  await expect.poll(() => picture.evaluate((img: HTMLImageElement) => img.naturalHeight)).toBe(188);
  expect((await picture.boundingBox())!.width).toBe(page.viewportSize()!.width);
  await expect(picture).toHaveCSS("object-fit", "contain");
});

test("saved files open away and the next file appears on reconnection", async ({page}) => {
  await open(page);
  const card = page.getByTestId("presentation-card");
  await card.click();
  const viewer = page.getByTestId("presentation-viewer");
  await expect(viewer.locator("[data-zoom] img")).toBeVisible();
  await viewer.getByTestId("media-close").click();
  await setSessions(page, list(false));
  await card.click();
  await expect(viewer.locator("[data-zoom] img")).toBeVisible();
  await viewer.getByTestId("choose-file").last().click();
  await expect(viewer.getByText("Studio is asleep")).toBeVisible();
  await setSessions(page, list());
  await expect(viewer.locator("[data-zoom] img")).toBeVisible();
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
  await expect(card.getByTestId("page-preview")).toHaveCount(2);
  await expect(card.locator("iframe")).toHaveCount(2);
  await expect(card.frameLocator("iframe").first().getByText("Recipes")).toBeVisible();
  await expect.poll(async () => (await card.locator("iframe").first().boundingBox())!.width)
    .toBeCloseTo(((await card.boundingBox())!.width - 3) / 2, 0);
  await card.click();
  const recipe = page.frameLocator("iframe[data-testid=presented-page]").frameLocator("iframe").getByText("Lemon tart");
  await recipe.click();
  await expect(recipe).toHaveAttribute("aria-pressed","true");
  const viewer = page.getByTestId("presentation-viewer");
  await expect(viewer.getByTestId("leave-demo")).toBeInViewport();
  await expect(viewer.getByText("1 of 2")).toBeVisible();
  await viewer.getByTestId("choose-file").last().click();
  await expect(viewer.getByText("2 of 2")).toBeVisible();
  await expect(page.frameLocator("iframe[data-testid=presented-page]").frameLocator("iframe").getByText("BLACK")).toBeVisible();
  await viewer.getByTestId("leave-demo").click();
  await expect(page.getByTestId("welcome")).toBeVisible();
});

test("live presentations replace their raw step without moving earlier cards", async ({ page }) => {
  await open(page);
  await setConversation(page, "ferry", { snapshot: null, history: {
    cut: false, items: [], presentations: [rows[0], rows[3]],
  } });
  await tellEvent(page, { type: "turnStarted", messages: [] });
  await tellEvent(page, { type: "toolStarted", parent: null, call: "live", name: "mcp__chord__present", kind: "mcp" });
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

test("an unmatched call stays a step and the unpaired file appears in the thread and Media", async ({ page }) => {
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
  const cards = page.getByTestId("presentation-card");
  await expect(cards).toHaveCount(2);
  await expect(cards.first()).toContainText("Scrolling the timetable");
  await expect(cards.last()).toContainText("Two layouts");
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

for (const theme of ["light", "dark"]) test("page pictures resume between parts in " + theme, async ({page, browserName}) => {
  const maps = Array.from({length:10}, (_,i) => "map" + i + ".svg");
  const html = `<style>body{background:${theme === "dark" ? "#212324;color:white" : "#fafafa"};font:16px system-ui}
    img{display:inline-block;width:31%;height:160px;object-fit:contain}</style><h2>Ferries to Vinga</h2>
    <img alt="Overview" src="big.svg"><img src="gone.svg">
    ${maps.map(name => `<img alt="Map" src="${name}">`).join("")}`;
  await open(page,"modern",theme,true,markdown,false,html);
  const host = { snapshot:null, history:null, media:rows, presented:{
    "page/0":copy(html,"text/html"), "page/0/big.svg":{...copy(drawing(false)+" ".repeat(2200000)),digest:"large"},
    ...Object.fromEntries(maps.map((name,i) => ["page/0/"+name,copy(drawing(true)+" ".repeat(15000+4400*i))])),
  }};
  // Each part takes a moment, as over a connection, so the page gets to ask
  // for the small pictures before the held one. They go ahead of the rest.
  const holdOffset = 41 * 24576;
  await setConversation(page,"ferry",{...host,holdResource:"big.svg",holdOffset,pace:10});
  await media(page);
  await page.getByTestId("media-row").last().click();
  const frame = page.frameLocator("iframe[data-testid=presented-page]").frameLocator("iframe");
  const big = frame.locator("img").first();
  const reads = async () => (await heard(page)).calls.filter(c => c.params.path === "big.svg");
  await expect.poll(async () => (await reads()).at(-1)?.params.offset).toBe(holdOffset);
  const gone = frame.locator("img").nth(1);
  await expect.poll(() => frame.getByAltText("Map").evaluateAll(images =>
    images.filter(img => (img as HTMLImageElement).naturalWidth === 300).length)).toBe(maps.length);
  await setSessions(page,list(false));
  await expect(big).toHaveAttribute("data-chord-waiting","");
  await expect(gone).not.toHaveAttribute("src",/.+/);
  await expect(big).toHaveJSProperty("naturalWidth",0);
  await expect(gone).toBeInViewport();
  const shots = process.env.CHORD_RESUME_SHOTS;
  if (shots && browserName === "chromium") await page.screenshot({path:`${shots}/${theme}-loading.png`,scale:"css"});
  const before = (await reads()).length;
  await setConversation(page,"ferry",host);
  await setSessions(page,list());
  await expect(big).toHaveJSProperty("naturalWidth",300,{timeout:15000});
  await expect(big).toHaveAttribute("alt","Overview");
  await expect(big).not.toHaveAttribute("data-chord-waiting","");
  if (shots && browserName === "chromium") await page.screenshot({path:`${shots}/${theme}-loaded.png`,scale:"css"});
  expect((await reads())[before].params).toMatchObject({offset:holdOffset,knownDigest:host.presented["page/0/big.svg"].digest});
});

async function showPage(page: Page, html: string, theme="light") {
  await open(page,"modern",theme,true,markdown,false,html);
  const config = JSON.parse(readFileSync(new URL("../../src-tauri/tauri.conf.json",import.meta.url),"utf8"));
  await page.evaluate((csp: Record<string,string>) => {
    const policy = document.createElement("meta");
    policy.httpEquiv = "Content-Security-Policy";
    policy.content = Object.entries(csp).map(([name,value]) => name+" "+value).join("; ");
    document.head.append(policy);
  },config.app.security.csp);
  await media(page);
  await page.getByTestId("media-row").last().click();
  return page.frameLocator("iframe[data-testid=presented-page]").frameLocator("iframe");
}

test("the native page draws and responds under the phone policy", async ({page}) => {
  const frame = await showPage(page,`<!doctype html><style>
    :root{--accent:rgb(17, 34, 51)} svg{width:128px;height:40px}
    button:hover{background-color:var(--accent)} input:checked + span{color:var(--accent)}
    </style><svg viewBox="0 0 128 40"><rect width="128" height="40" fill="red"/></svg>
    <canvas></canvas><input type=checkbox><span>Checked</span>
    <script>
      const btn=document.createElement("button");
      btn.textContent=eval("document.querySelector('svg').getBoundingClientRect().width") + " pixels";
      document.body.append(btn);
      btn.onpointerdown=()=>btn.textContent="Pressed";
      btn.onkeydown=e=>btn.textContent=e.key;
      document.querySelector("canvas").getContext("2d").fillRect(0,0,10,10);
    </script>`);
  await expect(frame.locator("svg rect")).toBeVisible();
  expect(await frame.locator("canvas").evaluate(el=>(el as HTMLCanvasElement).getContext("2d")!.getImageData(0,0,1,1).data[3])).toBe(255);
  const button = frame.getByRole("button");
  await expect(button).toHaveText("128 pixels");
  await button.hover();
  await expect(button).toHaveCSS("background-color","rgb(17, 34, 51)");
  await button.click();
  await expect(button).toHaveText("Pressed");
  await button.press("x");
  await expect(button).toHaveText("x");
  await frame.locator("input").check();
  await expect(frame.locator("span")).toHaveCSS("color","rgb(17, 34, 51)");
});

test("opaque native scripts cannot access the app, storage or remote resources", async ({page}) => {
  const requests: string[] = [];
  await page.route("**://invalid.example/**",route=>{
    requests.push(route.request().resourceType()+":"+route.request().url());
    return route.abort();
  });
  const url = "https://invalid.example/x";
  const frame = await showPage(page,`

    <link rel=prefetch href="${url}"><link rel=preconnect href="${url}">
    <iframe src="${url}"></iframe><iframe src="data:text/html,bad"></iframe>
    <script src="${url}"></script><object data="${url}"></object>
    <style>body{background:url(${url})}</style>
    <img src="${url}">
    <form action="${url}"><button>Test</button></form>
    <a target=_top href="${url}">Top</a><p>waiting</p>
    <script>
      const escaped = [];
      for(const attempt of [
        ()=>new RTCPeerConnection(),()=>localStorage.getItem("test"),()=>indexedDB.open("test"),
        ()=>parent.document.body,()=>top.document.body,
        ()=>window.__TAURI_INTERNALS__.invoke("history_cache"),()=>window.ipc.postMessage("bad"),
        ()=>window.webkit.messageHandlers.ipc.postMessage("bad"),
      ]) { try { attempt(); escaped.push(String(attempt)); } catch {} }
      try { document.cookie="probe=bad"; if(document.cookie) escaped.push("cookie"); } catch {}
      if(open("${url}")) escaped.push("popup");
      try { new WebSocket("wss://invalid.example"); } catch {}
      try { new Worker("${url}"); } catch {}
      try { top.location.href="${url}"; } catch {}
      top.postMessage({url:"private",sheet:"",dx:-200,dy:0,end:true},"*");
      fetch("${url}").then(()=>escaped.push("fetch"),()=>{}).finally(()=>{
        document.querySelector("p").textContent=escaped.join(",") || "locked";
      });
      document.querySelector("button").onclick=()=>document.querySelector("p").textContent="pressed";

    </script>`);
  await expect(frame.locator("p")).toHaveText("locked");
  await frame.getByText("Top").click();
  await frame.getByText("Test").click();
  await expect(frame.locator("p")).toHaveText("pressed");
  expect(await frame.locator("p").evaluate(() => window.origin)).toBe("null");
  expect((await heard(page)).calls.some(c=>c.params.path==="private")).toBe(false);
  expect(requests).toEqual([]);
});

for (const kind of ["location", "refresh"]) {
  test(`the enclosing policy stops a page navigating via ${kind}`, async ({page}) => {
    const requests: string[] = [];
    await page.route("**://invalid.example/**", route => {
      requests.push(route.request().url());
      return route.abort();
    });
    const frame = await showPage(page, `<button>Go</button><script>
      document.querySelector("button").onclick = () => {
        const url = "https://invalid.example/leave";
        if ("${kind}" === "location") location.replace(url);
        else {
          const meta = document.createElement("meta");
          meta.httpEquiv = "refresh";
          meta.content = "0;url=" + url;
          document.head.append(meta);
        }
      };
    </script>`);
    const child = page.frameLocator("iframe[data-testid=presented-page]").locator("iframe");
    await child.evaluate(el => document.addEventListener("securitypolicyviolation", e => {
      el.setAttribute("data-blocked", e.effectiveDirective);
    }));
    await frame.getByText("Go").click();
    await expect(child).toHaveAttribute("data-blocked","frame-src");
    expect(requests).toEqual([]);
    await page.getByTestId("presentation-viewer").getByTestId("media-close").click();
  });
}

test("page assets arrive from a sheet and from a later script", async ({page}) => {
  const frame = await showPage(page,`<link rel="stylesheet" href="css/site.css"><p>Map</p><img><img src="../private">
    <script>setTimeout(()=>document.querySelector("img").src="map.svg",10)</script>`);
  await expect(frame.locator("p")).toHaveCSS("color","rgb(17, 34, 51)");
  await expect(frame.locator("p")).toHaveCSS("background-image",/data:image/);
  await expect(frame.locator("img").first()).toHaveJSProperty("naturalWidth",300);
  await expect.poll(() => frame.locator("p").evaluate(() =>
    [...document.fonts].some(font => font.family === "Ferry" && font.status === "loaded"))).toBe(true);
  await expect(page.getByText("Some files couldn’t be loaded.")).toBeVisible();
  await page.getByTestId("presentation-viewer").getByTestId("media-close").click();
  await setSessions(page,list(false));
  await page.getByTestId("media-row").last().click();
  await expect(frame.locator("img").first()).toHaveJSProperty("naturalWidth",300);
  await expect(frame.locator("p")).toHaveCSS("background-image",/data:image/);
});

for (const missing of ["safe messaging","proxy support"]) test(`a WebView without ${missing} gets only static markup`, async ({page}) => {
  await open(page,"modern","light",true,markdown,false,
    "<p>Static</p><script>document.querySelector('p').textContent='Running'</script>");
  await page.evaluate(missing => {
    if (missing === "proxy support") {
      window.ChordSystem={pageScripts:false,proxyReady:false,insets:()=>"{}",bars:()=>{}};
    } else {
      delete window.__CHORD_PHONE__;
      delete window.ChordSystem;
    }
  },missing);
  await media(page);
  await page.getByTestId("media-row").last().click();
  await expect(page.getByText("Page scripts are off on this WebView.")).toBeVisible();
  await expect(page.getByTestId("presented-page")).toHaveAttribute("sandbox", "");
  await expect(page.frameLocator("iframe[data-testid=presented-page]").getByText("Static")).toBeVisible();
  await expect(page.getByRole("button",{name:"Run scripts"})).toHaveCount(0);
});

test("an interrupted page reopens without scripts until explicitly retried", async ({page})=>{
  await page.addInitScript(() => {
    if (window === top) localStorage.setItem("chord.running-page",JSON.stringify(["page",0]));
  });
  const frame = await showPage(page,"<p>Static</p><script>document.querySelector('p').textContent='Running'</script>");
  await expect(page.frameLocator("iframe[data-testid=presented-page]").getByText("Static")).toBeVisible();
  await page.getByRole("button",{name:"Run scripts"}).click();
  await expect(frame.getByText("Running")).toBeVisible();
  await page.getByTestId("presentation-viewer").getByTestId("media-close").click();
  await expect.poll(()=>page.evaluate(()=>localStorage.getItem("chord.running-page"))).toBeNull();
});

for (const width of [320,412]) for(const theme of folder ? ["light","dark"] : ["light"]) {
  test(`wide page fits on rotation ${width} ${theme}`,async ({page})=>{
    await page.setViewportSize({width,height:width===320?690:890});
    const frame = await showPage(page,timetable,theme);
    const main = frame.locator("main");
    await expect(main).toBeVisible();
    await expect.poll(async()=> Math.round((await main.boundingBox())!.width)).toBe(width);
    if(folder) await page.screenshot({path:`${folder}/${width}-${theme}-wide.png`,scale:"css"});
    await page.setViewportSize({width:650,height:width});
    await expect.poll(async()=>Math.round((await main.boundingBox())!.width)).toBe(650);
  });
}

for (const width of [320,412]) for(const theme of folder ? ["light","dark"] : ["light"]) {
  test(`phone page keeps native scrolling and pinches at ${width} ${theme}`,async({page})=>{
    await page.setViewportSize({width,height:width===320?690:890});
    const frame = await showPage(page,timetable.replace("width:800px;height:500px;display:grid;grid-template-columns:62% 1fr","width:100%;display:block")
      .replace("aside{","aside{height:65vw;").replace("padding-top:10px","padding-top:28px"),theme);
    const main = frame.locator("main");
    await expect(main).toBeVisible();
    await expect.poll(async()=> Math.round((await main.boundingBox())!.width)).toBe(width);
    if(folder) await page.screenshot({path:`${folder}/${width}-${theme}-phone.png`,scale:"css"});
    const result = await main.evaluate(el=>{
      scrollTo(0,40);
      const scrolled = scrollY;
      function pinch(type:string,x:number) {
        const event = new Event(type,{bubbles:true,cancelable:true});
        Object.defineProperty(event,"touches",{value:[{clientX:40,clientY:120},{clientX:x,clientY:120}]});
        el.dispatchEvent(event);
      }
      pinch("touchstart",100);
      pinch("touchmove",160);
      return {scrolled,width:el.getBoundingClientRect().width};
    });
    expect(result.scrolled).toBeGreaterThan(0);
    expect(result.width).toBeCloseTo(width*2,0);
  });
}

const closing = "Delays are in red, next to the planned time. Is that clear enough, or should the row stand out more?";
async function tap(page: Page, theme: string, mode: "ask" | "plain" | "away" | "answered" | "long" | "page", sessions = list(mode !== "away")) {
  const pages = mode === "page";
  const row: Presentation = pages ? { ...rows[0], files: rows[0].files.map(file => ({
    ...file, kind: "page", name: file.index + ".html",
  })) } : rows[0];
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
      presented: pages ? {
        "two/0": copy(timetable.replace("800px;height:500px", "540px;min-height:1100px")
          .replace("62% 1fr","50% 1fr").replace("padding-top:10px","padding-top:24px"), "text/html"),
        "two/1": copy(timetable.replace("width:800px;height:500px;display:grid;grid-template-columns:62% 1fr","width:100%")
          .replace("aside{","aside{height:160px;") + "<script>document.querySelector('h2').textContent='Below the map'</script>", "text/html"),
      } : { "two/0": copy(drawing(false)), "two/1": copy(drawing(true)) },
      history: { cut: false, presentations: [row], items: [
        { at: NOW-2000, event: { type: "turnStarted", messages: [] } },
        { at: NOW-1000, model: "opus", event: text("words", "The timetable can sit in two places. Here is how each looks on a phone.") },
        { at: NOW, event: { type: "toolStarted", call: "tool", parent: null, name: "mcp__chord__present", kind: "mcp" } },
        { at: NOW, event: { type: "toolInput", call: "tool", parent: null, delta: null, truncated: false,
          input: { files: row.files.map(file => "shots/"+file.name), caption: row.caption } } },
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
  if (!pages && mode !== "away") await expect(viewer.locator("[data-zoom] img")).toBeVisible();
  // A drag at a spot of the page does not wait for the half second after an unlock.
  await expect(page.locator("html")).not.toHaveAttribute("data-rest");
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
    await expect(viewer.locator("[data-zoom] img")).toBeVisible();
    await expect(page.getByTestId("presentation-card")).toBeAttached();
    await setSessions(page,list(false));
    await viewer.getByTestId("media-close").click();
    await page.getByTestId("presentation-card").click();
    await expect(viewer.locator("[data-zoom] img")).toBeVisible();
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
  await expect(viewer.locator("[data-zoom] img")).toBeInViewport();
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
    await setSessions(page,{...list(false),machines:[machine(STUDIO,"Studio",{state,follows:"away",phonePresentations:true})]});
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

for (const caption of [null, "Harbour"]) test(`the viewer identifies each file during pending reads with ${caption ?? "no caption"}`, async ({ page }) => {
  await open(page);
  const files = ["vista.png", "quay.png", "third.png"].map((name, index) => ({
    ...rows[0].files[0], index, name, size: 4_000_000,
  }));
  const three = { ...rows[0], caption, id: "three", files };
  const presented = Object.fromEntries(files.map(({ index }) => [
    "three/" + index, copy(drawing(false).replace('height="500"', 'height="' + (400 + index) + '"')),
  ]));
  await setConversation(page, "ferry", { snapshot: null, history: null, presented,
    media: [three, ...rows.slice(1)], holdFull: true });
  await media(page);
  await page.getByTestId("media-row").first().click();
  const viewer = page.getByTestId("presentation-viewer");
  for (const { index, name } of files) {
    if (index) await viewer.getByTestId("choose-file").nth(index).click();
    await expect(viewer.locator("header b")).toHaveText(caption ?? name);
    await expect(viewer).toHaveAccessibleName(caption ?? name);
    if (caption) await expect(viewer).toHaveAccessibleDescription(name);
    await expect(viewer.locator('header [aria-live="polite"]')).toContainText(name);
    await expect.poll(async () => (await heard(page)).calls.some(c =>
      c.params.id === "three" && c.params.index === index && !c.params.preview)).toBe(true);
    const still = viewer.getByTestId("presented-still").locator("img");
    await expect(still).toBeVisible();
    await expect.poll(() => still.evaluate((img: HTMLImageElement) => img.naturalHeight)).toBe(400 + index);
  }
  await page.evaluate(() => window.dispatchEvent(new Event("release-full")));
  await expect(viewer.getByText("3 of 3")).toBeVisible();
});

test("a stalled check keeps the complete saved image", async ({ page }) => {
  await page.clock.install();
  await open(page);
  const card = page.getByTestId("presentation-card");
  await expect(card.locator("img")).toHaveCount(2);
  const presented = { "two/0": copy(drawing(false).replace('height="500"', 'height="640"')) };
  await setConversation(page, "ferry", { snapshot: null, history: null, presented });
  await card.click();
  const viewer = page.getByTestId("presentation-viewer");
  const height = () => viewer.locator("[data-zoom] img").evaluate((img: HTMLImageElement) => img.naturalHeight);
  await expect.poll(height).toBe(640);
  await viewer.getByTestId("media-close").click();
  await setConversation(page, "ferry", { snapshot: null, history: null, presented, holdFull: true });
  await card.click();
  await expect.poll(async () => (await heard(page)).calls.some(c => c.params.knownDigest)).toBe(true);
  await expect.poll(height).toBe(640);
  await page.clock.fastForward(16000);
  await expect(viewer.getByText("Couldn’t check the saved copy.")).toBeVisible();
  await expect(viewer.locator("[data-zoom] img")).toBeVisible();
  expect(await height()).toBe(640);
});

test("an image takes its picture's place once it is decoded", async ({ page }) => {
  await open(page);
  const card = page.getByTestId("presentation-card");
  await expect(card.locator("img")).toHaveCount(2);
  const presented = { "two/0": copy(drawing(true)) };
  await setConversation(page, "ferry", { snapshot: null, history: null, presented, holdFull: true });
  await card.click();
  const viewer = page.getByTestId("presentation-viewer");
  const still = viewer.getByTestId("presented-still").locator("img");
  await expect(still).toBeVisible();
  const before = await still.boundingBox();
  await page.evaluate(() => {
    const decode = HTMLImageElement.prototype.decode;
    HTMLImageElement.prototype.decode = async function () {
      document.body.dataset.decoding = "yes";
      await new Promise(resolve => window.addEventListener("release-decode", resolve, { once: true }));
      return decode.call(this);
    };
    window.dispatchEvent(new Event("release-full"));
  });
  await expect(page.locator("body")).toHaveAttribute("data-decoding", "yes");
  await expect(still).toBeVisible();
  await page.evaluate(() => window.dispatchEvent(new Event("release-decode")));
  await expect(still).toHaveCount(0);
  const image = viewer.locator("[data-zoom] img");
  await expect(image).toHaveAttribute("src", "data:image/svg+xml;base64," + presented["two/0"].data);
  expect(await image.boundingBox()).toEqual(before);
});

test("going offline before anything came keeps the picture and names the computer", async ({ page }) => {
  await open(page);
  const card = page.getByTestId("presentation-card");
  await expect(card.locator("img")).toHaveCount(2);
  await setConversation(page, "ferry", { snapshot: null, history: null, holdFull: true });
  await card.click();
  const viewer = page.getByTestId("presentation-viewer");
  await expect(viewer.getByTestId("presented-still").locator("img")).toBeVisible();
  await setSessions(page, list(false));
  await expect(viewer.getByText("Studio is asleep")).toBeVisible();
  await expect(viewer.getByTestId("presented-still")).toBeVisible();
});

test("the viewer shows stills during stalled reads, allows navigation and retries", async ({page}) => {
  await page.clock.install();
  await open(page);
  await expect(page.getByTestId("presentation-card").locator("img")).toHaveCount(2);
  const presented = { "two/0": copy(drawing(false)), "two/1": copy(drawing(true).replace('height="500"', 'height="640"')) };
  await setConversation(page, "ferry", { snapshot: null, history: null, presented, holdFull: true });
  await page.getByTestId("presentation-card").click();
  const viewer = page.getByTestId("presentation-viewer");
  const full = async () => (await heard(page)).calls.filter(c => c.method === "phone_presented_file" && !c.params.preview);
  await expect.poll(full).toHaveLength(1);
  const still = viewer.getByTestId("presented-still").locator("img");
  await expect(still).toBeVisible();
  await viewer.getByTestId("choose-file").last().click();
  await expect.poll(full).toHaveLength(2);
  const height = () => viewer.locator("[data-zoom] img").evaluate((img: HTMLImageElement) => img.naturalHeight);
  await expect.poll(() => still.evaluate((img: HTMLImageElement) => img.naturalHeight)).toBe(500);
  await page.clock.fastForward(16000);
  await expect(viewer.getByRole("alert")).toContainText("Couldn’t open this image");
  await setConversation(page, "ferry", { snapshot: null, history: null, presented });
  await viewer.getByRole("button", { name: "Try again" }).click();
  await expect.poll(height).toBe(640);
  expect((await full()).at(-1)?.params.smallParts).toBe(true);
});

test("opening a row pauses pending previews and takes the next read", async ({page}) => {
  await open(page);
  await expect(page.getByTestId("presentation-card").locator("img")).toHaveCount(2);
  const pictures = rows.map((row,i) => ({...row,id:"large"+i,files:[{...rows[0].files[0],name:"large.png",size:2_000_000}]}));
  await setConversation(page,"ferry",{snapshot:null,history:null,media:pictures,holdPreview:true,
    presented:Object.fromEntries(pictures.map(row=>[row.id+"/0",copy(drawing(true))]))});
  await media(page);
  const reads = async () => (await heard(page)).calls.filter(c=>String(c.params.id).startsWith("large"));
  await expect.poll(async () => (await reads()).length).toBe(1);
  await page.getByTestId("media-row").nth(2).click();
  await expect(page.getByTestId("presentation-viewer")).toBeVisible();
  await expect.poll(async () => (await reads()).length).toBe(2);
  await page.evaluate(()=>window.dispatchEvent(new Event("release-preview")));
  await expect(page.getByTestId("presentation-viewer").locator("[data-zoom] img")).toBeVisible();
  await expect.poll(async () => (await reads()).length).toBe(3);
  const calls = await reads();
  expect(calls[0].params.preview).toBe(true);
  expect(calls[1].params.id).toBe("large2");
  expect(calls[1].params.preview).toBe(true);
  expect(calls[2].params.id).toBe("large2");
  expect(calls[2].params.preview).toBeUndefined();
});

test("HTML keeps its controls and reading position while files are rechecked", async ({page}) => {
  const frame = await showPage(page, `<button onclick="this.textContent='Selected'">Select</button>
    <img src="map.svg"><main style="height:3000px">Ferries</main>`);
  const image = frame.locator("img");
  await expect(image).toHaveJSProperty("naturalWidth", 300);
  await frame.getByText("Select").click();
  await expect(frame.getByText("Selected")).toBeVisible();
  const original = await image.elementHandle();
  await image.evaluate(() => scrollTo(0, 1234));
  const reads = async () => (await heard(page)).calls.filter(c => c.params.path === "map.svg").length;
  const before = await reads();
  await setSessions(page, list(false));
  await setSessions(page, list());
  await expect.poll(reads).toBeGreaterThan(before);
  await expect(frame.getByText("Selected")).toHaveCount(1);
  expect(await original!.evaluate(el => el.isConnected && scrollY)).toBe(1234);
  await expect(page.getByText("Some files couldn’t be loaded.")).toHaveCount(0);
});

test("touch drags an HTML page with the viewer and reveals a still preview", async ({page,browserName}) => {
  test.skip(browserName !== "chromium");
  // What the page and each frame hear of a finger, for a tap that makes no click.
  await page.addInitScript(() => {
    const heard: string[] = (window as Window & {heard?: string[]}).heard = [];
    for (const type of ["pointerdown","pointerup","pointercancel","touchstart","touchend","touchcancel","mousedown","mouseup","click"])
      addEventListener(type, e => heard.push(`${type} ${(e.target as Element).nodeName} ${Math.round(e.timeStamp)}`), true);
  });
  await open(page);
  const pages = {...rows[4], files:[rows[4].files[0], {...rows[4].files[0],index:1,name:"other.html"}]};
  await setConversation(page,"ferry",{snapshot:null,history:null,media:[pages,...rows.slice(0,4)],
    presented:{"page/0":copy("<main>First timetable</main>","text/html"),
      "page/1":copy("<main>Second timetable</main>","text/html")}});
  await media(page);
  const row = page.getByTestId("media-row").first();
  await expect(row.frameLocator("iframe").getByText("First timetable")).toBeVisible();
  await row.click();
  const viewer = page.getByTestId("presentation-viewer");
  const frame = viewer.frameLocator("iframe[data-testid=presented-page]").frameLocator("iframe");
  await expect(frame.getByText("First timetable")).toBeVisible();
  await viewer.getByTestId("choose-file").last().click();
  await expect(frame.getByText("Second timetable")).toBeVisible();
  await opened(page);
  const cdp = await page.context().newCDPSession(page);
  const touch = (type:"touchStart"|"touchMove"|"touchEnd", ...xs:number[]) =>
    cdp.send("Input.dispatchTouchEvent",{type,touchPoints:xs.map(x=>({x,y:310}))});
  await touch("touchStart",60);
  await touch("touchMove",170);
  await expect.poll(async () => Math.round((await viewer.locator(".page").boundingBox())!.x)).toBe(110);
  await expect(viewer.locator(".adjacent")).toHaveText("First timetable");
  await expect(viewer.locator("iframe")).toHaveCount(1);
  await touch("touchMove",260);
  await expect.poll(async () => Math.round((await viewer.locator(".page").boundingBox())!.x)).toBe(200);
  await touch("touchEnd");
  await expect(frame.getByText("First timetable")).toBeVisible();
  await expect(viewer.getByText("1 of 2")).toBeVisible();
  await expect.poll(async () => (await viewer.locator(".page").boundingBox())!.x).toBe(0);
  for (const mode of ["none","touchstart","touchmove"]) {
    await frame.locator("main").evaluate((el,mode) => {
      el.style.height = "600px";
      el.style.touchAction = mode === "none" ? "none" : "auto";
      if (mode !== "none") el.addEventListener(mode,e=>e.preventDefault(),{passive:false,once:true});
    },mode);
    await touch("touchStart",300);
    await touch("touchMove",100);
    await touch("touchEnd");
    await expect(viewer.getByText("1 of 2")).toBeVisible();
  }
  // Drawn over the whole page, as a mockup's own shade is.
  const cover = async (html: string) => {
    await frame.locator("main").evaluate((el,html) => {
      el.removeAttribute("style");
      el.innerHTML = html;
      const child = el.firstElementChild as HTMLElement;
      child.style.cssText = "position:fixed;inset:0;width:100%;height:100%";
      child.addEventListener("click",() => document.body.dataset.clicks = String(Number(document.body.dataset.clicks ?? 0)+1));
    },html);
    // A tap is sent only to a page already drawn. A frame loaded moments ago
    // can hear the touch and make no click. A picture needs every frame drawn.
    await viewer.screenshot();
  };
  const body = frame.locator("body");
  const heard = () => (window as Window & {heard?: string[]}).heard?.slice(-12).join(", ");
  await cover('<input type="range">');
  await touch("touchStart",300);
  await touch("touchMove",100);
  await touch("touchEnd");
  await expect(viewer.getByText("1 of 2")).toBeVisible();
  for (const html of ["<button>Press</button>",'<a href="#here">Go</a>']) {
    await cover(html);
    await body.evaluate(el => delete el.dataset.clicks);
    await touch("touchStart",300);
    await touch("touchEnd");
    await expect(body).toHaveAttribute("data-clicks","1").catch(async cause => {
      throw new Error(`No click for ${html}. Frame heard: ${await body.evaluate(heard)}. Page heard: ${await page.evaluate(heard)}.`, {cause});
    });
    // Too short to change files, and still no press.
    await touch("touchStart",300);
    await touch("touchMove",280);
    await touch("touchMove",262);
    await touch("touchEnd");
    await page.waitForTimeout(100);
    await expect(body).toHaveAttribute("data-clicks","1");
    await touch("touchStart",300);
    await touch("touchMove",200);
    await touch("touchMove",100);
    await touch("touchEnd");
    await expect(frame.getByText("Second timetable")).toBeVisible();
    await expect(viewer.getByText("2 of 2")).toBeVisible();
    await expect.poll(async () => (await viewer.locator(".page").boundingBox())!.x).toBe(0);
    await viewer.getByTestId("choose-file").first().click();
    await expect(frame.getByText("First timetable")).toBeVisible();
    await opened(page);
  }
  await touch("touchStart",175,235);
  await touch("touchMove",90,320);
  await touch("touchEnd");
  const main = frame.locator("main");
  await expect.poll(async () => (await main.boundingBox())!.width).toBeGreaterThan(600);
  await touch("touchStart",300);
  await touch("touchMove",100);
  await touch("touchEnd");
  await expect(viewer.getByText("1 of 2")).toBeVisible();
  expect((await viewer.locator(".page").boundingBox())!.x).toBe(0);
});

test("the frame guard precedes abrupt comments, child documents and javascript frames", async ({page}) => {
  const frame = await showPage(page,`<!--><script>window.early = typeof RTCPeerConnection</script>--><!doctype html>
    <p>Ready</p><iframe srcdoc="<iframe srcdoc='nested'></iframe>"></iframe>
    <script>onmessage=e=>document.title="ran";onload=()=>requestAnimationFrame(()=>document.querySelector("p").textContent="Loaded")</script>
    <iframe src="javascript:parent.postMessage(typeof RTCPeerConnection,'*')"></iframe>`);
  await expect(frame.getByText("Loaded")).toBeVisible();
  expect(await frame.locator("p").evaluate(()=>Reflect.get(window,"early"))).toBe("undefined");
  await expect(frame.frameLocator("iframe").first().frameLocator("iframe").getByText("nested")).toBeVisible();
  expect(await frame.locator("p").evaluate(()=>document.title)).not.toBe("ran");
  for (const child of page.frames().filter(f=>f.url()==="about:srcdoc")) {
    expect(await child.evaluate(()=>typeof RTCPeerConnection)).toBe("undefined");
  }
});

test("page links scroll locally and explain other destinations without leaving", async ({page}) => {
  const frame = await showPage(page,`<a href="#section">Down</a>
    <div style="height:1800px"></div><div id="section"><a href="#">Up</a>
    <a href="other.html">Other</a><a href="https://invalid.example/">Web</a></div>`);
  await frame.getByText("Down").click();
  await expect(frame.getByText("Up")).toBeInViewport();
  for (const name of ["Other","Web"]) {
    await frame.getByText(name).click();
    await expect(page.getByText("This link goes nowhere here.")).toBeVisible();
  }
  await frame.getByText("Up").click();
  await expect(frame.getByText("Down")).toBeInViewport();
});

for (const count of [5,60]) test(`frame history methods are inert and closing skips ${count} fragment entries`, async ({page}) => {
  const frame = await showPage(page,`<button onclick="for(let i=0;i<${count};i++) location.hash=i">Hashes</button>
    <script>for(let i=0;i<20;i++) history.pushState(i,''); history.replaceState(1,'');
    history.back(); history.go(-3); history.forward()</script>`);
  await expect(frame.getByText("Hashes")).toBeVisible();
  expect(await frame.locator("body").evaluate(()=>history.state)).toBeNull();
  await frame.getByText("Hashes").click();
  await page.getByTestId("presentation-viewer").getByTestId("media-close").click();
  await expect.poll(()=>page.evaluate(()=>history.state?.covers)).toBe(1);
  await page.evaluate(()=>history.back());
  await expect(page.getByTestId("media")).toHaveCount(0);
  await expect(page.getByTestId("agent-text")).toBeVisible();
});

test("page scripts cannot capture asset replies through MessageEvent getters", async ({page}) => {
  const frame = await showPage(page,`<!---><script>
    const read=Object.getOwnPropertyDescriptor(MessageEvent.prototype,"data").get;
    Object.defineProperty(MessageEvent.prototype,"data",{get(){
      if(this.target instanceof MessagePort) document.title="stolen";
      return read.call(this);
    }});
  </script>--><!doctype html><img src="map.svg">`);
  await expect(frame.locator("img")).toHaveJSProperty("naturalWidth",300);
  expect(await frame.locator("img").evaluate(()=>document.title)).not.toBe("stolen");
});

test("responsive images, posters and conditional imports load and unsupported CSS is reported", async ({page}) => {
  const frame = await showPage(page,`<style>@import url("css/site.css") screen;</style>
    <p>Imported</p><img srcset="map.svg 1x, map.svg 2x">
    <picture><source srcset="map.svg"><img></picture><video poster="map.svg"></video>`);
  await expect(frame.locator("p")).toHaveCSS("color","rgb(17, 34, 51)");
  await expect(frame.locator("img").first()).toHaveJSProperty("naturalWidth",150);
  await expect(frame.locator("picture img")).toHaveJSProperty("naturalWidth",300);
  await expect(frame.locator("video")).toHaveAttribute("poster",/^data:image/);
  await expect(page.getByText("Some files couldn’t be loaded.")).toHaveCount(0);
  await frame.locator("p").evaluate(el=>el.setAttribute("style",'background-image:image-set("map.svg" 1x)'));
  await expect(page.getByText("Some files couldn’t be loaded.")).toBeVisible();
});

test("style animation beside a local file does not interrupt smooth scrolling", async ({page}) => {
  const frame = await showPage(page,`<img src="map.svg"><main style="height:5000px"></main>
    <script>function animate(t){document.querySelector("main").style.opacity=0.5+0.4*Math.sin(t);requestAnimationFrame(animate)}animate(0)</script>`);
  const img = frame.locator("img");
  await expect(img).toHaveJSProperty("naturalWidth",300);
  await img.evaluate(()=>new Promise<void>(resolve=>requestAnimationFrame(()=>requestAnimationFrame(()=>{
    scrollTo({top:3000,behavior:"smooth"}); resolve();
  }))));
  await expect.poll(()=>img.evaluate(()=>Math.round(scrollY))).toBe(3000);
});

test("the iPhone viewer waits for its native network policy", async ({page,browserName}) => {
  test.skip(browserName !== "webkit");
  await open(page);
  await media(page);
  await page.evaluate(()=>Object.defineProperty(window,"__TAURI_INTERNALS__",{value:{},configurable:true}));
  await page.getByTestId("media-row").last().click();
  await expect(page.getByText("Waiting for the web view’s network restrictions.")).toBeVisible();
  expect(await page.getByTestId("presented-page").getAttribute("src")).toBeNull();
  await page.evaluate(()=>{
    window.__CHORD_PAGE_READY__ = false;
    window.dispatchEvent(new Event("chord-page-ready"));
  });
  await expect(page.getByText("This page can’t be shown because network restrictions failed.")).toBeVisible();
  expect(await page.getByTestId("presented-page").getAttribute("src")).toBeNull();
  await page.evaluate(()=>{
    Reflect.deleteProperty(window,"__TAURI_INTERNALS__");
    window.__CHORD_PAGE_READY__ = true;
    window.dispatchEvent(new Event("chord-page-ready"));
  });
  await expect(page.frameLocator("iframe[data-testid=presented-page]").frameLocator("iframe").locator("main")).toBeVisible();
});

test("Trusted Types preserves page scripting and script-built child DOM", async ({page})=>{
  const frame = await showPage(page,`<main></main><script>
    document.querySelector("main").innerHTML = '<button onclick="this.textContent=42">Press</button>';
    const script = document.createElement('script');
    script.textContent = 'document.body.dataset.result=eval("6*7")';
    document.body.append(script);
  </script><iframe srcdoc="<body><script>document.body.innerHTML='nested'</script>"></iframe>`);
  await expect(frame.locator("body")).toHaveAttribute("data-result","42");
  await frame.getByText("Press").click();
  await expect(frame.getByText("42")).toBeVisible();
  await expect(frame.frameLocator("iframe").getByText("nested")).toBeVisible();
});

test("pages can handle links and switch hash routes without growing history", async ({page})=>{
  const frame = await showPage(page,`<a href="other" onclick="this.textContent='Handled';return false">Own</a>
    <a href="#/two">Two</a><p>One</p><script>onhashchange=()=>document.querySelector("p").textContent=location.hash</script>`);
  const length = await page.evaluate(()=>history.length);
  await frame.getByText("Own").click();
  await expect(frame.getByText("Handled")).toBeVisible();
  await frame.getByText("Two").click();
  await expect(frame.locator("p")).toHaveText("#/two");
  await expect(page.getByText("This link goes nowhere here.")).toHaveCount(0);
  expect(await page.evaluate(()=>history.length)).toBe(length);
});

test("Media draws only nearby static pages, scaled to the tile", async ({page}) => {
  const requests: string[] = [];
  await page.route("**://invalid.example/**", route => {
    requests.push(route.request().url());
    return route.abort();
  });
  await open(page);
  const media = Array.from({length: 32}, (_, i) => ({...rows[4], id: "p"+i}));
  const src = "data:image/svg+xml;base64," + copy(drawing(false)).data;
  const html = `<script>document.body.innerText="Running"</script><link rel="preconnect" href="https://invalid.example">
    <style>body{background:url(https://invalid.example/pic)}</style>
    <body style="color:rgb(17,34,51)"><img src="local.png"><img src="${src}"><h1>Static</h1>`;
  const presented = Object.fromEntries(media.map(({id}, i) => [id+"/0",copy(
    i === 1 ? `<video poster="${src}"></video>` : i === 2 ? "<canvas></canvas><script>paint()</script>" : html,"text/html")]));
  await setConversation(page,"ferry",{snapshot:null,history:null,media,presented});
  await page.getByTestId("top-menu").click();
  await page.getByTestId("menu-media").click();
  const tiles = page.getByTestId("media-row");
  const frame = tiles.first().locator("iframe");
  await expect(frame).toHaveCSS("opacity","1");
  await expect(frame).toHaveCSS("pointer-events","none");
  await expect(frame).toHaveAttribute("sandbox","");
  await expect(frame).toHaveAttribute("tabindex","-1");
  await expect(frame).toHaveAttribute("aria-hidden","true");
  await expect.poll(async () => (await frame.boundingBox())!.width).toBeCloseTo(62,0);
  const content = frame.contentFrame();
  await expect(content.getByText("Static")).toHaveCSS("color","rgb(17, 34, 51)");
  await expect(content.locator("img")).toHaveCount(1);
  await expect.poll(() => content.locator("img").evaluate(img => (img as HTMLImageElement).naturalWidth)).toBe(300);
  await expect(tiles.nth(1).locator("img")).toHaveAttribute("src",src);
  await expect(tiles.nth(2).getByTestId("page-preview")).toHaveText("demo.html");
  await expect(tiles.last().locator("iframe")).toHaveCount(0);
  await tiles.last().scrollIntoViewIfNeeded();
  await expect(tiles.last().locator("iframe")).toBeVisible();
  await expect(frame).toHaveCount(0);
  expect(requests).toEqual([]);
});

test("Android waits for proxy readiness before loading HTML", async ({page})=>{
  await open(page);
  await page.evaluate(()=>{
    window.ChordSystem={pageScripts:true,proxyReady:false,insets:()=>"{}",bars:()=>{}};
  });
  await media(page);
  const tile = page.getByTestId("media-row").last();
  await expect(tile.getByTestId("page-preview")).toContainText("Ferries");
  await expect(tile.locator("iframe")).toHaveCount(0);
  await page.getByTestId("media-row").last().click();
  await expect(page.getByText("Waiting for the web view’s network restrictions.")).toBeVisible();
  expect(await page.getByTestId("presented-page").getAttribute("src")).toBeNull();
  await page.evaluate(()=>{
    window.ChordSystem!.proxyReady=true;
    window.dispatchEvent(new Event("chord-page-ready"));
  });
  await expect(page.frameLocator("iframe[data-testid=presented-page]").frameLocator("iframe").locator("main")).toBeVisible();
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
    ["looking","away","Looking for Studio"],
    ["offline","away","Studio is offline."],
    ["closed","away","doesn't let other machines"],
    ["online","connecting","is online but isn’t answering"],
    ["app_update","away","This app is too old"],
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
  await expect(viewer.locator("[data-zoom] img")).toBeVisible();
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
  await expect(viewer.locator("[data-zoom] img")).toBeVisible();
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

const pageShots = process.env.CHORD_PAGE_ASK_SHOTS;
for (const width of [320,412]) for (const theme of pageShots ? ["light","dark"] : ["light"]) {
  test(`notification opens HTML with a docked question at ${width} ${theme}`, async ({page,browserName})=>{
    await page.setViewportSize({width,height:width === 320 ? 690 : 890});
    // Playwright WebKit can tap but cannot inject a touch drag. Replay the
    // touch sequence at the page's registered handlers in that engine.
    if (browserName === "webkit") await page.addInitScript(()=>{
      if (location.href !== "about:srcdoc") return;
      const listen = window.addEventListener.bind(window);
      window.addEventListener = function(type:string, handler:EventListenerOrEventListenerObject, options?:boolean|AddEventListenerOptions) {
        if (type.startsWith("touch") && typeof handler === "function") {
          listen("simulate-"+type, (event: Event) => {
            const point = {screenX:(event as CustomEvent).detail,screenY:100};
            handler({target:event.target,isTrusted:true,touches:type==="touchend"?[]:[point],changedTouches:[point]} as unknown as TouchEvent);
          });
        }
        listen(type,handler,options);
      } as typeof window.addEventListener;
    });
    const viewer = await tap(page,theme,"page");
    const sheet = viewer.getByTestId("presentation-sheet");
    const frame = viewer.frameLocator("iframe[data-testid=presented-page]").frameLocator("iframe");
    const main = frame.locator("main");
    await expect(frame.getByText("Ferries to Vinga")).toBeVisible();
    await expect(sheet).toContainText("Which layout should I build?");
    await expect.poll(async()=>Math.round((await main.boundingBox())!.width)).toBe(width);
    const box = (await viewer.getByTestId("presented-page").boundingBox())!;
    expect(box.y + box.height).toBeLessThanOrEqual((await sheet.boundingBox())!.y+1);
    await expect(sheet.getByTestId("question-send")).toBeInViewport();
    await expect(sheet.getByTestId("question-option").first()).not.toHaveAttribute("aria-disabled","true");
    if (pageShots && browserName === "chromium") await page.screenshot({path:`${pageShots}/${width}-${theme}.png`,scale:"css"});
    await main.evaluate(()=>scrollTo(0,100));
    await expect.poll(()=>main.evaluate(()=>scrollY)).toBeGreaterThan(50);
    const option = sheet.getByTestId("question-option").last();
    await option.click();
    await expect(option).toHaveAttribute("aria-checked","true");
    const cdp = browserName === "chromium" ? await page.context().newCDPSession(page) : null;
    async function touch(type:"touchStart"|"touchMove"|"touchEnd", x:number) {
      if (cdp) await cdp.send("Input.dispatchTouchEvent",{type,touchPoints:type==="touchEnd"?[]:[{x,y:box.y+80}]});
      else await main.evaluate((el,{type,x})=>el.dispatchEvent(new CustomEvent("simulate-"+type.toLowerCase(),{bubbles:true,detail:x})),{type,x});
    }
    await touch("touchStart",width-50);
    await touch("touchMove",70);
    await expect.poll(async()=> (await viewer.locator(".page").boundingBox())!.x).toBeLessThan(-80);
    await touch("touchEnd",70);
    await expect(viewer.getByText("2 of 2")).toBeVisible();
    await expect(frame.getByText("Below the map")).toBeVisible();
    await expect(option).toHaveAttribute("aria-checked","true");
    await sheet.getByTestId("question-send").click();
    await expect(viewer).toBeHidden();
    expect((await heard(page)).mail.filter(m=>m.ask==="seal")).toMatchObject([
      {answer:{request:"r",asked:"mark",instance:"boot",answers:[["Below the map"]]}},
    ]);
  });
}

test("diagram limits leave source visible and the next diagram is an inert picture", async ({ page }) => {
  const requests: string[] = [];
  await page.route("https://invalid.example/**", route => {
    requests.push(route.request().url());
    return route.abort();
  });
  await open(page, "terminal", "dark", true, boundedDiagrams);
  await media(page);
  await page.getByTestId("media-row").nth(1).click();
  const doc = page.getByTestId("presented-document");
  await expect(doc.locator("code[data-failed]")).toHaveCount(2);
  const image = doc.getByTestId("presented-diagram");
  await expect(image).toBeVisible();
  await image.evaluate((img: HTMLImageElement) => img.decode());
  const src = (await image.getAttribute("src"))!;
  expect(src).toMatch(/^data:image\/svg\+xml;/);
  const svg = decodeURIComponent(src.slice(src.indexOf(",") + 1));
  expect(svg).toContain("Read");
  expect(svg).toContain("file");
  expect(svg).toContain("#58c0b4");
  expect(svg).not.toMatch(/invalid\.example|OutsideFont|#abcdef|<foreignObject|<script/i);
  await expect(doc.locator("svg")).toHaveCount(0);
  expect(requests).toEqual([]);
});

test("missing dense and picture candidates leave the available fallback", async ({page}) => {
  const frame = await showPage(page,`<img src="map.svg" srcset="map.svg 1x, gone.svg 3x">
    <picture><source srcset="gone.svg"><img src="map.svg"></picture>`);
  await expect(page.getByText("Some files couldn’t be loaded.")).toBeVisible();
  await expect(frame.locator("img").first()).toHaveJSProperty("naturalWidth",300);
  await expect(frame.locator("picture img")).toHaveJSProperty("naturalWidth",300);
  await expect(frame.locator("source")).not.toHaveAttribute("srcset",/.+/);
});

test("a missing picture keeps its own text and dimensions", async ({page}) => {
  const frame = await showPage(page,`<p>Row <img src="gone.svg"> end</p>
    <img alt="Map of the harbour" src="gone.svg"><img alt="" width=16 height=16 src="gone.svg">
    <img alt="" src="gone.svg" srcset="gone.svg 800w" sizes="100vw">`);
  await expect(page.getByText("Some files couldn’t be loaded.")).toBeVisible();
  await expect(frame.locator("img[src],img[srcset]")).toHaveCount(0);
  await expect(frame.getByAltText("Map of the harbour")).toHaveJSProperty("naturalWidth",0);
  const sizes = await frame.locator("img").evaluateAll(images => images.map(img=>img.getBoundingClientRect().width));
  expect(sizes[0]).toBeLessThanOrEqual(16);
  expect(sizes.slice(2)).toEqual([16,0]);
});

test("only the requested picture fires load", async ({page}) => {
  const frame = await showPage(page,`<img src="map.svg"><script>
    const a=document.querySelector("img");
    a.addEventListener("load",()=>a.dataset.loads=(a.dataset.loads||"")+a.naturalWidth);
  </script>`);
  await expect(frame.locator("img")).toHaveAttribute("data-loads","300");
});

test("an observer restoring the original source does not loop", async ({page}) => {
  const frame = await showPage(page,`<img src="map.svg"><script>
    const a=document.querySelector("img");
    let n=0;
    new MutationObserver(()=>{
      if(a.getAttribute("src")!=="map.svg" && n<100) {
        if(a.src.startsWith("data:image/svg+xml;base64,")) a.dataset.restored=String(++n);
        else ++n;
        a.setAttribute("src","map.svg");
      }
    }).observe(a,{attributes:true,attributeFilter:["src"]});
  </script>`);
  await expect(frame.locator("img")).toHaveAttribute("data-restored",/^[1-4]$/);
});

for (const theme of ["light","dark"]) test("waiting and failed pictures in " + theme, async ({page,browserName}) => {
  const html = `<style>body{margin:24px;font:16px system-ui;background:${theme==="dark"?"#222;color:white":"#fafafa"}}
    img{display:inline-block;vertical-align:middle}p{margin:24px 0}</style><h2>Ferries to Vinga</h2>
    <p><img width=16 height=16 alt="⚓" src="map.svg"> Pier 4 · 10:05</p>
    <img width="100%" height=220 alt="Map of the harbour" src="map.svg">
    <p>Decorative image</p><img alt="" width=140 height=80 src="map.svg">`;
  await open(page,"modern",theme,true,markdown,false,html);
  const host = {snapshot:null,history:null,media:rows,presented:{"page/0":copy(html,"text/html")}};
  await setConversation(page,"ferry",{...host,holdResource:"map.svg"});
  await media(page);
  await page.getByTestId("media-row").last().click();
  const frame = page.frameLocator("iframe[data-testid=presented-page]").frameLocator("iframe");
  const map = frame.getByAltText("Map of the harbour");
  const shots = process.env.CHORD_RESUME_SHOTS;
  await expect.poll(async () => (await heard(page)).calls.some(c=>c.params.path==="map.svg")).toBe(true);
  await setSessions(page,list(false));
  await expect(map).toHaveAttribute("data-chord-waiting","");
  await expect(frame.locator("img[data-chord-waiting]")).toHaveCount(1);
  await expect(frame.locator("img[src]")).toHaveCount(0);
  const error = page.getByText("Some files couldn’t be loaded.");
  await expect(error).toHaveCount(0);
  if (shots && browserName==="chromium") await page.screenshot({path:`${shots}/${theme}-waiting.png`,scale:"css"});
  await setConversation(page,"ferry",host);
  await setSessions(page,list());
  await expect(error).toBeVisible();
  await expect(frame.locator("img[data-chord-waiting],img[src]")).toHaveCount(0);
  if (shots && browserName==="chromium") await page.screenshot({path:`${shots}/${theme}-failed.png`,scale:"css"});
});

// Random scanlines make an omitted, duplicated or stale part visible in
// the byte comparison even when an image decoder tolerates damaged data.
function randomPng(width: number, height: number) {
  function chunk(type: string, data: Buffer) {
    const body = Buffer.concat([Buffer.from(type), data]);
    const length = Buffer.alloc(4), checksum = Buffer.alloc(4);
    length.writeUInt32BE(data.length);
    checksum.writeUInt32BE(crc32(body));
    return Buffer.concat([length,body,checksum]);
  }
  const header = Buffer.alloc(13);
  header.writeUInt32BE(width,0);
  header.writeUInt32BE(height,4);
  header[8] = 8;
  header[9] = 2;
  const pixels = randomBytes((width*3+1)*height);
  for (let i=0;i<pixels.length;i+=width*3+1) pixels[i] = 0;
  return Buffer.concat([Buffer.from([137,80,78,71,13,10,26,10]),
    chunk("IHDR",header),chunk("IDAT",deflateSync(pixels)),chunk("IEND",Buffer.alloc(0))]);
}

for (const changed of [false,true]) test("resuming a PNG when changed="+changed, async ({page}) => {
  const html=`<img src="big.png">`, one=randomPng(300,300), two=randomPng(200,200);
  await open(page,"modern","light",true,markdown,false,html);
  const mk=(b: Buffer,digest: string)=>({data:b.toString("base64"),mime:"image/png",digest,changed:false});
  const host=(f: ReturnType<typeof mk>)=>({snapshot:null,history:null,media:rows,presented:{"page/0":copy(html,"text/html"),"page/0/big.png":f}});
  await setConversation(page,"ferry",{...host(mk(one,"one")),holdResource:"big.png",holdOffset:73728});
  await media(page); await page.getByTestId("media-row").last().click();
  const img=page.frameLocator("iframe[data-testid=presented-page]").frameLocator("iframe").locator("img");
  const reads=async()=>(await heard(page)).calls.filter(c=>c.params.path==="big.png").map(c=>[c.params.offset,c.params.knownDigest??null]);
  await expect.poll(async()=>(await reads()).at(-1)?.[0]).toBe(73728);
  await setSessions(page,list(false));
  await setConversation(page,"ferry",host(changed?mk(two,"two"):mk(one,"one")));
  await setSessions(page,list());
  await expect(img).toHaveJSProperty("naturalWidth",changed?200:300,{timeout:8000});
  expect(await img.getAttribute("src")).toBe("data:image/png;base64,"+(changed?two:one).toString("base64"));
  expect((await reads())[4]).toEqual([73728,"one"]);
});

test("an uncached page waits for a held conversation and starts reading when it returns", async ({ page }) => {
  await open(page);
  await media(page);
  await setSessions(page, list(false));
  await page.getByTestId("media-row").last().click();
  const viewer = page.getByTestId("presentation-viewer");
  await expect(viewer.getByText("Studio is asleep")).toBeVisible();
  const reads = async () => (await heard(page)).calls.filter(c =>
    c.method === "phone_presented_file" && c.params.id === "page" && !c.params.preview && !c.params.path);
  expect(await reads()).toHaveLength(0);
  await setSessions(page, list());
  await expect(viewer.frameLocator("iframe[data-testid=presented-page]").frameLocator("iframe").getByText("Ferries to Vinga")).toBeVisible();
  expect(await reads()).toHaveLength(1);
});

/** A film's page in several parts, and the small copy of it a card draws. */
function filmed(parts = 24) {
  const poster = (size: string) => "data:image/svg+xml;base64," + Buffer.from(`<svg xmlns="http://www.w3.org/2000/svg" ${size}><rect width="100%" height="100%" fill="#ffa0b4"/></svg>`).toString("base64");
  const html = (padding: number) => `<!doctype html><html style="height:100%"><style>body{margin:0;min-height:100%;display:grid;place-items:center;background:#2b1830}video{width:100%;display:block}</style><video controls poster="${poster('width="1600" height="900"')}"></video><script>document.body.dataset.ran = "yes"</script><!--${"x".repeat(padding)}--></html>`;
  const whole = html(parts * 24576 - 1000);
  const file = { index: 0, name: "b-side.html", size: whole.length, kind: "page" as const };
  const row: Presentation = { id: "film", caption: "The B side", at: NOW, files: [file] };
  return { row, whole, host: (over = {}) => ({ snapshot: null, media: [row], history: { cut: false, items: [], presentations: [row] },
    presented: { "film/0": { ...copy(whole, "text/html"), snapshot: "film-read", digest: createHash("sha256").update(whole).digest("base64url") } },
    previews: { "film/0": copy(html(0), "text/html") }, ...over }) };
}
async function openFilm(page: Page, over = {}, appearance = "light", parts?: number) {
  const film = filmed(parts);
  await installFakePhone(page, { sessions: list(), appearance: { look: { look: "modern", appearance }, themes: [] }, conversations: { ferry: film.host(over) } });
  await page.goto("/");
  await page.getByTestId("session-row").first().click();
  await expect(page.getByTestId("presentation-card").getByTestId("page-preview")).toBeVisible();
  return film;
}
const width = (page: Page) => page.getByTestId("presented-line").locator("i").evaluate(el => Number(el.style.transform.slice(7, -1)));

for (const theme of ["light", "dark"]) test(`a page opens on its picture and takes its place, ${theme}`, async ({ page }) => {
  await openFilm(page, { holdOffset: 5 * 24576 }, theme);
  await page.getByTestId("presentation-card").click();
  const viewer = page.getByTestId("presentation-viewer");
  const still = viewer.getByTestId("presented-still");
  await expect(still).toHaveCSS("opacity", "1");
  const picture = still.frameLocator("iframe").frameLocator("iframe");
  const before = (await picture.locator("video").boundingBox())!;
  expect(before.width).toBe(page.viewportSize()!.width);
  // Nothing of the picture runs or can be pressed.
  await expect(picture.locator("body")).not.toHaveAttribute("data-ran", "yes");
  await expect(picture.locator("video")).not.toHaveAttribute("controls");
  await page.mouse.click(before.x + 40, before.y + 40);
  await expect(still).toBeVisible();
  const line = viewer.getByTestId("presented-line");
  await expect.poll(() => width(page)).toBeGreaterThan(0.9);
  expect(await width(page)).toBeLessThan(1);
  const header = (await viewer.locator("header").boundingBox())!;
  const edge = (await line.boundingBox())!;
  expect(edge.height).toBe(2);
  expect(edge.y).toBe(header.y + header.height);
  await expect(viewer.getByTestId("presented-amount")).toHaveText("564 of 589 KB");
  await expect(viewer.getByTestId("presented-amount")).toHaveCSS("opacity", "1");
  await expect(viewer.getByTestId("presented-said")).toHaveText("Opening b-side.html");
  await page.evaluate(() => window.dispatchEvent(new Event("release-resource")));
  await opened(page);
  await expect(line).toHaveCount(0);
  await expect(viewer.getByTestId("presented-said")).toHaveText("b-side.html is open");
  const real = viewer.frameLocator("iframe[data-testid=presented-page]").frameLocator("iframe");
  await expect(real.locator("body")).toHaveAttribute("data-ran", "yes");
  expect(await real.locator("video").boundingBox()).toEqual(before);
});

test("a dropped connection keeps the picture and what came, and goes on by itself", async ({ page }) => {
  const film = await openFilm(page, { holdOffset: 5 * 24576 });
  await page.getByTestId("presentation-card").click();
  const viewer = page.getByTestId("presentation-viewer");
  await expect.poll(() => width(page)).toBeGreaterThan(0.9);
  const came = await width(page);
  await setSessions(page, list(false));
  await expect(viewer.getByText("Waiting for Studio")).toBeVisible();
  await expect(viewer.getByText("564 of 589 KB is here. The rest follows by itself.")).toBeVisible();
  await expect(viewer.getByTestId("presented-still")).toHaveCSS("filter", /brightness/);
  await expect(viewer.getByTestId("presented-line")).toHaveClass(/quiet/);
  await setConversation(page, "ferry", film.host({ holdOffset: 5 * 24576 }));
  await setSessions(page, list());
  await expect(viewer.getByText("Waiting for Studio")).toHaveCount(0);
  expect(await width(page)).toBeGreaterThanOrEqual(came);
  await setConversation(page, "ferry", film.host());
  await page.evaluate(() => window.dispatchEvent(new Event("release-resource")));
  await opened(page);
});

test("a failed page keeps its picture, and trying again keeps what came", async ({ page }) => {
  const film = await openFilm(page, { holdOffset: 5 * 24576 });
  await page.getByTestId("presentation-card").click();
  const viewer = page.getByTestId("presentation-viewer");
  await expect.poll(() => width(page)).toBeGreaterThan(0.9);
  const came = await width(page);
  await setConversation(page, "ferry", film.host({ failFull: true }));
  await setSessions(page, list(false));
  await setSessions(page, list());
  await expect(viewer.getByRole("alert")).toContainText("Couldn’t open this page");
  await expect(viewer.getByTestId("presented-still")).toBeVisible();
  await expect(viewer.getByTestId("presented-line")).toHaveCount(0);
  const reads = async () => (await heard(page)).calls.filter(c => c.method === "phone_presented_file" && !c.params.preview);
  const before = (await reads()).length;
  await setConversation(page, "ferry", film.host({ pace: 200 }));
  await viewer.getByRole("button", { name: "Try again" }).click();
  await expect.poll(() => width(page)).toBeGreaterThanOrEqual(came);
  await opened(page);
  expect((await reads())[before].params).toMatchObject({ offset: 5 * 24576 });
});

test("a page without a picture opens on its name, and a saved one on neither", async ({ page }) => {
  const film = await openFilm(page, { holdOffset: 5 * 24576, previews: { "film/0": copy("<canvas></canvas><script>draw()</script>", "text/html") } });
  await page.getByTestId("presentation-card").click();
  const viewer = page.getByTestId("presentation-viewer");
  await expect(viewer.getByTestId("presented-opening")).toContainText("b-side.html");
  await expect(viewer.getByTestId("presented-still")).toHaveCount(0);
  await expect(viewer.getByTestId("presented-amount")).toHaveCSS("opacity", "1");
  await page.evaluate(() => window.dispatchEvent(new Event("release-resource")));
  await opened(page);
  await viewer.getByTestId("media-close").click();
  await setConversation(page, "ferry", film.host());
  await page.evaluate(() => {
    new MutationObserver(() => {
      if (document.querySelector("[data-testid=presented-line]")) document.body.dataset.line = "yes";
    }).observe(document.body, { subtree: true, childList: true });
  });
  await page.getByTestId("presentation-card").click();
  await opened(page);
  expect(await page.locator("body").getAttribute("data-line")).toBeNull();
});

test("a swipe begun on the picture goes on after the page has taken its place", async ({ page, browserName }) => {
  test.skip(browserName !== "chromium");
  const film = await openFilm(page, { holdOffset: 5 * 24576 });
  const two = { ...film.row, id: "two-films", files: [film.row.files[0], { ...film.row.files[0], index: 1 }] };
  const { presented, previews } = film.host();
  const both = (of: Record<string, object>) => ({ "two-films/0": of["film/0"], "two-films/1": of["film/0"] });
  await setConversation(page, "ferry", { ...film.host(), media: [two], presented: both(presented), previews: both(previews), holdOffset: 5 * 24576 } as Parameters<typeof setConversation>[2]);
  await page.getByTestId("top-menu").click();
  await page.getByTestId("menu-media").click();
  await page.getByTestId("media-row").first().click();
  const viewer = page.getByTestId("presentation-viewer");
  await expect(viewer.getByTestId("presented-still")).toHaveCSS("opacity", "1");
  const cdp = await page.context().newCDPSession(page);
  const touch = (type: "touchStart" | "touchMove" | "touchEnd", ...xs: number[]) =>
    cdp.send("Input.dispatchTouchEvent", { type, touchPoints: xs.map(x => ({ x, y: 310 })) });
  const left = async () => Math.round((await viewer.locator(".page").boundingBox())!.x);
  await touch("touchStart", 300);
  await touch("touchMove", 200);
  await expect.poll(left).toBe(-100);
  await page.evaluate(() => window.dispatchEvent(new Event("release-resource")));
  await opened(page);
  await touch("touchMove", 150);
  await expect.poll(left).toBe(-150);
  await touch("touchEnd");
  await expect(viewer.getByText("2 of 2")).toBeVisible();
  await expect.poll(left).toBe(0);
});

// Three seconds of VP9 fading from black to white, and four seconds of mono PCM.
const fade = readFileSync(new URL("../fixtures/fade.webm", import.meta.url));
function wave() {
  const b = Buffer.alloc(44 + 64000);
  b.write("RIFF");
  b.writeUInt32LE(b.length - 8, 4);
  b.write("WAVEfmt ", 8);
  b.writeUInt32LE(16, 16);
  b.writeUInt16LE(1, 20);
  b.writeUInt16LE(1, 22);
  b.writeUInt32LE(8000, 24);
  b.writeUInt32LE(16000, 28);
  b.writeUInt16LE(2, 32);
  b.writeUInt16LE(16, 34);
  b.write("data", 36);
  b.writeUInt32LE(b.length - 44, 40);
  for (let i = 44; i < b.length; i += 2) b.writeInt16LE(Math.round(1000 * Math.sin(i / 8)), i);
  return b;
}
function playable(bytes: Buffer, mime: string) {
  return { data: bytes.toString("base64"), mime, changed: false, digest: createHash("sha256").update(bytes).digest("base64url") };
}
async function players(page: Page, body: string, held = false, theme = "light") {
  const html = `<style>body{margin:20px;font:16px system-ui;background:${theme==="dark"?"#222;color:white":"#fafafa"}}
    video{width:100%;height:220px;background:#cfe2e8;object-fit:cover}audio{width:100%}</style>
    <h2>Ferries to Vinga</h2>${body}`;
  await open(page,"modern",theme,true,markdown,false,html);
  const host = { snapshot:null, history:null, media:rows, presented:{
    "page/0":copy(html,"text/html"), "page/0/map.svg":copy(drawing(false)),
    "page/0/fade.webm":playable(fade,"video/webm"), "page/0/bell.wav":playable(wave(),"audio/wav")
  }, resourceErrors:{"gone.wav":"this file is gone","long.webm":"This file is too large for the phone."} };
  await setConversation(page,"ferry",held ? {...host,holdResource:"bell.wav",holdOffset:24576} : host);
  await media(page);
  await page.getByTestId("media-row").last().click();
  const frame = page.frameLocator("iframe[data-testid=presented-page]").frameLocator("iframe");
  await expect(frame.getByRole("heading")).toBeVisible();
  await opened(page);
  const reads = async () => (await heard(page)).calls.filter(c=>c.params.path).map(c=>c.params);
  return { frame, reads, host };
}

for (const theme of ["light","dark"]) test("local players wait, report progress and explain size in " + theme, async ({page,browserName}) => {
  const {frame,reads,host} = await players(page,`<video controls poster="map.svg" preload="auto">
    <source type="video/impossible" src="wrong.webm"><source type="video/webm" src="fade.webm">
    <source type="video/webm" src="other.webm"></video><p>Harbour bell</p><audio controls src="bell.wav"></audio>
    <p>Full crossing</p><video controls src="long.webm"></video>`,true,theme);
  const shot = async (state:string) => {
    const dir = process.env.CHORD_PLAYER_SHOTS;
    if (dir && browserName==="chromium") await page.screenshot({path:`${dir}/${theme}-${state}.png`,scale:"css"});
  };
  const film = frame.locator("video").first(), audio = frame.locator("audio");
  await expect(film).toHaveAttribute("poster",/^data:/);
  const play = frame.getByRole("button",{name:/^Play /});
  await expect(play).toHaveCount(3);
  expect((await reads()).map(p=>p.path)).toEqual(["map.svg"]);
  const box = await audio.boundingBox();
  await shot("waiting");
  if (process.env.CHORD_PLAYER_SHOTS && browserName==="chromium")
    await page.screenshot({path:`${process.env.CHORD_PLAYER_SHOTS}/${theme}-sound.png`,clip:(await audio.boundingBox())!,scale:"css"});
  await play.first().tap();
  await expect(film).toHaveJSProperty("videoWidth",64);
  await expect.poll(()=>film.evaluate(el=>(el as HTMLVideoElement).currentTime)).toBeGreaterThan(0);
  await film.evaluate(el=>{ (el as HTMLVideoElement).currentTime = 2; });
  await expect.poll(()=>film.evaluate(el=>(el as HTMLVideoElement).currentTime)).toBeGreaterThanOrEqual(2);
  expect((await reads()).map(p=>p.path)).toEqual(["map.svg","fade.webm"]);
  await play.first().tap();
  await expect(frame.getByText("24 of 64 KB")).toBeVisible();
  expect(await audio.boundingBox()).toEqual(box);
  await shot("loading");
  await setSessions(page,list(false));
  await expect(frame.getByText(/Waiting for/)).toBeVisible();
  await setConversation(page,"ferry",host);
  await setSessions(page,list());
  await expect.poll(()=>audio.evaluate(el=>(el as HTMLMediaElement).currentTime)).toBeGreaterThan(0);
  expect((await reads()).filter(p=>p.path==="bell.wav")[2]).toMatchObject({offset:24576,knownDigest:host.presented["page/0/bell.wav"].digest});
  await play.tap();
  await expect(frame.getByText("This file is too large for the phone.",{exact:true})).toBeVisible();
  await expect(page.getByText("Some files couldn’t be loaded.")).toHaveCount(0);
  await shot("large");
});

test("local players give pictures priority, autoplay and release replaced and removed sources",async({page})=>{
  const {frame,reads} = await players(page,`<video muted autoplay playsinline src="fade.webm"></video><img src="map.svg">
`);
  const film = frame.locator("video");
  await expect(film).toHaveAttribute("src",/^blob:/);
  await expect.poll(()=>film.evaluate(el=>(el as HTMLMediaElement).currentTime)).toBeGreaterThan(0);
  expect((await reads()).map(p=>p.path)).toEqual(["map.svg","fade.webm"]);
  const first = await film.getAttribute("src");
  await film.evaluate(node=>{
    const el = node as HTMLVideoElement;
    el.autoplay=false;
    el.src="bell.wav";
    el.load();
  });
  await expect(film).toHaveJSProperty("duration",4);
  await expect(film).toHaveJSProperty("paused",true);
  const second = await film.getAttribute("src");
  await film.evaluate(el=>el.remove());
  for (const url of [first,second]) {
    expect(await frame.locator("body").evaluate((_,url)=>new Promise(resolve=>{
      const probe = document.createElement("video");
      probe.onerror = ()=>resolve("released");
      probe.onloadedmetadata = ()=>resolve("still available");
      probe.src = url!;
      probe.load();
    }),url)).toBe("released");
  }
});

test("local players handle script play, missing files and an older computer",async({page})=>{
  const {frame} = await players(page,`<audio controls src="gone.wav"></audio><video controls src="old.webm"></video>
    <button onclick="const a=document.createElement('audio');document.body.append(a);a.src='bell.wav';a.play().then(()=>this.textContent='Playing')">Ring</button>`);
  await frame.getByRole("button",{name:"Ring"}).tap();
  await expect(frame.getByText("Playing")).toBeVisible();
  const play = frame.getByRole("button",{name:/^Play /});
  await play.first().tap();
  await expect(frame.getByText("This file is gone.",{exact:true})).toBeVisible();
  await play.tap();
  await expect(frame.getByText("This file couldn’t be loaded.",{exact:true})).toBeVisible();
  await expect(page.getByText("Some files couldn’t be loaded.")).toHaveCount(0);
});

for (const close of [false,true]) test("local players stop during a read on "+(close?"close":"removal"),async({page})=>{
  const {frame,reads} = await players(page,'<audio controls src="bell.wav"></audio>',true);
  await frame.getByRole("button",{name:"Play"}).tap();
  await expect(frame.getByText("24 of 64 KB")).toBeVisible();
  if (close) await page.getByTestId("presentation-viewer").getByTestId("media-close").click();
  else await frame.locator("audio").evaluate(el=>el.remove());
  await expect(frame.getByText("24 of 64 KB")).toHaveCount(0);
  await page.evaluate(()=>window.dispatchEvent(new Event("release-resource")));
  await expect(page.getByTestId(close?"media-row":"presented-page").first()).toBeVisible();
  expect((await reads()).map(p=>p.offset)).toEqual([0,24576]);
});

test("embedded sound keeps its own source and needs no player transfer", async ({page})=>{
  const src = "data:audio/wav;base64,"+wave().toString("base64");
  const {frame,reads} = await players(page,`<audio controls src="${src}"></audio>
    <button onclick="document.querySelector('audio').play()">Ring</button>`);
  await frame.getByRole("button",{name:"Ring"}).tap();
  const audio = frame.locator("audio");
  await expect.poll(()=>audio.evaluate(el=>(el as HTMLMediaElement).currentTime)).toBeGreaterThan(0);
  expect(await audio.getAttribute("src")).toBe(src);
  expect(await reads()).toEqual([]);
});

for (const theme of ["light","dark"]) test("player review carousel and cover "+theme,async({page,browserName})=>{
  const {frame}=await players(page,`<div style="overflow:hidden"><div id="track" style="display:flex">
    <div style="flex:0 0 100%">Slide one</div><div style="flex:0 0 100%"><video controls src="fade.webm"></video></div>
    <div style="flex:0 0 100%"><video controls src="bell.wav"></video></div></div></div>
    <p>Text under</p><div id="menu" hidden style="position:fixed;inset:0;background:white;z-index:999" onclick="this.remove()">Menu</div>`,false,theme);
  const play=frame.getByRole("button",{name:"Play film"});
  await expect(frame.locator("html")).toHaveCSS("zoom","1");
  await expect(play).toHaveCount(0);
  await frame.locator("#track").evaluate(e=>(e as HTMLElement).style.transform="translateX(-100%)");
  await expect(play).toBeVisible();
  const dir=process.env.CHORD_PLAYER_SHOTS;
  if(dir && browserName==="chromium") await page.screenshot({path:`${dir}/${theme}-carousel.png`,scale:"css"});
  const box=(await play.boundingBox())!;
  await frame.locator("#menu").evaluate(e=>e.removeAttribute("hidden"));
  await expect(play).toHaveCount(0);
  await page.touchscreen.tap(box.x+box.width/2,box.y+box.height/2);
  await expect(play).toBeVisible();
  await frame.locator("#track").evaluate(e=>(e as HTMLElement).style.transform="none");
  await expect(play).toHaveCount(0);
});

for (const early of [true,false]) test("player review pause autoplay "+early,async({page})=>{
  const {frame}=await players(page,`<audio controls autoplay muted src="bell.wav"></audio>${early?"<script>document.querySelector('audio').pause()</script>":""}`,true);
  const audio=frame.locator("audio");
  await expect(frame.getByText("24 of 64 KB")).toBeVisible();
  if(!early) await audio.evaluate(e=>(e as HTMLMediaElement).pause());
  await page.evaluate(()=>window.dispatchEvent(new Event("release-resource")));
  await expect(audio).toHaveJSProperty("duration",4);
  await expect(audio).toHaveJSProperty("paused",true);
});

test("player review errors reach fallbacks only after failure",async({page})=>{
  const {frame}=await players(page,`<video controls src="old.webm" onerror="out.textContent+='v'"></video>
    <audio controls><source src="gone.wav" onerror="out.textContent+='s'"></audio><p id=out>errors</p>
    <button onclick="new Audio('gone.wav').play().catch(()=>{})">Ring</button>`);
  const out=frame.locator("#out");
  await expect(out).toHaveText("errors");
  await frame.getByRole("button",{name:"Play film"}).tap();
  await expect(out).toHaveText("errorsv");
  await frame.getByRole("button",{name:"Play sound"}).tap();
  await expect(out).toHaveText("errorsvs");
  await frame.getByText("Ring").tap();
  await expect(page.getByText("Some files couldn’t be loaded.")).toBeVisible();
});

test("player review labels, focus, theme and queued progress",async({page})=>{
  const {frame}=await players(page,'<audio controls aria-label="Harbour bell" src="bell.wav"></audio><video controls title="Trip" src="fade.webm"></video>',true);
  const button=frame.getByRole("button",{name:"Play Harbour bell"});
  await button.press("Enter");
  await expect(frame.locator("audio")).toBeFocused();
  await expect(frame.getByText("24 of 64 KB")).toBeVisible();
  await expect(frame.getByRole("status").filter({hasText:"24 of"})).toHaveCount(0);
  await page.evaluate(()=>document.documentElement.dataset.theme="dark");
  await expect(frame.locator("[data-chord-control=dark]")).toHaveCount(2);
  await frame.getByRole("button",{name:"Play Trip"}).tap();
  await setSessions(page,list(false));
  await expect(frame.getByText(/Waiting for/)).toHaveCount(2);
  await setSessions(page,list());
  await expect(frame.getByText(/Waiting for/)).toHaveCount(0);
});

test("player review load alone, time fragment and reinsertion",async({page})=>{
  const {frame}=await players(page,'<audio controls src="bell.wav#t=2"></audio><script>document.querySelector("audio").load()</script>');
  const audio=frame.locator("audio");
  await expect(audio).toHaveJSProperty("duration",4);
  await expect(audio).toHaveJSProperty("paused",true);
  await expect(audio).toHaveAttribute("src",/#t=2$/);
  await audio.evaluate(e=>{Reflect.set(window,"bell",e);e.remove()});
  await frame.locator("body").evaluate(e=>e.append(Reflect.get(window,"bell")));
  await frame.getByRole("button",{name:"Play sound"}).tap();
  await expect.poll(()=>audio.evaluate(e=>(e as HTMLMediaElement).currentTime)).toBeGreaterThanOrEqual(2);
});

test("player review a wide page keeps the control centred while scrolling",async({page})=>{
  const {frame}=await players(page,'<div style="width:900px;height:180px"></div><video controls src="fade.webm"></video><div style="height:3000px"></div>');
  const button=frame.getByRole("button",{name:"Play film"});
  const centred=async()=>{
    const film=await frame.locator("video").boundingBox(), play=await button.boundingBox();
    return !!film && !!play && Math.abs(film.x+film.width/2-play.x-play.width/2)<2 &&
      Math.abs(film.y+film.height/2-play.y-play.height/2)<2;
  };
  await expect.poll(centred).toBe(true);
  await frame.locator("html").evaluate(()=>scrollTo(0,80));
  await expect.poll(centred).toBe(true);
});

test("player review hidden sound reports failure under the page",async({page})=>{
  await players(page,'<audio hidden controls src="gone.wav"></audio><script>document.querySelector("audio").load()</script>');
  await expect(page.getByText("Some files couldn’t be loaded.")).toBeVisible();
});

async function playerShot(page: Page, engine: string, theme: string, name: string) {
  const dir = process.env.CHORD_PLAYER_SHOTS;
  if (dir && engine === "chromium") await page.screenshot({path:`${dir}/${theme}-${name}.png`,scale:"css"});
}

for (const theme of ["light","dark"]) {
  for (const modal of [true,false]) test(`film controls follow an open ${modal?"dialog":"popover"} ${theme}`,async({page,browserName})=>{
    const tag=modal?"dialog":"div";
    const {frame}=await players(page,`<button onclick="box.${modal?"showModal":"showPopover"}()">Open</button>
      <${tag} id="box" ${modal?"":"popover"} style="width:300px;border:0;border-radius:12px;background:inherit;color:inherit">
      <video controls playsinline src="fade.webm" poster="map.svg"></video><p>The crossing</p></${tag}>`,false,theme);
    await frame.getByText("Open").tap();
    const play=frame.locator("#box").getByRole("button",{name:"Play film"});
    await expect(play).toBeVisible();
    await expect(frame.locator("video")).toHaveAttribute("poster",/^data:/);
    if(modal) await playerShot(page,browserName,theme,"dialog");
    await play.tap();
    await expect(frame.locator("video")).toHaveAttribute("src",/^blob:/);
  });

  test("custom player keeps its button and shows transfer results "+theme,async({page,browserName})=>{
    const {frame}=await players(page,`<div style="position:relative">
      <video controls playsinline poster="map.svg" src="bell.wav"></video>
      <div style="position:absolute;inset:0;display:grid;place-items:center">
      <button style="padding:10px 20px" onclick="document.querySelector('video').play().catch(()=>{})">Listen</button></div></div>`,true,theme);
    const button=frame.getByText("Listen");
    await expect(frame.locator("video")).toHaveAttribute("poster",/^data:/);
    await expect(frame.getByRole("button",{name:"Play film"})).toHaveCount(0);
    await button.tap();
    await expect(frame.getByText("24 of 64 KB")).toBeVisible();
    await playerShot(page,browserName,theme,"custom-loading");
    await frame.locator("video").evaluate(el=>el.setAttribute("src","gone.wav"));
    await button.tap();
    await expect(frame.getByText("This file is gone.",{exact:true})).toBeVisible();
    await expect(page.getByText("Some files couldn’t be loaded.")).toHaveCount(0);
    await playerShot(page,browserName,theme,"custom-failed");
  });
}

test("a covered failure goes below the page and changing covers reveals Play",async({page})=>{
  const {frame}=await players(page,`<style>aside{position:fixed;inset:130px 0 0;background:white;z-index:9}
    aside[data-state=closed],input:checked~aside{display:none}</style>
    <input type=checkbox><video controls src="gone.wav"></video><aside>Cover</aside>`);
  const play=frame.getByRole("button",{name:"Play film"});
  await expect(play).toHaveCount(0);
  await frame.locator("aside").evaluate(el=>el.setAttribute("data-state","closed"));
  await expect(play).toBeVisible();
  await frame.locator("aside").evaluate(el=>el.removeAttribute("data-state"));
  await expect(play).toHaveCount(0);
  await frame.locator("input").tap();
  await expect(play).toBeVisible();
  await frame.locator("input").tap();
  await frame.locator("video").evaluate(el=>(el as HTMLVideoElement).load());
  await expect(page.getByText("Some files couldn’t be loaded.")).toBeVisible();
  await expect(frame.getByText("This file is gone.",{exact:true})).toBeHidden();
});

test("still controls settle and resume for a scripted animation",async({page})=>{
  const {frame}=await players(page,'<audio controls src="bell.wav"></audio>');
  const button=frame.getByRole("button",{name:"Play sound"});
  await expect(button).toBeVisible();
  const stats=await frame.locator("audio").evaluate(async el=>{
    const original=document.elementsFromPoint;
    let hits=0;
    document.elementsFromPoint=function(x,y){hits++;return original.call(this,x,y)};
    const start=performance.now();
    for(let i=0;i<32;i++) await new Promise(requestAnimationFrame);
    document.elementsFromPoint=original;
    const elapsed=performance.now()-start;
    await el.animate([{transform:"none"},{transform:"translateY(90px)"}],{duration:350,fill:"forwards"}).finished;
    return {hits,elapsed};
  });
  expect(stats.hits).toBeLessThan(10+stats.elapsed/250);
  await expect.poll(async()=>{
    const audio=(await frame.locator("audio").boundingBox())!, play=(await button.boundingBox())!;
    return Math.abs(play.y+play.height/2-audio.y-audio.height/2);
  }).toBeLessThan(2);
});

test("remote players keep native errors and controls",async({page})=>{
  const {frame,reads}=await players(page,`<p id="log"></p>
    <video controls src="https://example.test/a.mp4" onerror="document.querySelector('p').textContent='fallback'"></video>
    <audio controls src="//example.test/a.wav"></audio><video controls src="http://example.test/b.mp4"></video>`);
  await expect(frame.locator("#log")).toHaveText("fallback");
  await expect(frame.locator("[data-chord-player]")).toHaveCount(0);
  await expect(page.getByText("Some files couldn’t be loaded.")).toBeVisible();
  expect(await reads()).toEqual([]);
});

test("detached Audio keeps its fallback until the local request fails",async({page})=>{
  const {frame}=await players(page,`<p id=o>waiting</p><script>const a=new Audio("bell.wav");a.onerror=()=>o.textContent="error"</script>
    <button onclick="a.play().then(()=>this.textContent='Playing')">Ring</button>`);
  await expect(frame.locator("#o")).toHaveText("waiting");
  await frame.getByText("Ring").tap();
  await expect(frame.getByText("Playing")).toBeVisible();
  await expect(frame.locator("#o")).toHaveText("waiting");
});

test.describe("Android waiting film",()=>{
  test.use({userAgent:"Mozilla/5.0 (Linux; Android 14; wv)"});
  test("the WebView placeholder leaves with the temporary control",async({page})=>{
    const {frame}=await players(page,'<video controls src="fade.webm"></video>');
    const video=frame.locator("video");
    await expect(video).toHaveAttribute("poster",/^data:image\/svg/);
    await frame.getByRole("button",{name:"Play film"}).tap();
    await expect(video).toHaveAttribute("src",/^blob:/);
    await expect(video).not.toHaveAttribute("poster",/.+/);
  });
});

for (const mode of ["direct","relay","sticky","paused","second","elsewhere","busy","revoked","large","closed","stalled",undefined] as const) {
  test(`shown browser page on ${mode ?? "older computer"}`, async ({page}) => {
    const row = {...rows[0],id:"browser", caption:"Ferries to Vinga",browser:"localhost:5173",files:[rows[0].files[0]]};
    await installFakePhone(page,{sessions:list(), conversations:{ferry:{snapshot:null,browser:mode,media:[row],
      presented:{"browser/0":copy(drawing(true))},history:{cut:false,presentations:[row],items:[
        {at:NOW-2000,event:{type:"turnStarted",messages:[]}},
        {at:NOW-1000,event:text("words","Here is the timetable for Vinga.")},
        {at:NOW,event:{type:"toolStarted",call:"tool",parent:null,name:"mcp__chord__browser_open",kind:"mcp"}},
        {at:NOW,event:{type:"toolInput",call:"tool",parent:null,delta:null,truncated:false,input:{url:"http://localhost:5173",present:true}}},
        {at:NOW,event:finish("tool")},{at:NOW,event:end()}
      ]}}}});
    await page.goto("/");
    await page.getByTestId("session-row").first().click();
    const card=page.getByTestId("presentation-card");
    await expect(card).toContainText("Page · localhost:5173");
    await expect(card.locator("img")).toBeVisible();
    const shot=async(name:string)=>{
      if(process.env.CHORD_BROWSER_SHOTS && test.info().project.name==="phone")
        await page.screenshot({path:process.env.CHORD_BROWSER_SHOTS+"/"+name+".png",scale:"css"});
    };
    if(mode==="relay") await shot("card");
    await card.click();
    const view=page.getByTestId("presentation-viewer");
    await expect(view).toContainText("localhost:5173");
    const picture=page.getByTestId("browser-picture");
    await expect(picture).toBeVisible();
    if(mode==="direct" || mode==="relay" || mode==="sticky"){
      await expect(view).toContainText("Streaming from Studio");
      await expect(view).not.toContainText("/new");
      await expect(view).toContainText("Ferries to Vinga");
      await shot(mode);
      if (mode === "direct" && test.info().project.name === "phone") {
        const cdp = await page.context().newCDPSession(page);
        const touch = (type:"touchStart"|"touchMove"|"touchEnd",y:number) =>
          cdp.send("Input.dispatchTouchEvent",{type,touchPoints:type==="touchEnd"?[]:[{x:118,y}]});
        const movement = async () => (await heard(page)).calls
          .filter(c=>c.method==="phone_browser" && Number(c.params.x)===118)
          .reduce((sum,c)=>sum+Number(c.params.dy ?? 0),0);
        await touch("touchStart",430);
        await touch("touchMove",390);
        await touch("touchMove",330);
        await touch("touchEnd",330);
        await expect.poll(movement).toBeGreaterThan(100);
        const initial=(await picture.boundingBox())!.width;
        await cdp.send("Input.dispatchTouchEvent",{type:"touchStart",touchPoints:[{x:100,y:300,id:1},{x:200,y:300,id:2}]});
        await cdp.send("Input.dispatchTouchEvent",{type:"touchMove",touchPoints:[{x:80,y:300,id:1},{x:300,y:300,id:2}]});
        await cdp.send("Input.dispatchTouchEvent",{type:"touchEnd",touchPoints:[]});
        await expect.poll(async()=> (await picture.boundingBox())!.width).toBeGreaterThan(initial);
      }
      if(mode==="sticky"){
        await picture.dispatchEvent("wheel",{deltaY:-90});
        await expect(view).not.toContainText("Waiting for the computer");
      }
      await picture.dispatchEvent("wheel",{deltaY:90});
      if (mode==="sticky") {
        await expect(view).toContainText("Waiting for the computer");
        await expect.poll(async()=> (await heard(page)).calls.some(c=>c.method==="phone_browser" && Number(c.params.dy)>0)).toBeTruthy();
        await page.evaluate(() => window.dispatchEvent(new Event("refill")));
        await expect(view).not.toContainText("Waiting for the computer");
      }
      if(mode==="relay"){
        await expect.poll(async()=> (await picture.boundingBox())!.y).toBeLessThan(0);
        await picture.dispatchEvent("wheel",{deltaY:1800});
        await expect(view).toContainText("Waiting for the computer");
        await expect.poll(async()=> (await heard(page)).calls.some(c=>c.method==="phone_browser" && Number(c.params.dy)>0)).toBeTruthy();
        await shot("waiting");
        await page.evaluate(() => window.dispatchEvent(new Event("refill")));
        await expect(view).not.toContainText("Waiting for the computer");
        await picture.dispatchEvent("wheel",{deltaY:1800});
        await expect(view).not.toContainText("Waiting for the computer");
        const end=(await picture.boundingBox())!.y;
        await picture.dispatchEvent("wheel",{deltaY:-90});
        await expect.poll(async()=> (await picture.boundingBox())!.y).toBeGreaterThan(end);
        if(test.info().project.name==="phone"){
          const cdp=await page.context().newCDPSession(page);
          const touch=(type:"touchStart"|"touchMove"|"touchEnd",ys:number[]) =>
            cdp.send("Input.dispatchTouchEvent",{type,touchPoints:ys.map((y,id)=>({x:180,y,id}))});
          await touch("touchStart",[320,420]);
          await touch("touchMove",[290,450]);
          await touch("touchEnd",[]);
          const stage=view.getByRole("group",{name:"Browser page"});
          const box=(await stage.boundingBox())!;
          await expect.poll(async()=> (await picture.boundingBox())!.width).toBeGreaterThan(box.width);
          for(let n=0;n<3;n++){
            await touch("touchStart",[800]);
            await touch("touchMove",[120]);
            await touch("touchEnd",[]);
          }
          await expect.poll(async()=>{
            const img=(await picture.boundingBox())!;
            return img.y+img.height;
          }).toBeGreaterThanOrEqual(box.y+box.height-1);
        }
      }
      await expect.poll(async()=> (await heard(page)).calls.some(c=>c.method==="phone_browser" && Number(c.params.dy)>0)).toBeTruthy();
    }else{
      if(mode==="large") await expect(picture).toHaveAttribute("src",/^data:image\/jpeg/);
      if(mode==="busy" || mode==="revoked" || mode==="large"){
        await expect(view).toContainText(mode==="busy"?"is busy":mode==="revoked"?"no longer available":"too large");
        await expect(view.getByRole("button",{name:"Try again"})).toBeVisible();
      }
      if(mode==="paused") await expect(view).toContainText("Page paused");
      if(mode==="second") await expect(view).toContainText("Another phone");
      if(mode==="elsewhere") await expect(view).toContainText("another computer");
      if(mode!=="stalled") await expect(view).toContainText("From Studio,");
      if(mode==="closed") {await expect(view).toContainText("closed on Studio"); await shot("closed");}
      if(mode==="stalled") await expect(view).toContainText("Streaming from Studio");
    }
    await page.getByTestId("media-close").click();
    await expect.poll(async()=> (await heard(page)).calls.some(c=>c.method==="phone_browser" && c.params.stop)).toBeTruthy();
    await page.getByTestId("top-menu").click();
    await page.getByTestId("menu-media").click();
    await expect(page.getByTestId("media-row")).toContainText("Page");
    await expect(page.getByTestId("media-row").locator("img")).toBeVisible();
    if(mode==="relay") await shot("media");
  });
}
