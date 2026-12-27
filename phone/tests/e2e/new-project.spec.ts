import { expect, test, type Page } from "@playwright/test";
import { endStarts, heard, installFakePhone, moveInsets, setSessions, tellGate } from "./fake";
import { machine, STUDIO, LAB, NUC, session } from "../lists";
import type { Job } from "../../src/projects.svelte";

const host = machine(STUDIO, "attic-server", { phoneStart: true, phoneMakeProjects: true });
const other = machine(LAB, "harbor-mac", { phoneStart: true, phoneMakeProjects: true });
const list = { inAccount: true, relay: { state: "connected" as const }, machines: [host, other], sessions: [] };
const clone: Job = {
  at: Date.now() - 180000, id: "job", path: "/dev", project: "/dev/recipes", name: "recipes", state: "cloning", percent: 71,
  text: "Add a page for soups", url: "team/recipes", agent: "claude-code", token: null, kind: null,
  agents: [{ value: "claude-code", name: "Claude Code" }], signedOut: false,
};
const key = { state: "unknownKey", host: "git.harbor.example", port: 22, fingerprint: "SHA256:ExampleOnly", url: "git@git.harbor.example:team/invoices" };
const sample = session("garden", "Water less when it rains", { projectName: "garden-bot", machine: LAB, lastTurn: Date.now() - 240000 });

async function shot(page: Page, number: number) {
  const folder = process.env.CHORD_PHONE_SHOTS;
  if (!folder) return;
  await page.evaluate(() => document.fonts.ready);
  await page.screenshot({ scale: "css", path: `${folder}/${test.info().project.name}-${test.info().title.split(" ").slice(0, 2).join("-")}-${number}.png` });
}

