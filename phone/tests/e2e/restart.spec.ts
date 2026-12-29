// What a new page makes of the place the last one stored.
import { expect, test, type Page } from "@playwright/test";
import { LAB, machine, NOW, session, STUDIO } from "../lists";
import type { FakeConversation, FakePhone } from "./fake";
import { installFakePhone, setSessions, tellGate } from "./fake";
import type { SessionsList } from "../../src/phone";

const KEY = "chord-phone-place-v1";
const text = (name: string, body: string, mime = "text/markdown") => ({
  mime, digest: name, changed: false, data: Buffer.from(body).toString("base64"),
});
const svg = '<svg xmlns="http://www.w3.org/2000/svg" width="160" height="160"><circle cx="80" cy="80" r="60"/></svg>';
const files = {
  document: text("walk.md", "# Walk\n\n![Path](path.svg)\n\n" + "A long paragraph.\n\n".repeat(120)),
  image: text("map.svg", svg, "image/svg+xml"),
  diagram: text("way.mmd", "graph TD; Gate-->Pond", "text/plain"),
  page: text("map.html", '<div style="height:4000px">Map</div>', "text/html"),
};
type Kind = keyof typeof files;
const list = (sessions = [session("walk", "Walk", { held: true })], device = STUDIO, name = "Studio"): SessionsList => ({
  inAccount: true, relay: { state: "connected" }, machines: [machine(device, name, { phonePresentations: true })], sessions,
});
function options(kind: Kind = "document", over: Partial<FakeConversation> = {}): FakePhone {
  const row = { id: "guide", caption: "Field guide", at: NOW, files: [{ index: 0, name: files[kind].digest, kind, size: 4000 }] };
  return { sessions: list(), conversations: { walk: {
    snapshot: null, media: [row], history: { cut: false, items: [], presentations: [row] },
    presented: { "guide/0": files[kind], "guide/0/path.svg": files.image }, ...over,
  } } };
}
/** Starts the app over a stored place. */
async function start(page: Page, phone: FakePhone, place: object) {
  await installFakePhone(page, phone);
  await page.addInitScript(([key, value]) => {
    if (window === window.top && !sessionStorage.getItem("placed")) {
      sessionStorage.setItem("placed", "yes");
      localStorage.setItem(key, value);
    }
  }, [KEY, JSON.stringify({ device: null, screen: "session", machine: STUDIO, token: "walk", ...place })]);
  await page.goto("/");
}
/** The app as the system starts it after the last page ended without a
    word: an ordinary reload says goodbye first. */
async function crash(page: Page, phone: FakePhone) {
  const place = await record(page);
  const next = await page.context().newPage();
  await page.close();
  await start(next, phone, place);
  return next;
}
const record = (page: Page) => page.evaluate(key => JSON.parse(localStorage.getItem(key) ?? "null"), KEY);
const viewer = (page: Page) => page.getByTestId("presentation-viewer");

const shots = process.env.CHORD_PHONE_SHOTS;
for (const look of shots ? ["modern", "terminal"] : ["modern"]) for (const appearance of shots ? ["light", "dark"] : ["light"]) {
  for (const [over, place] of [["a file", { viewer: "guide", index: 0 }], ["Media", { media: true }], ["the menu", { menu: true }]] as const) {
    test(`a computer gone from the account under ${over} says so and leads to the sessions, ${look} ${appearance}`, async ({ page }) => {
      await start(page, { ...options(), sessions: list([], LAB, "Laptop"), appearance: { look: { look, appearance }, themes: [] } }, place);
      const top = over === "a file" ? viewer(page) : over === "Media" ? page.getByTestId("media") : page.getByTestId("conversation");
      await expect(top).toContainText("This computer was removed from your account.");
      if (shots) await page.screenshot({ scale: "css", path: `${shots}/${test.info().project.name}-${over.replace(" ", "-")}-${look}-${appearance}.png` });
      await top.getByTestId("to-sessions").click();
      await expect(page.getByTestId("sessions")).toBeVisible();
      await expect(page.locator("dialog[open]")).toHaveCount(0);
      await expect.poll(() => page.evaluate(() => history.state?.depth ?? 0)).toBe(0);
    });
  }
}

