import { expect, test, type Locator, type Page } from "@playwright/test";
import { DEFAULT_FIXTURE, PROJECT, asLinux, installFakeCore, startNew } from "./fake";

// From an answer to the change: the files an answer names are links, what
// each opens, the switch in the viewer, and the way back to the name.

const H = "int-1";

function agent(page: Page, script: string) {
  return page.evaluate(`(() => { const f = window.__integrated; ${script} })()`);
}

const EDIT = (path: string, lines: string[], start = 40) =>
  `f.tool("${H}", "Edit", { file_path: ${JSON.stringify(path)} }, "ok", { kind: "edit", changes: [{ path: ${JSON.stringify(path)}, kind: "update", to: null, content: null, truncated: false, hunks: [{ oldStart: ${start}, oldLines: 1, newStart: ${start}, newLines: 1, lines: ${JSON.stringify(lines)} }] }] });`;

/** A turn that edits the files given and then answers. */
function answers(page: Page, text: string, edits = "") {
  return agent(
    page,
    `f.send("${H}", crypto.randomUUID(), "change it"); f.startTurn("${H}"); ${edits}
     f.emit("${H}", { type: "text", block: crypto.randomUUID(), parent: null, text: ${JSON.stringify(text)}, done: true }); f.endTurn("${H}");`,
  );
}

/** Changes the working tree, as something other than the agent would. */
function tree(page: Page, change: { status?: unknown[]; files?: string[] }) {
  return page.evaluate(({ status, files }) => {
    const w = window as unknown as { __fixture: { fixture: { status: unknown[]; files: string[] } }; __gitChanged: (root: string) => void };
    const now = w.__fixture.fixture;
    w.__fixture.fixture = { status: [...now.status, ...(status ?? [])], files: [...now.files, ...(files ?? [])] };
    w.__gitChanged("/home/ada/dev/demo");
  }, change);
}

async function open(page: Page, files: string[] = [], status: typeof DEFAULT_FIXTURE.status = []) {
  await installFakeCore(page, {
    open: [PROJECT],
    settings: { integrated: ["claude-code"] },
    fixture: { status: [...DEFAULT_FIXTURE.status, ...status], files: [...DEFAULT_FIXTURE.files, ...files] },
  });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
}

const link = (page: Page, text: string) => page.getByTestId("agent-text").locator("code[data-file-link]").getByText(text, { exact: true });
const code = (page: Page, text: string) => page.getByTestId("agent-text").locator("code").getByText(text, { exact: true });
const path = (page: Page) => page.getByTestId("viewer").locator(".bar .path");
const view = (page: Page, name: "diff" | "content" | "rendered") => page.getByTestId(`view-${name}`);
const top = async (at: Locator) => (await at.boundingBox())!.y;
/** The columns have come to rest and the thread with them. */
async function still(page: Page, at: Locator) {
  let last = NaN;
  await expect
    .poll(async () => {
      const box = (await at.boundingBox())!;
      const now = box.y * 10000 + box.x;
      const same = now === last;
      last = now;
      return same;
    }, { intervals: [120] })
    .toBe(true);
}

const LONG = Array.from({ length: 9 }, (_, n) => `Paragraph ${n} of an answer that is long enough to wrap onto more lines once the viewer takes its part of the window, which moves everything under it unless the thread holds the name that was clicked where it stands.`).join("\n\n");

test("opens a changed file's diff at its line, and Escape leads back to the name", async ({ page }) => {
  await open(page);
  await answers(page, `${LONG}\n\n\`src/cache/mod.rs:5\` holds the cache.\n\n${LONG}`);
  const name = link(page, "src/cache/mod.rs:5");
  await expect(name).toHaveAttribute("role", "link");
  await name.evaluate((node) => node.scrollIntoView({ block: "center" }));
  // The wheel is the user leaving the foot.
  await page.getByTestId("thread").hover();
  await page.mouse.wheel(0, -1);
  await still(page, name);
  const before = await top(name);
  await name.click();
  await expect(path(page)).toHaveText("src/cache/mod.rs");
  await expect(view(page, "diff")).toHaveAttribute("aria-checked", "true");
  await expect(page.getByTestId("viewer").locator("tr.target")).toHaveAttribute("data-line", "5");
  await still(page, name);
  expect(Math.abs((await top(name)) - before)).toBeLessThan(2);
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("viewer")).toHaveCount(0);
  await expect(name).toBeFocused();
  await still(page, name);
  expect(Math.abs((await top(name)) - before)).toBeLessThan(2);
  // And on to the composer, as from anything in the thread.
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("composer-input")).toBeFocused();
});

