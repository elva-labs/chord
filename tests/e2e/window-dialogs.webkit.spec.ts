import { expect, test, type Locator, type Page } from "@playwright/test";
import { PROJECT, installFakeCore, startNew } from "./fake";
import { lead, tell } from "./teamRun";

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

test("a sheet left open in a conversation that goes out of sight holds nothing until it is back", async ({ page }) => {
  const own = await lead(page);
  const conversation = page.locator("[data-testid='conversation'].active");
  const first = (await conversation.getAttribute("data-session"))!;
  await page.getByTestId("new-session").click();
  await startNew(page);
  await expect(conversation).not.toHaveAttribute("data-session", first);
  const second = (await conversation.getAttribute("data-session"))!;
  await conversation.getByTestId("composer-input").fill("Look at the tests");
  await page.keyboard.press("Enter");
  const sent = () => page.evaluate(`window.__integrated.calls.find((call) => call.text === "Look at the tests")?.id`);
  await expect.poll(sent).toBeTruthy();
  const handle = JSON.stringify(await sent());

  // The other session's turn ends while the plan is open and the window is
  // behind, so the system tells of it.
  await page.locator(`[data-row="session:${first}"] > [data-testid='session-row']`).click();
  await expect(conversation).toHaveAttribute("data-session", first);
  await tell(page, own, { plan: true, gates: [{ who: "Security reviewer", when: "plan" }] });
  await conversation.getByTestId("gate-line-toggle").click();
  await conversation.getByTestId("run-plan-open").click();
  const sheet = page.getByTestId("run-plan");
  await expect(sheet).toBeFocused();
  await page.evaluate(() => window.dispatchEvent(new Event("blur")));
  await page.evaluate(`window.__integrated.startTurn(${handle}); window.__integrated.endTurn(${handle})`);
  const told = () => page.evaluate(() => (window as unknown as { __notified?: { id: string }[] }).__notified?.at(-1)?.id);
  await expect.poll(told).toBeTruthy();
  const notice = (await told())!;
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  await call(page, "__noticeClicked", notice);

  // No dialog is on screen, so the keyboard and the shortcuts are the
  // window's, Tab among them, and close does not reach the sheet.
  await expect(conversation).toHaveAttribute("data-session", second);
  await expect(sheet).toBeHidden();
  const field = conversation.getByTestId("composer-input");
  await expect(field).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(field).not.toBeFocused();
  await page.keyboard.press("ControlOrMeta+\\");
  await expect(changes(page)).toBeHidden();
  await page.keyboard.press("ControlOrMeta+\\");
  await expect(changes(page)).toBeVisible();
  await page.keyboard.press("ControlOrMeta+Shift+p");
  await expect(page.getByTestId("palette")).toBeVisible();
  await close(page);
  await expect(page.getByTestId("palette")).toHaveCount(0);
  await review(page);
  await close(page);
  await expect(shell(page)).toHaveAttribute("data-mode", "working");
  await expect(sheet).toHaveCount(1);

  // Back in front, it is there again, with the keyboard, and holds the window.
  await page.locator(`[data-row="session:${first}"] > [data-testid='session-row']`).click();
  await expect(sheet).toBeFocused();
  await keepsShortcuts(page, sheet);
  await close(page);
  await expect(sheet).toHaveCount(0);
  await expect(conversation.getByTestId("run-plan-open")).toBeFocused();
});