test("a computer that is only late is waited for", async ({ page }) => {
  const late = list([]);
  late.relay = { state: "connecting" };
  late.machines = [];
  await start(page, { ...options(), sessions: late }, { viewer: "guide", index: 0 });
  await expect(viewer(page)).toContainText("Connecting…");
  await setSessions(page, list());
  await expect(page.getByTestId("presented-document")).toContainText("Walk");
});

test("Media over a session that is gone says so", async ({ page }) => {
  await start(page, { ...options(), sessions: list([]) }, { media: true });
  const media = page.getByTestId("media");
  await expect(media).toContainText("This session is no longer on Studio.", { timeout: 10_000 });
  await media.getByTestId("to-sessions").click();
  await expect(page.getByTestId("sessions")).toBeVisible();
});

test("a file that never showed is not opened by the next start", async ({ page }) => {
  const phone = options("image", { holdFull: true });
  await start(page, phone, { viewer: "guide", index: 0, media: true });
  await expect(viewer(page)).toContainText("Loading…");
  expect((await record(page)).opening).toBe(true);
  const next = await crash(page, phone);
  await expect(next.getByTestId("media")).toContainText("Field guide");
  await expect(viewer(next)).toHaveCount(0);
  await next.goBack();
  await expect(next.getByTestId("media")).toHaveCount(0);
  await expect(next.getByTestId("conversation")).toBeVisible();
});

test("a lock while a file loads is not held against it", async ({ page }) => {
  await start(page, options("image", { holdFull: true }), { viewer: "guide", index: 0 });
  await expect(viewer(page)).toContainText("Loading…");
  await tellGate(page, { state: "locked", ask: false });
  await expect(page.getByTestId("locked")).toBeVisible();
  await page.reload();
  await expect(viewer(page)).toBeVisible();
});

for (const kind of Object.keys(files) as Kind[]) {
  test(`a ${kind} that showed comes back at every start, and Back leaves no entry behind`, async ({ page }) => {
    await start(page, options(kind), { viewer: "guide", index: 0 });
    for (let i = 0; i < 3; i++) {
      await expect(viewer(page)).toBeVisible();
      await expect.poll(async () => (await record(page)).opening).toBeUndefined();
      await expect(viewer(page).getByRole("status")).toHaveCount(0);
      if (i < 2) await page.reload();
    }
    await page.goBack();
    await expect(viewer(page)).toHaveCount(0);
    await expect(page.getByTestId("conversation")).toBeVisible();
    await page.goBack();
    await expect(page.getByTestId("sessions")).toBeVisible();
    // The first entry of the app is the one it opened on.
    await page.goBack();
    expect(page.url()).toBe("about:blank");
  });
}

test("a conversation reloaded with nothing over it leaves no entry behind", async ({ page }) => {
  await installFakePhone(page, options());
  await page.goto("/");
  for (let i = 0; i < 3; i++) {
    await page.getByTestId("session-row").first().click();
    await expect(page.getByTestId("presentation-card")).toBeVisible();
    await page.reload();
    await expect(page.getByTestId("sessions")).toBeVisible();
    await expect.poll(() => page.evaluate(() => history.state?.depth ?? 0)).toBe(0);
  }
  await page.goBack();
  expect(page.url()).toBe("about:blank");
});

test("a sent picture in a session that is gone leads to the sessions", async ({ page }) => {
  await start(page, { ...options(), sessions: list([]) }, { picture: "sent", attachment: 0 });
  const picture = page.getByTestId("picture-viewer");
  await expect(picture).toContainText("This session is no longer on Studio.", { timeout: 10_000 });
  if (shots) await page.screenshot({ scale: "css", path: `${shots}/${test.info().project.name}-picture-gone.png` });
  await picture.getByTestId("to-sessions").click();
  await expect(page.getByTestId("sessions")).toBeVisible();
  await expect(picture).toHaveCount(0);
});

