import { expect, test, type Page } from "@playwright/test";
import { PROJECT, SETTINGS_FILE, installFakeCore, startNew } from "./fake";

const MOD = "ControlOrMeta";
const AGENT = "section[data-pane='agent']";

test.beforeEach(async ({ page }) => {
  await installFakeCore(page);
  await page.goto("/");
  await expect(page.locator(AGENT)).toBeVisible();
});

test("opens on the chord and from the menu, and closes on Escape", async ({
  page,
}) => {
  await page.keyboard.press(`${MOD}+,`);
  await expect(page.getByTestId("settings")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("settings")).toBeHidden();

  // What the native menu's Settings item does.
  await page.evaluate(() =>
    (window as unknown as { __openSettings?: () => void }).__openSettings?.(),
  );
  await expect(page.getByTestId("settings")).toBeVisible();
  await page.getByTestId("settings-close").click();
  await expect(page.getByTestId("settings")).toBeHidden();
});

// What a control is for reaches the keyboard and a screen reader in
// words on the page, not only under the pointer.
test("says in words what a font, the custom styles and a fold's number are", async ({ page }) => {
  await page.keyboard.press(`${MOD}+,`);
  await page.getByTestId("settings-tab-appearance").click();
  for (const kind of ["mono", "sans"]) {
    await expect(page.getByTestId(`${kind}-hint`)).toHaveText("System is what the machine has.");
    await expect(page.getByTestId(`${kind}-system`)).toHaveAccessibleDescription("System is what the machine has.");
    await expect(page.getByTestId(`${kind}-system`)).not.toHaveAttribute("title");
  }
  const note = (await page.getByTestId("styles-note").innerText()).trim();
  expect(note).not.toBe("");
  await expect(page.getByTestId("styles")).toHaveAccessibleName(new RegExp(`^Custom styles\\s*${note.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}`));
  await page.getByTestId("settings-tab-sessions").click();
  await expect(page.getByTestId("hooks-overrides-count")).toHaveText("0 of their own");
});

// Tabs down the left, one section's worth of settings beside them.
test.describe("the tabs", () => {
  test("show one section at a time", async ({ page }) => {
    await page.keyboard.press(`${MOD}+,`);
    await expect(page.getByTestId("settings-tab-appearance")).toHaveAttribute(
      "aria-current",
      "page",
    );
    await expect(page.getByTestId("theme-system")).toBeVisible();
    await expect(page.getByTestId("settings-live")).toHaveCount(0);
    await expect(page.getByTestId("plugin-add-source")).toHaveCount(0);
    await expect(page.getByTestId("preset-vim")).toHaveCount(0);

    await page.getByTestId("settings-tab-keys").click();
    await expect(page.getByTestId("preset-vim")).toBeVisible();
    await expect(page.getByTestId("theme-system")).toHaveCount(0);
    await expect(page.getByTestId("settings-tab-keys")).toHaveAttribute(
      "aria-current",
      "page",
    );
    await expect(
      page.getByTestId("settings-tab-appearance"),
    ).not.toHaveAttribute("aria-current", "page");
  });

  test("keep one dialog size for every tab, so nothing moves when the tab changes", async ({ page }) => {
    await page.keyboard.press(`${MOD}+,`);
    const dialog = page.getByTestId("settings");
    const first = await dialog.boundingBox();
    const tabs = await page.getByTestId("settings-tab-appearance").boundingBox();
    for (const tab of ["agents", "keys", "notifications"]) {
      await page.getByTestId(`settings-tab-${tab}`).click();
      expect(await dialog.boundingBox(), tab).toEqual(first);
      expect(await page.getByTestId("settings-tab-appearance").boundingBox(), tab).toEqual(tabs);
    }
  });

  // "Settings" over the tabs and the tab's name over its panel are one
  // line of the window, as far from its top as the words are from its
  // sides, and the panel's rows keep the edges its name sets.
  test("draw both titles on one line, the gutter above them and beside them", async ({ page }) => {
    await page.keyboard.press(`${MOD}+,`);
    const dialog = page.getByTestId("settings");
    const measure = () =>
      dialog.evaluate((el) => {
        const part = (id: string) => el.querySelector<HTMLElement>(`[data-testid='${id}']`)!;
        // Where a title's words stand: their left edge, the line they are
        // written on and the top of their capitals.
        const words = (title: HTMLElement) => {
          const range = document.createRange();
          range.selectNodeContents(title);
          const mark = document.createElement("span");
          mark.style.cssText = "display:inline-block;width:0;height:0";
          title.appendChild(mark);
          const line = mark.getBoundingClientRect().bottom;
          mark.remove();
          const style = getComputedStyle(title);
          const pen = document.createElement("canvas").getContext("2d")!;
          pen.font = `${style.fontWeight} ${style.fontSize} ${style.fontFamily}`;
          const shown = style.textTransform === "uppercase" ? title.innerText.toUpperCase() : title.innerText;
          return { left: range.getBoundingClientRect().left, line, top: line - pen.measureText(shown).actualBoundingBoxAscent };
        };
        const box = el.getBoundingClientRect();
        const nav = el.querySelector("nav")!.getBoundingClientRect();
        const card = part("settings-scroll").querySelector(".s-card")!.getBoundingClientRect();
        const title = words(part("settings-title"));
        const heading = words(part("settings-heading"));
        return {
          lines: [title.line, heading.line],
          above: title.top - box.top,
          beside: [title.left - box.left, heading.left - nav.right],
          card: [card.left - nav.right, box.right - card.right],
          close: box.right - part("settings-close").getBoundingClientRect().right,
        };
      });
    for (const look of ["modern", "terminal"]) {
      await page.getByTestId("settings-tab-appearance").click();
      await page.getByTestId(`look-${look}`).click();
      for (const size of [
        { width: 1440, height: 900 },
        { width: 900, height: 620 },
      ]) {
        await page.setViewportSize(size);
        for (const tab of ["appearance", "plugins", "keys"]) {
          await page.getByTestId(`settings-tab-${tab}`).click();
          await expect(page.getByTestId("settings-heading")).toBeInViewport({ ratio: 1 });
          const at = await measure();
          const where = `${look}, ${size.width} wide, ${tab}`;
          expect(Math.abs(at.lines[0] - at.lines[1]), where).toBeLessThan(0.5);
          for (const gutter of [...at.beside, ...at.card]) expect(Math.abs(gutter - 28), where).toBeLessThanOrEqual(0.5);
          expect(Math.abs(at.close - 28), where).toBeLessThanOrEqual(8);
          expect(Math.abs(at.above - 28), where).toBeLessThanOrEqual(1);
        }
      }
    }
  });

  test("keep the tab from one opening to the next", async ({ page }) => {
    await page.keyboard.press(`${MOD}+,`);
    await page.getByTestId("settings-tab-plugins").click();
    await expect(page.getByTestId("plugin-add-source")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("settings")).toBeHidden();

    await page.keyboard.press(`${MOD}+,`);
    await expect(page.getByTestId("settings-tab-plugins")).toHaveAttribute(
      "aria-current",
      "page",
    );
    await expect(page.getByTestId("plugin-add-source")).toBeVisible();

    // A window of its own starts on the first tab again.
    await page.reload();
    await expect(page.locator(AGENT)).toBeVisible();
    await page.keyboard.press(`${MOD}+,`);
    await expect(page.getByTestId("settings-tab-appearance")).toHaveAttribute(
      "aria-current",
      "page",
    );
  });

  test("move on the arrows, either way", async ({ page }) => {
    const current = (name: string) =>
      expect(page.getByTestId(`settings-tab-${name}`)).toHaveAttribute(
        "aria-current",
        "page",
      );

    await page.keyboard.press(`${MOD}+,`);
    await page.getByTestId("settings-tab-appearance").click();
    await page.keyboard.press("ArrowDown");
    await current("sessions");
    await expect(page.getByTestId("settings-live")).toBeVisible();
    await page.keyboard.press("ArrowRight");
    await current("agents");
    await page.keyboard.press("ArrowUp");
    await current("sessions");
    await page.keyboard.press("ArrowLeft");
    await current("appearance");
    // The tab it reaches has the keyboard, so the next arrow moves from there.
    await expect(page.getByTestId("settings-tab-appearance")).toBeFocused();
  });
});

