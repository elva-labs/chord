import { expect, test, type Page } from "@playwright/test";
import { endStarts, heard, installFakePhone, setSessions, type FakePhone } from "./fake";
import { machine, STUDIO, LAB, session } from "../lists";
import type { Job } from "../../src/projects.svelte";

const host = machine(STUDIO, "attic-server", { phoneStart: true, phoneMakeProjects: true });
const other = machine(LAB, "harbor-mac", { phoneStart: true, phoneMakeProjects: true });
const clone: Job = { at: Date.now(), id: "job", path: "/dev", project: "/dev/recipes", name: "recipes",
  state: "cloning", percent: 71, text: null, url: "team/recipes", agent: null, token: null, kind: null,
  agents: [{ value: "claude-code", name: "Claude Code" }], signedOut: false };
const queued = { ...clone, text: "Add soup", agent: "claude-code" };
const stopped: Job = { ...queued, state: "failed", percent: 0, kind: "unreachable" };
const ready: Job = { ...clone, state: "ready", percent: 100, url: null };
const list = (...jobs: Job[]) => ({ inAccount: true, relay: { state: "connected" as const },
  machines: [{ ...host, projectJobs: jobs }, other], sessions: [] });
const by = (page: Page, id: string) => page.getByTestId(id);
async function open(page: Page, jobs: Job[], options: FakePhone = {}) {
  await installFakePhone(page, { sessions: list(...jobs), ...options });
  await page.goto("/");
  await expect(by(page, "new-session-button")).toBeVisible();
}
async function cancel(page: Page) {
  await by(page, "clone-progress").click();
  await by(page, "cancel-clone-choice").click();
}
async function editor(page: Page, clone = false) {
  await by(page, "new-session-button").click();
  await by(page, "pick-Project").click();
  await page.getByRole("option", { name: clone ? /Clone a repository/ : /New project/ }).click();
}

test("a lost start belongs only to the original clone", async ({ page }) => {
  await open(page, [clone], { projectReplies: { start: ["lose"] } });
  await by(page, "resume-project").click();
  await by(page, "new-message").fill(queued.text);
  await by(page, "start-session").click();
  await by(page, "trust-project-accept").click();
  await expect(page.getByRole("alert")).toContainText("connection closed");
  await page.goBack();
  await setSessions(page, list(stopped));
  await page.getByText("Try again", { exact: true }).click();
  await expect(by(page, "new-message")).toHaveValue(queued.text);
  await by(page, "start-session").click();
  await expect(by(page, "trust-project")).toBeVisible();
  await by(page, "trust-project-accept").click();
  await expect(by(page, "project-job")).toContainText(queued.text);
  const calls = (await heard(page)).calls.map(c => c.params);
  expect(calls.filter(p => p.op === "start").map(p => p.id)).toEqual([clone.id, calls.find(p => p.op === "clone")?.id]);
});

test("a late make cannot select a project on another computer", async ({ page }) => {
  await open(page, [], { sessions: { ...list(), machines: [host, { ...other, projectJobs: [clone] }] },
    projectReplies: { make: ["hold", { ...ready, id: "made", name: "alpha", project: "/dev/alpha" }] } });
  await editor(page);
  await by(page, "project-name").fill("alpha");
  await by(page, "make-project").click();
  await expect.poll(async () => (await heard(page)).calls.some(c => c.params.op === "make")).toBe(true);
  await page.goBack();
  await expect(by(page, "new-session")).toBeVisible();
  await page.goBack();
  await by(page, "resume-project").click();
  await expect(by(page, "pick-On")).toContainText("harbor");
  await endStarts(page);
  await expect(by(page, "pick-Project")).toBeEnabled();
  await expect(by(page, "pick-Project")).toContainText("recipes");
});

test("Remove leaves a stopped message available during another start", async ({ page }) => {
  await open(page, [stopped], { holdNew: true });
  await by(page, "new-session-button").click();
  await by(page, "new-message").fill("Shop");
  await by(page, "start-session").click();
  await expect.poll(async () => (await heard(page)).calls.some(c => c.method === "phone_start")).toBe(true);
  await page.goBack();
  await page.getByText("Remove", { exact: true }).click();
  await expect(by(page, "project-job").getByRole("alert")).toBeVisible();
  await endStarts(page);
  await expect(by(page, "project-job")).toContainText(queued.text);
  await page.getByText("Remove", { exact: true }).click();
  await expect(by(page, "project-job")).toHaveCount(0);
  await by(page, "new-session-button").click();
  await expect(by(page, "new-message")).toHaveValue(queued.text);
});

