import { expect, test, type Page } from "@playwright/test";
import { installFakeCore, paletteChoice } from "./fake";
import { holdingManifests, type ManifestState } from "./manifestStates";

/**
 * The Setup tab's added harnesses, on the fake core: what each harness file
 * in `~/.chord/harnesses` says in each state, its switch, and Show folder.
 */

test.use({ reducedMotion: "reduce" });

async function openSetup(page: Page, state: ManifestState) {
  await holdingManifests(page, state);
  await installFakeCore(page);
  await page.goto("/");
  await expect(page.locator("section[data-pane='agent']")).toBeVisible();
  await page.keyboard.press("ControlOrMeta+Shift+P");
  await page.keyboard.type("Check setup");
  await paletteChoice(page, "Check setup").click();
  const group = page.getByTestId("setup-manifests");
  await expect(group).toBeVisible();
  return group;
}

const row = (page: Page, file: string) => page.locator(`[data-testid="manifest-row"][data-manifest="${file}"]`);

test("an empty folder says what to put there, and Show folder makes it and shows it", async ({ page }) => {
  const group = await openSetup(page, "empty");
  await expect(group.locator(".label")).toContainText("Added harnesses");
  await expect(group.locator(".label")).toContainText("From ~/.chord/harnesses");
  const empty = page.getByTestId("manifest-empty");
  await expect(empty).toContainText("None added");
  await expect(empty).toContainText("Put a TOML file for each harness in ~/.chord/harnesses");
  await expect(page.getByTestId("manifest-note")).toHaveCount(0);

  await page.getByTestId("manifest-folder").click();
  await expect
    .poll(() => page.evaluate(() => (window as unknown as { __revealed?: string[] }).__revealed ?? []))
    .toEqual(["/Users/me/.chord/harnesses"]);
  expect(await page.evaluate(() => (window as unknown as { __manifestFolders?: number }).__manifestFolders)).toBe(1);
});

test("files that are off show their commands, what they can do and an off switch", async ({ page }) => {
  await openSetup(page, "off");
  const rows = page.getByTestId("manifest-row");
  await expect(rows).toHaveCount(2);
  await expect(rows.nth(0)).toHaveAttribute("data-manifest", "grok.toml");
  await expect(rows.nth(1)).toHaveAttribute("data-manifest", "kilo.toml");

  const grok = row(page, "grok.toml");
  await expect(grok.locator(".name")).toHaveText("Grok Buildgrok");
  await expect(grok.getByTestId("manifest-status")).toHaveText("Off");
  await expect(grok.getByRole("switch", { name: "Grok Build" })).toHaveAttribute("aria-checked", "false");
  await expect(grok.getByTestId("manifest-command")).toHaveText([
    "grok agent stdio",
    "grok -s {session}",
    "grok -r {session}",
  ]);
  await expect(grok.locator(".k")).toHaveText(["In Chord", "In a terminal", "Resume"]);
  await expect(grok.locator(".ph").first()).toHaveText("{session}");
  await expect(grok).toContainText("Runs in Chord or in a terminal. Chord hears each turn end, so workflows can use it.");
  await expect(grok.locator(".v")).toHaveCount(0);

  const kilo = row(page, "kilo.toml");
  await expect(kilo.locator(".k")).toHaveText(["In a terminal", "Resume"]);
  await expect(kilo).toContainText(
    "Runs in a terminal only. Chord does not hear its turns end, so workflows cannot use it.",
  );
  await expect(page.getByTestId("manifest-note")).toContainText("A change takes effect when Chord starts again.");

  // The note stands under the card, and the switch ends its row's meta.
  const card = await page.getByTestId("setup-manifests").locator(".card").boundingBox();
  const note = await page.getByTestId("manifest-note").boundingBox();
  expect(note!.y).toBeGreaterThan(card!.y + card!.height);
  const meta = await grok.locator(".meta").boundingBox();
  const turn = await grok.getByRole("switch").boundingBox();
  expect(Math.round(turn!.x + turn!.width)).toBe(Math.round(meta!.x + meta!.width));
});

