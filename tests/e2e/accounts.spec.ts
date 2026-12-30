import { expect, test, type Page } from "@playwright/test";
import { NO_WORKFLOW, PROJECT, SETTINGS_FILE, installFakeCore, paletteChoice, startNew, startWith, openEarlier } from "./fake";

const MOD = "ControlOrMeta";
const AGENT = "section[data-pane='agent']";

const file = (page: Page) =>
  page.evaluate(
    (key) => JSON.parse(localStorage.getItem(key) ?? "null"),
    SETTINGS_FILE,
  );

const spawns = (page: Page) =>
  page.evaluate(
    () =>
      (window as unknown as { __spawns?: Record<string, unknown>[] }).__spawns ??
      [],
  );

const WORK = {
  list: { Work: { directories: { "claude-code": "~/.claude-work" } } },
  everywhere: null,
  overrides: { [PROJECT]: "Work" },
};

test.describe("accounts on the Harnesses tab", () => {
  test.beforeEach(async ({ page }) => {
    await installFakeCore(page, { open: [PROJECT] });
    await page.goto("/");
    await expect(page.locator(AGENT)).toBeVisible();
    await page.keyboard.press(`${MOD}+,`);
    await page.getByTestId("settings-tab-harnesses").click();
  });

  test("offers Default only when the harness cannot use another home", async ({page}) => {
    await page.getByTestId("account-add-open").click();
    await expect(page.getByTestId("account-own-login")).toHaveText("Default login only");
  });

  test("adds only a chosen separate login and removes the account with confirmation", async ({page}) => {
    await page.getByTestId("account-add-open").click();
    await page.getByTestId("account-name").fill("Lab");
    await expect(page.getByTestId("account-add")).toBeDisabled();
    await page.getByTestId("account-claude-login").selectOption("separate");
    await expect(page.getByTestId("account-claude-dir")).toHaveValue("~/.claude-lab");
    await page.getByTestId("account-add").click();
    await expect(page.getByTestId("account-form")).toHaveCount(0);
    expect((await file(page)).accounts.list.Lab).toEqual({directories:{"claude-code":"~/.claude-lab"},own:["codex"]});
    await page.locator('[data-testid="account-everywhere-option"][data-account="Lab"]').click();
    await expect.poll(async () => (await file(page)).accounts.everywhere).toBe("Lab");
    await page.getByTestId("account-edit").click();
    await page.getByTestId("account-remove").click();
    await expect(page.getByTestId("account-remove-confirm")).toBeVisible();
    await page.getByTestId("account-remove-confirm-button").click();
    await expect(page.getByTestId("account-row")).toHaveCount(1);
    expect((await file(page)).accounts.everywhere).toBeNull();
  });

  test("validates names and confirms discarding changed fields", async ({page}) => {
    await page.getByTestId("account-add-open").click();
    await page.getByTestId("account-claude-login").selectOption("separate");
    await page.getByTestId("account-name").fill("default");
    await page.getByTestId("account-add").click();
    await expect(page.getByTestId("account-problem")).toContainText("no account can be called that");
    await page.getByTestId("account-cancel").click();
    await page.getByRole("button", {name:"Discard",exact:true}).click();
    await expect(page.getByTestId("account-form")).toHaveCount(0);
  });

  test("gives a project an account of its own", async ({ page }) => {
    await page.getByTestId("account-add-open").click();
    await page.getByTestId("account-name").fill("Work");
    await page.getByTestId("account-claude-login").selectOption("separate");
    await page.getByTestId("account-add").click();
    await page.getByTestId("account-overrides").click();
    const row = page.locator(
      `[data-testid="account-project-row"][data-project="${PROJECT}"]`,
    );
    await row
      .locator('[data-testid="account-project-option"][data-account="Work"]')
      .click();
    await expect
      .poll(async () => (await file(page)).accounts.overrides)
      .toEqual({ [PROJECT]: "Work" });
    await expect(page.getByTestId("account-overrides")).toHaveText(/By project\s*1/);
    await row.getByTestId("account-project-default").click();
    await expect.poll(async () => (await file(page)).accounts.overrides).toEqual({});
  });
});

