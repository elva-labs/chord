import { expect, test, type Locator, type Page } from "@playwright/test";
import { PROJECT, installFakeCore, startNew } from "./fake";

/**
 * An agent's ask for a secret, and the secrets a session holds.
 *
 * The core carries `secret_ask` to the window as a request; the card
 * takes the value and hands it to the core, which the fake records. The
 * window never keeps the value: after a give, nothing on the page holds
 * it. The fake holds the values as the core does, swaps them out of text
 * by the contract's rules, and says which names each session holds.
 */

const VALUE = "correct-horse-battery-staple";
const WHY = "The staging database password, for the migration job";
const AGENT = "section[data-pane='agent']";
const SETTLE = 600;

interface Give {
  id: string;
  cwd: string;
  given: boolean;
  length: number;
  value: string | null;
}

const gives = (page: Page) =>
  page.evaluate(() => (window as unknown as { __secretGives?: Give[] }).__secretGives ?? []);
const forgets = (page: Page) =>
  page.evaluate(
    () =>
      (window as unknown as { __secretForgets?: { cwd: string; session: string; name: string }[] }).__secretForgets ??
      [],
  );
const sent = (page: Page) =>
  page.evaluate(() =>
    (window as unknown as { __integrated: { calls: { method: string; text?: string }[] } }).__integrated.calls
      .filter((call) => call.method === "send")
      .map((call) => call.text ?? ""),
  );

async function ask(page: Page, over: { id?: string; session?: string; cwd?: string; name?: string } = {}) {
  await page.evaluate(
    (request) => (window as unknown as { __secretRequest: (r: unknown) => void }).__secretRequest(request),
    {
      id: over.id ?? "s-1",
      name: over.name ?? "DB_PASSWORD",
      why: WHY,
      cwd: over.cwd ?? PROJECT,
      session: over.session ?? "int-1",
    },
  );
}

async function hold(page: Page, session: string, name = "DB_PASSWORD", value = VALUE) {
  await page.evaluate(
    ([session, name, value]) =>
      (window as unknown as { __secretHold: (s: string, n: string, v: string) => void }).__secretHold(
        session,
        name,
        value,
      ),
    [session, name, value],
  );
}

/** Nothing on the page holds the value: not its markup, nor a field. */
async function valueNowhere(page: Page) {
  expect(await page.content()).not.toContain(VALUE);
  const inFields = await page.evaluate(
    (value) =>
      [...document.querySelectorAll<HTMLInputElement | HTMLTextAreaElement>("input, textarea")].some((field) =>
        field.value.includes(value),
      ),
    VALUE,
  );
  expect(inFields).toBe(false);
}

async function box(locator: Locator) {
  const found = await locator.boundingBox();
  expect(found).not.toBeNull();
  return found!;
}

/** An integrated Claude Code session that has said one turn. */
async function integrated(page: Page) {
  await installFakeCore(page, {
    open: [PROJECT],
    settings: { integrated: ["claude-code", "codex"] },
    agents: ["claude-code", "codex"],
    integrable: ["claude-code", "codex"],
  });
  await page.goto("/");
  await page.locator(`[data-row="project:${PROJECT}"]`).getByTestId("project-new-session").click();
  await startNew(page);
  const field = page.getByTestId("composer-input");
  await expect(field).toBeVisible();
  await field.fill("The staging deploy fails at the migration step. Find out why.");
  await field.press("Enter");
  await page.evaluate(`window.__integrated.turn("int-1", "I'll ask you for the staging password through Chord.")`);
  await expect(page.getByTestId("agent-run")).toHaveCount(1);
}

/** A Claude Code session in a terminal. */
async function terminal(page: Page) {
  await installFakeCore(page, { open: [PROJECT] });
  await page.goto("/");
  await expect(page.locator(AGENT)).toBeVisible();
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await expect(page.getByTestId("session-row")).toHaveCount(1);
}