test("changes the theme and keeps it", async ({ page }) => {
  await page.keyboard.press(`${MOD}+,`);
  await page.getByTestId("settings-tab-appearance").click();
  await page.getByTestId("theme-dark").click();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  await page.reload();
  await expect(page.locator(AGENT)).toBeVisible();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
});

test("changes the colour palette, which repaints the panes, and keeps it", async ({
  page,
}) => {
  const accentOf = () =>
    page.evaluate(() =>
      getComputedStyle(document.documentElement)
        .getPropertyValue("--accent")
        .trim(),
    );
  const before = await accentOf();

  await page.keyboard.press(`${MOD}+,`);
  await page.getByTestId("settings-tab-appearance").click();
  await page.getByTestId("palette-indigo").click();
  await expect(page.locator("html")).toHaveAttribute("data-palette", "indigo");
  expect(await accentOf()).not.toBe(before);
  await page.keyboard.press("Escape");

  await page.reload();
  await expect(page.locator(AGENT)).toBeVisible();
  await expect(page.locator("html")).toHaveAttribute("data-palette", "indigo");
});

test("changes the theme's look and keeps it", async ({ page }) => {
  await page.keyboard.press(`${MOD}+,`);
  await page.getByTestId("settings-tab-appearance").click();
  await page.getByTestId("look-modern").click();
  await expect(page.locator("html")).toHaveAttribute("data-look", "modern");
  await page.keyboard.press("Escape");

  await page.reload();
  await expect(page.locator(AGENT)).toBeVisible();
  await expect(page.locator("html")).toHaveAttribute("data-look", "modern");

  // Back to terminal, which is the look the tokens are written in and
  // carries no stamp at all.
  await page.keyboard.press(`${MOD}+,`);
  await page.getByTestId("settings-tab-appearance").click();
  await page.getByTestId("look-terminal").click();
  await expect(page.locator("html")).not.toHaveAttribute("data-look", /.*/);
});

