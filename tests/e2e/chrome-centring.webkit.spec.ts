import { expect, test, type Page } from "@playwright/test";
import { PROJECT, dropped, installFakeCore, startNew, tellRemote } from "./fake";

/**
 * The words of the window's chrome stand in the middle of their row, in
 * WebKit, which is the app's own webview on macOS: the status bar's in the
 * row the eye takes for the bar, and the pane headers' titles in their
 * header. A run of text stands in the middle when its
 * capitals, from the baseline up by the face's cap height, are as far from
 * the row's top as from its foot, give or take a pixel. In Chromium the
 * terminal look's fallback face sits a little lower in every header, so
 * there the agent header's title is held to the changes title's line,
 * and the pixel only in WebKit.
 */

const LAGOON = {
  dots: [
    { hue: 192, chroma: 0.9 },
    { hue: 252, chroma: 0.8 },
  ],
  harmony: "free",
  strength: 0.6,
  grain: 0.25,
};

async function open(page: Page, look: string, background: boolean) {
  await installFakeCore(page, {
    open: [PROJECT],
    settings: {
      integrated: ["claude-code"],
      appearance: "dark",
      look,
      ...(background ? { backgrounds: { teal: LAGOON } } : {}),
    },
  });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await expect(page.getByTestId("composer-input")).toBeFocused();
  await expect(page.getByTestId("status-bar")).toHaveAttribute("data-state", "idle");
  await page.evaluate(() => document.fonts.ready);
}

/** How far below the middle of its row each run of text in `selector`
    stands, in pixels: the row is `row`'s box under its top border, or for
    the status bar in the modern look, where it has no edge of its own,
    the band of ground from the cards' foot to the window's. */
function offsets(page: Page, selector: string, row: string): Promise<Record<string, number>> {
  return page.evaluate(
    ({ selector, row }) => {
      const canvas = document.createElement("canvas").getContext("2d")!;
      const box = document.querySelector(row)!;
      const rect = box.getBoundingClientRect();
      const top = rect.top + parseFloat(getComputedStyle(box).borderTopWidth);
      const middle = (top + rect.bottom) / 2;
      const out: Record<string, number> = {};
      for (const element of document.querySelectorAll<HTMLElement>(selector)) {
        const walker = document.createTreeWalker(element, NodeFilter.SHOW_TEXT);
        const node = walker.nextNode();
        if (node === null || (node.textContent ?? "").trim() === "") continue;
        const style = getComputedStyle(node.parentElement!);
        canvas.font = `${style.fontStyle} ${style.fontWeight} ${style.fontSize} ${style.fontFamily}`;
        const metrics = canvas.measureText("H");
        const range = document.createRange();
        range.selectNodeContents(node);
        const area = range.getClientRects()[0];
        const spare = area.height - (metrics.fontBoundingBoxAscent + metrics.fontBoundingBoxDescent);
        const baseline = area.top + spare / 2 + metrics.fontBoundingBoxAscent;
        const caps = (baseline - metrics.actualBoundingBoxAscent + baseline) / 2;
        out[(node.textContent ?? "").trim()] = Math.round((caps - middle) * 100) / 100;
      }
      return out;
    },
    { selector, row },
  );
}

const within = (found: Record<string, number>) => {
  expect(Object.keys(found).length).toBeGreaterThan(0);
  for (const [text, off] of Object.entries(found)) expect(Math.abs(off), `"${text}" off by ${off}`).toBeLessThanOrEqual(1);
};

for (const look of ["modern", "terminal"])
  for (const background of [false, true])
    test.describe(`${look}${background ? ", with a background" : ""}`, () => {
      test("centres the status bar's words in the bar's row", async ({ page }) => {
        await open(page, look, background);
        const bar = page.getByTestId("status-bar");
        // In the modern look the bar has no rule and stands on the ground,
        // so its row reaches up to the cards' foot.
        if (look === "modern") {
          const foot = await page.evaluate(() =>
            Math.max(...[...document.querySelectorAll("section[data-pane]")].map((one) => one.getBoundingClientRect().bottom)),
          );
          expect((await bar.boundingBox())!.y).toBeCloseTo(foot, 0);
        }
        within(await offsets(page, "[data-testid='status-bar'] :is([data-testid$='-readout'], .lb, .pc)", "[data-testid='status-bar']"));
        // At a larger size too.
        await page.addStyleTag({ content: ":root { --status-size: 14px !important; }" });
        within(await offsets(page, "[data-testid='status-bar'] :is([data-testid$='-readout'], .lb, .pc)", "[data-testid='status-bar']"));
      });

      test("stands the agent pane's title on the changes title's line", async ({ page, browserName }) => {
        await open(page, look, background);
        const head = "section[data-pane='agent'] > header";
        await expect(page.getByTestId("status-bar")).toHaveAttribute("data-state", "idle");
        const runs = await offsets(page, `${head} .title`, head);
        const changes = await offsets(page, "section[data-pane='changes'] > header .title", "section[data-pane='changes'] > header");
        const line = Object.values(changes)[0];
        expect(Object.keys(runs).length).toBeGreaterThan(0);
        for (const [text, off] of Object.entries(runs))
          expect(Math.abs(off - line), `"${text}" ${off} against the changes title's ${line}`).toBeLessThanOrEqual(0.5);
        if (browserName === "webkit") within(runs);
      });
    });

