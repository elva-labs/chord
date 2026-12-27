import { expect, test } from "@playwright/test";
import { installFakeCore, NO_WORKFLOW, PROJECT, SETTINGS_FILE, startNew } from "./fake";
import path from "node:path";

const bundles = { list: {
  Work: { directories: { "claude-code": "~/.claude-work" }, own: ["codex", "antigravity"] },
  Personal: { directories: { "claude-code": "~/.claude-personal" }, own: ["codex", "antigravity"] },
}, everywhere: "Work", overrides: {} };

for (const look of ["modern", "terminal"]) for (const theme of ["light", "dark"]) {
  test(`${look} ${theme}: choose, edit, remove and read one shared login`, async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await installFakeCore(page, { open: [PROJECT], agents: ["claude-code", "codex", "antigravity"], accountHomes: true, integrable: ["codex", "claude-code"],
      settings: { ...NO_WORKFLOW, integrated: ["codex"], accounts: bundles, appearance: theme, look } });
    await page.addInitScript(project => localStorage.setItem("chord.harnesses", JSON.stringify({[project]:"codex"})), PROJECT);
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/");
    await expect(page.locator("section[data-pane='agent']")).toBeVisible();
    await page.keyboard.press("ControlOrMeta+,");
    await page.getByTestId("settings-tab-harnesses").click();
    const mode = look === "modern" ? theme : `terminal-${theme}`;
    const capture = async (view: string) => {
      if (process.env.CHORD_ACCOUNT_CAPTURE) await page.screenshot({path: path.join(process.env.CHORD_ACCOUNT_CAPTURE, `${view}-${mode}.png`)});
    };
    const settings = () => page.evaluate(key => JSON.parse(localStorage.getItem(key)!), SETTINGS_FILE);
    await expect(page.getByTestId("account-row")).toHaveCount(3);
    await expect(page.getByTestId("account-edit")).toHaveCount(2);
    const work = page.locator('[data-testid="account-row"][data-account="Work"]');
    await expect(work).toContainText("Codex · Default");
    expect((await work.boundingBox())!.height).toBeGreaterThan(35);
    await capture("settings");
    if (mode === "light") {
      await capture("owner-cases-claude");
      await page.evaluate(async () => {
        const api = (window as unknown as {__CHORD_CORE__:{settingsSet:(settings:unknown)=>Promise<unknown>}}).__CHORD_CORE__;
        await api.settingsSet({accounts:{list:{Work:{directories:{codex:"~/.codex-work"},own:["claude-code","antigravity"]},Personal:{directories:{codex:"~/.codex-personal"},own:["claude-code","antigravity"]}},everywhere:"Work",overrides:{}}});
      });
      await expect(work).toContainText("Claude Code · Default");
      await capture("owner-cases-codex");
      await page.evaluate(async accounts => {
        await (window as unknown as {__CHORD_CORE__:{settingsSet:(settings:unknown)=>Promise<unknown>}}).__CHORD_CORE__.settingsSet({accounts});
      }, bundles);
      await expect(work).toContainText("Codex · Default");
    }
    await page.keyboard.press("Escape");
    await page.getByTestId("project-new-session").click();
    await expect(page.getByTestId("palette")).toBeVisible();
    await expect(page.getByTestId("palette-detail").first()).toContainText("Default login");
    await capture("new-session");
    await startNew(page);
    await expect(page.getByTestId("composer-input")).toBeVisible();
    await page.evaluate(() => {
      const fake = (window as unknown as {__integrated:{limits:(id:string,windows:unknown[],meta:unknown)=>void}}).__integrated;
      const now = Math.floor(Date.now()/1000);
      fake.limits("int-1", [{kind:"session",percent:100,resetsAt:now+2460},{kind:"weekly",percent:68,resetsAt:now+86400}], {takenAt:now,readAt:now});
    });
    await expect(page.getByTestId("account-readout")).toContainText("login: Default");
    await page.getByTestId("account-group").click();
    await expect(page.getByTestId("allowance-popover")).toBeVisible();
    await expect(page.getByTestId("allowance-row")).toHaveCount(2);
    await expect(page.getByTestId("allowance-login-details")).not.toContainText("Different folders");
    await expect(page.getByTestId("allowance-login-details")).not.toContainText("Sharing includes");
    const pop = (await page.getByTestId("allowance-popover").boundingBox())!;
    const bar = (await page.getByTestId("account-group").boundingBox())!;
    expect(pop.y+pop.height).toBeLessThanOrEqual(bar.y+1);
    await capture("limits");
    await page.keyboard.press("Escape");
    await page.keyboard.press("ControlOrMeta+,");
    await page.getByTestId("settings-tab-harnesses").click();


    await page.getByTestId("account-add-open").click();
    await page.getByTestId("account-name").fill("Side projects");
    await expect(page.getByTestId("account-add")).toBeDisabled();
    await expect(page.getByTestId("account-needs-separate")).toBeVisible();
    await expect(page.getByTestId("account-codex-dir")).toHaveCount(0);
    await page.getByTestId("account-claude-login").selectOption("separate");
    await expect(page.getByTestId("account-claude-dir")).toHaveValue("~/.claude-side-projects");
    await page.getByTestId("account-claude-dir").fill("~/.claude");
    await expect(page.getByTestId("account-add")).toBeDisabled();
    await page.getByTestId("account-claude-dir").fill("~/.claude-side-projects");
    await expect(page.getByTestId("account-add")).toBeEnabled();
    await capture("add");
    await page.getByTestId("account-add").click();
    await expect(page.getByTestId("account-form")).toHaveCount(0);
    expect((await settings()).accounts.list["Side projects"]).toMatchObject({directories:{"claude-code":"~/.claude-side-projects"},own:["antigravity","codex"]});

    await page.locator('[data-testid="account-row"][data-account="Work"]').getByTestId("account-edit").click();
    await page.getByTestId("account-claude-login").selectOption("use:~/.claude-personal");
    await expect(page.getByTestId("account-codex-login")).toHaveValue("use:");
    await capture("edit");
    await page.getByTestId("account-add").click();
    await expect(page.getByTestId("account-form")).toHaveCount(0);
    expect((await settings()).accounts.list.Work.directories["claude-code"]).toBe("~/.claude-personal");
    await page.locator('[data-testid="account-row"][data-account="Personal"]').getByTestId("account-edit").click();
    await page.getByTestId("account-claude-login").selectOption("separate");
    await page.getByTestId("account-claude-dir").fill("~/.claude-new");
    await page.getByTestId("account-add").click();
    await expect(page.getByTestId("account-form")).toHaveCount(0);
    expect((await settings()).accounts.list.Work.directories["claude-code"]).toBe("~/.claude-personal");

    await page.locator('[data-testid="account-row"][data-account="Personal"]').getByTestId("account-edit").click();
    await page.getByTestId("account-remove").click();
    await expect(page.getByTestId("account-remove-confirm")).toContainText("No login or conversation is deleted.");
    await capture("remove");
    await page.getByTestId("account-remove-confirm-button").click();
    await expect(page.getByTestId("account-form")).toHaveCount(0);
    expect((await settings()).accounts.list.Work.directories["claude-code"]).toBe("~/.claude-personal");

  });
}