test("turning a switch saves it and says it takes effect when Chord starts again", async ({ page }) => {
  await openSetup(page, "off");
  const grok = row(page, "grok.toml");
  await grok.getByRole("switch").click();
  await expect(grok.getByRole("switch")).toHaveAttribute("aria-checked", "true");
  await expect(grok.getByTestId("manifest-status")).toHaveText("On when Chord starts again");
  expect(await page.evaluate(() => (window as unknown as { __manifestSets: unknown }).__manifestSets)).toEqual([
    { file: "grok.toml", on: true },
  ]);
});

test("one in use shows its version and is not listed among the agents too", async ({ page }) => {
  await openSetup(page, "on");
  const grok = row(page, "grok.toml");
  await expect(grok.locator(".v")).toHaveText("0.9.2");
  await expect(grok.locator(".meta")).toContainText("grok.toml");
  await expect(grok.getByRole("switch")).toHaveAttribute("aria-checked", "true");
  await expect(grok.locator(".ic")).toHaveClass(/ok/);
  await expect(page.getByTestId("setup-agents").locator('[data-check="grok"]')).toHaveCount(0);
  await expect(page.getByTestId("setup-agents").locator('[data-check="codex"]')).toContainText("0.118.0");

  const kilo = row(page, "kilo.toml");
  await expect(kilo.getByTestId("manifest-status")).toHaveText("On when Chord starts again");

  // Turned off again, the one in use says it goes when Chord starts again.
  await grok.getByRole("switch").click();
  await expect(grok.getByTestId("manifest-status")).toHaveText("Off when Chord starts again");
  await expect(grok.locator(".v")).toHaveCount(0);
});

test("one that is on but not on the PATH says so", async ({ page }) => {
  await openSetup(page, "missing");
  const grok = row(page, "grok.toml");
  await expect(grok.getByTestId("manifest-status")).toHaveText("Not found on your PATH");
  await expect(grok.locator(".ic")).toHaveClass(/need/);
  await expect(grok.locator(".say")).toHaveText("Chord could not find grok. Install it, or turn this off.");
  await expect(grok.getByRole("switch")).toHaveAttribute("aria-checked", "true");
});

test("a file changed since it was turned on is off until turned on again", async ({ page }) => {
  await openSetup(page, "changed");
  const grok = row(page, "grok.toml");
  await expect(grok.getByTestId("manifest-status")).toHaveText("Changed since you turned it on");
  await expect(grok.locator(".say")).toHaveText(
    "The file changed, so Grok Build is off until you turn it on again. Check the commands below first.",
  );
  await expect(grok.getByRole("switch")).toHaveAttribute("aria-checked", "false");
  await expect(row(page, "kilo.toml").locator(".v")).toHaveText("2.4.0");

  await grok.getByRole("switch").click();
  await expect(grok.getByTestId("manifest-status")).toHaveText("On when Chord starts again");
  await expect(grok.locator(".say")).toHaveCount(0);
});

test("files that did not load say why, in file order, with no switch", async ({ page }) => {
  await openSetup(page, "errors");
  const rows = page.getByTestId("manifest-row");
  await expect(rows).toHaveCount(4);
  const files = await rows.evaluateAll((all) => all.map((el) => el.getAttribute("data-manifest")));
  expect(files).toEqual(["broken.toml", "codex.toml", "grok.toml", "hermes.toml"]);

  for (const file of ["broken.toml", "codex.toml", "hermes.toml"]) {
    const bad = row(page, file);
    await expect(bad.locator(".name")).toHaveText(file);
    await expect(bad.locator(".meta")).toHaveText("Not loaded");
    await expect(bad.getByRole("switch")).toHaveCount(0);
    await expect(bad.locator(".ic")).toHaveClass(/need/);
  }
  await expect(row(page, "broken.toml").getByTestId("manifest-problem")).toHaveText(
    "Not valid TOML on line 7: a string has no closing quote.",
  );
  await expect(row(page, "codex.toml").getByTestId("manifest-problem")).toHaveText(
    `Its id "codex" is Codex's, which is built in; give this harness an id of its own.`,
  );
  await expect(row(page, "grok.toml").getByRole("switch")).toHaveCount(1);
});
