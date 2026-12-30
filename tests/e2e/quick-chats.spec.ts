import { test, expect } from "@playwright/test";
import { CHATS_FOLDER, installFakeCore, NO_WORKFLOW, PROJECT, startNew } from "./fake";

for (const look of ["modern", "terminal"]) for (const palette of ["light", "dark", "rose"]) {
  test(`${look} ${palette}: window gap, focus and escape`, async ({ page }) => {
    await installFakeCore(page, { open: [PROJECT], settings: { ...NO_WORKFLOW, look, appearance: palette === "light" ? "light" : "dark", palette: palette === "rose" ? "rose" : "teal" } });
    await page.goto("/");
    const bubble = page.getByTestId("quick-chats-bubble");
    await expect(bubble).toBeVisible();
    await bubble.click();
    const panel = page.getByTestId("quick-chats-window");
    await expect(panel).toBeVisible();
    const input = panel.getByTestId("composer-input");
    await expect(input).toBeFocused();
    await expect.poll(async () => {
      const a = await panel.boundingBox(), b = await bubble.boundingBox();
      return Math.round(b!.y - a!.y - a!.height);
    }).toBe(8);
    await panel.evaluate(async el => { await Promise.all(el.getAnimations().map(a => a.finished)); });
    await page.setViewportSize({ width: 800, height: 620 });
    await expect.poll(async () => (await panel.boundingBox())!.y).toBeGreaterThanOrEqual(7);
    await expect.poll(async () => {
      const a = (await panel.boundingBox())!, b = (await bubble.boundingBox())!;
      return Math.round(b.y - a.y - a.height);
    }).toBe(8);
    await input.press(process.platform === "darwin" ? "Meta+k" : "Control+k");
    await expect(panel.getByRole("textbox", { name: "Search chats" })).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(input).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(panel).toBeHidden();
    await expect(bubble).toBeFocused();
  });
}

for (const mode of ["folded", "compact", "reduced", "narrow"]) {
  test(`${mode}: anchor and visibility`, async ({ page }) => {
    await installFakeCore(page, { open: [PROJECT], settings: { ...NO_WORKFLOW, compact: mode === "compact" } });
    if (mode === "reduced") await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/");
    const bubble = page.getByTestId("quick-chats-bubble");
    await expect(bubble).toBeVisible();
    if (mode === "narrow") {
      const splitter = page.getByRole("separator", { name: "Resize projects and sessions" });
      const rect = (await splitter.boundingBox())!;
      await page.mouse.move(rect.x + rect.width / 2, rect.y + rect.height / 2);
      await page.mouse.down();
      await page.mouse.move(220, rect.y + rect.height / 2);
      await page.mouse.up();
    }
    if (mode === "folded") await page.keyboard.press("ControlOrMeta+b");
    await bubble.click();
    const panel = page.getByTestId("quick-chats-window");
    await expect(panel.getByTestId("composer-input")).toBeFocused();
    if (mode === "reduced") await expect(panel).toHaveCSS("animation-name", /fade/);
    await expect.poll(async () => {
      const a = (await panel.boundingBox())!;
      const b = (await (mode === "compact" ? page.getByTestId("status-bar") : bubble).boundingBox())!;
      return Math.round(b.y - a.y - a.height);
    }).toBe(8);
    await panel.evaluate(async el => { await Promise.all(el.getAnimations().map(a => a.finished)); });
    await page.locator("section[data-pane=agent] > header").click();
    await expect(panel).toBeVisible();
  });
}

test("an unread answer and a permission mark only their chat", async ({ page }) => {
  await installFakeCore(page, { open: [PROJECT], settings: NO_WORKFLOW });
  await page.goto("/");
  const bubble = page.getByTestId("quick-chats-bubble");
  await bubble.click();
  const panel = page.getByTestId("quick-chats-window");
  await expect(panel.getByTestId("composer-input")).toBeFocused();
  await expect.poll(() => page.evaluate(() => (window as any).__integrated.calls.filter((c: any) => c.method === "start").length)).toBe(1);
  await panel.getByRole("button", { name: "Close", exact: true }).click();
  await page.evaluate(() => {
    const fake = (window as any).__integrated;
    const id = fake.calls.find((c: any) => c.method === "start").id;
    fake.turn(id, "An answer for you");
  });
  await expect(page.getByTestId("quick-chats-unread")).toBeVisible();
  await bubble.click();
  await expect(panel).toContainText("An answer for you");
  await expect(page.getByTestId("quick-chats-unread")).toBeHidden();
  await panel.getByRole("button", { name: "Close", exact: true }).click();
  await page.evaluate(() => {
    const fake = (window as any).__integrated;
    fake.ask(fake.calls.find((c: any) => c.method === "start").id, "Bash", { command: "pwd" });
  });
  await expect(page.getByTestId("quick-chats-asking")).toBeVisible();
  await bubble.click();
  await expect(panel).toBeVisible();
});