test.describe("starting a session under an account", () => {
  test.beforeEach(async ({ page }) => {
    await installFakeCore(page, {
      open: [PROJECT],
      settings: { accounts: WORK },
    });
    await page.goto("/");
    await expect(page.locator(AGENT)).toBeVisible();
  });

  test("marks the project, starts under its account, and lets one session go another way", async ({
    page,
  }) => {
    await expect(page.getByTestId("project-account")).toHaveText("Work");

    // The project's + asks in the palette, with the project's account as
    // the default. It starts on that account, and the agent's directory
    // reaches the spawn.
    await page.getByTestId("project-new-session").click();
    await expect(page.locator("[data-testid='palette-row'][data-kind='ready'] [data-testid='palette-detail']")).toHaveText(
      "Work account · Claude Code · in a terminal · Work login",
    );
    await startNew(page);
    await expect.poll(() => spawns(page)).toHaveLength(1);
    expect((await spawns(page))[0].agent).toBe("claude-code");
    expect((await spawns(page))[0].configDir).toBe("~/.claude-work");
    await expect(page.getByTestId("account-readout")).toHaveText("login: Work");

    // Switched under Change, for this one session only.
    await page.getByTestId("project-new-session").click();
    await startWith(page, "Default", "Claude Code");
    await expect.poll(() => spawns(page)).toHaveLength(2);
    expect((await spawns(page))[1].configDir).toBeUndefined();
    await expect(page.getByTestId("account-readout")).toHaveText("login: Default");
    await page.getByTestId("project-new-session").click();
    await expect(page.locator("[data-testid='palette-row'][data-kind='ready'] [data-testid='palette-detail']")).toHaveText(
      "Work account · Claude Code · in a terminal · Work login",
    );
  });

  test("walks the accounts with the arrows", async ({ page }) => {
    await page.getByTestId("project-new-session").click();
    await page.keyboard.press("ArrowDown");
    await page.keyboard.press("Enter");
    await expect(paletteChoice(page, "Work")).toHaveAttribute("aria-selected", "true");
    await page.keyboard.press("ArrowUp");
    await expect(paletteChoice(page, "Default")).toHaveAttribute("aria-selected", "true");
    await page.keyboard.press("ArrowDown");
    await expect(paletteChoice(page, "Work")).toHaveAttribute("aria-selected", "true");
    await page.keyboard.press("Enter");
    await page.keyboard.press("Enter");
    await expect.poll(() => spawns(page)).toHaveLength(1);
    expect((await spawns(page))[0].configDir).toBe("~/.claude-work");
  });
});

test.describe("a past session under another account", () => {
  test("an earlier conversation of a finished start opens as a session of its own", async ({ page }) => {
    const ids = ["starter", "first", "done"];
    await installFakeCore(page, {
      open: [PROJECT],
      settings: { accounts: { ...WORK, overrides: {} } },
      transcripts: ids.map((id) => ({
        id, title: id, modified: Math.floor(Date.now() / 1000), size: 100, configDir: "~/.claude-work",
      })),
    });
    await page.addInitScript(({ project, ids }) => {
      localStorage.setItem("chord.mine", JSON.stringify({ [project]: ids }));
      localStorage.setItem("chord.tokens", JSON.stringify({ starter: { project, token: "tok-starter" } }));
      localStorage.setItem("chord.wentOn", JSON.stringify({ ended: "first" }));
      localStorage.setItem("chord.started", JSON.stringify({
        "tok-starter": ["ended", "done"].map((id) => ({
          id, project, left: id, name: id, agent: "claude-code", account: "Work", worktree: null,
        })),
      }));
    }, { project: PROJECT, ids });
    await page.goto("/");
    await openEarlier(page);
    const past = page.getByTestId("past-session");
    await expect(past).toHaveCount(1);
    await expect(past).toContainText("starter");
    await expect(past.getByTestId("past-account")).toHaveText("login: Work");
    await past.click();
    await expect(page.getByTestId("session-row")).toBeVisible();
    await expect(page.getByTestId("earlier-fold")).toHaveText("Earlier · 1");
    await expect(past).toHaveCount(0);
    await page.getByTestId("finished-fold").click();
    const earlier = page.getByTestId("finished-session");
    await expect(earlier).toHaveCount(2);
    await earlier.filter({ hasText: "first" }).click();
    const rows = page.getByTestId("session-row");
    await expect(rows).toHaveCount(2);
    await expect(rows.filter({ hasText: "first" })).toBeVisible();
    await expect(page.getByTestId("started-session")).toHaveCount(0);
    await expect(past).toHaveCount(0);
  });

  test("is listed under its project, and resumes under that account", async ({
    page,
  }) => {
    // The project runs on the agents' own directory; the session ran
    // under Work, so Work's directory is where its transcript is.
    await installFakeCore(page, {
      open: [PROJECT],
      settings: { accounts: { ...WORK, overrides: {} } },
      transcripts: [
        {
          id: "work-1",
          modified: Math.floor(Date.now() / 1000) - 60,
          size: 100,
          title: "under work",
          configDir: "~/.claude-work",
        },
      ],
    });
    await page.addInitScript(
      ({ project }) => {
        localStorage.setItem("chord.mine", JSON.stringify({ [project]: ["work-1"] }));
      },
      { project: PROJECT },
    );
    await page.goto("/");
    await expect(page.locator(AGENT)).toBeVisible();

    await openEarlier(page);
    const past = page.getByTestId("past-session");
    await expect(past).toHaveCount(1);
    await expect(past).toContainText("under work");
    await expect(past.getByTestId("past-account")).toHaveText("login: Work");

    await past.click();
    await expect.poll(() => spawns(page)).toHaveLength(1);
    expect((await spawns(page))[0].session).toBe("work-1");
    expect((await spawns(page))[0].configDir).toBe("~/.claude-work");
    await expect(page.getByTestId("account-readout")).toHaveText("login: Work");
  });
});

