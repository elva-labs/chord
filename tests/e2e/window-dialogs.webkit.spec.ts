import { expect, test, type Locator, type Page } from "@playwright/test";
import { PROJECT, installFakeCore, startNew } from "./fake";

// Every dialog holds the window: with a conversation, the changes pane or
// the viewer behind it, no shortcut acts there, and close closes the dialog
// and not what is behind.

type Win = Record<string, (value: unknown) => void>;

async function open(page: Page) {
  await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"] } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await expect(page.getByTestId("composer-input")).toBeVisible();
  await expect(changes(page)).toBeVisible();
}

const changes = (page: Page) => page.locator("section[data-pane='changes']");
const shell = (page: Page) => page.getByTestId("shell");
const call = (page: Page, name: string, value: unknown) =>
  page.evaluate(([name, value]) => (window as unknown as Win)[name as string](value), [name, value] as const);

/** The viewer over the panes, which close would close with nothing over it. */
async function review(page: Page) {
  await page.locator("[data-testid='file-tree']").getByText("lib.rs", { exact: true }).click();
  await expect(shell(page)).toHaveAttribute("data-mode", "reviewing");
}

/** Presses what would act on the conversation, the panes and the settings,
    and sees that none of it does. */
async function keepsShortcuts(page: Page, dialog: Locator) {
  await expect(dialog).toBeVisible();
  for (const key of ["f", "\\", "j", "Shift+p", "3"]) await page.keyboard.press(`ControlOrMeta+${key}`);
  await expect(page.getByTestId("conversation-find-bar")).toHaveCount(0);
  await expect(page.getByTestId("palette")).toHaveCount(0);
  await expect(page.getByTestId("terminal-slot")).toBeHidden();
  await expect(changes(page)).toBeVisible();
  await expect(dialog).toBeVisible();
}

const close = (page: Page) => page.keyboard.press("ControlOrMeta+w");

const signedIn = { signedIn: true, login: "maja-lind", name: "Maja Lind", keys: "held" };

test("the question which settings go on holds the window, and close leaves it for later", async ({ page }) => {
  await open(page);
  await review(page);
  await call(page, "__setAccountOverview", { ...signedIn, sync: { state: "choosing", kinds: ["look"], clashes: [] } });
  const dialog = page.getByTestId("join-account");
  await keepsShortcuts(page, dialog);
  // The settings would open under it.
  await page.keyboard.press("ControlOrMeta+,");
  await expect(page.getByTestId("settings")).toHaveCount(0);
  expect(await dialog.evaluate((el) => el.contains(document.activeElement))).toBe(true);
  await close(page);
  await expect(dialog).toHaveCount(0);
  await expect(shell(page)).toHaveAttribute("data-mode", "reviewing");
  await close(page);
  await expect(shell(page)).toHaveAttribute("data-mode", "working");
});

test("an account key that waits to be saved holds the window, and close closes nothing", async ({ page }) => {
  await open(page);
  await review(page);
  await call(page, "__setAccountOverview", {});
  await call(page, "__setAccountOverview", { ...signedIn, keyUnshown: true, sync: { state: "running" } });
  const dialog = page.getByTestId("account-set-up");
  await keepsShortcuts(page, dialog);
  await close(page);
  await expect(dialog).toHaveAttribute("data-page", "saveKey");
  await expect(shell(page)).toHaveAttribute("data-mode", "reviewing");
});

test("an agent's ask for a secret over the window is what close declines, once it takes an answer", async ({ page }) => {
  await open(page);
  await review(page);
  await call(page, "__secretRequest", { id: "s-1", name: "DB_PASSWORD", why: "For the migration", cwd: PROJECT, session: "elsewhere" });
  const card = page.locator("[data-testid='secret-ask'][data-place='over']");
  await keepsShortcuts(page, card);
  await expect(page.getByTestId("secret-decline")).toBeEnabled();
  await expect(async () => {
    await close(page);
    await expect(card).toHaveCount(0, { timeout: 100 });
  }).toPass();
  await expect(shell(page)).toHaveAttribute("data-mode", "reviewing");
  expect(await page.evaluate(() => (window as unknown as { __secretGives: { given: boolean }[] }).__secretGives)).toMatchObject([{ given: false }]);
});

test("the settings stand over an agent's ask, and close takes them in turn", async ({ page }) => {
  await open(page);
  await call(page, "__settingsRequest", { id: "c-1", tool: "settings_change", arguments: { palette: "amber" }, cwd: PROJECT, session: null });
  const ask = page.getByTestId("settings-ask");
  await keepsShortcuts(page, ask);
  await page.keyboard.press("ControlOrMeta+,");
  await expect(page.getByTestId("settings")).toBeVisible();
  await close(page);
  await expect(page.getByTestId("settings")).toHaveCount(0);
  await expect(ask).toBeVisible();
  await expect(async () => {
    await close(page);
    await expect(ask).toHaveCount(0, { timeout: 100 });
  }).toPass();
  await expect(page.locator("html")).not.toHaveAttribute("data-palette", /.+/);
});

test("the question before quitting holds the window, and close cancels it", async ({ page }) => {
  await open(page);
  await page.evaluate(`window.__integrated.startTurn("int-1")`);
  await page.evaluate(() => (window as unknown as { __quit: () => void }).__quit());
  const ask = page.getByTestId("close-window");
  await keepsShortcuts(page, ask);
  await close(page);
  await expect(ask).toHaveCount(0);
  await expect(changes(page)).toBeVisible();
});

test("deleting the account is closed before the settings under it", async ({ page }) => {
  await open(page);
  await call(page, "__setAccountOverview", { ...signedIn, sync: { state: "running" } });
  await page.keyboard.press("ControlOrMeta+,");
  await page.getByTestId("settings-tab-chordAccount").click();
  await page.getByTestId("account-delete-open").click();
  const dialog = page.getByTestId("account-delete-dialog");
  await keepsShortcuts(page, dialog);
  await close(page);
  await expect(dialog).toHaveCount(0);
  await expect(page.getByTestId("settings")).toBeVisible();
  await close(page);
  await expect(page.getByTestId("settings")).toHaveCount(0);
});
