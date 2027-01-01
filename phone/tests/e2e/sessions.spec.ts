import { expect, test, type Locator, type Page } from "@playwright/test";
import { relaySnapshot, relayHistory } from "../conversations";
import type { SessionsList } from "../../src/phone";
import { LAB, NOW, NUC, STUDIO, machine, mockupList, session } from "../lists";
import { heard, installFakePhone, onIphone, setSessions, tellGate } from "./fake";

const box = async (locator: Locator) => (await locator.boundingBox())!;

/** Where the screenshots go when CHORD_PHONE_SHOTS names a folder. */
async function shoot(page: Page, name: string) {
  const folder = process.env.CHORD_PHONE_SHOTS;
  if (folder) await page.evaluate(() => document.fonts.ready);
  if (folder) await page.screenshot({ scale: "css", path: `${folder}/${name}.png`, fullPage: true });
}

async function open(page: Page, list: SessionsList, scheme: "light" | "dark" = "light") {
  await page.emulateMedia({ colorScheme: scheme });
  await page.clock.install({ time: NOW });
  await installFakePhone(page, { sessions: list });
  await page.goto("/");
  await expect(page.getByTestId("sessions")).toBeVisible();
}

const rowNamed = (page: Page, name: string) => page.getByTestId("session-row").filter({ hasText: name });
const project = (page: Page, name: string) =>
  page.getByTestId("project").filter({ has: page.getByRole("heading", { name, exact: false }) });

test("an idle session says why it cannot start on its computer", async ({ page }) => {
  const waitsFor = "A conversation could not be read.";
  await open(page, {
    inAccount: true, relay: { state: "connected" }, machines: [machine(STUDIO, "studio")],
    sessions: [session("idle", "Checkout", { live: false, waitsFor }),
      session("terminal", "Shell", { live: false, terminal: true, waitsFor: "Executable missing" })],
  });
  const terminal = rowNamed(page, "Shell");
  await expect(terminal.locator("em")).toHaveText("Executable missing");
  await expect(terminal.locator("em")).toBeVisible();
  const row = rowNamed(page, "Checkout");
  await expect(row.locator("em")).toHaveText(waitsFor);
  await expect(row.locator("em")).toBeVisible();
  await expect(page.getByTestId("needs-you")).toHaveCount(0);
});