test.describe("a new session from the palette with accounts", () => {
  const COMMANDS = `${MOD}+Shift+P`;
  const chosen = (page: Page) =>
    page.locator("[data-testid='palette-row'][aria-selected='true']");

  test.beforeEach(async ({ page }) => {
    // No workflows, so the account is the last question.
    await installFakeCore(page, { open: [PROJECT], settings: { accounts: WORK, ...NO_WORKFLOW } });
    await page.goto("/");
    await expect(page.locator(AGENT)).toBeVisible();
    await page.keyboard.press(COMMANDS);
    await page.keyboard.type("new session in");
    await page.keyboard.press("Enter");
  });

  test("offers the project's own account first, and asks for the account under Change", async ({
    page,
  }) => {
    await expect(page.getByTestId("palette-chip")).toHaveText(["New session", "demo"]);
    await expect(chosen(page)).toContainText("New session");
    await expect(chosen(page).getByTestId("palette-detail")).toHaveText("Work account · Claude Code · in a terminal · Work login");
    await expect(page.getByTestId("palette-row")).toHaveText([/New session/, /Change/, /As/]);

    await page.keyboard.press("ArrowDown");
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("palette-field")).toHaveAttribute(
      "placeholder",
      "Under which account",
    );
    await expect(page.getByTestId("palette-group")).toHaveCount(0);
    await expect(page.getByTestId("palette-row")).toHaveText([/Default/, /Work/]);
    await expect(chosen(page)).toContainText("Work");
    await expect(chosen(page)).toContainText("this project's");

    await page.keyboard.press("Enter");
    await expect(page.getByTestId("palette-field")).toHaveAttribute("placeholder", "How should it run");
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("palette")).toHaveCount(0);
    await expect.poll(() => spawns(page)).toHaveLength(1);
    expect((await spawns(page))[0].configDir).toBe("~/.claude-work");
    await expect(page.getByTestId("account-readout")).toHaveText("login: Work");
  });

  test("starts on the project's account when Enter is pressed on New session", async ({ page }) => {
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("palette")).toHaveCount(0);
    await expect.poll(() => spawns(page)).toHaveLength(1);
    expect((await spawns(page))[0].configDir).toBe("~/.claude-work");
  });

  test("steps back to the commands, as the one project is not asked", async ({ page }) => {
    await page.keyboard.press("Backspace");
    await expect(page.getByTestId("palette")).toHaveAttribute("data-mode", "commands");
  });

  test("starts under another account when the cursor is moved", async ({ page }) => {
    await page.keyboard.press("ArrowDown");
    await page.keyboard.press("Enter");
    await page.keyboard.press("ArrowUp");
    await expect(chosen(page)).toContainText("Default");
    await page.keyboard.press("Enter");
    await page.keyboard.press("Enter");
    await expect.poll(() => spawns(page)).toHaveLength(1);
    expect((await spawns(page))[0].configDir).toBeUndefined();
    await expect(page.getByTestId("account-readout")).toHaveText("login: Default");

    // The project names Work, so the next one starts under Work again.
    await page.keyboard.press(COMMANDS);
    await page.keyboard.type("new session in");
    await page.keyboard.press("Enter");
    await expect(chosen(page).getByTestId("palette-detail")).toHaveText("Work account · Claude Code · in a terminal · Work login");
  });
});