test("keeps the name where it stands at the foot of a thread that follows it", async ({ page }) => {
  await open(page);
  await answers(page, `${LONG}\n\n${LONG}\n\n\`src/cache/mod.rs\` holds the cache.`);
  const name = link(page, "src/cache/mod.rs");
  await expect(name).toBeInViewport();
  await still(page, name);
  const before = await top(name);
  await name.click();
  await expect(path(page)).toHaveText("src/cache/mod.rs");
  await still(page, name);
  expect(Math.abs((await top(name)) - before)).toBeLessThan(2);
  await page.getByTestId("viewer").getByRole("button", { name: "Close the viewer" }).click();
  await expect(name).toBeFocused();
  await still(page, name);
  expect(Math.abs((await top(name)) - before)).toBeLessThan(2);
});

test("makes a link of a file that is there, by its name, its path or its whole path, and of nothing else", async ({ page }) => {
  await open(page, ["src/pty/unix/env.rs"]);
  await answers(
    page,
    `\`main.rs\`, \`${PROJECT}/src/main.rs\`, \`src/token_cache.rs\`, \`cache/store.rs:1-2\`, \`mod.rs\`, \`env.rs\`, \`cargo test src/main.rs\`, \`/etc/main.rs\`, \`search.config\`, \`src\`.\n\n\`\`\`\nsrc/main.rs\n\`\`\``,
  );
  await expect(link(page, "main.rs")).toHaveAttribute("title", "Open src/main.rs");
  await expect(link(page, `${PROJECT}/src/main.rs`)).toHaveCount(1);
  await expect(link(page, "src/token_cache.rs")).toHaveCount(1);
  await expect(link(page, "cache/store.rs:1-2")).toHaveAttribute("title", "Open src/cache/store.rs");
  await expect(page.locator("code[data-file-link]")).toHaveCount(4);
  for (const plain of ["mod.rs", "env.rs", "cargo test src/main.rs", "/etc/main.rs", "search.config", "src"])
    await expect(code(page, plain)).not.toHaveAttribute("role", "link");
});

test("shows an unchanged file whole with Diff dimmed, and a deleted one by its diff", async ({ page }) => {
  await open(page);
  await answers(page, "`src/main.rs:3` is as it was and `src/token_cache.rs` is gone.");
  await link(page, "src/main.rs:3").click();
  await expect(path(page)).toHaveText("src/main.rs");
  await expect(view(page, "content")).toHaveAttribute("aria-checked", "true");
  await expect(view(page, "diff")).toBeDisabled();
  await expect(view(page, "diff")).toHaveAttribute("title", "No uncommitted changes");
  await expect(page.getByTestId("viewer-unchanged")).toHaveCount(0);
  await expect(page.getByTestId("viewer").locator("tr.target")).toHaveAttribute("data-line", "3");
  await link(page, "src/token_cache.rs").click();
  await expect(path(page)).toHaveText("src/token_cache.rs");
  await expect(view(page, "diff")).toHaveAttribute("aria-checked", "true");
  await expect(view(page, "content")).toBeDisabled();
  await expect(view(page, "content")).toHaveAttribute("title", "Deleted");
});

test("holds the view picked from file to file, and starts with the diff the next time", async ({ page }) => {
  await open(page);
  await answers(page, "`src/cache/mod.rs`, `src/lib.rs` and `README.md`.");
  await link(page, "src/cache/mod.rs").click();
  await view(page, "content").click();
  await expect(view(page, "content")).toHaveAttribute("aria-checked", "true");
  await link(page, "src/lib.rs").click();
  await expect(path(page)).toHaveText("src/lib.rs");
  await expect(view(page, "content")).toHaveAttribute("aria-checked", "true");
  await expect(view(page, "rendered")).toHaveCount(0);
  await link(page, "README.md").click();
  await expect(path(page)).toHaveText("README.md");
  await expect(view(page, "rendered")).toBeEnabled();
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("viewer")).toHaveCount(0);
  await link(page, "src/lib.rs").click();
  await expect(view(page, "diff")).toHaveAttribute("aria-checked", "true");
});

