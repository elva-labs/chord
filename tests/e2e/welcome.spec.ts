import { expect, test, type Page } from "@playwright/test";
import { installFakeCore, paletteChoice } from "./fake";

/**
 * The welcome, About and the Setup tab, on the fake core: what the checks
 * say, when Continue shows, and what each window asks of the core.
 */

const check = (id: string, binary: string, agent: boolean, found: boolean) => ({
  id,
  name: id === "claude-code" ? "Claude Code" : id === "codex" ? "Codex" : "git",
  binary,
  agent,
  path: found ? `/usr/local/bin/${binary}` : null,
  version: found ? "1.0.0" : null,
  signedIn: agent && found ? true : null,
  install: { command: `install ${binary}`, link: `https://example.com/${binary}` },
});

/** A machine with the agents and git named in `found`. */
const machine = (...found: string[]) => ({
  checks: [
    check("claude-code", "claude", true, found.includes("claude")),
    check("codex", "codex", true, found.includes("codex")),
    check("git", "git", false, found.includes("git")),
  ],
  fromLoginShell: true,
});

async function holding(page: Page, setup: unknown) {
  await page.addInitScript((setup) => {
    (window as unknown as { __setup: unknown }).__setup = setup;
  }, setup);
}

const commands = (page: Page) =>
  page.evaluate(() => (window as unknown as { __windowCommands?: string[] }).__windowCommands ?? []);

test.describe("the welcome", () => {
  test.use({ reducedMotion: "reduce" });

  test("lists what was found and goes on with Continue", async ({ page }) => {
    await installFakeCore(page);
    await page.goto("/welcome");
    await expect(page.getByRole("heading", { name: "Welcome to Chord" })).toBeVisible();
    await expect(page.locator('[data-check="claude-code"]')).toContainText("2.1.34");
    await expect(page.locator('[data-check="git"]')).toContainText("2.51.0");
    await expect(page.getByText("Kept in Settings, under Setup.")).toBeVisible();

    await page.getByRole("button", { name: "Continue" }).click();
    expect(await commands(page)).toEqual(["welcome_continue"]);
  });

  test("lets the user go on when the checks could not tell", async ({ page }) => {
    await holding(page, { ...machine("git"), fromLoginShell: false });
    await installFakeCore(page);
    await page.goto("/welcome?again");
    await expect(page.getByTestId("welcome-unsure")).toHaveText(
      "Chord could not read your shell's setup, so an agent may be here all the same.",
    );
    await expect(page.getByRole("heading", { name: "Welcome to Chord" })).toBeVisible();
    await expect(page.getByText("Install Claude Code, Codex or Antigravity CLI, then check again.")).toHaveCount(0);
    await page.getByRole("button", { name: "Continue" }).click();
    expect(await commands(page)).toEqual(["welcome_continue"]);
  });

  test("lets the user go on when the checks fail", async ({ page }) => {
    await page.addInitScript(() => {
      (window as unknown as { __setupFails: boolean }).__setupFails = true;
    });
    await installFakeCore(page);
    await page.goto("/welcome");
    await expect(page.getByTestId("welcome-unsure")).toHaveText(
      "Chord could not check this machine, so an agent may be here all the same.",
    );
    await expect(page.getByRole("button", { name: "Continue" })).toBeVisible();
  });

  test("with no agent, demands one and holds Continue back until a check finds one", async ({ page }) => {
    await holding(page, machine("git"));
    await installFakeCore(page);
    await page.goto("/welcome?again");
    await expect(page.getByRole("heading", { name: "Chord needs an agent" })).toBeVisible();
    await expect(page.getByText("Install Claude Code, Codex or Antigravity CLI, then check again.")).toBeVisible();
    await expect(page.getByRole("button", { name: "Continue" })).toHaveCount(0);
    await expect(page.locator('[data-check="codex"]')).toContainText("install codex");

    await page.evaluate((setup) => {
      (window as unknown as { __setup: unknown }).__setup = setup;
    }, machine("codex", "git"));
    await page.getByRole("button", { name: "Check again" }).click();
    await expect(page.getByRole("button", { name: "Continue" })).toBeVisible();
    await expect(page.getByRole("heading", { name: "Welcome to Chord" })).toBeVisible();
    await expect(page.locator('[data-check="claude-code"]')).not.toContainText("install claude");
    expect(await page.evaluate(() => (window as unknown as { __setupFresh: boolean[] }).__setupFresh)).toEqual([
      false,
      true,
    ]);
  });

  test("opens a quiet row's steps on Install and copies its command", async ({ page }) => {
    await holding(page, machine("claude", "git"));
    await installFakeCore(page);
    await page.goto("/welcome");
    const codex = page.locator('[data-check="codex"]');
    await expect(codex).toContainText("Not found");
    await expect(codex.locator("code", { hasText: "install codex" })).toHaveCount(0);

    await codex.getByRole("button", { name: "Install" }).click();
    await codex.getByRole("button", { name: "Copy the command" }).click();
    await expect(codex.getByRole("status")).toHaveText("Copied");
    expect(await page.evaluate(() => (window as unknown as { __copied: string[] }).__copied)).toEqual(["install codex"]);

    await codex.getByRole("link", { name: "Install guide" }).click();
    expect(await page.evaluate(() => (window as unknown as { __openedUrls: string[] }).__openedUrls)).toEqual([
      "https://example.com/codex",
    ]);
  });
});