test.describe("typing on a new session's line with accounts named", () => {
  test("finds the agent typed and starts it under the project's account", async ({ page }) => {
    await installFakeCore(page, {
      open: [PROJECT],
      agents: ["claude-code", "codex"],
      settings: { accounts: WORK, ...NO_WORKFLOW },
    });
    await page.goto("/");
    await expect(page.locator(AGENT)).toBeVisible();
    await page.keyboard.press(`${MOD}+Shift+P`);
    await page.keyboard.type("new session in");
    await page.keyboard.press("Enter");
    await page.keyboard.type("cod");
    await expect(page.getByTestId("palette-row").first()).toContainText("Codex");
    await expect(page.getByTestId("palette-row").first()).toHaveAttribute("aria-selected", "true");
    await expect(page.getByTestId("palette-group").first()).toHaveText("How it runs");
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("palette")).toHaveCount(0);
    await expect.poll(() => spawns(page)).toHaveLength(1);
    expect((await spawns(page))[0].agent).toBe("codex");
    await expect(page.getByTestId("account-readout")).toHaveText("login: Default");
  });

  test("offers in the footer only what Enter does on what is typed", async ({ page }) => {
    await installFakeCore(page, {
      open: [PROJECT],
      agents: ["claude-code", "codex"],
      settings: { accounts: WORK, ...NO_WORKFLOW },
    });
    await page.goto("/");
    await expect(page.locator(AGENT)).toBeVisible();
    await page.keyboard.press(`${MOD}+Shift+P`);
    await page.keyboard.type("new session in");
    await page.keyboard.press("Enter");
    const field = page.getByTestId("palette-field");
    const hints = page.getByTestId("palette-hints");
    await expect(field).toHaveAttribute("placeholder", "Enter starts it, or type to change");
    await expect(hints).toContainText("start");
    await page.keyboard.type("cod");
    await expect(field).toHaveAttribute("placeholder", "");
    await expect(hints).toContainText("start");
    await expect(hints).not.toContainText("choose");
    // Nothing matches, so Enter has nothing to do and the footer offers it
    // for nothing.
    await page.keyboard.type("zzz");
    await expect(page.getByText("Nothing matches.")).toBeVisible();
    await expect(hints).not.toContainText("choose");
    await expect(hints).not.toContainText("start");
    await expect(hints).toContainText("back");
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("palette")).toBeVisible();
    expect(await spawns(page)).toHaveLength(0);
  });
});

test.describe("a new session in a project that names no account", () => {
  const COMMANDS = `${MOD}+Shift+P`;
  const chosen = (page: Page) =>
    page.locator("[data-testid='palette-row'][aria-selected='true']");
  const newSession = async (page: Page) => {
    await page.keyboard.press(COMMANDS);
    await page.keyboard.type("new session in");
    await page.keyboard.press("Enter");
  };

  test("starts under the account picked there last", async ({ page }) => {
    await installFakeCore(page, {
      open: [PROJECT],
      settings: { accounts: { ...WORK, everywhere: "Work", overrides: {} }, ...NO_WORKFLOW },
    });
    await page.goto("/");
    await expect(page.locator(AGENT)).toBeVisible();
    await newSession(page);
    await expect(chosen(page).getByTestId("palette-detail")).toHaveText("Work account · Claude Code · in a terminal · Work login");
    await page.keyboard.press("ArrowDown");
    await page.keyboard.press("Enter");
    await page.keyboard.press("ArrowUp");
    await expect(chosen(page)).toContainText("Default");
    await page.keyboard.press("Enter");
    await page.keyboard.press("Enter");
    await expect.poll(() => spawns(page)).toHaveLength(1);

    await newSession(page);
    await expect(chosen(page).getByTestId("palette-detail")).toHaveText("Default account · Claude Code · in a terminal · Default login");
    await page.keyboard.press("Enter");
    await expect.poll(() => spawns(page)).toHaveLength(2);
    expect((await spawns(page))[1].configDir).toBeUndefined();
  });
});

