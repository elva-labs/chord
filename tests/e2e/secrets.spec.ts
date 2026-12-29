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

async function hold(page: Page, session: string, name = "DB_PASSWORD", value = VALUE, untold = false) {
  await page.evaluate(
    ([session, name, value, untold]) =>
      (window as unknown as { __secretHold: (s: string, n: string, v: string, u: boolean) => void }).__secretHold(
        session as string,
        name as string,
        value as string,
        untold as boolean,
      ),
    [session, name, value, untold] as const,
  );
}

/** The composer's text and selection. */
const selection = (field: Locator) =>
  field.evaluate((area: HTMLTextAreaElement) => ({
    value: area.value,
    start: area.selectionStart,
    end: area.selectionEnd,
  }));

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
    await expect(page.getByTestId("secret-note")).toContainText("asking you first if it asks before using Chord's tools");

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
    // Two emoji are two characters, as the core counts them.
    await field.fill("🔑🔑");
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

  test("checks a message with the core even when the window knows of no secret", async ({ page }) => {
    await hold(page, "int-1", "DB_PASSWORD", VALUE, true);
    await expect(page.getByTestId("session-secrets")).toHaveCount(0);
    const field = page.getByTestId("composer-input");
    await field.fill(`try ${VALUE} again`);
    await field.press("Enter");
    await expect.poll(() => sent(page)).toContain("try {{secret:DB_PASSWORD}} again");
    expect((await sent(page)).some((text) => text.includes(VALUE))).toBe(false);
  });

  test("sends the message as checked, and keeps what was typed while the core checked it", async ({ page }) => {
    await hold(page, "int-1");
    await page.evaluate(() => {
      (window as unknown as { __secretSwapPlan: unknown }).__secretSwapPlan = { hold: true };
    });
    const field = page.getByTestId("composer-input");
    await field.fill(`try ${VALUE} again`);
    await field.press("Enter");
    await expect
      .poll(() => page.evaluate(() => typeof (window as unknown as { __secretSwapRelease?: unknown }).__secretSwapRelease))
      .toBe("function");
    await field.press("End");
    await page.keyboard.type("Then read the logs.");
    await expect(page.getByTestId("composer-checking")).toHaveText(
      "Checking the message for secrets before it goes.",
    );
    await page.evaluate(() => (window as unknown as { __secretSwapRelease: () => void }).__secretSwapRelease());
    await expect.poll(() => sent(page)).toContain("try {{secret:DB_PASSWORD}} again");
    await expect(page.getByTestId("composer-checking")).toHaveCount(0);
    await expect(field).toHaveValue("Then read the logs.");
    expect((await sent(page)).some((text) => text.includes("logs") || text.includes(VALUE))).toBe(false);
    await expect(page.getByTestId("composer-notice")).toHaveCount(0);
  });

  test("keeps the message and says it was not sent when the core does not answer the check", async ({ page }) => {
    await page.evaluate(() => {
      (window as unknown as { __secretSwapPlan: unknown }).__secretSwapPlan = { never: true };
    });
    const field = page.getByTestId("composer-input");
    await field.fill("Look at the migration again.");
    const before = (await sent(page)).length;
    await field.press("Enter");
    await expect(page.getByTestId("composer-notice")).toHaveText(
      "Chord could not check the message for secrets, so it was not sent.",
      { timeout: 10_000 },
    );
    await expect(field).toHaveValue("Look at the migration again.");
    expect((await sent(page)).length).toBe(before);
  });

  test("sends unchecked only when the session's core does not have the check", async ({ page }) => {
    const field = page.getByTestId("composer-input");
    await page.evaluate(() => {
      (window as unknown as { __secretSwapPlan: unknown }).__secretSwapPlan = { fail: "not connected" };
    });
    await field.fill("Look at the migration again.");
    const before = (await sent(page)).length;
    await field.press("Enter");
    await expect(page.getByTestId("composer-notice")).toHaveText(
      "Chord could not check the message for secrets, so it was not sent.",
    );
    await expect(field).toHaveValue("Look at the migration again.");
    expect((await sent(page)).length).toBe(before);

    await page.evaluate(() => {
      (window as unknown as { __secretSwapPlan: unknown }).__secretSwapPlan = {
        fail: "no such method: secret_swap",
      };
    });
    await field.press("Enter");
    await expect.poll(() => sent(page)).toContain("Look at the migration again.");
    await expect(field).toHaveValue("");
  });

  test("keeps the caret out of a placeholder in the composer", async ({ page }) => {
    // "a " is 0-2, the placeholder 2-24, " b" 24-26.
    const text = "a {{secret:DB_PASSWORD}} b";
    const field = page.getByTestId("composer-input");
    await field.fill(text);
    const pill = page.getByTestId("composer-secret");
    await expect(pill).toBeVisible();
    await field.press("Home");
    await page.keyboard.press("ArrowRight");
    await page.keyboard.press("ArrowRight");
    await expect.poll(() => selection(field)).toEqual({ value: text, start: 2, end: 2 });
    // One key steps over it, either way, and no key stops inside it.
    await page.keyboard.press("ArrowRight");
    await expect.poll(() => selection(field)).toEqual({ value: text, start: 24, end: 24 });
    await page.keyboard.press("ArrowLeft");
    await expect.poll(() => selection(field)).toEqual({ value: text, start: 2, end: 2 });
    for (let step = 0; step < 4; step++) await page.keyboard.press("ArrowRight");
    await page.keyboard.type("Z");
    await expect(field).toHaveValue("a {{secret:DB_PASSWORD}} bZ");

    // A click inside it puts the caret at its nearer edge.
    await field.fill(text);
    const at = await box(pill);
    await page.mouse.click(at.x + 6, at.y + at.height / 2);
    await expect.poll(async () => (await selection(field)).start).toBe(2);
    await page.mouse.click(at.x + at.width - 4, at.y + at.height / 2);
    await expect.poll(async () => (await selection(field)).start).toBe(24);
  });

  test("takes a placeholder out whole with Backspace and Delete", async ({ page }) => {
    const text = "a {{secret:DB_PASSWORD}} b";
    const field = page.getByTestId("composer-input");
    await field.fill(text);
    await field.evaluate((area: HTMLTextAreaElement) => area.setSelectionRange(24, 24));
    await page.keyboard.press("Backspace");
    await expect(field).toHaveValue("a  b");
    await expect(page.getByTestId("composer-secret")).toHaveCount(0);

    await field.fill(text);
    await field.evaluate((area: HTMLTextAreaElement) => area.setSelectionRange(2, 2));
    await page.keyboard.press("Delete");
    await expect(field).toHaveValue("a  b");

    // Undo brings it back whole.
    await page.keyboard.press("ControlOrMeta+z");
    await expect(field).toHaveValue(text);

    // A deletion the browser reaches into it with takes the rest too.
    await field.fill(text);
    await field.evaluate((area: HTMLTextAreaElement) => area.setSelectionRange(25, 25));
    await page.keyboard.press("Alt+Backspace");
    await expect
      .poll(async () => {
        const { value } = await selection(field);
        return /[{}]/.test(value.replace("{{secret:DB_PASSWORD}}", ""));
      })
      .toBe(false);
  });

  test("takes a placeholder whole into a selection that cuts into it", async ({ page }) => {
    const text = "a {{secret:DB_PASSWORD}} b";
    const field = page.getByTestId("composer-input");
    await field.fill(text);
    await field.press("Home");
    await page.keyboard.press("Shift+ArrowRight");
    await page.keyboard.press("Shift+ArrowRight");
    await page.keyboard.press("Shift+ArrowRight");
    await expect.poll(() => selection(field)).toEqual({ value: text, start: 0, end: 24 });
    // Shrinking back lets it go whole.
    await page.keyboard.press("Shift+ArrowLeft");
    await expect.poll(() => selection(field)).toEqual({ value: text, start: 0, end: 2 });

    await field.evaluate((area: HTMLTextAreaElement) => area.setSelectionRange(5, 12));
    await expect.poll(() => selection(field)).toEqual({ value: text, start: 2, end: 24 });
    await page.keyboard.type("x");
    await expect(field).toHaveValue("a x b");

    // A drag from inside it out takes it whole.
    await field.fill(text);
    const at = await box(page.getByTestId("composer-secret"));
    const fieldAt = await box(field);
    await page.mouse.move(at.x + at.width / 2, at.y + at.height / 2);
    await page.mouse.down();
    await page.mouse.move(fieldAt.x + fieldAt.width - 4, at.y + at.height / 2, { steps: 4 });
    await page.mouse.up();
    await expect.poll(async () => (await selection(field)).start).toBe(2);
    await expect.poll(async () => (await selection(field)).end).toBe(26);

    // So does one whose press the field has seen before the pointer moves,
    // as a hand's always is: the caret stays where it was pressed until the
    // button goes up or the drag begins.
    await field.fill(text);
    await page.mouse.move(at.x + at.width / 2, at.y + at.height / 2);
    await page.mouse.down();
    await page.evaluate(
      () => new Promise<void>((done) => requestAnimationFrame(() => requestAnimationFrame(() => done()))),
    );
    const pressed = await selection(field);
    expect(pressed.start).toBe(pressed.end);
    expect(pressed.start).toBeGreaterThan(2);
    expect(pressed.start).toBeLessThan(24);
    await page.mouse.move(fieldAt.x + fieldAt.width - 4, at.y + at.height / 2, { steps: 4 });
    await page.mouse.up();
    await expect.poll(async () => (await selection(field)).start).toBe(2);
    await expect.poll(async () => (await selection(field)).end).toBe(26);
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

  test("flips the submenu left at the window's right edge, and keeps it inside a short window", async ({ page }) => {
    await page.setViewportSize({ width: 700, height: 420 });
    await integrated(page);
    const names = ["A_KEY", "B_KEY", "C_KEY", "D_KEY", "E_KEY", "F_KEY", "G_KEY", "H_KEY", "I_KEY"];
    for (const name of names) await hold(page, "int-1", name, `value-of-${name.toLowerCase()}`);
    await expect(page.getByTestId("session-secrets")).toHaveAttribute("title", /Holds 9 secrets/);

    await page.getByTestId("session-row").first().click({ button: "right" });
    await page.getByTestId("session-menu-secrets").hover();
    const sub = page.getByTestId("session-submenu");
    await expect(sub).toBeVisible();
    // Taller than the room under its item: held inside the window.
    let subAt = await box(sub);
    let menuAt = await box(page.getByTestId("session-menu"));
    expect(subAt.height).toBeGreaterThan(420 - (await box(page.getByTestId("session-menu-secrets"))).y);
    expect(subAt.x).toBeGreaterThanOrEqual(menuAt.x + menuAt.width - 1);
    expect(subAt.y).toBeGreaterThanOrEqual(0);
    expect(subAt.y + subAt.height).toBeLessThanOrEqual(420);

    // A menu at the window's right edge goes no further than the rows
    // reach in any layout, so the test stands it there: the submenu goes
    // on its left.
    await page.getByTestId("session-menu").evaluate((menu: HTMLElement) => {
      menu.style.left = `${innerWidth - menu.offsetWidth - 8}px`;
    });
    await expect
      .poll(async () => {
        const [menu, at] = [await box(page.getByTestId("session-menu")), await box(sub)];
        return at.x + at.width <= menu.x + 1;
      })
      .toBe(true);
    subAt = await box(sub);
    menuAt = await box(page.getByTestId("session-menu"));
    expect(menuAt.x + menuAt.width + subAt.width).toBeGreaterThan(700);
    expect(subAt.x).toBeGreaterThanOrEqual(0);
    expect(subAt.y).toBeGreaterThanOrEqual(0);
    expect(subAt.y + subAt.height).toBeLessThanOrEqual(420);
    await expect(sub.getByRole("menuitem")).toHaveCount(names.length);
    await expect(page.getByTestId("session-menu-forget-I_KEY")).toBeInViewport({ ratio: 1 });
  });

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
    // Whole inside the agent pane, low in its middle, at full height and
    // in a short window.
    for (const height of [900, 500]) {
      await page.setViewportSize({ width: 1440, height });
      await expect
        .poll(async () => {
          const pane = await box(page.locator(AGENT));
          const at = await box(card);
          return (
            at.x >= pane.x &&
            at.x + at.width <= pane.x + pane.width &&
            at.y >= pane.y &&
            at.y + at.height <= pane.y + pane.height - 8 &&
            Math.abs(at.x + at.width / 2 - (pane.x + pane.width / 2)) < 2
          );
        })
        .toBe(true);
    }

    await page.waitForTimeout(SETTLE);
    await page.getByTestId("secret-field").fill(VALUE);
    await page.getByTestId("secret-field").press("Enter");
    await expect(card).toHaveCount(0);
    await expect.poll(async () => (await gives(page)).map((each) => each.value)).toEqual([VALUE]);
    await expect(page.getByTestId("session-secrets")).toBeVisible();
    await valueNowhere(page);
  });

  test("passes the keyboard to the next ask's card, or back, when one goes by itself", async ({ page }) => {
    const inAgent = () => page.evaluate(() => document.activeElement?.closest("[data-pane='agent']") != null);
    await expect.poll(inAgent).toBe(true);
    await ask(page, { id: "s-1", name: "FIRST", session: "session-1" });
    await ask(page, { id: "s-2", name: "SECOND", session: "session-1" });
    const cancel = (id: string) =>
      page.evaluate((id) => (window as unknown as { __secretCancel: (id: string) => void }).__secretCancel(id), id);
    const card = page.getByTestId("secret-ask");
    const decline = page.getByTestId("secret-decline");
    await expect(page.getByTestId("secret-name")).toContainText("FIRST");
    await expect(decline).not.toHaveAttribute("aria-disabled", "true");
    await decline.focus();
    await cancel("s-1");
    await expect(page.getByTestId("secret-name")).toContainText("SECOND");
    await expect(card).toBeFocused();
    await expect(decline).not.toHaveAttribute("aria-disabled", "true");
    await page.keyboard.press("Space");
    await page.keyboard.press("Enter");
    await expect(card).toBeFocused();
    await expect(card).toHaveCount(1);
    await page.keyboard.press("ArrowDown");
    await expect(page.getByTestId("secret-field")).toBeFocused();
    await cancel("s-2");
    await expect(card).toHaveCount(0);
    await expect.poll(inAgent).toBe(true);
  });

  test("says where a remote session's value goes", async ({ page }) => {
    await page.evaluate(() =>
      (window as unknown as { __setRelay: (read: unknown) => void }).__setRelay({
        relay: { state: "connected" },
        machines: [
          { device: "d-devbox", machine: "devbox", name: "devbox", platform: "linux", state: "online", choosable: true, chordVersion: "1.0.0", lastSeen: 0 },
        ],
      }),
    );
    await ask(page, { session: "session-1", cwd: "chord://devbox/home/ada/dev/demo" });
    await expect(page.getByTestId("secret-remote")).toHaveText("This session runs on devbox.");
    await expect(page.getByTestId("secret-note")).toContainText("Giving it sends the value there end to end encrypted");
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