// The face the terminal draws in follows the choice without a restart: the
// open terminals are told the new family as the stamp lands.
test("changes the terminal font, which the open terminals take at once, and keeps it", async ({
  page,
}) => {
  const fontOf = () =>
    page.evaluate(() => {
      const registry =
        (
          window as unknown as {
            __CHORD_TERMINALS__?: Record<
              string,
              { options: { fontFamily?: string } }
            >;
          }
        ).__CHORD_TERMINALS__ ?? {};
      return Object.values(registry)[0]?.options.fontFamily ?? null;
    });
  // A session, so there is a terminal to change under us.
  const terminal = async () => {
    if ((await fontOf()) === null) {
      await page.getByTestId("new-session").click();
      await startNew(page);
    }
    await expect.poll(fontOf).not.toBeNull();
  };

  await terminal();
  expect(await fontOf()).toMatch(/^ui-monospace/);

  await page.keyboard.press(`${MOD}+,`);
  await page.getByTestId("settings-tab-appearance").click();
  await page.getByTestId("mono-jetbrains").click();
  await expect(page.locator("html")).toHaveAttribute("data-mono", "jetbrains");
  await expect.poll(fontOf).toContain("JetBrains Mono");
  await page.keyboard.press("Escape");

  await page.reload();
  await expect(page.locator(AGENT)).toBeVisible();
  await expect(page.locator("html")).toHaveAttribute("data-mono", "jetbrains");
  await terminal();
  expect(await fontOf()).toContain("JetBrains Mono");
});

test("changes the interface font, which repaints the chrome, and keeps it", async ({
  page,
}) => {
  const sansOf = () =>
    page.evaluate(() =>
      getComputedStyle(document.documentElement)
        .getPropertyValue("--sans")
        .trim(),
    );
  expect(await sansOf()).toMatch(/^-apple-system/);

  await page.keyboard.press(`${MOD}+,`);
  await page.getByTestId("settings-tab-appearance").click();
  await page.getByTestId("sans-plex").click();
  await expect(page.locator("html")).toHaveAttribute("data-sans", "plex");
  expect(await sansOf()).toContain("IBM Plex Sans");
  await page.keyboard.press("Escape");

  await page.reload();
  await expect(page.locator(AGENT)).toBeVisible();
  await expect(page.locator("html")).toHaveAttribute("data-sans", "plex");
  expect(await sansOf()).toContain("IBM Plex Sans");
});

// The vim preset moves between panes on h, j, k and l. The status bar and the
// keys themselves follow at once, and the choice survives a reload.
test("switches to the vim preset and the keys follow", async ({ page }) => {
  await page.keyboard.press(`${MOD}+,`);
  await page.getByTestId("settings-tab-keys").click();
  await page.getByTestId("preset-vim").click();
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("settings")).toBeHidden();

  await page.keyboard.press(`${MOD}+l`);
  await expect(page.getByTestId("status-bar")).toHaveAttribute("data-focus", "changes");
  await page.keyboard.press(`${MOD}+h`);
  await expect(page.getByTestId("status-bar")).toHaveAttribute("data-focus", "sessions");
  await page.keyboard.press(`${MOD}+k`);
  await expect(page.getByTestId("status-bar")).toHaveAttribute("data-focus", "agent");
  // The default chord for the same thing no longer does it.
  await page.keyboard.press(`${MOD}+3`);
  await expect(page.getByTestId("status-bar")).toHaveAttribute("data-focus", "agent");

  await page.reload();
  await expect(page.locator(AGENT)).toBeVisible();
  await page.keyboard.press(`${MOD}+l`);
  await expect(page.getByTestId("status-bar")).toHaveAttribute("data-focus", "changes");
});

test("records a chord of one's own", async ({ page }) => {
  await page.keyboard.press(`${MOD}+,`);
  await page.getByTestId("settings-tab-keys").click();
  await page.getByTestId("chord-review").click();
  await expect(page.getByTestId("chord-review")).toHaveText(/Press keys/);
  await page.keyboard.press(`${MOD}+g`);
  await expect(page.getByTestId("chord-review")).not.toHaveText(/Press keys/);
  await expect(page.getByTestId("preset-custom")).toBeVisible();
  await page.keyboard.press("Escape");

  // A chord on the arrows is recorded, not read as a walk down the tabs.
  await page.keyboard.press(`${MOD}+,`);
  await page.getByTestId("chord-view").click();
  await page.keyboard.press(`${MOD}+Shift+ArrowRight`);
  const mac = await page.evaluate(() => /Mac/.test(navigator.platform));
  await expect(page.getByTestId("chord-view")).toHaveText(mac ? "⌘⇧→" : "Ctrl+Shift+Right");
  await expect(page.getByTestId("settings-tab-keys")).toHaveAttribute(
    "aria-current",
    "page",
  );
  await page.keyboard.press("Escape");

  await page.keyboard.press(`${MOD}+g`);
  await expect(page.getByTestId("shell")).toHaveAttribute("data-mode", "reviewing");
  await page.keyboard.press("Escape");
  await page.keyboard.press(`${MOD}+d`);
  await expect(page.getByTestId("shell")).toHaveAttribute("data-mode", "working");
});