test("walks the switch with the arrows and the view chord", async ({ page }) => {
  await open(page);
  await answers(page, "`src/lib.rs`");
  await link(page, "src/lib.rs").click();
  await view(page, "diff").focus();
  await page.keyboard.press("ArrowRight");
  await expect(view(page, "content")).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(view(page, "content")).toHaveAttribute("aria-checked", "true");
  await page.keyboard.press("ControlOrMeta+e");
  await expect(view(page, "diff")).toHaveAttribute("aria-checked", "true");
  await page.keyboard.press("Escape");
  await expect(link(page, "src/lib.rs")).toBeFocused();
});

test("walks the switch with Ctrl off macOS, and says so on it", async ({ page }) => {
  await asLinux(page);
  await open(page);
  await answers(page, "`src/lib.rs`");
  await link(page, "src/lib.rs").click();
  await expect(page.getByTestId("viewer-views")).toHaveAttribute("title", /Ctrl\+E/);
  await expect(view(page, "diff")).toHaveAttribute("aria-checked", "true");
  await page.keyboard.press("Control+e");
  await expect(view(page, "content")).toHaveAttribute("aria-checked", "true");
});

test("shows what the turn did to a file without uncommitted changes, and not a change that was undone", async ({ page }) => {
  await open(page);
  await answers(
    page,
    "`src/git/diff.rs` and `src/git/status.rs`.",
    EDIT(`${PROJECT}/src/git/diff.rs`, ["-gone", "+// src/git/diff.rs"], 3) + EDIT(`${PROJECT}/src/git/status.rs`, ["-old", "+undone since"]),
  );
  await link(page, "src/git/diff.rs").click();
  await expect(page.getByTestId("viewer-turn")).toHaveText("No uncommitted changes. This is what this turn changed.");
  await expect(page.getByTestId("viewer").locator("tr.add")).toHaveAttribute("data-line", "3");
  await expect(page.getByTestId("viewer").locator("tr.del")).toContainText("gone");
  await view(page, "content").click();
  await expect(page.getByTestId("viewer-turn")).toHaveCount(0);
  await view(page, "diff").click();
  await expect(page.getByTestId("viewer-turn")).toBeVisible();
  await link(page, "src/git/status.rs").click();
  await expect(path(page)).toHaveText("src/git/status.rs");
  await expect(view(page, "diff")).toBeDisabled();
});

test("opens the one file changed from the line of work, and the steps from the rest of it", async ({ page }) => {
  await open(page);
  await answers(page, "Done.", EDIT(`${PROJECT}/src/lib.rs`, ["-a", "+b"]) + `f.tool("${H}", "Bash", { command: "npm test" }, "ok", { kind: "command" });`);
  const words = page.getByTestId("work-file");
  await expect(words).toHaveText("changed 1 file");
  await expect(page.getByTestId("work-row")).toHaveText(/^\s*Worked for \d+s, changed 1 file, ran 1 command$/);
  await words.click();
  await expect(path(page)).toHaveText("src/lib.rs");
  await expect(page.getByTestId("work-steps")).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(words).toBeFocused();
  // By keyboard the line has a stop for each.
  await page.keyboard.press("ArrowUp");
  await expect(page.getByTestId("work-line")).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("work-steps")).toBeVisible();
  await page.getByTestId("work-row").getByText("ran 1 command").click();
  await expect(page.getByTestId("work-steps")).toHaveCount(0);
  await answers(page, "More.", EDIT(`${PROJECT}/src/lib.rs`, ["-a", "+b"]) + EDIT(`${PROJECT}/src/main.rs`, ["-a", "+b"]));
  await expect(page.getByTestId("work-line").last()).toContainText("changed 2 files");
  await expect(words).toHaveCount(1);
});

test("stops the arrows once at a file named twice, and Enter opens it", async ({ page }) => {
  await open(page);
  await answers(page, "`src/lib.rs`, then `src/lib.rs:5` again, then `src/main.rs`.");
  await expect(link(page, "src/main.rs")).toHaveCount(1);
  await page.getByTestId("thread").focus();
  await page.keyboard.press("ArrowUp");
  await expect(link(page, "src/main.rs")).toBeFocused();
  await page.keyboard.press("ArrowUp");
  await expect(link(page, "src/lib.rs")).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(path(page)).toHaveText("src/lib.rs");
  await page.keyboard.press("Escape");
  await expect(link(page, "src/lib.rs")).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await expect(link(page, "src/main.rs")).toBeFocused();
});