test.describe("the account's ask in the welcome", () => {
  test.use({ reducedMotion: "reduce" });

  const ask = (page: Page) => page.getByTestId("welcome-ask");

  test("names the agent found and makes the ask the way on, put off with one click", async ({ page }) => {
    await holding(page, machine("claude", "git"));
    await installFakeCore(page);
    await page.goto("/welcome?ask");
    await expect(page.getByRole("heading", { name: "Welcome to Chord" })).toBeVisible();
    await expect(page.getByTestId("welcome-ready")).toHaveText("Claude Code is ready.");
    await expect(ask(page)).toContainText("Sign in to keep your settings and sessions on every machine you use.");
    await expect(page.getByRole("button", { name: "Continue" })).toHaveCount(0);
    await expect(page.getByText("Check again")).toHaveCount(0);
    await expect(page.locator("[data-check]")).toHaveCount(0);

    // The two buttons are the same size, side by side, inside the window.
    const notNow = await page.getByRole("button", { name: "Not now" }).boundingBox();
    const signIn = await page.getByRole("button", { name: "Sign in with GitHub" }).boundingBox();
    expect(notNow && signIn).toBeTruthy();
    expect(Math.abs(notNow!.width - signIn!.width)).toBeLessThan(1);
    expect(notNow!.y).toBe(signIn!.y);
    expect(signIn!.x).toBeGreaterThan(notNow!.x + notNow!.width);
    const window = page.viewportSize()!;
    expect(signIn!.y + signIn!.height).toBeLessThan(window.height);

    // The page sits in the middle of the window, mark to card.
    const top = (await page.locator(".slot").boundingBox())!.y;
    const bottom = (await ask(page).boundingBox())!;
    const below = window.height - (bottom.y + bottom.height);
    expect(top).toBeGreaterThan(40);
    expect(Math.abs(top - below)).toBeLessThan(40);

    await page.getByRole("button", { name: "Not now" }).click();
    expect(await commands(page)).toEqual(["welcome_continue answered"]);
  });

  test("puts what is missing above the ask, with Check again under it", async ({ page }) => {
    await holding(page, machine("claude", "codex"));
    await installFakeCore(page);
    await page.goto("/welcome?ask");
    await expect(page.getByTestId("welcome-ready")).toHaveText("Claude Code and Codex are ready.");
    const git = page.locator('[data-check="git"]');
    await expect(git).toContainText("Not found");
    await expect(page.locator("[data-check]")).toHaveCount(1);
    const again = await page.getByRole("button", { name: "Check again" }).boundingBox();
    const asked = await ask(page).boundingBox();
    expect(again!.y).toBeGreaterThan((await git.boundingBox())!.y);
    expect(asked!.y).toBeGreaterThan(again!.y);
  });

  test("with no agent, holds the ask back until a check finds one", async ({ page }) => {
    await holding(page, machine("git"));
    await installFakeCore(page);
    await page.goto("/welcome?again&ask");
    await expect(page.getByRole("heading", { name: "Chord needs an agent" })).toBeVisible();
    await expect(page.getByText("Install Claude Code, Codex or Antigravity CLI, then check again.")).toBeVisible();
    await expect(ask(page)).toHaveCount(0);
    await expect(page.getByRole("button", { name: "Not now" })).toHaveCount(0);

    await page.evaluate((setup) => {
      (window as unknown as { __setup: unknown }).__setup = setup;
    }, machine("codex", "git"));
    await page.getByRole("button", { name: "Check again" }).click();
    await expect(ask(page)).toBeVisible();
    await expect(page.getByTestId("welcome-ready")).toHaveText("Codex is ready.");
    await expect(page.getByRole("heading", { name: "Welcome to Chord" })).toBeVisible();
  });

  test("asks an existing user alone, without reading the machine", async ({ page }) => {
    await installFakeCore(page);
    await page.goto("/welcome?ask&new");
    await expect(page.getByRole("heading", { name: "New: a Chord account" })).toBeVisible();
    await expect(ask(page)).toBeVisible();
    await expect(page.getByTestId("welcome-ready")).toHaveCount(0);
    expect(await page.evaluate(() => (window as unknown as { __setupReads?: number }).__setupReads ?? 0)).toBe(0);
  });

  test("signs in through the browser and hands over to the main window", async ({ page }) => {
    await page.addInitScript(() => {
      (window as unknown as { __signInWaits: boolean }).__signInWaits = true;
    });
    await installFakeCore(page);
    await page.goto("/welcome?ask");
    await page.getByRole("button", { name: "Sign in with GitHub" }).click();
    await expect(page.getByRole("heading", { name: "Finish in your browser" })).toBeVisible();
    await expect(ask(page)).toHaveCount(0);
    expect(await commands(page)).toEqual([]);

    await page.evaluate(() => (window as unknown as { __finishSignIn: (end: string) => void }).__finishSignIn("signedIn"));
    await expect.poll(() => commands(page)).toEqual(["welcome_continue answered"]);
  });

  test("comes back to the ask after a cancel or a failure, in plain words", async ({ page }) => {
    await page.addInitScript(() => {
      (window as unknown as { __signInWaits: boolean }).__signInWaits = true;
    });
    await installFakeCore(page);
    await page.goto("/welcome?ask");
    await page.getByRole("button", { name: "Sign in with GitHub" }).click();
    await page.getByRole("button", { name: "Cancel" }).click();
    await expect(page.getByTestId("welcome-ask-fault")).toHaveText("Sign-in was cancelled. Nothing changed.");
    await expect(page.getByRole("button", { name: "Sign in with GitHub" })).toBeVisible();

    await page.getByRole("button", { name: "Sign in with GitHub" }).click();
    await page.evaluate(() =>
      (window as unknown as { __finishSignIn: (end: { fails: string }) => void }).__finishSignIn({
        fails: "network unreachable",
      }),
    );
    await expect(page.getByTestId("welcome-ask-fault")).toHaveText(
      "Signing in did not go through. Chord could not reach your account. Try again once you are online.",
    );
    await expect(page.getByRole("button", { name: "Try again" })).toBeVisible();
    expect(await commands(page)).toEqual([]);
  });

  test("goes on without the ask when the account is not read in time", async ({ page }) => {
    await installFakeCore(page);
    await page.addInitScript(() => {
      (window as unknown as { __setAccountOverview: (overview: unknown) => void }).__setAccountOverview({
        loaded: false,
      });
    });
    await page.goto("/welcome?ask");
    await expect(page.getByRole("button", { name: "Continue" })).toBeVisible({ timeout: 6000 });
    await expect(page.getByText("Here is what Chord found on this machine.")).toBeVisible();
    await expect(ask(page)).toHaveCount(0);
    await page.getByRole("button", { name: "Continue" }).click();
    expect(await commands(page)).toEqual(["welcome_continue"]);
  });

  test("opened for the ask alone, reads the machine once it gives the ask up", async ({ page }) => {
    await installFakeCore(page);
    await page.addInitScript(() => {
      (window as unknown as { __setAccountOverview: (overview: unknown) => void }).__setAccountOverview({
        loaded: false,
      });
    });
    await page.goto("/welcome?ask&new");
    await expect(page.getByRole("button", { name: "Continue" })).toBeVisible({ timeout: 6000 });
    await expect(page.getByRole("heading", { name: "Welcome to Chord" })).toBeVisible();
    await expect(ask(page)).toHaveCount(0);
  });

  test("is not asked when the keychain could not be read", async ({ page }) => {
    await installFakeCore(page);
    await page.addInitScript(() => {
      (window as unknown as { __setAccountOverview: (overview: unknown) => void }).__setAccountOverview({
        unreadable: true,
      });
    });
    await page.goto("/welcome?ask");
    await expect(page.getByText("Here is what Chord found on this machine.")).toBeVisible();
    await expect(ask(page)).toHaveCount(0);
    await expect(page.getByRole("button", { name: "Continue" })).toBeVisible();
  });

  test("is not asked of a machine signed in already", async ({ page }) => {
    await installFakeCore(page);
    await page.addInitScript(() => {
      (window as unknown as { __setAccountOverview: (overview: unknown) => void }).__setAccountOverview({
        signedIn: true,
        login: "octo",
        keys: "held",
      });
    });
    await page.goto("/welcome?ask");
    await expect(page.getByText("Here is what Chord found on this machine.")).toBeVisible();
    await expect(ask(page)).toHaveCount(0);
    await page.getByRole("button", { name: "Continue" }).click();
    expect(await commands(page)).toEqual(["welcome_continue answered"]);
  });
});

