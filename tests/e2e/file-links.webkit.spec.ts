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

async function open(page: Page, files: string[] = []) {
  await installFakeCore(page, {
    open: [PROJECT],
    settings: { integrated: ["claude-code"] },
    fixture: { ...DEFAULT_FIXTURE, files: [...DEFAULT_FIXTURE.files, ...files] },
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
  await expect(view(page, "diff")).toHaveAttribute("title", "Not changed");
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

test("shows what the turn did to a file committed since, and not a change that was undone", async ({ page }) => {
  await open(page);
  await answers(
    page,
    "`src/git/diff.rs` and `src/git/status.rs`.",
    EDIT(`${PROJECT}/src/git/diff.rs`, ["-gone", "+// src/git/diff.rs"], 3) + EDIT(`${PROJECT}/src/git/status.rs`, ["-old", "+undone since"]),
  );
  await link(page, "src/git/diff.rs").click();
  await expect(page.getByTestId("viewer-turn")).toHaveText("Committed since. This is what this turn changed.");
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