test("opens the viewer on the file while the changes pane is hidden", async ({ page }) => {
  await open(page);
  await answers(page, "`src/lib.rs`");
  await page.getByTestId("toggle-right").click();
  await expect(page.locator("section[data-pane='changes']")).toHaveCount(0);
  await link(page, "src/lib.rs").click();
  await expect(path(page)).toHaveText("src/lib.rs");
  await expect(view(page, "diff")).toHaveAttribute("aria-checked", "true");
  await page.keyboard.press("Escape");
  await expect(link(page, "src/lib.rs")).toBeFocused();
});

test("keeps the file's name whole in a narrow viewer", async ({ page }) => {
  await page.setViewportSize({ width: 760, height: 700 });
  await open(page, ["src/adapter/a_rather_long_name_for_an_adapter.rs"]);
  await answers(page, "`src/adapter/a_rather_long_name_for_an_adapter.rs`");
  await link(page, "src/adapter/a_rather_long_name_for_an_adapter.rs").click();
  const name = path(page).locator(".name");
  await expect(name).toHaveText("a_rather_long_name_for_an_adapter.rs");
  await still(page, page.getByTestId("viewer").locator(".bar"));
  const bar = (await page.getByTestId("viewer").locator(".bar").boundingBox())!;
  for (const part of [name, page.getByTestId("viewer-views"), page.getByTestId("viewer-edit")]) {
    const box = (await part.boundingBox())!;
    expect(box.x).toBeGreaterThanOrEqual(bar.x);
    expect(box.x + box.width).toBeLessThanOrEqual(bar.x + bar.width + 0.5);
  }
  expect(await name.evaluate((node) => node.scrollWidth <= node.clientWidth || getComputedStyle(node).display === "inline")).toBe(true);
});

const TURN = "This is what this turn changed.";

test("does not say there are no uncommitted changes in a file that may be the new end of a rename", async ({ page }) => {
  await open(page, ["src/renamed.rs"], [{ path: "src/before.rs", status: "R", add: 1, del: 1, binary: false }]);
  await answers(page, "`src/renamed.rs` and `src/main.rs`", EDIT(`${PROJECT}/src/renamed.rs`, ["-gone", "+// src/renamed.rs"], 3));
  await link(page, "src/renamed.rs").click();
  await expect(path(page)).toHaveText("src/renamed.rs");
  await expect(page.getByTestId("viewer-turn")).toHaveText(TURN);
  await link(page, "src/main.rs").click();
  await expect(path(page)).toHaveText("src/main.rs");
  await expect(view(page, "diff")).toHaveAttribute("title", "No diff to show");
});

test("does not show a change that was undone for a line the file has elsewhere", async ({ page }) => {
  await open(page);
  await answers(page, "`src/git/status.rs`", EDIT(`${PROJECT}/src/git/status.rs`, ["-    return cached;", "+use std::collections::HashMap;"], 80));
  await link(page, "src/git/status.rs").click();
  await expect(path(page)).toHaveText("src/git/status.rs");
  await expect(view(page, "content")).toHaveAttribute("aria-checked", "true");
  await expect(view(page, "diff")).toHaveAttribute("title", "No uncommitted changes");
  await expect(page.getByTestId("viewer-turn")).toHaveCount(0);
});

test("shows what the turn left of a line it changed twice", async ({ page }) => {
  await open(page);
  const file = `${PROJECT}/src/git/diff.rs`;
  await answers(page, "`src/git/diff.rs`", EDIT(file, ["-gone", "+first try"], 3) + EDIT(file, ["-first try", "+// src/git/diff.rs"], 3));
  await link(page, "src/git/diff.rs").click();
  await expect(page.getByTestId("viewer-turn")).toHaveText(`No uncommitted changes. ${TURN}`);
  await expect(view(page, "diff")).toHaveAttribute("aria-checked", "true");
});

test("shows each answer its own turn's change", async ({ page }) => {
  await open(page);
  const file = `${PROJECT}/src/git/diff.rs`;
  await answers(page, "First `src/git/diff.rs`", EDIT(file, ["-gone", "+use std::collections::HashMap;"], 1));
  await answers(page, "Second `src/git/diff.rs`", EDIT(file, ["-old", "+// src/git/diff.rs"], 3));
  const added = page.getByTestId("viewer").locator("tr.add");
  await link(page, "src/git/diff.rs").first().click();
  await expect(added).toHaveCount(1);
  await expect(added).toContainText("HashMap");
  await link(page, "src/git/diff.rs").last().click();
  await expect(added).toContainText("// src/git/diff.rs");
  await expect(added).toHaveCount(1);
});