/** A call on the start tool, as the core delivers one. */
async function startCall(
  page: Page,
  id: string,
  args: Record<string, unknown>,
  session: string | null,
) {
  await page.evaluate(
    ({ id, args, session, project }) =>
      (
        window as unknown as { __conductRequest: (call: unknown) => void }
      ).__conductRequest({
        id,
        tool: "start",
        arguments: args,
        cwd: project,
        session,
      }),
    { id, args, session, project: PROJECT },
  );
}

/** What a call was answered with, once it has been. */
const answerTo = (page: Page, id: string) =>
  page.evaluate(
    (id) =>
      (
        window as unknown as {
          __conductAnswers?: { id: string; content: string | null; error: string | null }[];
        }
      ).__conductAnswers?.find((answer) => answer.id === id) ?? null,
    id,
  );

test.describe("a session started by a session under another account", () => {
  test("runs under the starting session's account, not the project's", async ({ page }) => {
    // The project runs under the agents' own, and there is an account to
    // start a session under instead.
    const OTHER = "/home/ada/dev/other";
    await installFakeCore(page, {
      open: [PROJECT, OTHER],
      settings: { accounts: { ...WORK, overrides: {} } },
    });
    await page.goto("/");
    await expect(page.locator(AGENT)).toBeVisible();
    await expect(page.getByTestId("project-account")).toHaveCount(0);

    // The user's own session, started under Work from the palette.
    await page.keyboard.press(`${MOD}+Shift+P`);
    await page.keyboard.type("new session in");
    await page.keyboard.press("Enter");
    await page.keyboard.press("ArrowDown");
    await page.keyboard.press("Enter");
    await page.keyboard.press("ArrowDown");
    await expect(
      page.locator("[data-testid='palette-row'][aria-selected='true']"),
    ).toContainText("Work");
    await page.keyboard.press("Enter");
    await page.keyboard.press("Enter");
    await expect.poll(() => spawns(page)).toHaveLength(1);
    expect((await spawns(page))[0].configDir).toBe("~/.claude-work");
    await expect(page.getByTestId("account-readout")).toHaveText("login: Work");

    // That session starts another in the project beside its own and names
    // no account.
    await startCall(page, "c-1", { project: OTHER, prompt: "Fix the flaky test" }, "session-1");
    // The question says the account, since it is not the project's own.
    const ask = page.getByTestId("conduct-ask");
    await expect(ask).toBeVisible();
    await expect(ask.getByTestId("conduct-account")).toHaveText(
      "Under the Work account, not the project's own.",
    );
    await ask.getByTestId("conduct-allow").hover();
    await expect(ask).toContainText("under the Work account without asking again.");
    await ask.getByTestId("conduct-allow").click();
    await expect(ask).toHaveCount(0);

    // The new session's agent is pointed at the same account's directory,
    // and the caller is told the account too.
    await expect.poll(() => spawns(page)).toHaveLength(2);
    expect((await spawns(page))[1].prompt).toContain("Fix the flaky test");
    expect((await spawns(page))[1].configDir).toBe("~/.claude-work");
    await expect
      .poll(async () => (await answerTo(page, "c-1"))?.content ?? null)
      .toContain(`in ${OTHER}, under the Work account.`);

    // Its row, under the session that started it, says the account too.
    await expect(page.getByTestId("started-account")).toHaveText("login: Work");
  });

  test("names the project's account to an unnamed agent, one session at a time", async ({ page }) => {
    await installFakeCore(page, { open: [PROJECT], settings: { accounts: WORK } });
    await page.goto("/");
    await expect(page.locator(AGENT)).toBeVisible();

    // A call that names no session is from an agent the workbench cannot
    // name: the question says so, and offers no standing answer.
    await startCall(page, "c-1", { project: PROJECT, prompt: "Fix the flaky test" }, null);
    const ask = page.getByTestId("conduct-ask");
    await expect(ask).toContainText("An unnamed agent wants to start a session");
    await expect(ask.getByTestId("conduct-outside")).toContainText(
      "does not say which session it is: an agent run outside Chord, or a session that left its name out.",
    );
    await expect(ask.getByTestId("conduct-allow")).toHaveCount(0);
    await expect(ask.getByTestId("conduct-account")).toHaveText(
      "Under the project's account, Work.",
    );
    await page.getByTestId("conduct-once").click();
    await expect.poll(() => spawns(page)).toHaveLength(1);
    expect((await spawns(page))[0].configDir).toBe("~/.claude-work");
    await expect
      .poll(async () => (await answerTo(page, "c-1"))?.content ?? null)
      .toContain(`in ${PROJECT}, under the project's account, Work.`);
  });
});