test("the welcome brings the checks in after the mark", async ({ page }) => {
  await installFakeCore(page);
  await page.goto("/welcome");
  await expect(page.getByRole("button", { name: "Continue" })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Welcome to Chord" })).not.toHaveAttribute("style", /opacity/, {
    timeout: 6000,
  });
});

test("About shows the version, copies it with the system, and closes on Escape", async ({ page }) => {
  await installFakeCore(page);
  await page.goto("/about");
  await expect(page.getByTestId("about-version")).toHaveText("1.0.0-test");
  await page.getByRole("button", { name: "Copy the version" }).click();
  expect(await page.evaluate(() => (window as unknown as { __copied: string[] }).__copied)).toEqual([
    "Chord 1.0.0-test (abcd1234), macOS 27.2, arm64",
  ]);

  await page.getByRole("link", { name: /github.com\/elva-labs\/chord/ }).click();
  expect(await page.evaluate(() => (window as unknown as { __openedUrls: string[] }).__openedUrls)).toEqual([
    "https://github.com/elva-labs/chord",
  ]);

  await page.keyboard.press("Escape");
  expect(await page.evaluate(() => (window as unknown as { __windowControls: string[] }).__windowControls)).toContain(
    "close",
  );
});

test("Check setup in the palette opens the Setup tab, which reads the machine again and shows the welcome", async ({
  page,
}) => {
  await installFakeCore(page);
  await page.goto("/");
  await expect(page.locator("section[data-pane='agent']")).toBeVisible();
  await page.keyboard.press("ControlOrMeta+Shift+P");
  await page.keyboard.type("Check setup");
  await paletteChoice(page, "Check setup").click();

  const tab = page.getByTestId("settings-setup");
  await expect(tab).toBeVisible();
  await expect(tab.locator('[data-check="codex"]')).toContainText("0.118.0");
  const reads = () => page.evaluate(() => (window as unknown as { __setupReads: number }).__setupReads);
  expect(await reads()).toBe(1);
  await page.getByTestId("setup-check").click();
  await expect.poll(reads).toBe(2);
  expect(await page.evaluate(() => (window as unknown as { __setupFresh: boolean[] }).__setupFresh)).toEqual([
    false,
    true,
  ]);

  await page.getByTestId("setup-welcome").click();
  expect(await commands(page)).toEqual(["welcome_show"]);
});