for (const look of ["modern", "terminal"]) for (const appearance of ["light", "dark"]) {
  const style = { look: { look, appearance }, themes: [] };
  test(`${look} ${appearance} an unused ready job shows just the project row`, async ({ page }) => {
    await page.setViewportSize({ width: 360, height: 520 });
    const ready: Job = { ...clone, state: "ready", agent: null, text: null, percent: 100 };
    await installFakePhone(page, { sessions: { ...list, machines: [{ ...host, projectJobs: [ready] }, other] }, appearance: style });
    await page.goto("/");
    const project = page.getByTestId("project").filter({ hasText: ready.name });
    await expect(project).toBeVisible();
    await expect(project.getByRole("button")).toHaveCount(0);
    await expect(page.getByTestId("project-job")).toHaveCount(0);
    await shot(page, 28);
  });

  test(`${look} ${appearance} create, choose a place and recover the draft`, async ({ page }) => {
    await page.setViewportSize({ width: 360, height: 520 });
    await installFakePhone(page, { sessions: list, appearance: style, noProjects: true, projectReplies: {
      target: [{ state: "free" }, { state: "free" }, { state: "error", kind: "taken" },
        { state: "project", project: "/dev/inbox-rules" }],
    } });
    await page.goto("/");
    const by = (id: string) => page.getByTestId(id);
    await by("new-session-button").click();
    await expect(by("pick-Project")).toContainText("Choose");
    await shot(page, 1);
    await by("pick-Project").click();
    await page.getByRole("option", { name: /New project/ }).click();
    const name = by("project-name");
    const make = by("make-project");
    await name.fill("tide-table");
    await expect(make).toBeEnabled();
    await shot(page, 4);
    await by("project-place").click();
    await expect(by("project-places")).toBeVisible();
    await shot(page, 5);
    await page.getByRole("option", { name: /work/ }).click();
    await expect(by("project-place")).toContainText("~/work");
    await expect(make).toBeEnabled();
    await name.fill("backups");
    await expect(page.getByRole("alert")).toContainText("already a folder");
    await expect(make).toBeDisabled();
    await shot(page, 6);
    await name.fill("inbox-rules");
    await expect(make).toHaveText("Use inbox-rules");
    await shot(page, 7);
    await name.fill("tide-table");
    await setSessions(page, { ...list, machines: [{ ...host, state: "offline", follows: "away" }] });
    await expect(make).toBeDisabled();
    await expect(page.getByRole("alert")).toContainText("Nothing was made");
    await shot(page, 23);
    await setSessions(page, list);
    await tellGate(page, { state: "locked", ask: false });
    await expect(name).toBeHidden();
    await tellGate(page, { state: "open", ask: false });
    await expect(name).toHaveValue("tide-table");
    await expect(by("project-place")).toContainText("~/work");
    await name.focus();
    await moveInsets(page, { top: 24, left: 0, right: 0, bottom: 12, keyboard: 220 });
    await expect.poll(() => make.evaluate(n => n.getBoundingClientRect().bottom)).toBeLessThanOrEqual(300);
    await moveInsets(page, { top: 24, left: 0, right: 0, bottom: 12, keyboard: 0 });
    await make.click();
    await expect(by("pick-Project")).toContainText("tide-table");
    await by("new-message").fill("Make a page that shows today’s tides for a harbor I choose.");
    await shot(page, 8);
    expect((await heard(page)).calls.find(c => c.params.op === "make")?.params).toMatchObject({ name: "tide-table", path: "/work" });
  });

  test(`${look} ${appearance} check a repository, confirm each trust and cancel`, async ({ page }) => {
    await page.setViewportSize({ width: 360, height: 560 });
    await installFakePhone(page, { sessions: list, appearance: style, projectReplies: {
      check: ["hold", { state: "error", kind: "refused", message: "Permission denied" },
        { ...key, published: false }, { ...key, published: null }, { state: "readable", url: key.url }],
    } });
    await page.goto("/");
    const by = (id: string) => page.getByTestId(id);
    await by("new-session-button").click();
    await expect(by("pick-Project")).toContainText("shop");
    await by("pick-Project").click();
    const cloneOption = page.getByRole("option", { name: /Clone a repository/ });
    await expect(cloneOption).toBeInViewport({ ratio: .99 });
    await shot(page, 2);
    await cloneOption.click();
    const invoices = by("known-repository").filter({ hasText: "invoices" });
    await expect(invoices).toBeVisible();
    await shot(page, 9);
    await by("repo-address").fill("team/lighthouse");
    await expect(by("check-repository")).toContainText("github.com/team/lighthouse");
    await shot(page, 10);
    await by("repo-address").fill("");
    await invoices.click();
    await expect(page.getByRole("status")).toContainText("Checking");
    await shot(page, 11);
    await expect.poll(async () => (await heard(page)).calls.some(c => c.params.op === "check")).toBe(true);
    await endStarts(page);
    await expect(page.getByText("What Git said")).toBeVisible();
    await shot(page, 13);
    await page.getByText("What Git said").click();
    await expect(page.getByText("Permission denied")).toBeVisible();
    await page.getByRole("button", { name: "Try again" }).click();
    await expect(page.getByText(/Someone may be in between/)).toBeVisible();
    await expect(by("trust-key")).toHaveCount(0);
    await shot(page, 15);
    await page.getByText("Back", { exact: true }).click();
    await invoices.click();
    await expect(by("trust-key")).toBeVisible();
    await shot(page, 14);
    await by("trust-key").click();
    await expect(by("make-project")).toBeEnabled();
    await shot(page, 12);
    await by("make-project").click();
    await expect(by("clone-progress")).toContainText("64%");
    await by("new-message").fill("Add a page for soups");
    await shot(page, 16);
    await by("start-session").click();
    await expect(by("trust-project-accept")).toBeVisible();
    await shot(page, 17);
    await page.getByText("Not now").click();
    expect((await heard(page)).calls.some(c => c.params.op === "start")).toBe(false);
    await by("start-session").click();
    await by("trust-project-accept").click();
    await expect(by("project-job")).toContainText("Starts when the clone is done");
    await shot(page, 18);
    await by("clone-progress").click();
    await expect(by("cancel-clone")).toBeVisible();
    await shot(page, 19);
    await by("cancel-clone-choice").click();
    await expect(by("new-message")).toHaveValue("Add a page for soups");
    const calls = (await heard(page)).calls.filter(c => c.method === "phone_project");
    expect(calls.filter(c => c.params.op === "trustKey")).toHaveLength(1);
    expect(calls.find(c => c.params.op === "start")?.params).toMatchObject({ trust: true, id: calls.find(c => c.params.op === "clone")?.params.id });
  });

  test(`${look} ${appearance} sleeping and failed clone, retry with fresh trust`, async ({ page }) => {
    await page.setViewportSize({ width: 360, height: 560 });
    const running = { ...list, machines: [{ ...host, projectJobs: [clone] }, other], sessions: [sample] };
    await installFakePhone(page, { sessions: running, appearance: style });
    await page.goto("/");
    await expect(page.getByTestId("clone-progress")).toContainText("71%");
    await setSessions(page, { ...running, machines: [{ ...host, state: "asleep", follows: "away" }, other] });
    await expect(page.getByTestId("clone-progress")).toContainText("when last seen");
    await shot(page, 24);
    await setSessions(page, { ...running, machines: [{ ...host, projectJobs: [{ ...clone, state: "failed", kind: "unreachable" }] }, other] });
    await expect(page.getByTestId("project-job")).toContainText("Your message is kept.");
    await expect(page.getByTestId("project-job")).toContainText("attic-server lost its connection to github.com.");
    await shot(page, 20);
    await page.getByTestId("project-job").getByText("Try again").click();
    await expect(page.getByTestId("new-message")).toHaveValue(clone.text!);
    await page.getByTestId("start-session").click();
    await expect(page.getByTestId("trust-project")).toBeVisible();
    expect((await heard(page)).calls.find(c => c.params.op === "clone")?.params.id).not.toBe(clone.id);
  });

  test(`${look} ${appearance} retry a failed start in the existing folder`, async ({ page }) => {
    await page.setViewportSize({ width: 360, height: 560 });
    const failed: Job = { ...clone, at: Date.now() - 180000, percent: 100, state: "failed", kind: "startFailed" };
    await page.clock.setFixedTime(failed.at + 180000);
    await installFakePhone(page, { appearance: style, sessions: { ...list, machines: [{ ...host, projectJobs: [failed] }] } });
    await page.goto("/");
    const row = page.getByTestId("project-job");
    await expect(row.locator("time")).toHaveText("3m");
    await expect(row).toContainText("Try again in the same folder.");
    await shot(page, 25);
    await row.getByText("Try again", { exact: true }).click();
    await expect(row).toContainText("Starting…");
    await expect(row).toContainText(failed.text!);
    expect((await heard(page)).calls.filter(c => c.method === "phone_project").map(c => c.params)).toEqual([
      { op: "start", id: failed.id, agent: failed.agent, text: failed.text, trust: true },
    ]);
  });

  test(`${look} ${appearance} the fourth clone keeps its name and explains the limit`, async ({ page }) => {
    await page.setViewportSize({ width: 360, height: 560 });
    const jobs = [1, 2, 3].map(n => ({ ...clone, id: "job" + n, project: "/dev/repo" + n, name: "repo" + n }));
    const ready: Job = { ...clone, id: "ready", state: "ready", percent: 100, text: null, agent: null };
    await installFakePhone(page, { appearance: style, sessions: { ...list, machines: [{ ...host, projectJobs: [...jobs, ready] }] } });
    await page.goto("/");
    await page.getByTestId("new-session-button").click();
    await expect(page.getByTestId("pick-Project")).toContainText("recipes");
    await page.getByTestId("pick-Project").click();
    await expect(page.getByRole("option", { name: "recipes" })).toHaveCount(1);
    await shot(page, 26);
    await page.getByRole("option", { name: /Clone a repository/ }).click();
    await page.getByTestId("repo-address").fill("team/tides");
    await page.getByTestId("check-repository").click();
    await page.getByTestId("make-project").click();
    await expect(page.getByRole("alert")).toContainText("three clones");
    await expect(page.getByTestId("project-name")).toHaveValue("tides");
    await expect(page.getByTestId("make-project")).toBeEnabled();
    await shot(page, 27);
  });

  test(`${look} ${appearance} older and unavailable computers`, async ({ page }) => {
    await page.setViewportSize({ width: 360, height: 520 });
    await installFakePhone(page, { appearance: style, sessions: { ...list, machines: [
      { ...host, phoneMakeProjects: false }, { ...other, state: "offline", follows: "away" },
      machine(NUC, "juniper", { state: "closed", follows: "away" }),
    ] } });
    await page.goto("/");
    await page.getByTestId("new-session-button").click();
    await page.getByTestId("pick-On").click();
    await expect(page.getByRole("option", { name: /closed/ })).toBeDisabled();
    await shot(page, 21);
    await page.goBack();
    await page.getByTestId("pick-Project").click();
    await expect(page.getByRole("option", { name: /New project.*Update/ })).toBeDisabled();
    await expect(page.getByRole("option", { name: /empty$/ })).toBeEnabled();
    await shot(page, 22);
  });
}