// A setup from before hooks were a choice is offered once to turn them on;
// the offer turns them on in place and goes for good on Not now.
test.describe("the hooks notice", () => {
  test.beforeEach(async ({ page }) => {
    // A setup from before the choice: the fake's workspace on record, hooks
    // off, and the word not yet taken.
    await page.addInitScript((file) => {
      // Once for the tab: a reload after that keeps what the app wrote.
      if (sessionStorage.getItem("notice-test") !== null) return;
      sessionStorage.setItem("notice-test", "1");
      const off = { everywhere: false, overrides: {} };
      localStorage.setItem("chord.hooks", JSON.stringify(off));
      const settings = JSON.parse(localStorage.getItem(file) ?? "{}");
      localStorage.setItem(file, JSON.stringify({ ...settings, hooks: off }));
      localStorage.removeItem("chord.notices");
    }, SETTINGS_FILE);
    await page.reload();
    await expect(page.locator(AGENT)).toBeVisible();
  });

  test("turns hooks on for every project from the offer, and goes for good", async ({ page }) => {
    const notice = page.getByTestId("hooks-notice");
    await expect(notice).toBeVisible();
    await expect(notice).toHaveAccessibleName("Let sessions talk to Chord?");
    await expect(notice).toContainText("Shows when a session works, waits or asks. In every project.");
    await page.getByTestId("hooks-notice-turn-on").click();
    await expect(notice).toHaveCount(0);
    await page.keyboard.press(`${MOD}+,`);
    await page.getByTestId("settings-tab-sessions").click();
    await expect(page.getByTestId("hooks-everywhere")).toHaveAttribute("aria-checked", "true");
    await page.keyboard.press("Escape");
    await page.reload();
    await expect(page.locator(AGENT)).toBeVisible();
    await expect(page.getByTestId("hooks-notice")).toHaveCount(0);
  });

  test("goes for good when dismissed", async ({ page }) => {
    await page.getByTestId("hooks-notice-dismiss").click();
    await expect(page.getByTestId("hooks-notice")).toHaveCount(0);
    await page.reload();
    await expect(page.locator(AGENT)).toBeVisible();
    await expect(page.getByTestId("hooks-notice")).toHaveCount(0);
  });

  test("goes when hooks are turned on, and stays gone", async ({ page }) => {
    await page.keyboard.press(`${MOD}+,`);
    await page.getByTestId("settings-tab-sessions").click();
    await page.getByTestId("hooks-everywhere").click();
    await expect(page.getByTestId("hooks-notice")).toHaveCount(0);
    await page.keyboard.press("Escape");
    await page.reload();
    await expect(page.locator(AGENT)).toBeVisible();
    await expect(page.getByTestId("hooks-notice")).toHaveCount(0);
  });

  test("does not show on a fresh install, which has hooks on", async ({
    page,
  }) => {
    // Nothing on the machine: no workspace, no hooks answer, no settings
    // file.
    await page.addInitScript((file) => {
      localStorage.removeItem("chord.workspace");
      localStorage.removeItem("chord.hooks");
      localStorage.removeItem("chord.notices");
      localStorage.removeItem(file);
    }, SETTINGS_FILE);
    await page.reload();
    await expect(page.locator(AGENT)).toBeVisible();
    await expect(page.getByTestId("hooks-notice")).toHaveCount(0);
  });
});

