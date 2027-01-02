import { expect, test, type Page } from "@playwright/test";
import { machine, session, STUDIO, NOW } from "../lists";
import { heard, installFakePhone, setConversation, setSessions, tellAgain, tellGate, type FakePhone } from "./fake";
import type { Presentation } from "../../src/presentations";
import type { GateView, SessionsList } from "../../src/phone";

const row: Presentation = {
  id: "guide", caption: "Field guide", at: NOW,
  files: [0, 1].map(index => ({ index, name: index + ".md", kind: "document", size: 4000 })),
};
const copy = (name: string) => ({
  mime: "text/markdown", digest: name, changed: false,
  data: Buffer.from("# " + name + "\n\n" + "A long private paragraph.\n\n".repeat(120)).toString("base64"),
});
function list(online = true): SessionsList {
  return { inAccount: true, relay: { state: "connected" },
    machines: [machine(STUDIO, "Studio", { phonePresentations: true, follows: online ? "held" : "away", state: online ? "online" : "asleep" })],
    sessions: [session("walk", "Walk", { held: online })] };
}
function options(): FakePhone {
  return { sessions: list(), conversations: { walk: {
    snapshot: null, media: [row], history: { cut: false, items: [], presentations: [row] },
    presented: { "guide/0": copy("First"), "guide/1": copy("Second") },
  } } };
}
async function open(page: Page) {
  await installFakePhone(page, options());
  await page.goto("/");
  await page.getByTestId("session-row").first().click();
  await page.getByTestId("presentation-card").click();
  await page.getByTestId("choose-file").last().click();
  const doc = page.getByTestId("presented-document");
  await expect(doc).toContainText("Second");
  await doc.evaluate(el => new Promise<void>(resolve => {
    el.addEventListener("scroll", () => resolve(), { once: true });
    el.scrollTop = 612;
  }));
  await expect.poll(() => doc.evaluate(el => el.scrollTop)).toBe(612);
}
async function lock(page: Page) {
  await tellGate(page, { state: "locked", ask: false });
  await expect(page.getByTestId("locked")).toBeVisible();
  await expect(page.getByTestId("presentation-viewer")).toHaveCount(0);
}
for (const restart of [false, true]) {
  test(`unlock restores the second file and reading position after ${restart ? "a web view restart" : "app lock"}`, async ({ page }) => {
    await open(page);
    await lock(page);
    if (restart) await page.reload();
    else await tellGate(page, { state: "open", ask: false });
    const doc = page.getByTestId("presented-document");
    await expect(doc).toBeVisible();
    await expect(doc).toContainText("Second");
    await expect.poll(() => doc.evaluate(el => el.scrollTop)).toBe(612);
    await page.goBack();
    await expect(page.getByTestId("presentation-viewer")).toHaveCount(0);
    await expect(page.getByTestId("conversation")).toBeVisible();
    await page.goBack();
    await expect(page.getByTestId("sessions")).toBeVisible();
  });
}

test("locking before the last scroll event preserves the visible paragraph", async ({ page }) => {
  await open(page);
  const doc = page.getByTestId("presented-document");
  await doc.evaluate(el => {
    el.scrollTop = 850;
    (window as unknown as { __TELL_GATE__: (v: GateView) => void }).__TELL_GATE__({ state: "locked", ask: false });
  });
  await expect(page.getByTestId("locked")).toBeVisible();
  await tellGate(page, { state: "open", ask: false });
  await expect(doc).toContainText("Second");
  await expect.poll(() => doc.evaluate(el => el.scrollTop)).toBe(850);
});