test("shows a file's own changes before the turn's, also once it changes while open", async ({ page }) => {
  await open(page);
  await answers(page, "`src/lib.rs` and `src/git/diff.rs`", EDIT(`${PROJECT}/src/lib.rs`, ["-a", "+// src/lib.rs"], 3) + EDIT(`${PROJECT}/src/git/diff.rs`, ["-gone", "+// src/git/diff.rs"], 3));
  await link(page, "src/lib.rs").click();
  await expect(page.getByTestId("viewer").locator("tr.add").first()).toContainText("pub struct Cache {");
  await expect(page.getByTestId("viewer-turn")).toHaveCount(0);
  await link(page, "src/git/diff.rs").click();
  await expect(page.getByTestId("viewer-turn")).toBeVisible();
  await tree(page, { status: [{ path: "src/git/diff.rs", status: "M", add: 1, del: 0, binary: false }] });
  await expect(page.getByTestId("viewer-turn")).toHaveCount(0);
  await expect(page.getByTestId("viewer").locator("tr.add").first()).toContainText("pub struct Cache {");
});

test("keeps a deleted file on its diff, and the view picked for the next", async ({ page }) => {
  await open(page);
  await answers(page, "`src/lib.rs`, `src/token_cache.rs` and `src/cache/mod.rs`.");
  await link(page, "src/lib.rs").click();
  await view(page, "content").click();
  await link(page, "src/token_cache.rs").click();
  await expect(path(page)).toHaveText("src/token_cache.rs");
  await expect(view(page, "diff")).toHaveAttribute("aria-checked", "true");
  await page.keyboard.press("ControlOrMeta+e");
  await expect(view(page, "diff")).toHaveAttribute("aria-checked", "true");
  await expect(page.getByTestId("viewer").locator("tr.del").first()).toBeVisible();
  await link(page, "src/cache/mod.rs").click();
  await expect(path(page)).toHaveText("src/cache/mod.rs");
  await expect(view(page, "content")).toHaveAttribute("aria-checked", "true");
});

/** Puts a name in the middle of the thread, left there by the user, and
    gives its height. */
async function placed(page: Page, name: Locator) {
  await still(page, name);
  // The wheel is the user leaving the foot.
  await page.getByTestId("thread").hover();
  await page.mouse.wheel(0, -300);
  await still(page, name);
  await name.evaluate((node) => node.scrollIntoView({ block: "center" }));
  await still(page, name);
  return top(name);
}

const NAMED = `${LONG}\n\n\`src/cache/mod.rs:5\` holds the cache.\n\n${LONG}\n\n${LONG}`;

for (const width of [1200, 1050, 970, 760])
  for (const pane of ["shown", "hidden"])
    test(`leads back to the name at its height at ${width} px with the pane ${pane}`, async ({ page }) => {
      await page.setViewportSize({ width, height: 800 });
      await open(page);
      await answers(page, NAMED);
      const changes = page.locator("section[data-pane='changes']");
      if (pane === "hidden" && (await changes.count()) > 0) await page.getByTestId("toggle-right").click();
      if (pane === "hidden") await expect(changes).toHaveCount(0);
      const name = link(page, "src/cache/mod.rs:5");
      const before = await placed(page, name);
      await name.click();
      await expect(path(page)).toHaveText("src/cache/mod.rs");
      if (width > 970) {
        await still(page, name);
        expect(Math.abs((await top(name)) - before)).toBeLessThan(2);
      } else await expect(name).toBeHidden();
      await page.keyboard.press("Escape");
      await expect(page.getByTestId("viewer")).toHaveCount(0);
      await expect(name).toBeFocused();
      await still(page, name);
      expect(Math.abs((await top(name)) - before)).toBeLessThan(2);
    });