test("a clone finishing before cancellation leaves no draft", async ({ page }) => {
  await open(page, [queued], { projectReplies: { cancel: [{ state: "error", kind: "conflict" }] } });
  await cancel(page);
  await expect(page.getByRole("alert")).toBeVisible();
  await setSessions(page, list());
  await by(page, "new-session-button").click();
  await expect(by(page, "new-message")).toHaveValue("");
});

test("repeated cancellation leaves another computer’s draft alone", async ({ page }) => {
  await open(page, [queued], { projectReplies: { cancel: ["drop", "drop"] } });
  await by(page, "new-session-button").click();
  await by(page, "pick-On").click();
  await page.getByRole("option", { name: /harbor/ }).click();
  await by(page, "new-message").fill("Shop");
  await page.goBack();
  for (let i = 1; i <= 2; i++) {
    await cancel(page);
    await expect.poll(async () => (await heard(page)).calls.filter(c => c.params.op === "cancel").length).toBe(i);
    await expect(page.getByRole("alert")).toContainText("connection closed");
  }
  await cancel(page);
  await expect(by(page, "project-job")).toContainText("cancelled");
  await by(page, "new-session-button").click();
  await expect(by(page, "new-message")).toHaveValue("Shop");
  await expect(by(page, "pick-On")).toContainText("harbor");
});

for (const held of [false, true]) test("Back after cancellation returns to the list, held " + held, async ({ page }) => {
  await open(page, [queued], held ? { projectReplies: { cancel: ["hold", { ...queued, state: "cancelled" }] } } : {});
  await cancel(page);
  if (held) {
    await expect.poll(async () => (await heard(page)).calls.some(c => c.params.op === "cancel")).toBe(true);
    await endStarts(page);
  }
  await expect(by(page, "new-message")).toHaveValue(queued.text);
  await by(page, "back").click();
  await expect(by(page, "sessions")).toBeVisible();
});

test("an untouched editor follows the next filter", async ({ page }) => {
  await open(page, [], { noProjects: true });
  await editor(page);
  await expect(by(page, "project-name")).toBeVisible();
  await page.goBack();
  await expect(by(page, "new-session")).toBeVisible();
  await page.goBack();
  await page.getByRole("button", { name: /harbor-mac/ }).first().click();
  await by(page, "new-session-button").click();
  await expect(by(page, "pick-On")).toContainText("harbor");
});

test("a rejected retry explains the limit", async ({ page }) => {
  await open(page, [stopped], { projectReplies: { clone: [{ state: "error", kind: "tooMany" }] } });
  await page.getByText("Try again", { exact: true }).click();
  await expect(page.getByRole("alert")).toContainText("three clones");
});

test("changing place keeps the readable address", async ({ page }) => {
  await open(page, [], { projectReplies: { check: [{ state: "readable", url: "team/x" }, "hold"] } });
  await editor(page, true);
  await by(page, "repo-address").fill("team/x");
  await by(page, "check-repository").click();
  await by(page, "project-place").click();
  await page.getByRole("option", { name: /work/ }).click();
  await expect(by(page, "project-place")).toContainText("~/work");
  await expect(by(page, "make-project")).toBeEnabled();
  expect((await heard(page)).calls.filter(c => c.params.op === "check")).toHaveLength(1);
});

for (const name of ["clone", "make"]) test("a project may be named " + name, async ({ page }) => {
  await installFakePhone(page);
  await page.goto("/");
  await by(page, "try-demo").click();
  await editor(page);
  await by(page, "project-name").fill(name);
  await by(page, "make-project").click();
  await by(page, "pick-Project").click();
  await expect(page.getByRole("option", { name, exact: true })).toBeVisible();
});

test("a ready project already in use starts normally", async ({ page }) => {
  await open(page, [], { sessions: { ...list(ready), sessions: [session("s", "Desk", { project: ready.project, machine: STUDIO })] } });
  await expect(by(page, "resume-project")).toHaveCount(0);
  await by(page, "new-session-button").click();
  await by(page, "new-message").fill("Hello");
  await by(page, "start-session").click();
  await expect(page.getByRole("alert")).toContainText("folder trust");
});