test("returning offline and rereading a shorter Media list keeps the open file", async ({ page }) => {
  await installFakePhone(page, options());
  await page.goto("/");
  await page.getByTestId("session-row").first().click();
  await page.getByTestId("top-menu").click();
  await page.getByTestId("menu-media").click();
  await page.getByTestId("media-row").click();
  await page.getByTestId("choose-file").last().click();
  const doc = page.getByTestId("presented-document");
  await expect(doc).toContainText("Second");
  await page.evaluate(() => {
    Object.defineProperty(document, "visibilityState", { configurable: true, value: "hidden" });
    document.dispatchEvent(new Event("visibilitychange"));
  });
  await setSessions(page, list(false));
  await page.evaluate(() => {
    Reflect.deleteProperty(document, "visibilityState");
    document.dispatchEvent(new Event("visibilitychange"));
  });
  await expect(doc).toContainText("Second");
  await lock(page);
  await tellGate(page, { state: "open", ask: false });
  await expect(doc).toContainText("Second");
  await setConversation(page, "walk", { snapshot: null, media: [], history: { cut: false, items: [], presentations: [] } });
  await setSessions(page, list());
  await tellAgain(page);
  await expect(page.getByTestId("media")).toContainText("Nothing presented yet");
  await expect(doc).toContainText("Second");
  await page.goBack();
  await expect(page.getByTestId("media")).toBeVisible();
  await page.goBack();
  await expect(page.getByTestId("media")).toHaveCount(0);
  await expect(page.getByTestId("conversation")).toBeVisible();
});

test("a missing presentation after process death stays in the viewer", async ({ page, context }) => {
  await open(page);
  await lock(page);
  await page.close();
  const next = await context.newPage();
  await installFakePhone(next, { sessions: list(), conversations: { walk: {
    snapshot: null, history: { cut: false, items: [], presentations: [] },
  } } });
  await next.goto("/");
  const viewer = next.getByTestId("presentation-viewer");
  await expect(viewer.getByRole("alert")).toBeVisible();
  await setConversation(next, "walk", options().conversations!.walk);
  await viewer.getByText("Try again").click();
  await expect(next.getByTestId("presented-document")).toContainText("Second");
  await next.goBack();
  await expect(viewer).toHaveCount(0);
  await expect(next.getByTestId("conversation")).toBeVisible();
  await next.reload();
  await expect(next.getByTestId("sessions")).toBeVisible();
});

test("a notification waiting on startup takes precedence over the reader", async ({ page, context }) => {
  await open(page);
  await lock(page);
  await page.close();
  const next = await context.newPage();
  const sessions = list();
  sessions.sessions.push(session("another", "Other session", { held: true }));
  await installFakePhone(next, { sessions, conversations: { another: { snapshot: null, history: { cut: false, items: [] } } },
    resolutions: [{ machine: STUDIO, token: "another", request: null, name: null, title: "Other session", project: null }] });
  await next.goto("/");
  await expect(next.getByTestId("conversation-title")).toHaveText("Other session");
  await expect(next.getByTestId("presentation-viewer")).toHaveCount(0);
  await next.goBack();
  await expect(next.getByTestId("sessions")).toBeVisible();
});

test("settings and a composer sheet return with the draft and their Back steps", async ({ page }) => {
  await installFakePhone(page, options());
  await page.goto("/");
  await page.getByTestId("settings-button").click();
  await page.getByTestId("settings-machines").click();
  await expect(page.getByRole("dialog")).toBeVisible();
  await lock(page);
  await page.reload();
  await expect(page.getByRole("dialog", { name: "Machines" })).toBeVisible();
  await page.goBack();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.getByTestId("settings")).toBeVisible();
  await page.goBack();
  await page.getByTestId("session-row").first().click();
  await page.getByTestId("composer-field").fill("Private draft");
  await page.getByTestId("composer-controls").click();
  await lock(page);
  await tellGate(page, { state: "open", ask: false });
  await expect(page.getByTestId("controls-sheet")).toBeVisible();
  await page.goBack();
  await expect(page.getByTestId("controls-sheet")).toHaveCount(0);
  await expect(page.getByTestId("composer-field")).toHaveValue("Private draft");
  expect(await page.evaluate(() => JSON.stringify(localStorage))).not.toContain("Private draft");
  await expect.poll(async () => (await heard(page)).outgoing).toContain("Private draft");
});