// Plugin sources: the ones the app offers, and the ones added by URL,
// listed with their plugins off, turned on after the question, and removed.
test.describe("plugins", () => {
  test("says a plugin writes to sessions, in its row and in the question that turns it on", async ({ page }) => {
    await page.keyboard.press(`${MOD}+,`);
    await page.getByTestId("settings-tab-plugins").click();
    await page.getByTestId("plugin-add-source").click();
    await page.getByTestId("plugin-location").fill("https://example.com/good-tells.git");
    await page.getByTestId("plugin-add").click();
    const source = page.locator('[data-testid="plugin-source"][data-source="src-1"]');
    const row = source.getByTestId("plugin-row");
    await expect(source.getByTestId("plugin-tells")).toHaveText(
      "Writes to those sessions when a pull request they watch changes",
    );
    // Under what it hears, one line each, inside the row.
    const hears = (await source.getByTestId("plugin-listens").boundingBox())!;
    const tells = (await source.getByTestId("plugin-tells").boundingBox())!;
    const box = (await row.boundingBox())!;
    expect(tells.y).toBeGreaterThanOrEqual(hears.y + hears.height - 1);
    expect(tells.y + tells.height).toBeLessThanOrEqual(box.y + box.height + 1);

    await row.getByTestId("plugin").click();
    const ask = source.getByTestId("plugin-ask");
    // Each sentence is whole, with a space after its full stop.
    const said = (text: string | null) => (text ?? "").replace(/\s+/g, " ").trim();
    expect(said(await ask.locator("p").first().textContent())).toBe(
      "github runs node with your privileges: 2 tools, 1 section, a wide view, runs node. Hears when a session runs gh pr create, gh pr merge, and is told that command's own words, its folder and whether it worked; its output too, unless another command in the same line prints.",
    );
    expect(said(await ask.getByTestId("plugin-ask-tells").textContent())).toBe(
      "It may also write to the sessions it heard from. Those are the ones that ran one of the commands it hears, called one of its tools, or whose section you ran one of its actions on. It can put a line in such a session's conversation, shown as the github plugin's and sent to the agent as your message would be, and a session put away is resumed with it. It never starts a session or brings one on screen this way. Turn it on?",
    );
    await expect(ask.getByTestId("plugin-ask-tells").locator("strong")).toHaveText(
      "It may also write to the sessions it heard from.",
    );
    // The question is asked once, at its end.
    expect(said(await ask.textContent()).match(/Turn it on\?/g)).toHaveLength(1);
    await page.getByTestId("plugin-agree").click();
    await expect(row.getByTestId("plugin")).toHaveAttribute("aria-checked", "true");

    // Turned off and on, its leave holds and nothing is asked.
    await row.getByTestId("plugin").click();
    await expect(row.getByTestId("plugin")).toHaveAttribute("aria-checked", "false");
    await row.getByTestId("plugin").click();
    await expect(row.getByTestId("plugin")).toHaveAttribute("aria-checked", "true");
    await expect(ask).toHaveCount(0);

    // Leave the core no longer holds is asked for again, whatever the
    // window remembers.
    await page.evaluate(() => {
      const w = window as unknown as { __pluginSources: { id: string; plugins: { tellsAllowed?: boolean }[] }[] };
      w.__pluginSources.find((s) => s.id === "src-1")!.plugins[0].tellsAllowed = false;
    });
    await row.getByTestId("plugin").click();
    await expect(row.getByTestId("plugin")).toHaveAttribute("aria-checked", "false");
    await row.getByTestId("plugin").click();
    await expect(ask.getByTestId("plugin-ask-tells")).toBeVisible();
    await ask.getByTestId("plugin-cancel").click();

    // Trusted before it came to write, it is asked again.
    await page.evaluate(() => localStorage.setItem("chord.plugins.trusted", JSON.stringify(["src-1/github"])));
    await row.getByTestId("plugin").click();
    await expect(ask.getByTestId("plugin-ask-tells")).toBeVisible();
  });

  test("adds a source, turns a plugin on after the question, and removes it", async ({
    page,
  }) => {
    await page.keyboard.press(`${MOD}+,`);
    await expect(page.getByTestId("settings")).toBeVisible();
    await page.getByTestId("settings-tab-plugins").click();
    await page.getByTestId("plugin-add-source").click();
    const source = page.locator(
      '[data-testid="plugin-source"][data-source="src-1"]',
    );
    await page
      .getByTestId("plugin-location")
      .fill("https://example.com/bad.git");
    await page.getByTestId("plugin-add").click();
    await expect(page.getByTestId("plugin-error")).toContainText(
      "could not clone",
    );
    await expect(source).toHaveCount(0);

    await page
      .getByTestId("plugin-location")
      .fill("https://example.com/good-plugins.git");
    await page.getByTestId("plugin-add").click();
    await expect(source).toHaveCount(1);
    await expect(source).toContainText("good-plugins.git");
    await expect(source).toContainText("0123456");
    const row = source.getByTestId("plugin-row");
    await expect(row).toContainText("github");
    await expect(source.getByTestId("plugin-state")).toContainText(
      "2 tools, 1 section, a wide view, runs node · off",
    );
    // What it hears of the sessions' commands, before it is turned on.
    await expect(source.getByTestId("plugin-listens")).toHaveText(
      "Hears when a session runs gh pr create, gh pr merge",
    );

    // On asks once, and says what it means.
    await row.getByTestId("plugin").click();
    await expect(source.getByTestId("plugin-ask")).toContainText(
      "runs node with your privileges",
    );
    await expect(source.getByTestId("plugin-ask")).toContainText(
      "is told that command's own words, its folder and whether it worked; its output too, unless another command in the same line prints.",
    );
    await page.getByTestId("plugin-cancel").click();
    await expect(source.getByTestId("plugin-ask")).toHaveCount(0);
    await expect(row.getByTestId("plugin")).toHaveAttribute(
      "aria-checked",
      "false",
    );
    await row.getByTestId("plugin").click();
    await page.getByTestId("plugin-agree").click();
    await expect(row.getByTestId("plugin")).toHaveAttribute(
      "aria-checked",
      "true",
    );
    await expect(source.getByTestId("plugin-state")).toContainText("starting");
    // A plugin with a build is built before its process starts, and the row
    // says so while it goes.
    await page.evaluate(() =>
      (
        window as unknown as { __pluginState: (event: unknown) => void }
      ).__pluginState({
        source: "src-1",
        name: "github",
        state: "building",
        detail: null,
        hello: null,
      }),
    );
    await expect(source.getByTestId("plugin-state")).toContainText("building");
    // The core's word arrives: running, with the greeting's version.
    await page.evaluate(() =>
      (
        window as unknown as { __pluginState: (event: unknown) => void }
      ).__pluginState({
        source: "src-1",
        name: "github",
        state: "running",
        detail: null,
        hello: {
          name: "github",
          version: "0.2.0",
          tools: [{ name: "pr" }],
          sections: [],
          view: null,
        },
      }),
    );
    await expect(source.getByTestId("plugin-state")).toContainText(
      "running 0.2.0",
    );

    // Off, then on again: no question the second time.
    await row.getByTestId("plugin").click();
    await expect(source.getByTestId("plugin-state")).toContainText("off");
    await row.getByTestId("plugin").click();
    await expect(source.getByTestId("plugin-ask")).toHaveCount(0);
    await expect(row.getByTestId("plugin")).toHaveAttribute(
      "aria-checked",
      "true",
    );

    // A check finds a newer commit; the update takes it.
    await source.getByTestId("plugin-check").click();
    await expect(source.getByTestId("plugin-update")).toContainText("fedcba9");
    await source.getByTestId("plugin-update").click();
    await expect(source.getByTestId("plugin-update")).toHaveCount(0);
    await expect(source).toContainText("fedcba9");

    await source.getByTestId("plugin-remove").click();
    await expect(source).toHaveCount(0);
  });

  // A source the app knows is offered from the first launch: listed, its
  // plugins named and off, and nothing fetched until one is turned on.
  test("offers the sources it knows, fetched only when a plugin is turned on", async ({
    page,
  }) => {
    await page.keyboard.press(`${MOD}+,`);
    await page.getByTestId("settings-tab-plugins").click();
    const known = page.locator(
      '[data-testid="plugin-source"][data-source="known-elva-labs"]',
    );
    await expect(known).toHaveAttribute("data-known", "true");
    await expect(known).toHaveAttribute("data-fetched", "false");
    await expect(known).toContainText("chord-plugins");
    await expect(known).toContainText("known");
    const rows = known.getByTestId("plugin-row");
    await expect(rows).toHaveCount(2);
    await expect(rows.nth(0)).toContainText("todos");
    await expect(rows.nth(0)).toContainText("The TODOs in the code");
    await expect(rows.nth(1)).toContainText("git");
    // Nothing has run and no manifest has been read: the rows say nothing
    // of either, and there is nothing to check, update or remove.
    await expect(known.getByTestId("plugin-state")).toHaveCount(0);
    await expect(known.getByTestId("plugin-check")).toHaveCount(0);
    await expect(known.getByTestId("plugin-remove")).toHaveCount(0);
    await expect(known.getByTestId("plugin").first()).toHaveAttribute(
      "aria-checked",
      "false",
    );
    // The form for a source of your own is behind the link.
    await expect(page.getByTestId("plugin-location")).toHaveCount(0);
    await page.getByTestId("plugin-add-source").click();
    await expect(page.getByTestId("plugin-location")).toBeVisible();
  });

  test("fetches a known source once, on the way to turning a plugin on", async ({
    page,
  }) => {
    await page.keyboard.press(`${MOD}+,`);
    await page.getByTestId("settings-tab-plugins").click();
    const known = page.locator(
      '[data-testid="plugin-source"][data-source="known-elva-labs"]',
    );
    const todos = known.locator('[data-testid="plugin-row"][data-plugin=todos]');
    await todos.getByTestId("plugin").click();

    // The question names where the plugin comes from and what it is for,
    // and is asked once: agreeing fetches the source and turns it on.
    const ask = known.getByTestId("plugin-ask");
    await expect(ask).toContainText("chord-plugins");
    await expect(ask).toContainText("The TODOs in the code");
    await expect(ask).toContainText("with your privileges");
    await page.getByTestId("plugin-agree").click();
    await expect(ask).toHaveCount(0);

    await expect(known).toHaveAttribute("data-fetched", "true");
    await expect(known).toContainText("known");
    await expect(known).toContainText("0123456");
    await expect(known.getByTestId("plugin-check")).toBeVisible();
    await expect(known.getByTestId("plugin-remove")).toBeVisible();
    await expect(todos.getByTestId("plugin")).toHaveAttribute(
      "aria-checked",
      "true",
    );
    await expect(todos.getByTestId("plugin-state")).toContainText(
      "3 tools, 2 sections, runs node · starting",
    );
    // The other plugin came with the manifest, and is off.
    const git = known.locator('[data-testid="plugin-row"][data-plugin=git]');
    await expect(git.getByTestId("plugin-state")).toContainText(
      "3 tools, 2 sections, a full view, runs node · off",
    );

    // Removing the fetched copy leaves the source offered, unfetched.
    await known.getByTestId("plugin-remove").click();
    await expect(known).toHaveAttribute("data-fetched", "false");
    await expect(known.getByTestId("plugin-row")).toHaveCount(2);
    await expect(known.getByTestId("plugin-state")).toHaveCount(0);
    await expect(known.getByTestId("plugin-remove")).toHaveCount(0);
  });

  // The projects open reach the core, so the plugins on the machine know
  // which ones they serve.
  test("tells the core which projects are open", async ({ page }) => {
    await expect
      .poll(() =>
        page.evaluate(
          () =>
            (
              window as unknown as { __pluginProjects?: string[][] }
            ).__pluginProjects?.at(-1) ?? null,
        ),
      )
      .toEqual([PROJECT]);
  });
});