test("a retired job falls back to the ordinary start", async ({ page }) => {
  await open(page, [ready], { projectReplies: { start: [{ state: "error", kind: "unknownJob" }] } });
  await by(page, "new-session-button").click();
  await by(page, "new-message").fill("Hello");
  await by(page, "start-session").click();
  await expect(page.getByRole("alert")).toContainText("folder trust");
});

test("a trust sheet cannot transfer to another job", async ({ page }) => {
  const second = { ...clone, id: "b", name: "second", project: "/dev/second" };
  await open(page, [clone, second]);
  await by(page, "resume-project").first().click();
  const gone = (await by(page, "pick-Project").textContent())!.includes("second") ? second : clone;
  const stay = gone === clone ? second : clone;
  await by(page, "new-message").fill("Hello");
  await by(page, "start-session").click();
  await expect(by(page, "trust-project")).toBeVisible();
  await setSessions(page, list({ ...gone, state: "failed", kind: "unreachable" }, stay));
  await expect(by(page, "trust-project")).toBeHidden();
  await by(page, "pick-Project").click();
  await page.getByRole("option", { name: stay.name }).click();
  await expect(by(page, "pick-Project")).toContainText(stay.name);
  await expect(by(page, "trust-project")).toBeHidden();
});

test("the stopped clone uses the computer’s place label", async ({ page }) => {
  await open(page, [stopped]);
  await expect(by(page, "project-job")).toContainText("Nothing is left in ~/dev.");
});

for (const published of [null, false]) test("key warning emphasizes the full sentence, published " + published, async ({ page }) => {
  await open(page, [], { textSize: 32, projectReplies: { check: [{ state: "unknownKey", host: "forge.example",
    port: 22, fingerprint: "SHA256:ExampleOnly", url: "git@forge.example:team/x", published }] } });
  await editor(page, true);
  await by(page, "repo-address").fill("git@forge.example:team/x");
  await by(page, "check-repository").click();
  const status = page.getByRole("status");
  await expect(status.locator("b")).toHaveText(published === false ? "This is not the key forge.example publishes." :
    "attic-server has never connected to forge.example over SSH.");
  await expect(status.locator("svg path")).toHaveAttribute("d", /M8 7.5/);
});

test("a folder with instructions asks for trust on Start", async ({ page }) => {
  await open(page, [ready], { projectReplies: { start: [{ state: "error", kind: "trustRequired" }] } });
  await by(page, "new-session-button").click();
  await by(page, "new-message").fill("Hello");
  await by(page, "start-session").click();
  await expect(by(page, "trust-project")).toBeVisible();
  await by(page, "trust-project-accept").click();
  await expect(by(page, "sessions")).toBeVisible();
  expect((await heard(page)).calls.filter(c => c.params.op === "start").map(c => c.params.trust)).toEqual([false, true]);
});

test("a stopped message survives a lost removal reply", async ({ page }) => {
  await open(page, [stopped], { projectReplies: { remove: ["lose"] } });
  await page.getByRole("button", { name: "Remove", exact: true }).click();
  await expect(by(page, "project-job")).toHaveCount(0);
  await by(page, "new-session-button").click();
  await expect(by(page, "new-message")).toHaveValue(queued.text);
});

test("retrying a folder start asks when the folder gained instructions", async ({ page }) => {
  const failed: Job = { ...ready, text: queued.text, agent: queued.agent, state: "failed", kind: "startFailed" };
  await open(page, [failed], { projectReplies: { start: [{ state: "error", kind: "trustRequired" }] } });
  await page.getByText("Try again", { exact: true }).click();
  await by(page, "trust-project-accept").click();
  await expect(by(page, "project-job")).toContainText("Starting");
  const calls = (await heard(page)).calls.filter(c => c.params.op === "start");
  expect(calls.map(c => [c.params.id, c.params.trust, c.params.text])).toEqual([
    [failed.id, false, queued.text], [failed.id, true, queued.text],
  ]);
});