test.describe("an ask in an integrated session", () => {
  test.beforeEach(async ({ page }) => integrated(page));

  test("docks over the composer, takes the value once and keeps none of it", async ({ page }) => {
    await ask(page);
    const card = page.getByTestId("secret-ask");
    await expect(card).toBeVisible();
    await expect(card).toHaveAttribute("data-place", "dock");
    await expect(card).toContainText("Claude asks for a secret");
    await expect(page.getByTestId("secret-name")).toHaveText("DB_PASSWORD");
    await expect(page.getByTestId("secret-why")).toHaveText(WHY);
    await expect(page.getByTestId("secret-note")).toContainText("Chord holds it in memory for this session");

    // In the agent pane, standing over the composer.
    const pane = await box(page.locator(AGENT));
    const at = await box(card);
    const composer = await box(page.getByTestId("composer-input"));
    expect(at.x).toBeGreaterThanOrEqual(pane.x);
    expect(at.x + at.width).toBeLessThanOrEqual(pane.x + pane.width);
    expect(at.y + at.height).toBeLessThanOrEqual(composer.y);

    // The row waits on the user while it is up.
    await expect(page.locator("[data-testid='session-row'] .dot.permission")).toBeVisible();

    const field = page.getByTestId("secret-field");
    await expect(field).toHaveAttribute("type", "password");
    await expect(field).toHaveAttribute("placeholder", "Type DB_PASSWORD; Claude gets only its name");
    await page.getByTestId("secret-show").click();
    await expect(field).toHaveAttribute("type", "text");
    await page.getByTestId("secret-show").click();
    await expect(field).toHaveAttribute("type", "password");

    await field.fill("abc");
    await expect(page.getByTestId("secret-give")).toBeDisabled();
    await field.fill(VALUE);
    await expect(page.getByTestId("secret-give")).toBeEnabled();
    await page.waitForTimeout(SETTLE);
    await page.getByTestId("secret-give").click();

    await expect(card).toHaveCount(0);
    await expect.poll(() => gives(page)).toEqual([
      { id: "s-1", cwd: PROJECT, given: true, length: VALUE.length, value: VALUE },
    ]);
    await expect(page.locator("[data-testid='session-row'] .dot.permission")).toHaveCount(0);
    await expect(page.getByTestId("session-secrets")).toBeVisible();
    await valueNowhere(page);
  });

  test("says Don't give it with no value", async ({ page }) => {
    await ask(page);
    await page.getByTestId("secret-field").fill(VALUE);
    await page.waitForTimeout(SETTLE);
    await page.getByTestId("secret-decline").click();
    await expect(page.getByTestId("secret-ask")).toHaveCount(0);
    await expect.poll(() => gives(page)).toEqual([{ id: "s-1", cwd: PROJECT, given: false, length: 0, value: null }]);
    await expect(page.getByTestId("session-secrets")).toHaveCount(0);
    await valueNowhere(page);
  });

  test("closes when the core cancels the ask", async ({ page }) => {
    await ask(page);
    await expect(page.getByTestId("secret-ask")).toBeVisible();
    await page.evaluate(() => (window as unknown as { __secretCancel: (id: string) => void }).__secretCancel("s-1"));
    await expect(page.getByTestId("secret-ask")).toHaveCount(0);
  });

  test("words a run with a secret, and draws the hidden value as its name", async ({ page }) => {
    await page.evaluate(`(() => {
      const f = window.__integrated;
      f.startTurn("int-1");
      f.tool("int-1", "mcp__chord__secret_run", { command: "npm run db:migrate -- --env staging", env: ["DB_PASSWORD"] }, "Connected to postgres://app:[DB_PASSWORD]@staging-db:5432/app\\n[INFO] Batch 14 run\\nexit 0\\nChord hid DB_PASSWORD in the output 1 time.", { kind: "mcp" });
      f.tool("int-1", "mcp__chord__secret_run", { command: "gh secret set DB_PASSWORD --env staging", stdin: "DB_PASSWORD" }, "exit 0", { kind: "mcp" });
      f.turn("int-1", "Both migrations ran on staging.", { parent: null });
      f.endTurn("int-1");
    })()`);
    await page.getByTestId("work-line").last().click();
    const steps = page.getByTestId("step").filter({ hasText: "npm run db:migrate" });
    await expect(steps.getByTestId("step-row")).toContainText("Ran");
    await expect(steps.getByTestId("step-row")).toContainText("in its environment");
    await expect(steps.getByTestId("step-secret")).toHaveText("DB_PASSWORD");
    const stdin = page.getByTestId("step").filter({ hasText: "gh secret set" });
    await expect(stdin.getByTestId("step-row")).toContainText("on stdin");
    await expect(stdin.getByTestId("step-secret")).toBeVisible();

    await steps.getByTestId("step-head").click();
    const output = steps.getByTestId("step-output");
    await expect(output.getByTestId("step-output-secret")).toHaveText("DB_PASSWORD");
    await expect(output).not.toContainText("[DB_PASSWORD]");
    await expect(output).toContainText("[INFO]");
    const pill = await box(output.getByTestId("step-output-secret"));
    const block = await box(output);
    expect(pill.x).toBeGreaterThan(block.x);
    expect(pill.x + pill.width).toBeLessThan(block.x + block.width);
  });

  test("swaps a pasted value for its name, and sends the name only", async ({ page }) => {
    await hold(page, "int-1");
    await expect(page.getByTestId("session-secrets")).toBeVisible();
    const field = page.getByTestId("composer-input");
    await field.fill("If the migration fails again, the password is ");
    await field.press("End");
    await page.evaluate((value) => {
      const area = document.querySelector<HTMLTextAreaElement>("[data-testid='composer-input']")!;
      const data = new DataTransfer();
      data.setData("text/plain", value);
      area.dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
    }, VALUE);
    await expect(field).toHaveValue("If the migration fails again, the password is {{secret:DB_PASSWORD}}");
    await field.press("End");
    await page.keyboard.type(" for the replica too.");

    const pill = page.getByTestId("composer-secret");
    await expect(pill).toBeVisible();
    const pillAt = await box(pill);
    const fieldAt = await box(field);
    expect(pillAt.y).toBeGreaterThanOrEqual(fieldAt.y - 1);
    expect(pillAt.y + pillAt.height).toBeLessThanOrEqual(fieldAt.y + fieldAt.height + 1);
    const note = page.getByTestId("composer-secret-swapped");
    await expect(note).toHaveText(
      "You pasted the value of DB_PASSWORD. It is swapped for its name, so Claude gets the name only.",
    );
    expect((await box(note)).y).toBeGreaterThan(fieldAt.y);
    await valueNowhere(page);

    await field.press("Enter");
    await expect.poll(() => sent(page)).toContain(
      "If the migration fails again, the password is {{secret:DB_PASSWORD}} for the replica too.",
    );
    expect((await sent(page)).some((text) => text.includes(VALUE))).toBe(false);
    const message = page.getByTestId("user-message").last();
    await expect(message.getByTestId("message-secret")).toHaveText("DB_PASSWORD");
    await expect(message).not.toContainText("{{secret:");
  });

  test("checks a value typed rather than pasted before it goes", async ({ page }) => {
    await hold(page, "int-1");
    await expect(page.getByTestId("session-secrets")).toBeVisible();
    const field = page.getByTestId("composer-input");
    await field.fill(`try ${VALUE} again`);
    await field.press("Enter");
    await expect.poll(() => sent(page)).toContain("try {{secret:DB_PASSWORD}} again");
    expect((await sent(page)).some((text) => text.includes(VALUE))).toBe(false);
  });

  test("forgets a secret from the palette", async ({ page }) => {
    await hold(page, "int-1");
    await expect(page.getByTestId("session-secrets")).toBeVisible();
    await page.keyboard.press("ControlOrMeta+Shift+P");
    const palette = page.getByTestId("palette");
    await expect(palette).toBeVisible();
    await page.keyboard.type("Forget DB");
    const row = page.getByTestId("palette-row").filter({ hasText: "Forget DB_PASSWORD" });
    await expect(row).toBeVisible();
    await row.click();
    await expect.poll(async () => (await forgets(page)).map((each) => each.name)).toEqual(["DB_PASSWORD"]);
    await expect(page.getByTestId("session-secrets")).toHaveCount(0);
    await expect(page.getByTestId("secret-forgotten")).toBeVisible();
  });
});