test("leads back to the name in a narrow window when more was said meanwhile", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.setViewportSize({ width: 760, height: 800 });
  await open(page);
  await answers(page, `${LONG}\n\n\`src/cache/mod.rs\` holds the cache.`);
  const name = link(page, "src/cache/mod.rs");
  await still(page, name);
  const before = await top(name);
  await name.click();
  await expect(name).toBeHidden();
  await answers(page, LONG);
  await page.keyboard.press("Escape");
  await expect(name).toBeFocused();
  await still(page, name);
  expect(Math.abs((await top(name)) - before)).toBeLessThan(2);
});

test("takes a double click for one, with the name where it stands and the keyboard in the pane", async ({ page }) => {
  await page.setViewportSize({ width: 1200, height: 800 });
  await open(page);
  await answers(page, NAMED);
  await page.getByTestId("toggle-right").click();
  const name = link(page, "src/cache/mod.rs:5");
  const before = await placed(page, name);
  await name.dblclick();
  await expect(path(page)).toHaveText("src/cache/mod.rs");
  await still(page, name);
  expect(Math.abs((await top(name)) - before)).toBeLessThan(2);
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("viewer")).toHaveCount(0);
  await expect(name).toBeFocused();
  await still(page, name);
  expect(Math.abs((await top(name)) - before)).toBeLessThan(2);
});

for (const width of [560, 760])
  for (const delay of [0, 60, 200])
    test(`does nothing on the second press of a double click at ${width} px, ${delay} ms after the first`, async ({ page }) => {
      await page.setViewportSize({ width, height: 800 });
      await open(page);
      await answers(page, NAMED);
      const name = link(page, "src/cache/mod.rs:5");
      await placed(page, name);
      const box = (await name.boundingBox())!;
      await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
      await page.mouse.down();
      await page.mouse.up();
      await page.waitForTimeout(delay);
      await page.mouse.down({ clickCount: 2 });
      await page.mouse.up({ clickCount: 2 });
      // Long enough for the press to have closed the viewer.
      await page.waitForTimeout(300);
      await expect(path(page)).toHaveText("src/cache/mod.rs");
      await page.keyboard.press("Escape");
      await expect(page.getByTestId("viewer")).toHaveCount(0);
      await expect(name).toBeFocused();
    });

test("counts hiding the pane as closing the viewer", async ({ page }) => {
  await open(page);
  await answers(page, "`src/lib.rs` and `src/cache/mod.rs`.");
  await link(page, "src/lib.rs").click();
  await view(page, "content").click();
  await page.getByTestId("toggle-right").click();
  await expect(page.getByTestId("viewer")).toHaveCount(0);
  await link(page, "src/cache/mod.rs").click();
  await expect(path(page)).toHaveText("src/cache/mod.rs");
  await expect(view(page, "diff")).toHaveAttribute("aria-checked", "true");
  // The way back goes with it: a file opened from the tree leads there.
  await page.getByTestId("toggle-right").click();
  await page.getByTestId("toggle-right").click();
  await page.getByTestId("tree-column").getByText("lib.rs", { exact: true }).click();
  await expect(path(page)).toHaveText("src/lib.rs");
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("viewer")).toHaveCount(0);
  await expect(page.locator("section[data-pane='changes']")).toHaveClass(/focused/);
});

test("opens an unchanged Markdown file rendered, and in its source at a line named", async ({ page }) => {
  await open(page);
  await answers(page, "`README.md:2`, `docs/adapters.md` and `docs/architecture.md:3`.");
  await link(page, "README.md:2").click();
  await expect(path(page)).toHaveText("README.md");
  await expect(view(page, "content")).toHaveAttribute("aria-checked", "true");
  await expect(page.getByTestId("viewer").locator("tr.target")).toHaveAttribute("data-line", "2");
  await link(page, "docs/adapters.md").click();
  await expect(path(page)).toHaveText("docs/adapters.md");
  await expect(view(page, "rendered")).toHaveAttribute("aria-checked", "true");
});

test("opens a picture that has not changed as the picture", async ({ page }) => {
  await open(page, ["art/logo.png"]);
  await answers(page, "`art/logo.png`");
  await link(page, "art/logo.png").click();
  await expect(path(page)).toHaveText("art/logo.png");
  await expect(view(page, "rendered")).toHaveAttribute("aria-checked", "true");
  await expect(view(page, "content")).toBeDisabled();
  await expect(page.getByTestId("viewer")).not.toContainText("Binary file, not shown.");
});