test.describe("draft handoff", () => {
  const failed: Job = { ...clone, state: "failed", percent: 0, kind: "unreachable" };
  for (const action of ["Remove", "Try again"]) test(action + " keeps the unsent clone draft", async ({ page }) => {
    await open(page, [clone]);
    await by(page, "resume-project").click();
    await by(page, "new-message").fill("Soup");
    await setSessions(page, list(failed));
    await expect(by(page, "start-session")).toBeDisabled();
    await page.goBack();
    await page.getByText(action, { exact: true }).click();
    if (action === "Remove") {
      await expect(by(page, "project-job")).toHaveCount(0);
      await by(page, "new-session-button").click();
      await expect(by(page, "pick-Project")).toContainText("Choose");
    } else {
      await expect(by(page, "pick-Project")).toContainText("recipes");
      await expect(by(page, "start-session")).toBeEnabled();
    }
    await expect(by(page, "new-message")).toHaveValue("Soup");
  });

  for (const action of ["Remove", "Cancel", "Try again"]) test(action + " leaves another draft alone", async ({ page }) => {
    await open(page, [action === "Cancel" ? clone : failed]);
    await by(page, "new-session-button").click();
    await by(page, "new-message").fill("Shop");
    await page.goBack();
    if (action === "Cancel") await cancel(page);
    else await page.getByText(action, { exact: true }).click();
    if (action === "Try again") await expect(by(page, "clone-progress")).toBeVisible();
    else await expect(by(page, "project-job")).toHaveCount(0);
    await by(page, "new-session-button").click();
    await expect(by(page, "pick-Project")).toContainText("shop");
    await expect(by(page, "new-message")).toHaveValue("Shop");
  });

  test("clear an uncertain ordinary start before taking a message", async ({ page }) => {
    await open(page, [stopped], { lostStart: "tok" });
    await by(page, "new-session-button").click();
    await by(page, "new-message").fill("Shop");
    await by(page, "start-session").click();
    await expect(page.getByRole("alert")).toContainText("connection closed");
    await by(page, "new-message").fill("");
    await page.goBack();
    await page.getByText("Remove", { exact: true }).click();
    await expect(by(page, "project-job")).toHaveCount(0);
    await by(page, "new-session-button").click();
    await expect(by(page, "new-message")).toHaveValue(queued.text);
    await expect(page.getByRole("status")).toHaveCount(0);
  });

  test("late creation cannot replace a clone on the same machine", async ({ page }) => {
    const made = { ...ready, id: "made", name: "alpha", project: "/dev/alpha" };
    await open(page, [clone], { projectReplies: { make: ["hold", made] } });
    await editor(page);
    await by(page, "project-name").fill("alpha");
    await by(page, "make-project").click();
    await expect.poll(async () => (await heard(page)).calls.some(c => c.params.op === "make")).toBe(true);
    await page.goBack();
    await expect(by(page, "new-session")).toBeVisible();
    await page.goBack();
    await by(page, "resume-project").click();
    await by(page, "new-message").fill("Soup");
    await endStarts(page);
    await expect(by(page, "pick-Project")).toBeEnabled();
    await expect(by(page, "pick-Project")).toContainText("recipes");
    await expect(by(page, "new-message")).toHaveValue("Soup");
  });

  for (const restart of [false, true]) test("old then empty list after lost removal, restart " + restart, async ({ page, context }) => {
    await open(page, [stopped], { projectReplies: { remove: [restart ? "hold" : "drop"] } });
    await page.getByText("Remove", { exact: true }).click();
    if (restart) {
      await expect.poll(async () => (await heard(page)).calls.some(c => c.params.op === "remove")).toBe(true);
      const outgoing = (await heard(page)).outgoing!;
      expect(JSON.parse(outgoing).start.taking.job.text).toBe(queued.text);
      await page.close();
      page = await context.newPage();
      await open(page, [stopped], { outgoing });
    } else await expect(page.getByRole("alert")).toContainText("connection closed");
    await setSessions(page, list(stopped));
    await expect(by(page, "project-job")).toContainText(queued.text);
    await setSessions(page, { ...list(), sessions: [session("next", "Next list", { machine: STUDIO })] });
    await expect(page.getByText("Next list")).toBeVisible();
    await expect(by(page, "project-job")).toContainText(queued.text);
  });

  test("after empty cancellation plus defaults to the usual project", async ({ page }) => {
    await open(page, [clone]);
    await by(page, "resume-project").click();
    await page.goBack();
    await cancel(page);
    await expect(by(page, "project-job")).toHaveCount(0);
    await by(page, "new-session-button").click();
    await expect(by(page, "pick-Project")).toContainText("shop");
  });
});