test.describe("the session menu's secrets", () => {
  for (const width of [1440, 800]) {
    test(`opens beside the menu and forgets one, at ${width} px`, async ({ page }) => {
      await page.setViewportSize({ width, height: 900 });
      await integrated(page);
      await hold(page, "int-1", "A_KEY", "another-value");
      await hold(page, "int-1");
      const lock = page.getByTestId("session-secrets");
      await expect(lock).toHaveAttribute("title", "Holds 2 secrets: A_KEY, DB_PASSWORD");

      await page.getByTestId("session-row").first().click({ button: "right" });
      const menu = page.getByTestId("session-menu");
      const secrets = page.getByTestId("session-menu-secrets");
      await expect(secrets).toBeVisible();
      expect((await box(secrets)).y).toBeLessThan((await box(page.getByTestId("session-menu-stop"))).y);

      await secrets.hover();
      const sub = page.getByTestId("session-submenu");
      await expect(sub).toBeVisible();
      const menuAt = await box(menu);
      const subAt = await box(sub);
      const itemAt = await box(secrets);
      // Beside the menu, level with the item, whole inside the window.
      expect(subAt.x >= menuAt.x + menuAt.width - 1 || subAt.x + subAt.width <= menuAt.x + 1).toBe(true);
      expect(Math.abs(subAt.y + 5 - itemAt.y)).toBeLessThan(8);
      expect(subAt.x).toBeGreaterThanOrEqual(0);
      expect(subAt.x + subAt.width).toBeLessThanOrEqual(width);
      expect(subAt.y + subAt.height).toBeLessThanOrEqual(900);
      await expect(sub.getByRole("menuitem")).toHaveText(["Forget A_KEY", "Forget DB_PASSWORD"]);

      await page.getByTestId("session-menu-forget-DB_PASSWORD").click();
      await expect(menu).toHaveCount(0);
      await expect.poll(async () => (await forgets(page)).map((each) => [each.cwd, each.name])).toEqual([
        [PROJECT, "DB_PASSWORD"],
      ]);
      await expect(lock).toHaveAttribute("title", "Holds 1 secret: A_KEY");
      const line = page.getByTestId("secret-forgotten");
      await expect(line).toBeVisible();
      await expect(line).toContainText("You forgot DB_PASSWORD at");
      await expect(line).toContainText("Claude would have to ask for it again.");
    });
  }

  test("walks the submenu with the keyboard", async ({ page }) => {
    await integrated(page);
    await hold(page, "int-1");
    await page.getByTestId("session-row").first().click({ button: "right" });
    const items = page.getByTestId("session-menu").locator(":scope > [role='menuitem']");
    const ids = await items.evaluateAll((all) => all.map((item) => item.getAttribute("data-testid")));
    const at = ids.indexOf("session-menu-secrets");
    expect(at).toBeGreaterThan(-1);
    for (let step = 0; step < at; step++) await page.keyboard.press("ArrowDown");
    await expect(page.getByTestId("session-menu-secrets")).toHaveClass(/\bat\b/);
    await expect(page.getByTestId("session-submenu")).toHaveCount(0);

    await page.keyboard.press("ArrowRight");
    await expect(page.getByTestId("session-submenu")).toBeVisible();
    await expect(page.getByTestId("session-menu-forget-DB_PASSWORD")).toHaveClass(/\bat\b/);
    await page.keyboard.press("ArrowLeft");
    await expect(page.getByTestId("session-submenu")).toHaveCount(0);
    await expect(page.getByTestId("session-menu")).toBeVisible();

    await page.keyboard.press("Enter");
    await expect(page.getByTestId("session-submenu")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("session-submenu")).toHaveCount(0);
    await expect(page.getByTestId("session-menu")).toBeVisible();
    await page.keyboard.press("ArrowRight");
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("session-menu")).toHaveCount(0);
    await expect.poll(async () => (await forgets(page)).map((each) => each.name)).toEqual(["DB_PASSWORD"]);
    await expect(page.getByTestId("session-secrets")).toHaveCount(0);
  });

  test("offers no Secrets item to a session that holds none", async ({ page }) => {
    await integrated(page);
    await page.getByTestId("session-row").first().click({ button: "right" });
    await expect(page.getByTestId("session-menu")).toBeVisible();
    await expect(page.getByTestId("session-menu-secrets")).toHaveCount(0);
  });
});