test("a file an answer names stays text", async ({ page }) => {
  await installFakeCore(page, { open: [PROJECT], settings: NO_WORKFLOW });
  await page.goto("/");
  await page.getByTestId("quick-chats-bubble").click();
  const panel = page.getByTestId("quick-chats-window");
  await expect(panel.getByTestId("composer-input")).toBeFocused();
  await expect.poll(() => page.evaluate(() => (window as any).__integrated.calls.filter((c: any) => c.method === "start").length)).toBe(1);
  await page.evaluate(() => {
    const fake = (window as any).__integrated;
    fake.turn(fake.calls.find((c: any) => c.method === "start").id, "In `src/lib.rs` and `README.md`.");
  });
  await expect(panel.locator("code")).toHaveCount(2);
  await expect(panel.locator("code[data-file-link]")).toHaveCount(0);
});

test("the global chord, local new, full size and Float preserve drafts", async ({ page }) => {
  await installFakeCore(page, { open: [PROJECT], settings: NO_WORKFLOW });
  await page.goto("/");
  await expect(page.getByTestId("quick-chats-bubble")).toBeVisible();
  const chord = process.platform === "darwin" ? "Meta+Shift+c" : "Control+Shift+m";
  await page.keyboard.press(chord);
  const panel = page.getByTestId("quick-chats-window");
  await expect(panel.getByTestId("composer-input")).toBeFocused();
  await panel.getByTestId("composer-input").fill("Keep this draft");
  await page.keyboard.press(chord);
  await expect(panel).toBeHidden();
  await page.keyboard.press(chord);
  await expect(panel.getByTestId("composer-input")).toHaveValue("Keep this draft");
  await panel.getByRole("button", { name: "Open in the middle" }).click();
  await expect(panel).toBeHidden();
  await page.getByTestId("float-chat").click();
  await expect(panel.getByTestId("composer-input")).toHaveValue("Keep this draft");
  await expect(panel.getByTestId("composer-input")).toBeFocused();
  await page.keyboard.press("ControlOrMeta+n");
  await expect(panel.getByTestId("composer-input")).toHaveValue("");
  await expect(panel.getByTestId("composer-input")).toBeFocused();
});