test("the offline demo keeps the project name through Back and starts in a new folder", async ({ page }) => {
  await installFakePhone(page);
  await page.goto("/");
  await page.getByTestId("try-demo").click();
  await page.getByTestId("new-session-button").click();
  const open = async () => {
    await page.getByTestId("pick-Project").click();
    await page.getByRole("option", { name: /New project/ }).click();
  };
  await open();
  const name = page.getByTestId("project-name");
  await name.fill("tide-table");
  await page.getByTestId("back").click();
  await open();
  await expect(name).toHaveValue("tide-table");
  await page.getByTestId("make-project").click();
  await expect(page.getByTestId("pick-Project")).toContainText("tide-table");
  await page.getByTestId("new-message").fill("Which ports have tides?");
  await page.getByTestId("start-session").click();
  await expect(page.getByTestId("conversation-card")).toContainText("Which ports have tides?");
});

test("remove saves the failed clone message in New session", async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 560 });
  await installFakePhone(page, { sessions: { ...list, machines: [{ ...host,
    projectJobs: [{ ...clone, kind: "interrupted", state: "failed" }] }] } });
  await page.goto("/");
  const fold = page.getByTestId("project-fold");
  await fold.click();
  await expect(page.getByTestId("project-job")).toBeHidden();
  await fold.click();
  const remove = page.getByRole("button", { name: "Remove", exact: true });
  await expect(remove).toBeVisible();
  expect((await remove.boundingBox())!.height).toBeGreaterThanOrEqual(30);
  await shot(page, 20);
  await remove.click();
  await expect(page.getByTestId("project-job")).toHaveCount(0);
  await page.getByTestId("new-session-button").click();
  await expect(page.getByTestId("new-message")).toHaveValue(clone.text!);
});