/** Each button with nothing but one icon in it, and how far that icon is
    from the button's middle, by the button's name. */
const iconOffsets = (page: Page) =>
  page.evaluate(() => {
    const out: Record<string, number> = {};
    for (const button of document.querySelectorAll("button")) {
      if (button.children.length !== 1 || (button.textContent ?? "").trim() !== "") continue;
      const icon = button.firstElementChild!;
      if (icon.tagName !== "svg") continue;
      const a = button.getBoundingClientRect();
      const b = icon.getBoundingClientRect();
      if (a.width === 0 || b.width === 0) continue;
      out[button.dataset.testid ?? button.className] = Math.max(
        Math.abs(a.left + a.width / 2 - b.left - b.width / 2),
        Math.abs(a.top + a.height / 2 - b.top - b.height / 2),
      );
    }
    return out;
  });

const centred = (found: Record<string, number>) => {
  for (const [name, by] of Object.entries(found)) expect(by, `${name} off by ${by}`).toBeLessThanOrEqual(0.5);
};

test("stands a button's icon in the middle of the button, in either mode", async ({ page }) => {
  await open(page, "modern", false);
  const off = () => iconOffsets(page);
  const agent = await off();
  expect(Object.keys(agent)).toEqual(expect.arrayContaining(["project-more", "project-new-session"]));
  centred(agent);

  await page.locator("section[data-pane='changes']").getByText("lib.rs", { exact: true }).click();
  await page.keyboard.press("ControlOrMeta+Shift+E");
  await expect(page.getByTestId("shell")).toHaveAttribute("data-mode", "editing");
  await expect(page.getByTestId("tree-new-file")).toBeVisible();
  const editor = await off();
  expect(Object.keys(editor)).toContain("tree-new-file");
  centred(editor);
});

test("stands the × of each dialog in the settings' look in the middle of its button", async ({ page }) => {
  await page.addInitScript(() =>
    localStorage.setItem(
      "fake.relay",
      JSON.stringify({
        relay: { state: "connected" },
        machines: [
          { device: "d-lab", machine: "m-lab", name: "lab", platform: "linux", state: "online", choosable: true, chordVersion: "1.0.0", lastSeen: 0 },
        ],
      }),
    ),
  );
  await installFakeCore(page, {
    open: [PROJECT],
    settings: { appearance: "dark", look: "modern" },
    transcripts: [{ id: "earlier-1", modified: Date.now() - 3_600_000, size: 100, title: "earlier work" }],
  });
  await page.goto("/");
  await expect(page.locator("section[data-pane='agent']")).toBeVisible();
  const off = (testid: string) =>
    page.getByTestId(testid).evaluate((button) => {
      const a = button.getBoundingClientRect();
      const b = button.querySelector("svg")!.getBoundingClientRect();
      return Math.max(
        Math.abs(a.left + a.width / 2 - b.left - b.width / 2),
        Math.abs(a.top + a.height / 2 - b.top - b.height / 2),
      );
    });

  await page.getByTestId("earlier-fold").click();
  expect(await off("resume-close")).toBeLessThanOrEqual(0.5);
  await page.getByTestId("resume-close").click();

  await page.getByTestId("sessions-nav").focus();
  await page.getByTestId("sessions-menu").click();
  await page.getByTestId("open-remote").click();
  expect(await off("remote-close")).toBeLessThanOrEqual(0.5);
  await page.getByTestId("remote-close").click();

  await page.evaluate(
    (project) =>
      (window as unknown as { __pluginSection: (event: unknown) => void }).__pluginSection({
        source: "src-1",
        plugin: "github",
        section: "Pull request",
        title: "Pull request",
        detail: null,
        project,
        rows: [],
        actions: [{ id: "note", label: "Note", input: [{ id: "body", label: "Note", kind: "text", options: null, placeholder: null }] }],
        folded: false,
        order: 0,
      }),
    PROJECT,
  );
  await page.getByTestId("plugin-fold").click();
  await page.getByTestId("plugin-section-action").click();
  expect(await off("action-close")).toBeLessThanOrEqual(0.5);
});

test("stands the close icon of a machine's offline card in the middle of its button", async ({ page }) => {
  const STUDIO = "chord://m-studio";
  await installFakeCore(page, { open: [`${STUDIO}/home/ada/notes`], settings: { appearance: "dark", look: "modern" } });
  const studio = {
    device: "d-studio",
    machine: "m-studio",
    name: "studio",
    platform: "macos",
    state: "offline",
    choosable: false,
    chordVersion: "1.0.0",
    lastSeen: Math.floor(Date.now() / 1000) - 3600,
  };
  await page.addInitScript(
    (machine) => localStorage.setItem("fake.relay", JSON.stringify({ relay: { state: "connected" }, machines: [machine] })),
    studio,
  );
  await page.goto("/");
  await expect(page.getByTestId("project-host")).toHaveText("studio");
  await tellRemote(page, dropped(STUDIO, { trying: false }));
  await expect(page.getByTestId("reach-close")).toBeVisible();
  const found = await iconOffsets(page);
  expect(Object.keys(found)).toContain("reach-close");
  centred(found);
});