test("focus can work beside the chat and Escape stops a turn first", async ({ page }) => {
  await installFakeCore(page, { open: [PROJECT], settings: { ...NO_WORKFLOW, integrated: ["claude-code"] } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  const middle = page.locator("section[data-pane=agent] [data-testid=composer-input]:visible");
  await expect(middle).toBeFocused();
  const chord = process.platform === "darwin" ? "Meta+Shift+c" : "Control+Shift+m";
  await page.keyboard.press(chord);
  const panel = page.getByTestId("quick-chats-window");
  const input = panel.getByTestId("composer-input");
  await expect(input).toBeFocused();
  await middle.click();
  await expect(middle).toBeFocused();
  await expect(panel).toBeVisible();
  await page.keyboard.press(chord);
  await expect(input).toBeFocused();
  await expect.poll(() => page.evaluate(() => (window as any).__integrated.calls.filter((c: any) => c.method === "start").length)).toBe(2);
  await page.evaluate(() => {
    const fake = (window as any).__integrated;
    fake.startTurn(fake.calls.filter((c: any) => c.method === "start").at(-1).id);
  });
  await expect(panel.getByTestId("stop")).toBeVisible();
  await input.press("Escape");
  await expect.poll(() => page.evaluate(() => (window as any).__integrated.calls.some((c: any) => c.method === "interrupt"))).toBe(true);
  await expect(panel).toBeVisible();
  await expect(panel.getByTestId("stop")).toBeHidden();
  await input.press("Escape");
  await expect(panel).toBeHidden();
  await expect(middle).toBeFocused();
});

test("opening the bubble from the same chat in the middle restores the session behind it", async ({ page }) => {
  await installFakeCore(page, { open: [PROJECT], settings: { ...NO_WORKFLOW, integrated: ["claude-code"] } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  const middle = page.locator("section[data-pane=agent] [data-testid=composer-input]:visible");
  await middle.fill("The project's draft");
  await page.getByTestId("quick-chats-bubble").click();
  const panel = page.getByTestId("quick-chats-window");
  await panel.getByTestId("composer-input").fill("The chat's draft");
  await panel.getByRole("button", { name: "Open in the middle" }).click();
  await expect(middle).toHaveValue("The chat's draft");
  await page.getByTestId("quick-chats-bubble").click();
  await expect(panel.getByTestId("composer-input")).toHaveValue("The chat's draft");
  await expect(middle).toHaveValue("The project's draft");
  await expect(page.getByTestId("chat-readout")).toBeHidden();
});

test("drag and resize retain capture over a frame, save at the end and restore after reload", async ({ page }) => {
  await installFakeCore(page, { open: [PROJECT], settings: NO_WORKFLOW });
  await page.addInitScript(() => {
    const write = Storage.prototype.setItem;
    (window as any).__geometryWrites = [];
    Storage.prototype.setItem = function(key, value) {
      if (key === "chord.quickChatGeometry") (window as any).__geometryWrites.push(value);
      write.call(this, key, value);
    };
  });
  await page.goto("/");
  await page.getByTestId("quick-chats-bubble").click();
  const panel = page.getByTestId("quick-chats-window");
  await expect(panel.getByTestId("composer-input")).toBeFocused();
  await panel.evaluate(async el => { await Promise.all(el.getAnimations().map(a => a.finished)); });
  await page.evaluate(() => {
    const frame = document.createElement("iframe");
    frame.id = "capture-obstacle";
    frame.srcdoc = "<input placeholder='A frame'>";
    frame.style.cssText = "position:fixed;left:480px;top:200px;width:350px;height:500px;z-index:100";
    document.body.append(frame);
  });
  const before = (await panel.boundingBox())!;
  const title = (await page.getByTestId("quick-chats-title").boundingBox())!;
  await page.mouse.move(title.x + title.width + 1, title.y + title.height / 2);
  await page.mouse.down();
  await page.mouse.move(900, 260, { steps: 12 });
  expect(await page.evaluate(() => (window as any).__geometryWrites.length)).toBe(0);
  await page.mouse.up();
  await expect.poll(() => page.evaluate(() => (window as any).__geometryWrites.length)).toBe(1);
  const dragged = (await panel.boundingBox())!;
  expect(dragged.x).toBeGreaterThan(before.x + 200);
  await page.locator("#capture-obstacle").evaluate(el => el.remove());
  await page.getByTestId("quick-chats-title").click();
  await expect(panel.getByRole("textbox", { name: "Search chats" })).toBeVisible();
  await page.keyboard.press("Escape");
  await page.evaluate(() => { const frame = document.createElement("iframe"); frame.srcdoc = "A frame"; frame.style.cssText = "position:fixed;left:430px;top:200px;width:150px;height:500px;z-index:100"; document.body.append(frame); });
  const handle = (await page.getByTestId("quick-chats-resize-w").boundingBox())!;
  await page.mouse.move(handle.x + 2, handle.y + 40);
  await page.mouse.down();
  await page.mouse.move(430, handle.y + 40, { steps: 12 });
  expect(await page.evaluate(() => (window as any).__geometryWrites.length)).toBe(1);
  await page.mouse.up();
  await expect.poll(() => page.evaluate(() => (window as any).__geometryWrites.length)).toBe(2);
  const resized = (await panel.boundingBox())!;
  expect(resized.width).toBeGreaterThan(dragged.width);
  await page.reload();
  await page.getByTestId("quick-chats-bubble").click();
  await expect(panel.getByTestId("composer-input")).toBeFocused();
  await expect.poll(async () => Math.round((await panel.boundingBox())!.width)).toBe(Math.round(resized.width));
  await expect.poll(async () => Math.round((await panel.boundingBox())!.x)).toBe(Math.round(resized.x));
  await page.getByTestId("quick-chats-title").dblclick({ position: { x: 40, y: 12 } });
  await expect.poll(async () => Math.round((await panel.boundingBox())!.width)).toBe(400);
  await expect.poll(async () => {
    const box = (await panel.boundingBox())!, bubble = (await page.getByTestId("quick-chats-bubble").boundingBox())!;
    return Math.round(bubble.y - box.y - box.height);
  }).toBe(8);
});

test("the account chip uses the composer choice menu with accounts and harnesses", async ({ page }) => {
  await installFakeCore(page, { open: [PROJECT], settings: { ...NO_WORKFLOW, accounts: {
    list: { Personal: { directories: { "claude-code": "/accounts/personal" } }, Work: { directories: { "claude-code": "/accounts/work" } } },
    everywhere: "Work", overrides: {},
  } } });
  await page.goto("/");
  await page.getByTestId("quick-chats-bubble").click();
  await page.getByTestId("chat-account-chip").click();
  const menu = page.getByTestId("chat-account-menu");
  await expect(menu).toContainText("Start this chat under");
  await expect(menu).toContainText("With");
  await expect(menu.locator("select")).toHaveCount(0);
  await menu.getByRole("menuitemradio", { name: "Personal", exact: true }).click();
  await expect(page.getByTestId("chat-account-chip")).toContainText("Personal");
  await expect(menu).toBeHidden();
  await page.getByTestId("chat-account-chip").click();
  await expect(menu.getByRole("menuitemradio", { name: "Personal", exact: true })).toHaveAttribute("aria-checked", "true");
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("chat-account-chip")).toBeFocused();
});

test("a presented card stays in the turn that presented it after a later answer", async ({ page }) => {
  await installFakeCore(page, { open: [PROJECT], settings: NO_WORKFLOW });
  await page.goto("/");
  await page.getByTestId("quick-chats-bubble").click();
  const panel = page.getByTestId("quick-chats-window");
  await expect(panel.getByTestId("composer-input")).toBeFocused();
  await expect.poll(() => page.evaluate(() => (window as any).__integrated.calls.filter((c: any) => c.method === "start").length)).toBe(1);
  await page.evaluate(() => {
    const f = (window as any).__integrated;
    const id = f.calls.find((c: any) => c.method === "start").id;
    const session = f.events.find((e: any) => e.type === "ready" && e.id === id).sessionId;
    f.turn(id, "Here is the timeline.");
    (window as any).__presentRequest({ session, cwd: "/home/ada/.chord/chats", files: ["/home/ada/.chord/chats/retry-timeline.html"], caption: null });
  });
  const card = panel.getByTestId("presented-card");
  await expect(card).toContainText("retry-timeline.html");
  await expect(card).toContainText("Presented · HTML page");
  await expect(page.getByTestId("media-stack")).toBeHidden();
  await page.evaluate(() => {
    const f = (window as any).__integrated;
    f.turn(f.calls.find((c: any) => c.method === "start").id, "A later answer.");
  });
  await expect(panel.getByTestId("agent-run")).toHaveCount(2);
  await expect(panel.getByTestId("agent-run").first().getByTestId("presented-card")).toBeVisible();
  await expect(panel.getByTestId("agent-run").last().getByTestId("presented-card")).toHaveCount(0);
  await card.getByRole("button", { name: "Open", exact: true }).click();
  await expect(page.getByTestId("media-stack")).toBeVisible();
  await expect(panel).toBeVisible();
});

test("drops and paste go to the quick chat over the main conversation", async ({ page }) => {
  await installFakeCore(page, { open: [PROJECT], settings: { ...NO_WORKFLOW, integrated: ["claude-code"] } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  const main = page.locator("section[data-pane=agent]");
  const middle = main.getByTestId("composer-input");
  await expect(middle).toBeFocused();
  const bubble = page.getByTestId("quick-chats-bubble");
  const panel = page.getByTestId("quick-chats-window");
  const input = panel.getByTestId("composer-input");
  const drag = async (testId: string, type: "over" | "drop") => {
    await page.getByTestId(testId).evaluate((el, type) => {
      const { x, y, width, height } = el.getBoundingClientRect();
      (window as unknown as { __fileDrag: (drag: unknown) => void }).__fileDrag({
        type, x: x + width / 2, y: y + height / 2, paths: ["/home/ada/shot.png", "/home/ada/notes.md"],
      });
    }, type);
  };
  await drag("quick-chats-bubble", "drop");
  await bubble.click();
  await expect(input).toBeFocused();
  await panel.evaluate(async el => { await Promise.all(el.getAnimations().map(a => a.finished)); });
  await input.fill("!pwd");
  await middle.focus();
  await drag("quick-chats-header", "drop");
  await expect(middle).toBeFocused();
  await expect(panel.getByTestId("attachments")).toHaveCount(0);
  await input.fill("");
  await middle.focus();
  await drag("quick-chats-header", "over");
  const highlight = /inset.*2px|2px.*inset/;
  await expect(panel.getByTestId("composer")).toHaveCSS("box-shadow", highlight);
  await expect(main.getByTestId("composer")).not.toHaveCSS("box-shadow", highlight);
  await drag("quick-chats-header", "drop");
  await expect(input).toBeFocused();
  await expect(panel.getByTestId("composer")).not.toHaveCSS("box-shadow", highlight);
  await expect(panel.getByTestId("attached-file")).toContainText("notes.md");
  await expect(panel.getByTestId("attachments").locator("img")).toHaveCount(1);
  await input.evaluate(field => {
    const data = new DataTransfer();
    data.items.add(new File(["image"], "paste.png", { type: "image/png" }));
    data.items.add(new File(["text"], "paste.md", { type: "text/plain" }));
    data.setData("text/uri-list", "file:///home/ada/paste.md");
    field.dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
  });
  await expect(panel.getByTestId("attachments").locator("img")).toHaveCount(2);
  await expect(panel.getByTestId("attached-file")).toHaveCount(2);
  await page.getByTestId("quick-chats-title").click();
  const search = panel.getByRole("textbox", { name: "Search chats" });
  await expect(search).toBeFocused();
  await drag("quick-chats-header", "drop");
  await expect(search).toBeFocused();
  await expect(main.getByTestId("attachments")).toHaveCount(0);
  await expect(main.getByTestId("attached-file")).toHaveCount(0);
});

test("a quick chat opens a finished child from its own Done line", async ({ page }) => {
  const now = Math.floor(Date.now() / 1000);
  await installFakeCore(page, {
    open: [PROJECT], settings: { ...NO_WORKFLOW, integrated: ["claude-code"] },
    chatTranscripts: [{ id: "lead", title: "Shipping", modified: now, size: 100 }],
    transcripts: [{ id: "kid", title: "Check labels", modified: now, size: 100 }],
  });
  await page.addInitScript(({ project, chats }) => {
    localStorage.setItem("chord.tokens", JSON.stringify({ lead: { project: chats, token: "lead-token" } }));
    localStorage.setItem("chord.started", JSON.stringify({
      "lead-token": [{ project, id: "kid", left: "done", agent: "claude-code", worktree: null, name: null }],
    }));
  }, { project: PROJECT, chats: CHATS_FOLDER });
  await page.goto("/");
  await page.getByTestId("quick-chats-bubble").click();
  await page.getByTestId("quick-chats-title").click();
  const done = page.getByTestId("quick-chat-done");
  await expect(done.locator("summary")).toHaveText("Done · 1");
  await expect(page.getByTestId("quick-chat-child")).toBeHidden();
  await done.locator("summary").click();
  await expect(page.getByTestId("quick-chat-child")).toHaveText(/Check labels/);
  await page.getByTestId("quick-chat-child").click();
  await expect(page.getByTestId("quick-chats-window")).toBeHidden();
  // It stands behind Earlier, so its project carries the mark.
  await expect(page.locator(`[data-row="project:${PROJECT}"]`)).toHaveClass(/\bmarked\b/);
  await page.getByTestId("earlier-fold").click();
  await expect(page.getByTestId("chat-tag")).toBeVisible();
});