test("turns the notifications and the chime on and off, and keeps them", async ({ page }) => {
  const file = () =>
    page.evaluate(
      (key) => JSON.parse(localStorage.getItem(key) ?? "{}"),
      SETTINGS_FILE,
    );
  const chimes = () =>
    page.evaluate(() => (window as unknown as { __chimes?: number }).__chimes ?? 0);

  await page.keyboard.press(`${MOD}+,`);
  await page.getByTestId("settings-tab-notifications").click();
  await expect(page.getByTestId("notifications")).toHaveAttribute("aria-checked", "true");
  await expect(page.getByTestId("chime")).toHaveAttribute("aria-checked", "false");

  await page.getByTestId("chime").click();
  await page.getByTestId("notifications").click();
  await expect.poll(file).toMatchObject({ notifications: false, chime: true });
  // Turning it on lets the user hear what they chose.
  expect(await chimes()).toBe(1);

  await page.reload();
  await expect(page.locator(AGENT)).toBeVisible();
  await page.keyboard.press(`${MOD}+,`);
  await page.getByTestId("settings-tab-notifications").click();
  await expect(page.getByTestId("notifications")).toHaveAttribute("aria-checked", "false");
  await expect(page.getByTestId("chime")).toHaveAttribute("aria-checked", "true");
});