test("a document whose picture has not arrived is opened by the next start", async ({ page }) => {
  const phone = options("document", { holdResource: "path.svg" });
  await start(page, phone, { viewer: "guide", index: 0 });
  await expect(page.getByTestId("presented-document")).toContainText("Walk");
  await expect.poll(async () => (await record(page)).opening).toBeUndefined();
  const next = await crash(page, phone);
  await expect(next.getByTestId("presented-document")).toContainText("Walk");
  await expect.poll(async () => (await record(next)).opening).toBeUndefined();
  await next.evaluate(() => window.dispatchEvent(new Event("release-resource")));
  await expect(next.getByTestId("presented-document").locator("img")).toBeVisible();
  await expect.poll(async () => (await record(next)).opening).toBeUndefined();
});

test("an expired notification says so and leaves the last file closed", async ({ page }) => {
  await installFakePhone(page, { ...options(), resolutions: ["expired"] });
  await page.goto("/");
  const said = page.getByText("This notification has expired.");
  await expect(said).toBeVisible();
  await page.getByTestId("session-row").first().click();
  await page.getByTestId("presentation-card").click();
  await expect(page.getByTestId("presented-document")).toContainText("Walk");
  await expect.poll(async () => (await record(page))?.viewer).toBe("guide");
  await page.reload();
  await expect(said).toBeVisible();
  await expect(viewer(page)).toHaveCount(0);
});

test("a file is written as it opens, and its place while scrolling goes on", async ({ page }) => {
  await installFakePhone(page, options());
  await page.goto("/");
  await page.getByTestId("session-row").first().click();
  await expect(page.getByTestId("presentation-card")).toBeVisible();
  // No timer of the page's runs out, so only what is written at once is.
  await page.evaluate(() => {
    const real = window.setTimeout;
    window.setTimeout = ((run: () => void, after?: number, ...rest: unknown[]) => after === 300 ? 0 : real(run, after, ...rest)) as typeof window.setTimeout;
  });
  await page.getByTestId("presentation-card").click();
  await expect.poll(async () => (await record(page))?.viewer).toBe("guide");
  await page.reload();
  const doc = page.getByTestId("presented-document");
  await expect(doc).toContainText("Walk");
  const stored = await doc.evaluate(async (el, key) => {
    const until = performance.now() + 3000;
    for (let i = 1; performance.now() < until; i++) {
      el.scrollTop = 100 + i % 200;
      await new Promise(resolve => requestAnimationFrame(resolve));
      const { y } = JSON.parse(localStorage.getItem(key)!);
      if (y >= 100) return y;
    }
    return 0;
  }, KEY);
  expect(stored).toBeGreaterThanOrEqual(100);
});

test("scrolling writes the place now and then, and at once as the app is hidden", async ({ page }) => {
  await start(page, options(), { viewer: "guide", index: 0 });
  const doc = page.getByTestId("presented-document");
  await expect(doc).toContainText("Walk");
  await expect.poll(async () => (await record(page)).opening).toBeUndefined();
  const writes = await doc.evaluate(async (el, key) => {
    let count = 0;
    const set = Storage.prototype.setItem;
    Storage.prototype.setItem = function (name, value) {
      if (name === key) count += 1;
      set.call(this, name, value);
    };
    for (let i = 1; i <= 30; i++) {
      el.scrollTop = i * 10;
      await new Promise(resolve => requestAnimationFrame(resolve));
    }
    return count;
  }, KEY);
  expect(writes).toBeLessThan(10);
  await expect.poll(async () => (await record(page)).y).toBe(300);
  const hidden = await doc.evaluate((el, key) => {
    el.scrollTop = 480;
    Object.defineProperty(document, "hidden", { configurable: true, value: true });
    document.dispatchEvent(new Event("visibilitychange"));
    return JSON.parse(localStorage.getItem(key)!).y;
  }, KEY);
  expect(hidden).toBe(480);
});