test("a sent picture stays open across a web view restart", async ({ page }) => {
  const image = { mediaType: "image/png", data: "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jRZkAAAAASUVORK5CYII=" };
  await installFakePhone(page, { sessions: list(), conversations: { walk: {
    snapshot: null, images: { photo: image }, thumbnails: { photo: image },
    history: { cut: false, items: [{ at: NOW, event: {
      type: "message", message: "sent", text: "The path", state: "sent", error: null,
      images: [{ data: "", mediaType: image.mediaType, ref: "sent/0", picture: { id: "photo", width: 1, height: 1 } }],
    } }] },
  } } });
  await page.goto("/");
  await page.getByTestId("session-row").first().click();
  await page.getByTestId("sent-image").click();
  const picture = page.getByTestId("picture-viewer").locator("img");
  await expect(picture).toBeVisible();
  await lock(page);
  expect(await page.evaluate(() => JSON.stringify(localStorage))).not.toContain(image.data);
  await page.reload();
  await expect(picture).toBeVisible();
  await page.goBack();
  await expect(page.getByTestId("picture-viewer")).toHaveCount(0);
  await expect(page.getByTestId("conversation")).toBeVisible();
});

test("a project choice over a draft still picks after unlock", async ({ page }) => {
  const sessions = list();
  sessions.machines[0].phoneStart = true;
  await installFakePhone(page, { sessions });
  await page.goto("/");
  await page.getByTestId("new-session-button").click();
  await page.getByTestId("new-message").fill("A new path");
  await page.getByTestId("pick-Project").click();
  const option = page.getByRole("option", { name: "empty" });
  await expect(option).toBeVisible();
  await lock(page);
  await tellGate(page, { state: "open", ask: false });
  await option.click();
  await expect(page.getByTestId("pick-Project")).toContainText("empty");
  await expect(page.getByTestId("new-message")).toHaveValue("A new path");
});

test("the HTML reader resumes scrolling with the script guard intact", async ({ page }) => {
  const phone = options();
  const walk = phone.conversations!.walk;
  walk.history!.presentations = [{ ...row, files: [{ index: 0, name: "map.html", kind: "page", size: 100 }] }];
  walk.presented = { "guide/0": { ...copy('<div style="height:4000px">Map</div>'), mime: "text/html" } };
  await installFakePhone(page, phone);
  await page.goto("/");
  await page.getByTestId("session-row").first().click();
  await page.getByTestId("presentation-card").click();
  const body = page.frameLocator("iframe[data-testid=presented-page]").frameLocator("iframe").locator("body");
  await expect(body).toContainText("Map");
  await body.evaluate(el => el.ownerDocument.defaultView!.scrollTo(0, 740));
  await expect.poll(() => page.evaluate(() => JSON.parse(localStorage.getItem("chord-phone-place-v1") ?? "{}").y)).toBe(740);
  await lock(page);
  await page.reload();
  await expect.poll(() => body.evaluate(el => el.ownerDocument.defaultView!.scrollY)).toBe(740);
  await expect(page.getByText("Run scripts")).toHaveCount(0);
});

const shots = process.env.CHORD_PHONE_SHOTS;
for (const look of shots ? ["modern", "terminal"] : ["modern"]) for (const appearance of shots ? ["light", "dark"] : ["light"]) {
  test(`image zoom and pan after unlock, ${look} ${appearance}`, async ({ page, browserName }) => {
    test.skip(browserName !== "chromium");
    const phone = options();
    const walk = phone.conversations!.walk;
    walk.history!.presentations = [{ ...row, files: [{ index: 0, name: "map.svg", kind: "image", size: 220 }] }];
    const map = '<svg xmlns="http://www.w3.org/2000/svg" width="360" height="600"><rect width="360" height="600" fill="#e1edda"/><path stroke="#5396af" stroke-width="48" fill="none" d="M22,0 Q300,220 160,370 T230,600"/><circle fill="#9a4438" cx="150" cy="300" r="16"/></svg>';
    walk.presented = { "guide/0": { data: Buffer.from(map).toString("base64"), mime: "image/svg+xml", digest: "map", changed: false } };
    await installFakePhone(page, { ...phone, appearance: { look: { look, appearance }, themes: [] } });
    await page.goto("/");
    await page.getByTestId("session-row").first().click();
    await page.getByTestId("presentation-card").click();
    const image = page.getByTestId("presentation-viewer").locator("[data-zoom] img");
    await expect.poll(() => image.evaluate((img: HTMLImageElement) => img.naturalWidth)).toBe(360);
    await expect(page.getByTestId("presented-opening")).toHaveCount(0);
    const cdp = await page.context().newCDPSession(page);
    for (const [type, gap] of [["touchStart", 40], ["touchMove", 85], ["touchEnd", 0]] as const) {
      await cdp.send("Input.dispatchTouchEvent", { type, touchPoints: gap ? [{ x: 180-gap, y: 450 }, { x: 180+gap, y: 450 }] : [] });
    }
    await expect.poll(async () => (await image.boundingBox())!.width).toBeGreaterThan(600);
    const before = await image.boundingBox();
    await lock(page);
    await page.reload();
    await expect.poll(() => image.boundingBox()).toEqual(before);
    if (shots) await page.screenshot({ scale: "css", path: shots + "/" + look + "-" + appearance + ".png" });
  });
}