test("asks before every start only once turned on, and keeps it", async ({ page }) => {
  const file = () =>
    page.evaluate(
      (key) => JSON.parse(localStorage.getItem(key) ?? "{}"),
      SETTINGS_FILE,
    );
  await page.keyboard.press(`${MOD}+,`);
  await page.getByTestId("settings-tab-sessions").click();
  const outside = page.getByTestId("ask-start-outside");
  const every = page.getByTestId("ask-start-every");
  await expect(outside).toHaveAttribute("aria-checked", "true");
  await expect(every).toHaveAttribute("aria-checked", "false");
  await every.click();
  await expect(every).toHaveAttribute("aria-checked", "true");
  await expect.poll(file).toMatchObject({ askEveryStart: true });

  await page.reload();
  await expect(page.locator(AGENT)).toBeVisible();
  await page.keyboard.press(`${MOD}+,`);
  await page.getByTestId("settings-tab-sessions").click();
  await expect(page.getByTestId("ask-start-every")).toHaveAttribute("aria-checked", "true");
  await page.getByTestId("ask-start-outside").click();
  await expect.poll(file).toMatchObject({ askEveryStart: false });
});

test("compacts started sessions at 300,000 and the user's own at the agent's default, and keeps a change", async ({
  page,
}) => {
  const file = () =>
    page.evaluate(
      (key) => JSON.parse(localStorage.getItem(key) ?? "{}"),
      SETTINGS_FILE,
    );
  await page.keyboard.press(`${MOD}+,`);
  await page.getByTestId("settings-tab-sessions").click();
  const own = page.getByTestId("compact-at-own");
  const started = page.getByTestId("compact-at-started");
  await expect(own).toHaveValue("");
  await expect(own).toHaveAttribute("placeholder", "Default");
  await expect(started).toHaveValue("");
  await expect(started).toHaveAttribute("placeholder", "300,000");

  // Below the fewest Claude Code takes is refused, nothing is kept, and the
  // field goes back to the figure kept under the row's own refusal.
  const ownProblem = page.getByTestId("compact-at-own-problem");
  const startedProblem = page.getByTestId("compact-at-started-problem");
  await own.fill("50000");
  await own.press("Enter");
  await expect(ownProblem).toContainText("50000 is not taken");
  await expect(ownProblem).toContainText("from 100,000 to 1,000,000");
  await expect(own).toHaveValue("");
  await expect(own).toHaveAttribute("aria-describedby", "compact-at-own-problem");
  // A figure taken in the other row leaves this row's refusal.
  await started.fill("200000");
  await started.press("Enter");
  await expect(started).toHaveValue("200,000");
  await expect.poll(file).toMatchObject({ startedCompactAt: 200000 });
  await expect(ownProblem).toBeVisible();
  await expect(startedProblem).toHaveCount(0);
  await own.fill("40k");
  await own.press("Enter");
  await expect(ownProblem).toContainText("40k is not taken");
  await own.fill("400,000");
  await own.press("Enter");
  await expect(ownProblem).toHaveCount(0);
  await expect(own).not.toHaveAttribute("aria-describedby");
  await expect.poll(file).toMatchObject({ ownCompactAt: 400000 });
  await started.fill("");
  await started.press("Enter");
  await expect.poll(file).toMatchObject({ startedCompactAt: null });
  // None is Claude Code's own limit, kept apart from no choice.
  await started.fill("none");
  await started.press("Enter");
  await expect(started).toHaveValue("None");
  await expect(startedProblem).toHaveCount(0);
  await expect.poll(file).toMatchObject({ startedCompactAt: "none" });

  await page.reload();
  await expect(page.locator(AGENT)).toBeVisible();
  await page.keyboard.press(`${MOD}+,`);
  await page.getByTestId("settings-tab-sessions").click();
  await expect(page.getByTestId("compact-at-own")).toHaveValue("400,000");
  await expect(page.getByTestId("compact-at-started")).toHaveValue("None");
});