test("what a session waits for is cut within its row, and an older machine's says only on what", async ({ page }) => {
  const list = mockupList();
  list.sessions = list.sessions.map((s) =>
    s.token === "relay"
      ? { ...s, waitsFor: "Wants to run cargo test -p chord-core relay:: -- --nocapture --test-threads 1" }
      : s.token === "review"
        ? { ...s, waits: "permission" as const }
        : s,
  );
  await open(page, list);
  const row = rowNamed(page, "Bound the relay's frame queue");
  const line = row.locator("em");
  const cut = await line.evaluate((el) => ({
    over: el.scrollWidth > el.clientWidth,
    ellipsis: getComputedStyle(el).textOverflow,
  }));
  expect(cut).toEqual({ over: true, ellipsis: "ellipsis" });
  const [inner, outer] = [await box(line), await box(row)];
  expect(inner.x + inner.width).toBeLessThanOrEqual(outer.x + outer.width);
  expect(inner.height).toBeLessThan(30);
  await expect(row.locator(".machine-tag")).toHaveText(["chord", "studio"]);
  for (const tag of await row.locator(".machine-tag").all())
    expect(await tag.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  await expect(rowNamed(page, "Review #668")).toContainText("Wants your permission");
});

for (const scheme of ["light", "dark"] as const) {
  test(`the list is drawn as the mockup draws it, ${scheme}`, async ({ page }) => {
    await open(page, mockupList(), scheme);
    await shoot(page, `sessions-${scheme}`);

    // The page fits the phone's width.
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(412);

    // Needs you on top, the asking row first, each with its tags.
    const needs = page.getByTestId("needs-you");
    await expect(needs.getByRole("heading")).toHaveText("Needs you2");
    await expect(page.getByText(/^Needs you/)).toHaveCount(1);
    const pinned = needs.getByTestId("session-row");
    await expect(pinned).toHaveCount(2);
    await expect(pinned.nth(0)).toContainText("Bound the relay's frame queue");
    await expect(pinned.nth(0)).toContainText("Wants to run cargo test");
    await expect(pinned.nth(1)).toContainText("Finished");
    await expect(pinned.nth(0).locator(".machine-tag")).toHaveText(["chord", "studio"]);
    await expect(pinned.nth(0).getByTestId("session-dot")).toHaveAttribute("data-dot", "permission");
    await expect(pinned.nth(1).getByTestId("session-dot")).toHaveAttribute("data-dot", "unread");

    // Then each project with its machine as a tag, the latest used first,
    // the asking rows not again in their project.
    const projects = page.getByTestId("project");
    await expect(projects.getByRole("heading")).toHaveText(["chordstudio", "demolab", "gardennuc"]);
    const chord = project(page, "chord");
    await expect(chord.getByTestId("session-row")).toHaveCount(4);
    expect((await box(needs)).y).toBeLessThan((await box(projects.first())).y);

    // Dots by what each session is doing.
    await expect(rowNamed(page, "Draft the phone pairing flow").getByTestId("session-dot")).toHaveAttribute("data-dot", "live working");
    await expect(rowNamed(page, "Review #668").getByTestId("session-dot")).toHaveAttribute("data-dot", "live");
    await expect(rowNamed(page, "Release notes").getByTestId("session-dot")).toHaveAttribute("data-dot", "");
    await expect(rowNamed(page, "Port the fixtures").getByTestId("session-dot")).toHaveAttribute("data-dot", "stale");
    await expect(rowNamed(page, "Tidy the seed beds").getByTestId("session-dot")).toHaveAttribute("data-dot", "away");

    // The terminal session is dimmed and says where it is read.
    const terminal = rowNamed(page, "claude");
    await expect(terminal).toContainText("Read on the desktop");
    await expect(terminal).toHaveCSS("opacity", "0.62");
    await expect(rowNamed(page, "Review #668")).toHaveCSS("opacity", "1");

    // The machine asleep says so in its project, with Try now, and its
    // synced rows are dimmed.
    const card = project(page, "garden").getByTestId("away-card");
    await expect(card).toContainText("nuc is asleep. Its sessions wait there and come back when it wakes.");
    await expect(card).toContainText(/Last seen (22:40|10:40\s?PM)/);
    await expect(card.getByTestId("away-try")).toBeVisible();
    await expect(rowNamed(page, "Tidy the seed beds")).toHaveCSS("opacity", "0.62");

    // The chips: all, then each machine, the one asleep with an open dot.
    const chips = page.getByTestId("machine-chips").getByRole("button");
    await expect(chips).toHaveText(["All machines", "studio", "lab", "nuc"]);
    await expect(chips.first()).toHaveAttribute("aria-pressed", "true");
    const dots = page.getByTestId("machine-chip").locator(".cdot");
    expect(await dots.evaluateAll((all) => all.map((dot) => getComputedStyle(dot).backgroundColor))).toEqual([
      expect.not.stringMatching(/rgba\(0, 0, 0, 0\)/),
      expect.not.stringMatching(/rgba\(0, 0, 0, 0\)/),
      "rgba(0, 0, 0, 0)",
    ]);

    // Projects quiet for weeks fold under Inactive.
    const fold = page.getByTestId("inactive-fold");
    await expect(fold).toHaveText(/Inactive\s*3/);
    await expect(project(page, "atlas")).toHaveCount(0);

    // A row's name and its time share the first line, the time at its end.
    const row = rowNamed(page, "Review #668");
    const time = row.locator("time");
    expect((await box(time)).x + (await box(time)).width).toBeGreaterThan(412 - 40);
    expect(Math.abs((await box(time)).y - (await box(row.locator(".name"))).y)).toBeLessThan(6);
    expect((await box(row)).height).toBeGreaterThanOrEqual(48);

    // The ground is the window's darkest tone, the desktop's for the
    // scheme: its page background in the dark, a step under it in the light.
    const [ground, deep, page_] = await page.getByTestId("sessions").evaluate((el) => {
      const probe = document.createElement("div");
      probe.style.background = "var(--deep)";
      document.body.append(probe);
      const deep = getComputedStyle(probe).backgroundColor;
      probe.remove();
      return [getComputedStyle(el).backgroundColor, deep, getComputedStyle(document.body).backgroundColor];
    });
    expect(ground).toBe(deep);
    if (scheme === "dark") expect(ground).toBe(page_);
    else expect(ground).not.toBe(page_);
  });
}

test("Inactive opens to the projects folded under it", async ({ page }) => {
  await open(page, mockupList());
  await page.getByTestId("inactive-fold").click();
  await expect(page.getByTestId("inactive-fold")).toHaveAttribute("aria-expanded", "true");
  await expect(project(page, "atlas")).toBeVisible();
  await project(page, "atlas").getByTestId("earlier-fold").click();
  await expect(project(page, "atlas").getByTestId("session-row")).toHaveCSS("opacity", "1");
  await shoot(page, "sessions-inactive-open");
});

test("the view menu groups by project only and orders by name, and is kept", async ({ page }) => {
  await open(page, mockupList());
  const button = page.getByTestId("view-button");
  await button.click();
  const menu = page.getByTestId("view-menu");
  await expect(menu).toBeVisible();
  await shoot(page, "sessions-view-menu");

  // It opens under the button, inside the screen, its choice in use ticked.
  const under = await box(menu);
  expect(under.y).toBeGreaterThan((await box(button)).y + (await box(button)).height - 4);
  expect(under.x + under.width).toBeLessThanOrEqual(412);
  await expect(page.getByTestId("view-group-needs")).toHaveAttribute("aria-checked", "true");
  await expect(page.getByTestId("view-order-used")).toHaveAttribute("aria-checked", "true");

  await page.getByTestId("view-group-project").click();
  await expect(menu).toHaveCount(0);
  await expect(page.getByTestId("needs-you")).toHaveCount(0);
  // The asking rows stay in their project.
  await expect(project(page, "chord").getByTestId("session-row")).toHaveCount(6);
  await expect(rowNamed(page, "Bound the relay's frame queue")).toContainText("Wants to run cargo test");

  await button.click();
  await page.getByTestId("view-order-name").click();
  await page.getByTestId("inactive-fold").click();
  await expect(page.getByTestId("project").getByRole("heading")).toHaveText([
    "chordstudio",
    "demolab",
    "gardennuc",
    "atlasstudio",
    "beaconstudio",
    "cartographystudio",
  ]);

  await page.reload();
  await button.click();
  await expect(page.getByTestId("view-group-project")).toHaveAttribute("aria-checked", "true");
  await expect(page.getByTestId("view-order-name")).toHaveAttribute("aria-checked", "true");
});

test("a press outside the view menu puts it away", async ({ page }) => {
  await open(page, mockupList());
  await page.getByTestId("view-button").click();
  await page.mouse.click(40, 600);
  await expect(page.getByTestId("view-menu")).toHaveCount(0);
  await expect(page.getByTestId("view-group-needs")).toHaveCount(0);
});

test("a machine's chip shows its sessions alone", async ({ page }) => {
  await open(page, mockupList());
  await page.getByTestId("machine-chip").filter({ hasText: "lab" }).click();
  await expect(page.getByTestId("project").getByRole("heading")).toHaveText(["demolab"]);
  await expect(page.getByTestId("needs-you")).toHaveCount(0);
  await page.getByRole("button", { name: "All machines" }).click();
  await expect(page.getByTestId("project")).toHaveCount(3);
});

test("the search narrows the list to what holds what is typed", async ({ page }) => {
  await open(page, mockupList());
  await page.getByTestId("sessions-search").fill("fixtures");
  await expect(page.getByTestId("session-row")).toHaveText([/Port the fixtures/]);
  await page.getByTestId("sessions-search").fill("garden");
  await expect(page.getByTestId("session-row")).toHaveText([/Tidy the seed beds/]);
  await page.getByTestId("sessions-search").fill("nothing like it");
  await expect(page.getByTestId("sessions-empty")).toHaveText("No session or project holds that.");
});

test("Try now tries again, and a card put away stays away until the machine is back", { tag: "@state" }, async ({ page }) => {
  const list = mockupList();
  await open(page, list);
  const card = page.getByTestId("away-card");
  await card.getByTestId("away-try").click();
  await expect.poll(async () => (await heard(page)).tried).toBe(1);

  await card.getByTestId("away-close").click();
  await expect(card).toHaveCount(0);
  await page.reload();
  await expect(page.getByTestId("sessions")).toBeVisible();
  await expect(card).toHaveCount(0);

  // Seen online, its card shows again the next time it is away.
  const online = structuredClone(list);
  online.machines[2] = { ...online.machines[2], state: "online", follows: "held" };
  await setSessions(page, online);
  const asleep = structuredClone(list);
  asleep.machines[2] = { ...asleep.machines[2], lastSeen: asleep.machines[2].lastSeen + 60 };
  await setSessions(page, asleep);
  await expect(card).toBeVisible();
});

test("a machine closed to others says how to open it, and one too old what to update", { tag: "@state" }, async ({ page }) => {
  const list: SessionsList = {
    inAccount: true,
    relay: { state: "connected" },
    machines: [
      machine(STUDIO, "studio", { state: "closed", follows: "away" }),
      machine(LAB, "lab", { state: "update", follows: "update" }),
      machine(NUC, "nuc", { state: "offline", follows: "away" }),
    ],
    sessions: [
      session("a", "Synced work", { held: false, live: false, project: "#p1" }),
      session("b", "Lab work", { machine: LAB, held: false, live: false, project: "#p2", projectName: "demo" }),
    ],
  };
  await open(page, list);
  await page.clock.fastForward(12000);
  await shoot(page, "sessions-closed-update-offline");
  const closed = project(page, "chord").getByTestId("away-card");
  await expect(closed).toContainText(
    "studio doesn't let other machines open it. To see all its sessions here, turn it on there: Settings › Your machines › Use this machine from my others.",
  );
  await expect(closed.getByTestId("away-close")).toHaveCount(0);
  await expect(project(page, "demo").getByTestId("away-card")).toContainText(
    "Chord on lab is too old to tell its sessions to this phone.",
  );
  // A machine away with no saved rows has its card under
  // its name.
  const offline = page.getByTestId("away-card").filter({ hasText: "nuc is offline" });
  await expect(offline).toBeVisible();
  await expect(rowNamed(page, "Synced work")).toHaveCSS("opacity", "0.62");
});

test("a phone needing an update shows the last rows with the reason", async ({ page }) => {
  const list = mockupList();
  list.machines = [machine(STUDIO, "studio", { state: "app_update", follows: "update" })];
  list.sessions = [session("a", "Saved work", { held: false, live: false })];
  await open(page, list);
  await expect(rowNamed(page, "Saved work")).toHaveCSS("opacity", "0.62");
  await expect(page.getByTestId("away-card")).toContainText("This app is too old for Chord on studio.");
});

test("with the relay out of reach one line says so in place of each machine's", { tag: "@state" }, async ({ page }) => {
  const list = mockupList();
  list.relay = { state: "waiting", detail: "no network" };
  await open(page, list);
  await page.clock.fastForward(12000);
  await expect(page.getByTestId("relay-line").locator("p")).toHaveText(/^Can't reach your machines\.$/);
  await expect(page.getByTestId("away-card")).toHaveCount(0);
  await page.getByTestId("relay-line").getByRole("button", { name: "Try now" }).click();
  await expect.poll(async () => (await heard(page)).tried).toBe(1);
});

test("the list follows what the machines tell as it changes", { tag: "@state" }, async ({ page }) => {
  const list = mockupList();
  await open(page, list);
  const next = structuredClone(list);
  next.sessions = next.sessions.map((s) => (s.token === "review" ? { ...s, waits: "question" as const } : s));
  await setSessions(page, next);
  await expect(page.getByTestId("needs-you").getByTestId("session-row")).toHaveCount(3);
  await expect(rowNamed(page, "Review #668")).toContainText("Has a question");
});

test("a row opens its conversation over the list, and back returns to it", async ({ page }) => {
  await open(page, mockupList());
  await page.getByTestId("sessions-search").fill("");
  await rowNamed(page, "Review #668").click();
  const conversation = page.getByTestId("conversation");
  await expect(conversation).toHaveAttribute("data-token", "review");
  await expect(conversation.locator("header")).toContainText("Review #668");
  await expect(conversation.locator("header")).toContainText("chord · studio");
  await shoot(page, "conversation-stub");

  await page.getByTestId("back").click();
  await expect(page.getByTestId("sessions")).toBeVisible();

  // The system's back gesture goes back in the page's history.
  await rowNamed(page, "Review #668").click();
  await expect(conversation).toBeVisible();
  await page.goBack();
  await expect(page.getByTestId("sessions")).toBeVisible();
});

test("the list keeps clear of the system's bars", async ({ page }) => {
  await page.clock.install({ time: NOW });
  await installFakePhone(page, { sessions: mockupList(), insets: { top: 40, right: 0, bottom: 30, left: 0 } });
  await page.goto("/");
  const title = page.getByRole("heading", { name: "Projects & sessions" });
  expect((await box(title)).y).toBeGreaterThanOrEqual(40);
});

test("a phone that follows no account shows Welcome", { tag: "@state" }, async ({ page }) => {
  await installFakePhone(page);
  await page.goto("/");
  await expect(page.getByTestId("welcome")).toBeVisible();
  await expect(page.getByTestId("sessions")).toHaveCount(0);
});

test("a relay that says a while it is signed out keeps the list, reaching the machines", { tag: "@state" }, async ({ page }) => {
  const list = mockupList();
  await open(page, list);
  await setSessions(page, { ...list, relay: { state: "signed_out" } });
  await page.clock.fastForward(12000);
  await expect(page.getByTestId("relay-line")).toHaveText(/Reaching your machines\./);
  await expect(page.getByTestId("sessions")).toBeVisible();
  await expect(page.getByTestId("welcome")).toHaveCount(0);
});

test("a locked app shows no session, and the list as it is now once it opens", { tag: "@state" }, async ({ page }) => {
  await page.clock.install({ time: NOW });
  await installFakePhone(page, { sessions: mockupList(), gate: "locked", unlocks: ["cancelled"] });
  await page.goto("/");
  await expect(page.getByTestId("locked")).toBeVisible();
  await expect.poll(async () => (await heard(page)).unlocks).toBe(1);
  await expect(page.getByTestId("session-row")).toHaveCount(0);
  expect((await heard(page)).refused).toBe(0);

  await page.getByTestId("unlock").click();
  await expect(page.getByTestId("sessions")).toBeVisible();
  await expect(rowNamed(page, "Bound the relay's frame queue")).toBeVisible();

  await tellGate(page, { state: "locked", ask: false });
  await expect(page.getByTestId("locked")).toBeVisible();
  await expect(page.getByTestId("session-row")).toHaveCount(0);
  const list = mockupList();
  await setSessions(page, {
    ...list,
    sessions: list.sessions.map((row) =>
      row.title === "Bound the relay's frame queue" ? { ...row, title: "Renamed while locked" } : row,
    ),
  });

  await page.getByTestId("unlock").click();
  await expect(rowNamed(page, "Renamed while locked")).toBeVisible();
  await expect(rowNamed(page, "Bound the relay's frame queue")).toHaveCount(0);
});

for (const scheme of ["light", "dark"] as const) {
  test(`row menu is accessible and marks only its row unread, ${scheme}`, async ({ page }) => {
    await open(page, { inAccount: true, relay: { state: "connected" }, machines: [machine(STUDIO, "studio")], sessions: [session("one", "First", { unread: false, running: true, run: "run-2" }), session("two", "Second", { unread: false })] }, scheme);
    const row = rowNamed(page, "First");
    await row.focus();
    await page.keyboard.press("Shift+F10");
    await expect(page.getByTestId("session-menu")).toBeVisible();
    await expect(page.getByTestId("session-menu").getByRole("button")).toHaveText(["Open", "Mark as unread", "Stop the turn"]);
    await shoot(page, `row-menu-${scheme}`);
    await page.getByTestId("mark-unread").click();
    await expect(page.getByTestId("session-menu")).toHaveCount(0);
    expect((await heard(page)).calls.filter((call) => call.method === "sessions_held_unread")).toMatchObject([{ token: "one" }]);
    await expect(page.getByTestId("conversation")).toHaveCount(0);
  });
}

test("the row menu opens in the middle under its row, and over it at the foot", async ({ page }) => {
  const sessions = Array.from({ length: 30 }, (_, at) => session(`s${at}`, `Session ${at}`, { unread: false }));
  await open(page, { inAccount: true, relay: { state: "connected" }, machines: [machine(STUDIO, "studio")], sessions });
  const rows = page.getByTestId("session-row");
  for (const size of [{ width: 412, height: 915 }, { width: 740, height: 360 }]) {
    await page.setViewportSize(size);
    await page.evaluate(() => scrollTo(0, 0));
    const seen: string[] = [];
    for (let at = 0; at < await rows.count(); at++) {
      const row = (await rows.nth(at).boundingBox())!;
      if (row.y + row.height > size.height) break;
      await rows.nth(at).dispatchEvent("contextmenu");
      const menu = (await page.getByTestId("session-menu").boundingBox())!;
      expect(Math.abs(menu.x + menu.width / 2 - size.width / 2)).toBeLessThanOrEqual(1);
      expect(menu.y).toBeGreaterThanOrEqual(0);
      expect(menu.y + menu.height).toBeLessThanOrEqual(size.height);
      const under = Math.abs(menu.y - (row.y + row.height + 4)) <= 1;
      const over = Math.abs(menu.y + menu.height + 4 - row.y) <= 1;
      // On its side there may be room neither under nor over a row.
      if (size.height > 500) expect(under || over).toBe(true);
      seen.push(under ? "under" : over ? "over" : "between");
      await shoot(page, `row-menu-${size.width}-${at}`);
      await page.keyboard.press("Escape");
      await expect(page.getByTestId("session-menu")).toHaveCount(0);
    }
    if (size.height > 500) {
      expect(seen[0]).toBe("under");
      expect(seen.at(-1)).toBe("over");
    }
  }
});

test("long press opens only a cover, movement cancels it, and Back dismisses it", async ({ page }) => {
  await open(page, { inAccount: true, relay: { state: "connected" }, machines: [machine(STUDIO, "studio")], sessions: [session("one", "First")] });
  const row = rowNamed(page, "First");
  await row.dispatchEvent("pointerdown", { clientX: 100, clientY: 200 });
  await row.dispatchEvent("pointermove", { clientX: 100, clientY: 220 });
  await page.clock.runFor(500);
  await expect(page.getByTestId("session-menu")).toHaveCount(0);
  await row.dispatchEvent("pointerdown", { clientX: 100, clientY: 200 });
  await page.clock.runFor(500);
  await row.dispatchEvent("pointerup");
  await row.dispatchEvent("click");
  await expect(page.getByTestId("session-menu")).toBeVisible();
  await expect(page.getByTestId("conversation")).toHaveCount(0);
  await page.goBack();
  await expect(page.getByTestId("session-menu")).toHaveCount(0);
  await expect(row).toBeVisible();
});

for (const method of ["sessions_held_read", "sessions_held_unread", "integrated_interrupt"] as const) {
  test(`row ${method} completed while locking stays done after unlock`, { tag: "@state" }, async ({ page }) => {
    await page.clock.install({ time: NOW });
    const unread = method === "sessions_held_read";
    await installFakePhone(page, {
      sessions: { inAccount: true, relay: { state: "connected" }, machines: [machine(STUDIO, "studio")], sessions: [session("one", "First", { unread, running: true, run: "run-2" })] },
      conversations: { one: { snapshot: relaySnapshot(), history: relayHistory(), lockAfter: method } },
    });
    await page.goto("/");
    await rowNamed(page, "First").focus();
    await page.keyboard.press("Shift+F10");
    await page.getByTestId(method === "integrated_interrupt" ? "menu-stop" : "mark-unread").click();
    await expect(page.getByTestId("sessions")).toHaveCount(0);
    await tellGate(page, { state: "open", ask: false });
    await expect(rowNamed(page, "First")).toBeVisible();
    await expect(page.getByTestId("session-menu")).toHaveCount(0);
    expect((await heard(page)).calls.filter((call) => call.method === method)).toMatchObject([{ machine: STUDIO, token: "one", params: { run: "run-2" } }]);
    const row = rowNamed(page, "First");
    await row.focus();
    await page.keyboard.press("Shift+F10");
    if (method !== "integrated_interrupt") await expect(page.getByTestId("mark-unread")).toHaveText(unread ? "Mark as unread" : "Mark as read");
  });
}

test("a row says its status to a screen reader, which can open its menu without a long press", async ({ page }) => {
  await open(page, { inAccount: true, relay: { state: "connected" }, machines: [machine(STUDIO, "studio")], sessions: [session("one", "First", { waits: "question", waitsFor: "Choose a destination", projectName: "Project" })] });
  const row = rowNamed(page, "First");
  await expect(row).toHaveAccessibleDescription(/Project.*Choose a destination/);
  const menu = page.getByRole("button", { name: "Session menu for First", exact: true });
  expect((await box(menu)).width, "out of sight until a key reaches it").toBeLessThanOrEqual(1);
  await row.focus();
  // Safari's Tab stops at fields alone, and at every control with Option.
  await page.keyboard.press(onIphone(page) ? "Alt+Tab" : "Tab");
  await expect(menu).toBeFocused();
  expect((await box(menu)).width).toBe(40);
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("session-menu")).toBeVisible();
});

test("an unheard computer is looking and then offline", { tag: "@state" }, async ({ page }) => {
  const list = mockupList();
  list.machines = [machine(STUDIO, "studio", { state: "looking", follows: "away" })];
  list.sessions = [];
  await open(page, list);
  await expect(page.getByTestId("away-card")).toHaveCount(0);
  await expect(page.getByText(/No sessions yet/)).toHaveCount(0);
  await expect(page.getByTestId("sessions-loading")).toBeVisible();
  await page.clock.fastForward(12000);
  await expect(page.getByText("Looking for studio…", { exact: true })).toBeVisible();
  list.machines[0].state = "offline";
  await setSessions(page, list);
  await expect(page.getByText("Studio is offline.", { exact: false })).toBeVisible();
  await expect(page.getByText("doesn't let other machines open it", { exact: false })).toHaveCount(0);
});

test("returning while the first list is pending hides the host timeout", { tag: "@state" }, async ({ page }) => {
  const list = mockupList();
  list.sessions = [];
  list.machines = [machine(STUDIO, "studio", { follows: "connecting" })];
  await open(page, list);
  const visibility = (value: string) => page.evaluate(value => {
    Object.defineProperty(document, "visibilityState", { configurable: true, value });
    document.dispatchEvent(new Event("visibilitychange"));
  }, value);
  await visibility("hidden");
  await page.clock.fastForward(200000);
  await visibility("visible");
  await expect(page.getByTestId("away-card")).toHaveCount(0);
  await expect(page.getByTestId("sessions-loading")).toBeVisible();
  await page.clock.fastForward(12000);
  await expect(page.getByTestId("away-card")).toContainText("studio is online but isn’t answering.");
});

for (const resume of ["visibility", "unlock"]) {
  test(`recovery restarts on ${resume} even after a minute away`, { tag: "@state" }, async ({ page }) => {
    const list = mockupList();
    list.machines = [machine(STUDIO, "studio")];
    list.sessions = [session("one", "Live title")];
    await open(page, list);
    const visibility = (value: string) => page.evaluate(value => {
      Object.defineProperty(document, "visibilityState", { configurable: true, value });
      document.dispatchEvent(new Event("visibilitychange"));
    }, value);
    if (resume === "visibility") await visibility("hidden");
    await setSessions(page, { ...list, machines: [machine(STUDIO, "studio", { state: "offline", follows: "away" })], relay: { state: "waiting" }, sessions: [] });
    if (resume === "unlock") await tellGate(page, { state: "locked", ask: false });
    await page.clock.fastForward(60000);
    if (resume === "visibility") await visibility("visible");
    else await tellGate(page, { state: "open", ask: false });
    await expect(page.getByTestId("sessions")).toBeVisible();
    await page.clock.fastForward(10000);
    await expect(page.getByTestId("relay-line")).toHaveCount(0);
    await expect(rowNamed(page, "Live title")).toHaveCSS("opacity", "1");
    await page.clock.fastForward(2000);
    await expect(page.getByTestId("relay-line").locator("p")).toHaveText("Can't reach your machines.");
  });
}

test("cold discovery keeps nested rows and chips quiet", { tag: "@state" }, async ({ page }) => {
  const list = mockupList();
  list.machines = [machine(STUDIO, "studio", { state: "looking", follows: "away" })];
  list.sessions = [session("one", "Parent", { held: false }), session("two", "Nested", { starter: "one", held: false, running: true })];
  await open(page, list);
  await page.getByTestId("sub-sessions-fold").click();
  await expect(rowNamed(page, "Nested")).toHaveCSS("opacity", "1");
  await expect(page.getByTestId("machine-chip").locator(".away")).toHaveCount(0);
  await page.clock.fastForward(12000);
  await expect(rowNamed(page, "Nested")).toHaveCSS("opacity", "0.62");
  await expect(page.getByTestId("machine-chip").locator(".away")).toBeVisible();
});

test("online opening reports an unanswered request only after grace", { tag: "@state" }, async ({ page }) => {
  const list = mockupList();
  list.sessions = [];
  list.machines = [machine(STUDIO, "studio", { follows: "connecting" })];
  await open(page, list);
  await expect(page.getByTestId("away-card")).toHaveCount(0);
  await expect(page.getByText(/No sessions yet/)).toHaveCount(0);
  await page.clock.fastForward(12000);
  await expect(page.getByTestId("away-card")).toContainText("studio is online but isn’t answering.");
  await expect(page.getByTestId("away-try")).toBeVisible();
});

test("an empty list and an empty search stay put through a drop", { tag: "@state" }, async ({ page }) => {
  const list = mockupList();
  list.sessions = [];
  list.machines = [machine(STUDIO, "studio")];
  await open(page, list);
  const empty = page.getByTestId("sessions-empty");
  await expect(empty).toContainText("No sessions yet");
  await setSessions(page, { ...list, machines: [], relay: { state: "waiting" } });
  await expect(empty).toContainText("No sessions yet");
  await page.getByTestId("sessions-search").fill("missing");
  await setSessions(page, { ...list, machines: [machine(STUDIO, "studio", { state: "looking", follows: "away" })] });
  await expect(empty).toHaveText("No session or project holds that.");
  await expect(page.getByTestId("sessions-loading")).toHaveCount(0);
});

test("a search during first discovery shows its empty result", { tag: "@state" }, async ({ page }) => {
  const list = mockupList();
  list.sessions = [];
  list.machines = [machine(STUDIO, "studio", { state: "looking", follows: "away" })];
  await open(page, list);
  await expect(page.getByTestId("sessions-loading")).toBeVisible();
  await page.getByTestId("sessions-search").fill("missing");
  await expect(page.getByTestId("sessions-empty")).toHaveText("No session or project holds that.");
});

test("an offline card and dimmed row survive unlock", { tag: "@state" }, async ({ page }) => {
  const list = mockupList();
  list.machines = [machine(STUDIO, "studio")];
  list.sessions = [session("one", "Saved")];
  await open(page, list);
  await setSessions(page, { ...list, machines: [machine(STUDIO, "studio", { state: "offline", follows: "away" })], sessions: [session("one", "Saved", { held: false })] });
  await page.clock.fastForward(12000);
  const card = page.getByTestId("away-card");
  await expect(card).toContainText("studio is offline");
  await tellGate(page, { state: "locked", ask: false });
  await expect(page.getByTestId("sessions")).toHaveCount(0);
  await tellGate(page, { state: "open", ask: false });
  await expect(card).toContainText("studio is offline");
  await expect(rowNamed(page, "Saved")).toHaveCSS("opacity", "0.62");
});

test("an online computer with two projects gets one quiet retry line after grace", async ({ page }) => {
  const list = mockupList();
  list.machines = [machine(STUDIO, "studio")];
  list.sessions = [session("one", "First"), session("two", "Second", { project: "/second", projectName: "Second project" })];
  await open(page, list);
  const first = rowNamed(page, "First");
  const before = await box(first);
  await setSessions(page, { ...list, machines: [machine(STUDIO, "studio", { follows: "connecting" })],
    sessions: list.sessions.map(row => ({ ...row, held: false })) });
  const line = page.getByTestId("away-card");
  await page.clock.fastForward(8000);
  await expect(line).toHaveCount(0);
  await expect(first).toHaveCSS("opacity", "1");
  expect((await box(first)).y).toBe(before.y);
  await page.clock.fastForward(4000);
  await expect(line).toHaveCount(1);
  await expect(line).toContainText("studio is online but isn’t answering.");
  expect((await box(line)).height).toBeLessThanOrEqual(40);
  await line.getByTestId("away-try").click();
  await expect.poll(async () => (await heard(page)).tried).toBe(1);
  await setSessions(page, list);
  await expect(line).toHaveCount(0);
});

test("project folds survive news, search and restart and keep the away card reachable", async ({ page }) => {
  const list = mockupList();
  list.machines = [machine(STUDIO, "Studio", { state: "asleep", follows: "away" })];
  list.sessions = ["recipes", "website"].map(name => session(name, name + " work", {
    project: "/" + name, projectName: name, held: false, live: false,
  }));
  await open(page, list);
  const first = project(page, "recipes");
  const second = project(page, "website");
  const button = first.getByTestId("project-fold");
  await expect(first.getByTestId("away-card")).toBeVisible();
  expect((await box(button)).height).toBeGreaterThanOrEqual(48);
  await button.click({ position: { x: 4, y: 22 } });
  await expect(second.getByTestId("away-card")).toBeVisible();
  await expect(button).toHaveAccessibleName(/Away, last known at rest/);
  await setSessions(page, { ...list, sessions: list.sessions.map(s => ({ ...s, running: true })) });
  await expect(button).toHaveAccessibleName(/Away, last known active/);
  await expect(first.getByTestId("project-dot")).toHaveAttribute("data-dot", "away");
  await expect(first.getByTestId("project-dot")).toHaveCSS("animation-name", "none");
  await expect(first.getByTestId("session-row")).toHaveCount(0);
  const search = page.getByTestId("sessions-search");
  await search.fill("recipes work");
  await expect(first.getByTestId("session-row")).toBeVisible();
  await search.clear();
  await expect(button).toHaveAttribute("aria-expanded", "false");
  await page.reload();
  await expect(button).toHaveAttribute("aria-expanded", "false");
  await shoot(page, "projects-restored");
  await page.getByTestId("view-button").click();
  await page.getByTestId("collapse-all").click();
  await expect(page.getByTestId("session-row")).toHaveCount(0);
  await expect(page.getByTestId("away-card")).toHaveCount(0);
  await expect(page.getByTestId("machine-chip")).toHaveAccessibleName(/Studio, away/);
  await shoot(page, "projects-away");
  await page.getByTestId("view-button").click();
  await page.getByTestId("open-all").click();
  await expect(page.getByTestId("session-row")).toHaveCount(2);
  await expect(first.getByTestId("away-card")).toBeVisible();
});

for (const scheme of ["light", "dark"] as const) {
  for (const look of ["modern", "terminal"]) {
    test(`folded summaries and nested rails with long names, ${look} ${scheme}`, async ({ page }) => {
      await page.setViewportSize({ width: 360, height: 800 });
      await page.emulateMedia({ colorScheme: scheme });
      await page.clock.install({ time: NOW });
      const list = mockupList();
      list.machines = [machine(STUDIO, "Studio workstation for the release team")];
      const website = { project: "/website", projectName: "Website redesign and accessibility review" };
      list.sessions = [
        session("main", "Main build", { projectName: "Recipes" }),
        session("review", "Review the new dialog", { projectName: "Recipes", starter: "main", running: true }),
        session("check", "Check keyboard navigation", { projectName: "Recipes", starter: "review", running: true }),
        session("web", "Change the landing page", website),
        session("asking", "Ask about layout", { ...website, starter: "web", waits: "permission", unread: true }),
        session("done", "Audit results", { ...website, starter: "asking", unread: true }),
      ];
      await installFakePhone(page, { sessions: list, appearance: { look: { look }, themes: [] } });
      await page.goto("/");
      await page.getByTestId("view-button").click();
      await page.getByTestId("view-group-project").click();
      const head = project(page, "Website").getByTestId("project-fold");
      await head.getByTestId("project-machine").click();
      await expect(head).toHaveAccessibleName(/2 sessions need you, 1 asking, 1 unread/);
      await expect(head.getByTestId("project-summary")).toHaveText("2");
      await expect(head.getByTestId("project-dot")).toHaveAttribute("data-dot", "permission");
      const recipes = project(page, "Recipes");
      const fold = recipes.getByTestId("project-fold");
      const arrow = await box(fold.locator(".chevron"));
      const dot = await box(recipes.getByTestId("session-dot").first());
      expect(Math.abs(arrow.x + arrow.width / 2 - dot.x - dot.width / 2)).toBeLessThan(1);
      expect((await box(fold.locator("b"))).x).toBe((await box(recipes.locator(".name").first())).x);
      await recipes.getByTestId("sub-sessions-fold").first().click();
      await recipes.getByTestId("sub-sessions-fold").nth(1).click();
      await fold.click();
      await expect(fold).toHaveAccessibleName(/2 working/);
      await shoot(page, `projects-${look}-${scheme}-folded`);
      await fold.click();
      await expect(rowNamed(page, "Check keyboard")).toBeVisible();
      await shoot(page, `projects-${look}-${scheme}-nested`);
      await page.addStyleTag({ content: "html { font-size: 200%; } body, .grp, .name, .machine-tag { font-size: 26px !important; }" });
      await expect(head.getByTestId("project-summary")).toBeVisible();
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(360);
      await shoot(page, `projects-${look}-${scheme}-large`);
    });
  }
}

for (const scheme of ["light", "dark"] as const) {
  test("sleeping card has a small visible retry and a full target " + scheme, async ({page}) => {
    const list = mockupList();
    list.machines = [machine(STUDIO, "Studio", { state: "asleep", follows: "away" })];
    list.sessions = ["recent", "older", "oldest"].map((name, i) => session(name, name, {
      project: "/" + name, projectName: name, held: false, live: false,
      lastTurn: NOW - i * 10 * 86400000, started: NOW - i * 10 * 86400000,
    }));
    await open(page, list, scheme);
    const retry = page.getByTestId("away-try");
    expect((await box(retry)).height).toBe(30);
    expect(await retry.evaluate(el => getComputedStyle(el, "::after").height)).toBe("48px");
    await shoot(page, "retry-" + scheme);
    await project(page, "recent").getByTestId("project-fold").click();
    await expect(page.getByTestId("inactive-fold")).toHaveText(/Inactive\s*2/);
    await expect(retry).toHaveCount(0);
    await shoot(page, "inactive-" + scheme);
    await setSessions(page, {...list, sessions:list.sessions.slice(1)});
    await expect(retry).toBeVisible();
    await project(page, "older").getByTestId("project-fold").click();
    await expect(project(page, "older")).toBeVisible();
    await expect(retry).toHaveCount(0);
    await shoot(page, "only-old-" + scheme);
  });
}

test("an unfamiliar request stays visible without guessing its kind", async ({ page }) => {
  const list = mockupList();
  const relay = list.sessions.find(s => s.token === "relay")!;
  relay.waits = "unknown";
  relay.waitsFor = null;
  await open(page, list);
  await expect(rowNamed(page, "Bound the relay's frame queue").locator("em.asks")).toHaveText("Needs you");
});