test("a missing preceding file leaves the original file number intact", async ({ page, context }) => {
  await open(page);
  await lock(page);
  await page.close();
  const next = await context.newPage();
  const phone = options();
  phone.conversations!.walk.history!.presentations = [{ ...row, files: [row.files[1]] }];
  await installFakePhone(next, phone);
  await next.goto("/");
  await expect(next.getByTestId("presented-document")).toContainText("Second");
});

test("Back from an enlarged illustration returns to the restored document", async ({ page }) => {
  const phone = options();
  const walk = phone.conversations!.walk;
  walk.presented!["guide/0"] = copy("Map\n\n![Path](path.svg)");
  walk.presented!["guide/0/path.svg"] = {
    digest: "path", changed: false, mime: "image/svg+xml",
    data: Buffer.from('<svg xmlns="http://www.w3.org/2000/svg" width="160" height="160"><circle cx="80" cy="80" r="60"/></svg>').toString("base64"),
  };
  await installFakePhone(page, phone);
  await page.goto("/");
  await page.getByTestId("session-row").first().click();
  await page.getByTestId("presentation-card").click();
  const doc = page.getByTestId("presented-document");
  await doc.getByAltText("Path").click();
  const enlarged = page.getByRole("dialog", { name: "Path" });
  await expect(enlarged).toBeVisible();
  await lock(page);
  await page.reload();
  await expect(enlarged.getByRole("img")).toBeVisible();
  await page.goBack();
  await expect(enlarged).toHaveCount(0);
  await expect(doc).toBeVisible();
  await page.goBack();
  await expect(doc).toHaveCount(0);
  await expect(page.getByTestId("conversation")).toBeVisible();
});

test("a reply sheet reopened after process death uses the sealed draft", async ({ page, context }) => {
  const phone = options();
  await installFakePhone(page, { ...phone, resolutions: [{
    machine: STUDIO, token: "walk", title: "Walk", request: null, project: null, name: "Studio",
    presentation: { id: row.id, row, closing: "Private closing words" },
  }] });
  await page.goto("/");
  const sheet = page.getByTestId("presentation-sheet");
  await sheet.getByTestId("composer-field").fill("Work in progress");
  await sheet.getByTestId("sheet-toggle").click();
  await page.getByTestId("choose-file").last().click();
  await expect(page.getByTestId("presented-document")).toContainText("Second");
  await lock(page);
  await expect.poll(async () => (await heard(page)).outgoing).toContain("Work in progress");
  const outgoing = (await heard(page)).outgoing!;
  const storage = await page.evaluate(() => JSON.stringify(localStorage));
  expect(storage).not.toMatch(/Work in progress|Private closing words|Field guide|private paragraph/);
  await page.close();
  const next = await context.newPage();
  await installFakePhone(next, { ...phone, outgoing });
  await next.goto("/");
  await expect(next.getByTestId("presented-document")).toContainText("Second");
  const toggle = next.getByTestId("sheet-toggle");
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
  await toggle.click();
  await expect(next.getByTestId("presentation-sheet").getByTestId("composer-field")).toHaveValue("Work in progress");
});