test.describe("a started session's row", () => {
  test.beforeEach(async ({ page }) => {
    // Rows that fade in are measured where they end up.
    await page.emulateMedia({ reducedMotion: "reduce" });
    const LEAD = "/home/ada/dev/lead";
    await installFakeCore(page, {
      open: [PROJECT, LEAD],
      settings: { accounts: { ...WORK, overrides: {} } },
    });
    // Give the login and model room on the row measured below.
    await page.addInitScript(() => localStorage.setItem("chord.layout", JSON.stringify({ sessions: 420 })));
    await page.goto("/");
    await expect(page.locator(AGENT)).toBeVisible();
    // A session of a second project's own, under the account that project
    // follows: session-1.
    await page.locator(`[data-row="project:${LEAD}"]`).getByTestId("project-new-session").click();
    await startNew(page);
    await expect(page.getByTestId("status-bar")).toHaveAttribute("data-state", "running");
  });

  test("names its account after its name when it is not the project's", async ({ page }) => {
    const start = async (id: string, name: string, account?: string) => {
      await startCall(
        page,
        id,
        { project: PROJECT, prompt: "Go", name, agent: "claude-code", model: "sonnet", ...(account ? { account } : {}) },
        "session-1",
      );
      const allow = page.getByTestId("conduct-allow");
      await expect(allow).toBeVisible();
      await allow.click();
      await expect.poll(() => answerTo(page, id)).not.toBeNull();
    };
    await start("o-1", "Bump the client", "Work");
    await start("o-2", "Check the palette");

    const work = page.getByTestId("started-session").filter({ hasText: "Bump the client" });
    const own = page.getByTestId("started-session").filter({ hasText: "Check the palette" });
    await expect(work.getByTestId("started-account")).toHaveText("login: Work");
    await expect(work.getByTestId("started-account")).toBeVisible();
    // The project's own account goes unsaid.
    await expect(own).toBeVisible();
    await expect(own.getByTestId("started-account")).toHaveCount(0);

    // On the row's one line, after the name and before the model, in the
    // quiet ink the model has.
    const name = (await work.locator(".label").boundingBox())!;
    const tag = (await work.getByTestId("started-account").boundingBox())!;
    const model = (await work.getByTestId("started-model").boundingBox())!;
    expect(tag.x).toBeGreaterThanOrEqual(name.x + name.width - 1);
    expect(model.x).toBeGreaterThanOrEqual(tag.x + tag.width - 1);
    expect(Math.abs(tag.y + tag.height / 2 - (name.y + name.height / 2))).toBeLessThan(3);
    const ink = (testid: string) =>
      work.getByTestId(testid).evaluate((el) => getComputedStyle(el).color);
    expect(await ink("started-account")).toBe(await ink("started-model"));
  });
});

test("refuses an explicit account without the chosen harness", async ({ page }) => {
  await installFakeCore(page, {
    open: [PROJECT], agents: ["claude-code", "codex"],
    settings: { accounts: WORK, ...NO_WORKFLOW },
  });
  await page.goto("/");
  await page.getByTestId("project-new-session").click();
  await startWith(page, "Work", "Codex");
  await expect(page.getByText("The account Work has no Codex directory. Choose Default for Codex.", { exact: true })).toBeVisible();
  expect(await spawns(page)).toHaveLength(0);
});