test("leads back to the name after going to another session and back", async ({ page }) => {
  await open(page);
  await answers(page, "`src/lib.rs` holds it.");
  const name = link(page, "src/lib.rs");
  await name.click();
  await expect(path(page)).toHaveText("src/lib.rs");
  await page.keyboard.press("ControlOrMeta+n");
  await startNew(page);
  await expect(name).toBeHidden();
  await expect(page.getByTestId("viewer")).toHaveCount(0);
  await page.getByTestId("session-row").last().click();
  await expect(name).toBeVisible();
  await expect(path(page)).toHaveText("src/lib.rs");
  await page.getByTestId("viewer").locator(".bar .path").click();
  await page.getByTestId("file-tree").focus();
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("viewer")).toHaveCount(0);
  await expect(name).toBeFocused();
});

test("reads the names again when files come or go, not at every change", async ({ page }) => {
  await open(page);
  await answers(page, "`src/lib.rs` and `src/made.rs`");
  await expect(link(page, "src/lib.rs")).toHaveCount(1);
  const reads = () => page.evaluate(() => (window as unknown as { __filesReads?: number }).__filesReads ?? 0);
  const before = await reads();
  for (let n = 1; n <= 5; n++) {
    await page.evaluate((add) => {
      const w = window as unknown as { __fixture: { fixture: { status: { path: string; add: number }[] } }; __gitChanged: (root: string) => void };
      const now = w.__fixture.fixture;
      w.__fixture.fixture = { ...now, status: now.status.map((file) => (file.path === "src/lib.rs" ? { ...file, add } : file)) };
      w.__gitChanged("/home/ada/dev/demo");
    }, 700 + n);
    await expect(page.getByTestId("file-tree")).toContainText(`+${700 + n}`);
  }
  expect(await reads()).toBe(before);
  await tree(page, { files: ["src/made.rs"], status: [{ path: "src/made.rs", status: "A", add: 1, del: 0, binary: false }] });
  await expect(link(page, "src/made.rs")).toHaveCount(1);
  await expect.poll(reads).toBe(before + 1);
});

test("makes no links while an answer is being written, nor in a subagent's run", async ({ page }) => {
  await open(page);
  const text = (block: string, parent: string, done: boolean) =>
    `f.emit("${H}", { type: "text", block: "${block}", parent: ${parent}, text: "In \`src/lib.rs\`.", done: ${done} });`;
  await agent(page, `f.send("${H}", crypto.randomUUID(), "look"); f.startTurn("${H}"); ${text("main", "null", false)}`);
  await expect(code(page, "src/lib.rs")).toHaveCount(1);
  // Read by now: the names of a whole text beside it are links.
  await agent(page, text("whole", "null", true));
  await expect(link(page, "src/lib.rs")).toHaveCount(1);
  await expect(code(page, "src/lib.rs")).toHaveCount(2);
  await agent(page, `const call = f.startTool("${H}", "Agent", { description: "Read it", subagent_type: "Explore", prompt: "go" }, { kind: "agent" }); ${text("nested", "call", true)}`);
  await page.getByTestId("work-line").last().click();
  await page.locator("[data-testid='step-head']").last().click();
  await expect(code(page, "src/lib.rs")).toHaveCount(3);
  await expect(link(page, "src/lib.rs")).toHaveCount(1);
});

test("opens once for a held Enter, and not for a name that is selected", async ({ page }) => {
  await open(page);
  await answers(page, "`src/lib.rs` holds it.");
  const name = link(page, "src/lib.rs");
  // The press that selects it ends on it, as a drag across it does.
  await name.evaluate((node) => {
    document.getSelection()!.selectAllChildren(node);
    node.dispatchEvent(new MouseEvent("click", { bubbles: true, detail: 1 }));
  });
  await page.evaluate(() => document.getSelection()!.removeAllRanges());
  await name.evaluate((node) => {
    (node as HTMLElement).focus();
    node.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, repeat: true }));
  });
  // Neither opened it: the one after them is the first the viewer shows.
  await page.waitForFunction(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(() => done(true)))));
  await expect(page.getByTestId("viewer")).toHaveCount(0);
  await name.press("Enter");
  await expect(path(page)).toHaveText("src/lib.rs");
});

const scale = (page: Page) => page.evaluate(() => document.documentElement.style.getPropertyValue("--text-scale") || "1");
/** Presses a size key, and waits for the conversation at that size. */
async function resize(page: Page, key: "=" | "-" | "0", to: string) {
  await page.keyboard.press(`ControlOrMeta+${key}`);
  await expect.poll(() => scale(page)).toBe(to);
}

