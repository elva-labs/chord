import { expect, test, type Page } from "@playwright/test";
import { NO_WORKFLOW, PROJECT, installFakeCore, startNew } from "./fake";

/**
 * Move to Inactive stands in the menu of every project in the list. A session
 * at rest does not hold the project, whether it stands in the list or in
 * Earlier, and runs on under Inactive. While one works, waits for an answer
 * or is unread, the item is disabled and says which; a session that does
 * any of these under an inactive project brings it back.
 */

const OTHER = "/home/ada/dev/other";
const H = "int-1";

const head = (page: Page, name: string) =>
  page.getByTestId("project-head").filter({ has: page.locator(".name", { hasText: new RegExp(`^${name}$`) }) });

function agent(page: Page, script: string) {
  return page.evaluate(`(() => { const f = window.__integrated; ${script} })()`);
}

const killed = (page: Page) =>
  page.evaluate(() => (window as unknown as { __killed?: string[] }).__killed ?? []);

/** A conversation at rest in the project in front, with another project
    open beside it. */
async function open(page: Page) {
  await installFakeCore(page, { open: [PROJECT, OTHER], settings: { integrated: ["claude-code"], ...NO_WORKFLOW } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await expect(page.getByTestId("conversation")).toBeVisible();
}

async function openMenu(page: Page) {
  await head(page, "demo").click({ button: "right" });
  await expect(page.getByTestId("project-menu")).toBeVisible();
}

async function closeMenu(page: Page) {
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("project-menu")).toHaveCount(0);
}

test("an idle session moved into Earlier does not keep the project from being made inactive", async ({ page }) => {
  await open(page);
  const row = page.locator("[data-row^='session:']");
  await row.hover();
  await row.getByTestId("close-session").click();
  // The line it leaves goes once the pointer is off the list.
  await page.mouse.move(1000, 400);
  await expect(page.getByTestId("earlier-fold")).toBeVisible();

  await openMenu(page);
  const item = page.getByTestId("project-menu-inactive");
  await expect(item).toBeEnabled();
  await expect(page.getByTestId("project-menu-inactive-detail")).toHaveCount(0);
  await item.click();

  await expect(head(page, "demo")).toHaveCount(0);
  await expect(page.getByTestId("inactive-fold")).toBeVisible();
  // Nothing was stopped, and the project stays under Inactive.
  expect(await killed(page)).toEqual([]);
});

test("an idle session in the list does not keep it either, and the menu says nothing is held", async ({ page }) => {
  await open(page);
  await openMenu(page);
  await expect(page.getByTestId("project-menu-inactive")).toBeEnabled();
  await page.getByTestId("project-menu-inactive").click();
  await expect(page.getByTestId("inactive-fold")).toBeVisible();
  expect(await killed(page)).toEqual([]);
});

test("a session at work, waiting for an answer or unread holds the project and the menu says which", async ({ page }) => {
  await open(page);
  const item = page.getByTestId("project-menu-inactive");
  const reason = page.getByTestId("project-menu-inactive-detail");

  await agent(page, `f.startTurn("${H}");`);
  await openMenu(page);
  await expect(item).toBeDisabled();
  await expect(reason).toHaveText("A session is working");
  await expect(item).toHaveAccessibleName("Move to Inactive");
  await expect(item).toHaveAccessibleDescription("A session is working");
  await closeMenu(page);

  await agent(page, `f.ask("${H}", "Bash", { command: "ls" });`);
  await openMenu(page);
  await expect(item).toBeDisabled();
  await expect(reason).toHaveText("A session waits for your answer");
  await page.getByTestId("choice-allow").click().catch(() => {});
  await closeMenu(page);
});

test("a session unread holds the project", async ({ page }) => {
  await open(page);
  // A session started in the other project takes the screen, so the first
  // ends its turn unseen.
  await agent(page, `f.startTurn("${H}");`);
  await head(page, "other").hover();
  await page.locator("[data-row='project:" + OTHER + "']").getByTestId("project-more").click();
  await page.getByTestId("project-menu-other").click();
  await expect(page.locator("section[data-pane='agent'] .xterm")).toBeVisible();
  await agent(page, `f.turn("${H}", "Done.");`);
  await expect(page.locator("[data-row^='session:'] .dot").first()).toHaveClass(/unread/);
  await head(page, "demo").click({ button: "right" });
  await expect(page.getByTestId("project-menu-inactive")).toBeDisabled();
  await expect(page.getByTestId("project-menu-inactive-detail")).toHaveText("A session is unread");
});

test("an inactive project comes back when its session gets to work or asks", async ({ page }) => {
  await open(page);
  await openMenu(page);
  await page.getByTestId("project-menu-inactive").click();
  await expect(head(page, "demo")).toHaveCount(0);

  await agent(page, `f.startTurn("${H}");`);
  await expect(head(page, "demo")).toBeVisible();
  await expect(page.getByTestId("inactive-fold")).toHaveCount(0);

  await agent(page, `f.endTurn("${H}");`);
  await head(page, "other").click();
  await expect(head(page, "demo")).toBeVisible();
});

test("a session that asks under an inactive project brings it out", async ({ page }) => {
  await open(page);
  await openMenu(page);
  await page.getByTestId("project-menu-inactive").click();
  await expect(page.getByTestId("inactive-fold")).toBeVisible();

  await agent(page, `f.startTurn("${H}"); f.ask("${H}", "Bash", { command: "ls" });`);
  await expect(head(page, "demo")).toBeVisible();
  await expect(page.getByTestId("inactive-fold")).toHaveCount(0);
});

test("a filed project stays under Inactive when a reload takes its running conversation up again", async ({ page }) => {
  await installFakeCore(page, {
    open: [PROJECT, OTHER],
    settings: { integrated: ["claude-code"], ...NO_WORKFLOW },
    keepIntegrated: true,
  });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await page.getByTestId("composer-input").fill("Fix the tests");
  await page.keyboard.press("Enter");
  await agent(page, `f.turn("${H}", "Done.");`);
  await expect(page.getByTestId("agent-text")).toHaveText("Done.");
  await openMenu(page);
  await expect(page.getByTestId("project-menu-inactive")).toBeEnabled();
  await page.getByTestId("project-menu-inactive").click();
  await expect(page.getByTestId("inactive-fold")).toBeVisible();

  // The window starts again with the other project in front.
  await page.addInitScript((front) => {
    const kept = JSON.parse(localStorage.getItem("chord.workspace") ?? "null");
    if (kept !== null) localStorage.setItem("chord.workspace", JSON.stringify({ ...kept, active: front }));
  }, OTHER);
  await page.reload();
  await expect(head(page, "other")).toBeVisible();
  // The conversation the core still runs is taken up, at rest.
  await expect
    .poll(() =>
      page.evaluate(
        () =>
          (window as unknown as { __integrated: { calls: { method: string }[] } }).__integrated.calls.filter((call) => call.method === "snapshot")
            .length,
      ),
    )
    .toBeGreaterThan(0);
  await expect(page.getByTestId("inactive-fold")).toBeVisible();
  await expect(head(page, "demo")).toHaveCount(0);
});

for (const appearance of ["light", "dark"] as const) {
  test(`the menu with the item enabled and disabled in ${appearance}`, async ({ page }) => {
    await open(page);
    await page.evaluate((appearance) => {
      (window as unknown as { __settingsChanged: (settings: unknown) => void }).__settingsChanged({
        // The settings come whole, and an idle session moves to a terminal
        // when its agent is not named here.
        integrated: ["claude-code"],
        appearance,
      });
    }, appearance);
    await expect(page.locator("html")).toHaveAttribute("data-theme", appearance);
    const menu = page.getByTestId("project-menu");
    const dir = process.env.CHORD_SHOTS;

    await openMenu(page);
    await expect(page.getByTestId("project-menu-inactive")).toBeEnabled();
    await expect(menu).toHaveCSS("opacity", "1");
    await expect(page.getByTestId("project-menu-other")).toBeEnabled();
    if (dir) await menu.screenshot({ path: `${dir}/make-inactive-enabled-${appearance}.png` });
    await closeMenu(page);

    await agent(page, `f.startTurn("${H}");`);
    await openMenu(page);
    await expect(page.getByTestId("project-menu-inactive")).toBeDisabled();
    await expect(menu).toHaveCSS("opacity", "1");
    if (dir) await menu.screenshot({ path: `${dir}/make-inactive-held-${appearance}.png` });
  });
}