test.describe("an ask in a terminal session", () => {
  test.beforeEach(async ({ page }) => terminal(page));

  test("floats over the window and gives with Enter", async ({ page }) => {
    await ask(page, { session: "session-1" });
    const card = page.getByTestId("secret-ask");
    await expect(card).toBeVisible();
    await expect(card).toHaveAttribute("data-place", "over");
    await expect(page.getByTestId("secret-session")).toBeVisible();
    const at = await box(card);
    const viewport = page.viewportSize()!;
    expect(at.x).toBeGreaterThan(0);
    expect(at.x + at.width).toBeLessThan(viewport.width);
    expect(at.y + at.height).toBeLessThan(viewport.height);
    expect(Math.abs(at.x + at.width / 2 - viewport.width / 2)).toBeLessThan(2);

    await page.waitForTimeout(SETTLE);
    await page.getByTestId("secret-field").fill(VALUE);
    await page.getByTestId("secret-field").press("Enter");
    await expect(card).toHaveCount(0);
    await expect.poll(async () => (await gives(page)).map((each) => each.value)).toEqual([VALUE]);
    await expect(page.getByTestId("session-secrets")).toBeVisible();
    await valueNowhere(page);
  });

  test("says where a remote session's value goes", async ({ page }) => {
    await ask(page, { session: "session-1", cwd: "ssh://ada@devbox/home/ada/dev/demo" });
    await expect(page.getByTestId("secret-remote")).toHaveText("This session runs on devbox.");
    await expect(page.getByTestId("secret-note")).toContainText("Giving it sends the value there over SSH");
    await expect(page.getByTestId("secret-give")).toHaveText("Give it to devbox");
    const warn = await page.getByTestId("secret-remote").evaluate((node) => getComputedStyle(node).color);
    const note = await page.getByTestId("secret-note").evaluate((node) => getComputedStyle(node).color);
    expect(warn).not.toBe(note);
  });

  test("shows the lock the core reports, with the names in its title", async ({ page }) => {
    await page.evaluate(() =>
      (window as unknown as { __secretsChanged: (c: unknown) => void }).__secretsChanged({
        session: "session-1",
        names: ["A_KEY", "DB_PASSWORD"],
      }),
    );
    const lock = page.getByTestId("session-secrets");
    await expect(lock).toBeVisible();
    await expect(lock).toHaveAttribute("title", "Holds 2 secrets: A_KEY, DB_PASSWORD");
    const row = await box(page.getByTestId("session-row").first());
    const at = await box(lock);
    const when = await box(page.getByTestId("session-when").first());
    expect(at.x + at.width).toBeLessThanOrEqual(when.x + 1);
    expect(at.y).toBeGreaterThanOrEqual(row.y);
    expect(at.y + at.height).toBeLessThanOrEqual(row.y + row.height);
    await page.evaluate(() =>
      (window as unknown as { __secretsChanged: (c: unknown) => void }).__secretsChanged({
        session: "session-1",
        names: [],
      }),
    );
    await expect(lock).toHaveCount(0);
  });
});