test("an existing target selects its path and agent without making another folder", async ({ page }) => {
  await installFakePhone(page, { sessions: list, projectReplies: { target: [{ state: "project", project: "/empty" }] } });
  await page.goto("/");
  await page.getByTestId("new-session-button").click();
  await page.getByTestId("pick-Project").click();
  await page.getByRole("option", { name: /New project/ }).click();
  await page.getByTestId("project-name").fill("empty");
  await page.getByRole("button", { name: "Use empty" }).click();
  await expect(page.getByTestId("pick-Project")).toContainText("empty");
  await expect(page.getByTestId("pick-Agent")).toContainText("Codex");
  expect((await heard(page)).calls.some(c => c.params.op === "make")).toBe(false);
});

test("the completed demo clone opens the first message from session history once", async ({ page }) => {
  await installFakePhone(page);
  await page.goto("/");
  await page.getByTestId("try-demo").click();
  await page.getByTestId("new-session-button").click();
  await page.getByTestId("pick-Project").click();
  await page.getByRole("option", { name: /Clone a repository/ }).click();
  await page.getByTestId("repo-address").fill("forge.example:team/tides.git");
  await page.getByTestId("check-repository").click();
  await page.getByTestId("make-project").click();
  await expect(page.getByTestId("pick-Project")).toContainText("tides");
  await page.getByTestId("new-message").fill("List the ports");
  await expect(page.getByTestId("start-session")).toHaveText("Start on Sample computer", { timeout: 24000 });
  await page.getByTestId("start-session").click();
  await page.getByTestId("trust-project-accept").click();
  await expect(page.getByTestId("conversation-card").getByText("List the ports", { exact: true })).toHaveCount(1);
});