test.describe("the context group", () => {
  /** Has the core describe its harnesses as `change` makes them, from the
      next load on. */
  async function describedAs(page: Page, change: string) {
    await page.addInitScript(`(() => {
      const core = window.__CHORD_CORE__;
      const given = core.harnesses;
      core.harnesses = async (...args) => {
        const harnesses = await given(...args);
        return (${change})(harnesses);
      };
    })()`);
    await page.reload();
    await expect(page.locator(AGENT)).toBeVisible();
    await page.keyboard.press(`${MOD}+,`);
    await page.getByTestId("settings-tab-sessions").click();
  }

  test("is named for the harness that compacts at a figure", async ({ page }) => {
    await describedAs(
      page,
      `(harnesses) => [
        { ...harnesses[0], id: "tern", product: "Tern CLI", name: "Tern" },
        ...harnesses.map((harness) => ({ ...harness, caps: { ...harness.caps, compactsAtFigure: false } })),
      ]`,
    );
    await expect(page.getByRole("heading", { name: "Tern CLI context" })).toBeVisible();
    const own = page.getByTestId("compact-at-own");
    await own.fill("50000");
    await own.press("Enter");
    await expect(page.getByTestId("compact-at-own-problem")).toContainText("none for Tern CLI's own limit");
  });

  test("is left out where no harness compacts at a figure", async ({ page }) => {
    await describedAs(
      page,
      `(harnesses) => harnesses.map((harness) => ({ ...harness, caps: { ...harness.caps, compactsAtFigure: false } }))`,
    );
    await expect(page.getByTestId("ask-start-every")).toBeVisible();
    await expect(page.getByTestId("compact-at-own")).toHaveCount(0);
    await expect(page.getByTestId("compact-at-started")).toHaveCount(0);
  });
});

test.describe("a change the settings file refuses", () => {
  test("is said over the window wherever it was made, and the window shows what is stored", async ({
    page,
  }) => {
    await page.keyboard.press(`${MOD}+,`);
    await page.evaluate(() => {
      (window as unknown as { __refuseSettings?: string }).__refuseSettings =
        "the settings file is empty or not valid settings. Try again in a moment, or mend it";
    });
    const before = await page.evaluate(() => document.documentElement.dataset.palette);
    await page.getByTestId("palette-rose").click();
    const refused = page.getByTestId("settings-refused");
    await expect(refused).toBeVisible();
    await expect(refused).toContainText(
      "The change was not saved: the settings file is empty or not valid settings. Try again in a moment, or mend it. The window shows what is stored.",
    );
    await expect
      .poll(() => page.evaluate(() => document.documentElement.dataset.palette))
      .toBe(before);

    await page.getByTestId("settings-refused-dismiss").click();
    await expect(refused).toBeHidden();
  });
});

test.describe("what the file holds that is not used", () => {
  test("names a theme and the palette that chose it under Colour", async ({ page }) => {
    await page.keyboard.press(`${MOD}+,`);
    await expect(page.getByTestId("unread-entry")).toHaveCount(0);
    await page.evaluate(() => {
      const w = window as unknown as { __settingsChanged?: (settings: unknown) => void };
      w.__settingsChanged?.({
        unreadEntries: [
          {
            field: "themes",
            section: "",
            name: "dusk",
            reason: "accent in the light colours of dusk is a hex colour such as #1a2b3c, not \"red\"",
          },
          { field: "palette", section: "", name: "", reason: "it is dusk, a theme that is not used" },
        ],
      });
    });
    const entries = page.getByTestId("unread-entry");
    await expect(entries).toHaveCount(2);
    await expect(entries.first()).toBeVisible();
    await expect(entries.first()).toContainText("dusk is not used: accent in the light colours");
    await expect(entries.nth(1)).toContainText("The palette in the file is not used: it is dusk");
  });

  test("names a span the file holds that is not used beside each span setting", async ({
    page,
  }) => {
    await page.keyboard.press(`${MOD}+,`);
    await page.getByTestId("settings-tab-sessions").click();
    await expect(page.getByTestId("unread-entry")).toHaveCount(0);
    await page.evaluate(() => {
      const w = window as unknown as { __settingsChanged?: (settings: unknown) => void };
      w.__settingsChanged?.({
        unreadEntries: [
          { field: "pastSessions", section: "", name: "", reason: "it is fortnight, not forever, month, week or day" },
          { field: "inactiveAfter", section: "", name: "", reason: "it is fortnight, not day, week, month or never" },
        ],
      });
    });
    const entries = page.getByTestId("unread-entry");
    await expect(entries).toHaveCount(2);
    await expect(entries.first()).toContainText(
      "The span past sessions stay listed in the file is not used",
    );
    await expect(entries.nth(1)).toContainText(
      "The span a project stays active in the file is not used: it is fortnight",
    );
    const heading = page.getByRole("heading", { name: "Past sessions" });
    const box = await heading.boundingBox();
    const notice = await entries.nth(1).boundingBox();
    expect(notice!.y).toBeGreaterThan(box!.y);
    expect(notice!.y).toBeLessThan((await page.getByTestId("inactive-after").boundingBox())!.y);
  });

  test("is named on the keys tab with the rule it breaks", async ({ page }) => {
    await page.keyboard.press(`${MOD}+,`);
    await page.getByTestId("settings-tab-keys").click();
    await expect(page.getByTestId("unread-entry")).toHaveCount(0);
    await page.evaluate(() => {
      const w = window as unknown as { __settingsChanged?: (settings: unknown) => void };
      w.__settingsChanged?.({
        unreadEntries: [
          {
            field: "keys",
            section: "",
            name: "find",
            reason: "the chord for find is not a key with shift and alt",
          },
        ],
      });
    });
    const entry = page.getByTestId("unread-entry");
    await expect(entry).toBeVisible();
    await expect(entry).toContainText("find");
    await expect(entry).toContainText("is not a key with shift and alt");
  });
});