for (const turns of [1, 100])
  for (const width of [1400, 760])
    test(`keeps the name at its height as the text changes size, ${turns} turns at ${width} px`, async ({ page }) => {
      await page.setViewportSize({ width, height: 800 });
      await open(page);
      await agent(
        page,
        `for (let n = 1; n < ${turns}; n++) { f.send("${H}", crypto.randomUUID(), "again"); f.startTurn("${H}");
           f.emit("${H}", { type: "text", block: crypto.randomUUID(), parent: null, text: "Answer " + n + " to it.", done: true }); f.endTurn("${H}"); }`,
      );
      await answers(page, NAMED);
      const name = link(page, "src/cache/mod.rs:5");
      const before = await placed(page, name);
      const holds = async (when: string) => {
        await still(page, name);
        expect(Math.abs((await top(name)) - before), when).toBeLessThan(2);
      };
      await name.click();
      await expect(path(page)).toHaveText("src/cache/mod.rs");
      if (width > 1000) {
        for (const next of [1200, 900, 1400]) {
          await page.setViewportSize({ width: next, height: 800 });
          if (next === 900) await expect(name).toBeHidden();
          else {
            await expect(name).toBeVisible();
            await holds(`viewer open at ${next}px`);
          }
        }
      }
      for (const to of ["1.1", "1.25", "1.5"]) {
        await resize(page, "=", to);
        if (width > 1000) await holds(`viewer open at ${to}`);
        else await expect(name).toBeHidden();
      }
      await page.keyboard.press("Escape");
      await expect(page.getByTestId("viewer")).toHaveCount(0);
      await expect(name).toBeFocused();
      await holds("back at the name");
      // From the name itself, the size keys leave it held.
      await resize(page, "=", "1.75");
      await holds("larger from the name");
      await resize(page, "0", "1");
      await holds("the usual size from the name");
      // A press in the thread lets it go: the line at the top is kept.
      await page.getByTestId("thread").click({ position: { x: 4, y: 300 } });
      await resize(page, "=", "1.1");
      await resize(page, "=", "1.25");
      await resize(page, "=", "1.5");
      await still(page, name);
      expect((await top(name)) - before).toBeGreaterThan(20);
    });

for (const action of ["scroll", "Latest"]) {
  test(`a ${action === "scroll" ? "scroll" : "press on Latest"} releases the file name held for resizing`, async ({ page }) => {
    await open(page);
    await answers(page, NAMED);
    const name = link(page, "src/cache/mod.rs:5");
    await placed(page, name);
    await name.click();
    await expect(path(page)).toHaveText("src/cache/mod.rs");
    await page.keyboard.press("Escape");
    await expect(name).toBeFocused();
    await still(page, name);
    const thread = page.getByTestId("thread");
    if (action === "scroll") {
      const was = await top(name);
      await thread.hover();
      await page.mouse.wheel(0, -180);
      await expect.poll(() => top(name)).toBeGreaterThan(was + 160);
      await resize(page, "=", "1.1");
      await still(page, name);
      expect(await top(name)).toBeGreaterThan(was + 120);
    } else {
      await agent(page, `f.turn("${H}", "Another answer.");`);
      await page.getByTestId("jump-latest").click();
      const gap = () => thread.evaluate(node => node.scrollHeight - node.clientHeight - node.scrollTop);
      await expect.poll(gap).toBeLessThan(2);
      await resize(page, "=", "1.1");
      await expect.poll(gap).toBeLessThan(2);
    }
  });
}

test("keeps the name at its height at the foot of the thread as the text changes size", async ({ page }) => {
  await open(page);
  await answers(page, `${LONG}\n\n${LONG}\n\n\`src/cache/mod.rs\` holds the cache.`);
  const name = link(page, "src/cache/mod.rs");
  await still(page, name);
  const before = await top(name);
  await name.click();
  await expect(path(page)).toHaveText("src/cache/mod.rs");
  await resize(page, "=", "1.1");
  await resize(page, "=", "1.25");
  await still(page, name);
  expect(Math.abs((await top(name)) - before)).toBeLessThan(2);
  await page.keyboard.press("Escape");
  await expect(name).toBeFocused();
  await still(page, name);
  expect(Math.abs((await top(name)) - before)).toBeLessThan(2);
});
