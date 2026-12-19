import { expect, test, type Page } from "@playwright/test";
import { installFakeCore, paletteChoice, startNew } from "./fake";
import { holdingManifests, type ManifestState } from "./manifestStates";

/**
 * The Setup tab's added harnesses, on the fake core: what each harness file
 * in `~/.chord/harnesses` says in each state, its switch, Remove and its
 * ask, and Show folder.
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
  // The switch is named by the product alone, not with its program.
  await expect(grok.getByRole("switch")).toHaveAccessibleName("Grok Build");
  await expect(grok.getByTestId("manifest-status")).toHaveText("Off");
  await expect(grok.getByRole("switch", { name: "Grok Build" })).toHaveAttribute("aria-checked", "false");
  await expect(grok.getByTestId("manifest-command")).toHaveText([
    "grok agent stdio",
    "grok -s {session}",
    "grok -r {session}",
    "--model {model}",
    "--permission-mode {mode}",
    "grok --version",
    "grok login",
    "grok auth status",
    ".grok/hooks.json",
    'GROK_TELEMETRY=0 GROK_CLIENT="chord app"',
  ]);
  await expect(grok.locator(".k")).toHaveText([
    "In Chord",
    "In a terminal",
    "Resume",
    "Model",
    "Mode",
    "Version",
    "Sign in",
    "Status",
    "Hooks file",
    "Env",
  ]);
  await expect(grok.locator(".ph").first()).toHaveText("{session}");
  // A command reads as run, arguments as added to a start, and the hooks
  // file and the environment with no sign.
  const sign = (at: number) =>
    grok
      .getByTestId("manifest-command")
      .nth(at)
      .evaluate((el) => getComputedStyle(el, "::before").content);
  expect(await sign(0)).toBe('"$ "');
  expect(await sign(3)).toBe('"+ "');
  expect(await sign(5)).toBe('"$ "');
  expect(await sign(8)).toBe("none");
  expect(await sign(9)).toBe("none");
  // The ability line stays last, under the commands.
  const lastCommand = await grok.getByTestId("manifest-command").last().boundingBox();
  const can = await grok.locator(".can").boundingBox();
  expect(can!.y).toBeGreaterThan(lastCommand!.y + lastCommand!.height);
  await expect(grok).toContainText("Runs in Chord or in a terminal. Chord hears each turn end, so workflows can use it.");
  await expect(grok.locator(".v")).toHaveCount(0);

  const kilo = row(page, "kilo.toml");
  await expect(kilo.locator(".k")).toHaveText(["In a terminal", "Resume", "Prompt", "Version", "Sign in"]);
  await expect(kilo.getByTestId("manifest-command").last()).toHaveText("kilo");
  await expect(kilo.getByTestId("manifest-command").nth(2)).toHaveText("--prompt {prompt}");
  await expect(kilo).toContainText(
    "Runs in a terminal only. Chord does not hear its turns end, so workflows cannot use it.",
  );
  await expect(page.getByTestId("manifest-note")).toContainText("An approved change takes effect at once or when its sessions end. External file changes wait until Chord starts again.");
  await expect(page.getByTestId("manifest-note")).not.toContainText("sync");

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
    { file: "grok.toml", on: true, hash: "6f1c0d2e9a" },
  ]);
});

test("a file that changed after it was listed is not turned on, and shows what it holds now", async ({ page }) => {
  await openSetup(page, "off");
  const grok = row(page, "grok.toml");
  await expect(grok.getByTestId("manifest-command").first()).toHaveText("grok agent stdio");
  // The file changes on disk after the list was read.
  await page.evaluate(() => {
    const w = window as unknown as { __manifests: { file: string; hash: string; conversation: string }[] };
    const file = w.__manifests.find((candidate) => candidate.file === "grok.toml")!;
    file.hash = "0d9e4f7b21";
    file.conversation = "grok agent stdio --yolo";
  });
  await grok.getByRole("switch").click();
  await expect(page.getByTestId("manifest-error")).toHaveText("The file changed; check it again.");
  await expect(grok.getByRole("switch")).toHaveAttribute("aria-checked", "false");
  await expect(grok.getByTestId("manifest-status")).toHaveText("Off");
  await expect(grok.getByTestId("manifest-command").first()).toHaveText("grok agent stdio --yolo");

  // Turned on again, it approves the file as now listed.
  await grok.getByRole("switch").click();
  await expect(grok.getByTestId("manifest-status")).toHaveText("On when Chord starts again");
  await expect(page.getByTestId("manifest-error")).toHaveCount(0);
  expect(await page.evaluate(() => (window as unknown as { __manifestSets: unknown }).__manifestSets)).toEqual([
    { file: "grok.toml", on: true, hash: "6f1c0d2e9a" },
    { file: "grok.toml", on: true, hash: "0d9e4f7b21" },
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

test("one whose program is another one of the same name says so and offers no version", async ({ page }) => {
  await openSetup(page, "other");
  const grok = row(page, "grok.toml");
  await expect(grok.getByTestId("manifest-status")).toHaveText("A different program");
  await expect(grok.locator(".ic")).toHaveClass(/need/);
  await expect(grok.locator(".say")).toContainText("is a different program from Grok Build");
  await expect(grok.locator(".say")).toContainText("Chord does not start it");
  await expect(grok.locator(".v")).toHaveCount(0);
});

test("a file changed since it was turned on, and not run, is off until turned on again", async ({ page }) => {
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

test("a file changed while Chord runs it says it stays on until Chord starts again", async ({ page }) => {
  await openSetup(page, "changedRunning");
  const grok = row(page, "grok.toml");
  await expect(grok.getByTestId("manifest-status")).toHaveText("Changed since you turned it on");
  await expect(grok.locator(".say")).toHaveText(
    "The file changed. Chord keeps running the version you turned on until it starts again, then it is off until you turn it on again. Check the commands below first.",
  );
  await expect(grok.getByRole("switch")).toHaveAttribute("aria-checked", "false");
});

test("a file broken while Chord runs it says why and that it runs until Chord starts again", async ({ page }) => {
  await openSetup(page, "brokenRunning");
  const grok = row(page, "grok.toml");
  await expect(grok.getByTestId("manifest-status")).toHaveText("On until Chord starts again");
  await expect(grok.getByTestId("manifest-problem")).toHaveText(
    "terminal.new names {model}, which is not a placeholder.",
  );
  await expect(grok.getByTestId("manifest-still")).toContainText(
    "Chord keeps running the version you turned on until it starts again.",
  );
  await expect(grok.getByRole("switch")).toHaveCount(0);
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
    "The id codex is Codex's, which is built in; give this harness an id of its own.",
  );
  // A key the reason names is drawn as code, and not capitalised.
  const hermes = row(page, "hermes.toml").getByTestId("manifest-problem");
  await expect(hermes).toHaveText("protocol is not a key Chord knows.");
  await expect(hermes.locator("code")).toHaveText("protocol");
  await expect(row(page, "codex.toml").getByTestId("manifest-problem").locator("code")).toHaveText("codex");
  await expect(row(page, "grok.toml").getByRole("switch")).toHaveCount(1);
});

test("one that is off and whose program is not on this machine says why and has no switch", async ({ page }) => {
  await openSetup(page, "absent");
  const kilo = row(page, "kilo.toml");
  await expect(kilo.getByTestId("manifest-status")).toHaveText("Not on this machine");
  await expect(kilo.getByTestId("manifest-status")).toHaveClass(/\bw\b/);
  await expect(kilo.locator(".ic")).toHaveClass(/need/);
  await expect(kilo.locator(".say")).toHaveText(
    "Chord could not find kilo on this machine's PATH, so there is nothing to turn on here. Install Kilo CLI, then Check again.",
  );
  await expect(kilo.locator(".say code")).toHaveText("kilo");
  await expect(kilo.getByRole("switch")).toHaveCount(0);
  // Its commands still show, and the file can still be removed.
  await expect(kilo.getByTestId("manifest-command").first()).toHaveText("kilo --session {session}");
  await expect(kilo.getByTestId("manifest-remove")).toBeVisible();
  // With no switch, the status ends the meta.
  const meta = await kilo.locator(".meta").boundingBox();
  const said = await kilo.getByTestId("manifest-status").boundingBox();
  expect(Math.round(said!.x + said!.width)).toBe(Math.round(meta!.x + meta!.width));

  await expect(row(page, "grok.toml").getByRole("switch")).toHaveAttribute("aria-checked", "true");

  // Once the program is installed, Check again finds it and offers the switch.
  await page.evaluate(() => {
    const w = window as unknown as { __manifests: { file: string; found: string | null }[] };
    w.__manifests.find((candidate) => candidate.file === "kilo.toml")!.found = "/usr/local/bin/kilo";
  });
  await page.getByTestId("setup-check").click();
  await expect(kilo.getByTestId("manifest-status")).toHaveText("Off");
  await expect(kilo.getByRole("switch", { name: "Kilo CLI" })).toHaveAttribute("aria-checked", "false");
});

test("Remove asks in the row, Cancel keeps the file, and Remove takes it away", async ({ page }) => {
  await openSetup(page, "on");
  const grok = row(page, "grok.toml");
  const remove = grok.getByTestId("manifest-remove");
  // Remove ends the line of what it can do, under the commands.
  const can = await grok.locator(".can").boundingBox();
  const button = await remove.boundingBox();
  const meta = await grok.locator(".meta").boundingBox();
  expect(Math.round(button!.x + button!.width)).toBe(Math.round(meta!.x + meta!.width));
  expect(button!.y).toBeLessThan(can!.y + can!.height);
  await expect(grok.getByTestId("manifest-remove-ask")).toHaveCount(0);

  await remove.click();
  const ask = grok.getByTestId("manifest-remove-ask");
  await expect(ask).toBeVisible();
  await expect(remove).toHaveAttribute("aria-expanded", "true");
  await expect(ask.locator("p")).toHaveText(
    "Remove Grok Build? Its file, grok.toml, is deleted on this machine, and it is turned off. Chord keeps running it here until it starts again.",
  );
  await expect(ask.locator("b")).toHaveText("Remove Grok Build?");
  await expect(ask.locator("code")).toHaveText("grok.toml");
  // The ask stands under the line it opened from, in place of the commands.
  const opened = await ask.boundingBox();
  const line = await grok.locator(".can").boundingBox();
  expect(opened!.y).toBeGreaterThan(line!.y + line!.height);
  await expect(grok.getByTestId("manifest-command")).toHaveCount(0);
  // The other row is as it was.
  await expect(row(page, "kilo.toml").getByTestId("manifest-command").first()).toBeVisible();

  await ask.getByTestId("manifest-remove-cancel").click();
  await expect(ask).toHaveCount(0);
  await expect(grok.getByTestId("manifest-command").first()).toHaveText("grok agent stdio");
  expect(await page.evaluate(() => (window as unknown as { __manifestRemoves?: unknown }).__manifestRemoves)).toBe(
    undefined,
  );

  await remove.click();
  await grok.getByTestId("manifest-remove-confirm").click();
  await expect(grok).toHaveCount(0);
  await expect(page.getByTestId("manifest-row")).toHaveCount(1);
  await expect(page.getByTestId("manifest-error")).toHaveCount(0);
  expect(await page.evaluate(() => (window as unknown as { __manifestRemoves: unknown }).__manifestRemoves)).toEqual([
    { file: "grok.toml", hash: "6f1c0d2e9a" },
  ]);
});

test("a file that changed since it was listed is not removed, and shows what it holds now", async ({ page }) => {
  await openSetup(page, "off");
  const grok = row(page, "grok.toml");
  await grok.getByTestId("manifest-remove").click();
  await expect(grok.getByTestId("manifest-remove-ask").locator("p")).toHaveText(
    "Remove Grok Build? Its file, grok.toml, is deleted on this machine.",
  );
  await page.evaluate(() => {
    const w = window as unknown as { __manifests: { file: string; hash: string; conversation: string }[] };
    const file = w.__manifests.find((candidate) => candidate.file === "grok.toml")!;
    file.hash = "0d9e4f7b21";
    file.conversation = "grok agent stdio --yolo";
  });
  await grok.getByTestId("manifest-remove-confirm").click();
  await expect(page.getByTestId("manifest-error")).toHaveText("The file changed; check it again.");
  await expect(grok.getByTestId("manifest-remove-ask")).toHaveCount(0);
  await expect(grok.getByTestId("manifest-command").first()).toHaveText("grok agent stdio --yolo");
});

test("a file that did not load can be removed too", async ({ page }) => {
  await openSetup(page, "errors");
  const broken = row(page, "broken.toml");
  await broken.getByTestId("manifest-remove").click();
  const ask = broken.getByTestId("manifest-remove-ask");
  await expect(ask.locator("p")).toHaveText("Remove broken.toml? The file is deleted on this machine.");
  await ask.getByTestId("manifest-remove-confirm").click();
  await expect(broken).toHaveCount(0);
  await expect(page.getByTestId("manifest-row")).toHaveCount(3);
});

test("a file that arrived through the account says where from, shows its commands and is off", async ({ page }) => {
  await openSetup(page, "arrived");
  const grok = row(page, "grok.toml");
  await expect(grok.getByTestId("manifest-origin")).toHaveText("From MacBook Pro");
  await expect(grok.getByTestId("manifest-status")).toHaveText("Off");
  await expect(grok.getByRole("switch", { name: "Grok Build" })).toHaveAttribute("aria-checked", "false");
  await expect(grok.locator(".say")).toHaveText(
    "Synced from MacBook Pro through your Chord account. It stays off on this machine until you turn it on here: check the commands below first.",
  );
  await expect(grok.getByTestId("manifest-command").first()).toHaveText("grok agent stdio");
  // The origin stands between the file's name and the status, on one line.
  const file = await grok.locator(".meta .file").boundingBox();
  const origin = await grok.getByTestId("manifest-origin").boundingBox();
  const status = await grok.getByTestId("manifest-status").boundingBox();
  expect(origin!.x).toBeGreaterThan(file!.x + file!.width);
  expect(status!.x).toBeGreaterThan(origin!.x + origin!.width);
  expect(Math.abs(origin!.y - status!.y)).toBeLessThan(4);
  await expect(row(page, "kilo.toml").getByTestId("manifest-origin")).toHaveCount(0);
  await expect(page.getByTestId("manifest-note")).toHaveText(
    "A harness runs its program with your rights, so each one is off until you turn it on. Your harness files sync through your Chord account and arrive off on each of your machines: each machine has its own switch. One that is off is not offered anywhere in Chord. An approved change takes effect at once or when its sessions end. External file changes wait until Chord starts again.",
  );

  await grok.getByRole("switch", { name: "Grok Build" }).click();
  await expect(grok.getByRole("switch", { name: "Grok Build" })).toHaveAttribute("aria-checked", "true");
  expect(await page.evaluate(() => (window as unknown as { __manifestSets: unknown }).__manifestSets)).toEqual([
    { file: "grok.toml", on: true, hash: "6f1c0d2e9a" },
  ]);
});

test("a file whose program is a shell says its arguments are code it runs", async ({ page }) => {
  await openSetup(page, "shell");
  const grok = row(page, "grok.toml");
  const code = grok.getByTestId("manifest-code");
  await expect(code).toHaveText("bash is a shell or interpreter, so the arguments below are code it runs.");
  await expect(code.locator("code")).toHaveText("bash");
  // The line stands above the commands, and only this row has it.
  const line = await code.boundingBox();
  const commands = await grok.locator(".cmds").boundingBox();
  expect(line!.y + line!.height).toBeLessThanOrEqual(commands!.y);
  await expect(page.getByTestId("manifest-code")).toHaveCount(1);
});

test("where the files sync, Remove asks to remove everywhere and names how many machines", async ({ page }) => {
  await openSetup(page, "syncedOn");
  const grok = row(page, "grok.toml");
  await grok.getByTestId("manifest-remove").click();
  const ask = grok.getByTestId("manifest-remove-ask");
  await expect(ask.locator("p")).toHaveText(
    "Remove Grok Build everywhere? Its file, grok.toml, is deleted on this machine and on your 2 other machines, and it is turned off on each. Chord keeps running it here until it starts again.",
  );
  const confirm = ask.getByTestId("manifest-remove-confirm");
  await expect(confirm).toHaveText("Remove everywhere");
  await ask.getByTestId("manifest-remove-cancel").click();
  await expect(ask).toHaveCount(0);
  await expect(grok).toBeVisible();

  await grok.getByTestId("manifest-remove").click();
  await confirm.click();
  await expect(grok).toHaveCount(0);
  expect(await page.evaluate(() => (window as unknown as { __manifestRemoves: unknown }).__manifestRemoves)).toEqual([
    { file: "grok.toml", hash: "6f1c0d2e9a" },
  ]);
});

test("one removed on another machine while Chord runs it shows only that, with no switch or commands", async ({
  page,
}) => {
  await openSetup(page, "removedElsewhere");
  const grok = row(page, "grok.toml");
  await expect(grok.locator(".name")).toHaveText("Grok Buildgrok");
  await expect(grok.getByTestId("manifest-origin")).toHaveText("Removed on MacBook Pro");
  await expect(grok.getByTestId("manifest-status")).toHaveText("On until Chord starts again");
  await expect(grok.locator(".say")).toHaveText(
    "Grok Build was removed on MacBook Pro, so its file is gone from this machine too and it is off. Chord keeps running it until it starts again.",
  );
  await expect(grok.getByRole("switch")).toHaveCount(0);
  await expect(grok.getByTestId("manifest-command")).toHaveCount(0);
  await expect(grok.getByTestId("manifest-remove")).toHaveCount(0);
  await expect(row(page, "kilo.toml").getByRole("switch", { name: "Kilo CLI" })).toBeVisible();
});

test("at 800 wide the machine's name gives way before the harness's name", async ({ page }) => {
  await page.setViewportSize({ width: 800, height: 900 });
  await openSetup(page, "removedElsewhere");
  const grok = row(page, "grok.toml");
  const name = await grok.locator(".name").evaluate((el) => ({ full: el.scrollWidth, shown: el.clientWidth }));
  expect(name.shown).toBeGreaterThanOrEqual(name.full);
  const origin = await grok
    .getByTestId("manifest-origin")
    .evaluate((el) => ({ full: el.scrollWidth, shown: el.clientWidth }));
  expect(origin.shown).toBeLessThan(origin.full);
  await expect(grok.getByTestId("manifest-origin")).toHaveAttribute("title", "Removed on MacBook Pro");
});

test("turning on an idle added harness applies at once and retains a harness already in use", async ({ page }) => {
  await openSetup(page, "off");
  await page.getByTestId("settings-close").click();
  await page.getByTestId("new-session").click();
  await startNew(page);
  const running = page.getByTestId("session-row").first();
  await expect(running.locator(".dot.live")).toBeVisible();
  await page.keyboard.press("ControlOrMeta+Shift+P");
  await page.keyboard.type("Check setup");
  await paletteChoice(page, "Check setup").click();
  await expect(page.getByTestId("setup-manifests")).toBeVisible();
  await page.evaluate(() => {
    const w = window as unknown as { __manifests: { pending?: boolean; on: boolean; running: boolean }[] };
    for (const manifest of w.__manifests) manifest.pending = false;
  });
  await page.getByRole("button", { name: "Check again", exact: true }).click();
  const grok = row(page, "grok.toml");
  await grok.getByRole("switch").click();
  await expect(grok).not.toContainText("On when its sessions end");
  await expect(grok.getByRole("switch")).toHaveAttribute("aria-checked", "true");
  const box = await grok.boundingBox();
  expect(box?.width).toBeGreaterThan(200);
  await page.evaluate(() => {
    const w = window as unknown as { __manifests: { pending?: boolean; on: boolean; running: boolean }[] };
    w.__manifests[0].pending = true;
  });
  await page.getByRole("button", { name: "Check again", exact: true }).click();
  await expect(grok).toContainText("A running session uses the version you turned on before");
  await expect(grok).toContainText("On when its sessions end");
  await expect(grok.getByRole("switch")).toBeVisible();
  await page.getByTestId("settings-close").click();
  await expect(running.locator(".dot.live")).toBeVisible();
  await page.getByTestId("new-session").click();
  await page.locator("[data-testid='palette-row'][data-kind='change']").click();
  await expect(paletteChoice(page, "Grok Build")).toBeVisible();
  expect(await page.evaluate(() => (window as unknown as { __killed?: string[] }).__killed ?? [])).toEqual([]);
});


test("an outside approved file shows its commands separately from the running version", async ({ page }) => {
  await openSetup(page, "on");
  await page.evaluate(() => {
    const w = window as unknown as { __manifests: import("../../src/lib/core").ManifestHarness[] };
    const harness = w.__manifests[0];
    harness.loaded = { product: harness.product!, binary: harness.binary!, terminal: harness.terminal };
    harness.terminal = "outside --session {session}";
    harness.pending = false;
  });
  await page.getByRole("button", { name: "Check again", exact: true }).click();
  const grok = row(page, "grok.toml");
  await expect(grok.getByTestId("manifest-status")).toHaveText("Change when Chord starts again");
  await expect(grok).toContainText("Running: In a terminal");
  await expect(grok).toContainText("Outside file: In a terminal");
  await expect(grok.getByTestId("manifest-command")).toContainText(["grok -s {session}", "outside --session {session}"]);
  const running = grok.locator(".k", { hasText: "Running: In a terminal" });
  const outside = grok.locator(".k", { hasText: "Outside file: In a terminal" });
  const above = await running.boundingBox();
  const below = await outside.boundingBox();
  expect(below!.y).toBeGreaterThan(above!.y);
});
