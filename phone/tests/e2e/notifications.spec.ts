import { readFileSync } from "node:fs";
import { test, expect, type Page } from "@playwright/test";
import { endStarts, installFakePhone, heard, setSessions, tellEvent, type FakePhone } from "./fake";
import { mockupList, session, STUDIO } from "../lists";
import { ASKS_TO_RUN, relaySnapshot, relayHistory } from "../conversations";

// The Android 11 job supplies the activity's actual pending id, the inbox
// destination and the two system states read back after blocking notices.
const device = process.env.CHORD_ANDROID_NOTICES
  ? JSON.parse(readFileSync(process.env.CHORD_ANDROID_NOTICES, "utf8"))
  : undefined;
const system = { services: true, enabled: true, blocked: [] };
async function settings(page: Page, on: boolean, options: FakePhone = {}) {
  await installFakePhone(page, {
    sessions: mockupList(),
    system,
    accountSettings: {
      name: null,
      login: null,
      picture: null,
      devices: [],
      notifications: {
        choices: { on, machines: [], projects: {} },
        projects: [{ host: STUDIO, name: "chord", ids: ["stable"] }],
      },
    },
    ...options,
  });
  await page.goto("/");
  await page.getByTestId("settings-button").click();
  await page.getByTestId("settings-notifications").click();
}
test("explanation precedes permission, Not now returns, choices survive Android refusal", async ({
  page,
}) => {
  await settings(page, false, { system: { ...system, enabled: false } });
  await expect(page.getByText("When a session needs you")).toBeVisible();
  await page.getByText("Not now").click();
  await page.getByTestId("settings-notifications").click();
  await expect(page.locator("body")).not.toHaveAttribute("data-prompt", "requested");
  await page.getByTestId("notification-enable").click();
  await expect(page.locator("body")).toHaveAttribute("data-prompt", "requested");
  await expect(page.getByTestId("notification-blocked")).toContainText("Notifications are off");
  await page.getByText("Open system settings").click();
  await expect(page.locator("body")).toHaveAttribute("data-channel", "");
  for (const name of ["Questions", "Permissions", "Finished turns"])
    await expect(page.getByRole("switch", { name })).toBeChecked();
});
test("channel links and retained project switches", async ({ page }) => {
  await settings(page, true, { system: { ...system, blocked: ["permission"] } });
  await expect(page.getByTestId("notification-blocked")).toContainText("Permissions are off");
  await page.getByText("Open system settings").click();
  await expect(page.locator("body")).toHaveAttribute("data-channel", "permission");
  const project = page.getByRole("switch", { name: "chord" });
  const host = page.getByRole("switch", { name: "studio" });
  await project.click();
  await host.click();
  await expect(project).toBeDisabled();
  await expect(project).toHaveCSS("opacity", "0.5");
  await host.click();
  await expect(project).toBeEnabled();
  await expect(project).not.toBeChecked();
  const kind = page.getByRole("switch", { name: "Questions" });
  await kind.click();
  await expect(kind).not.toBeChecked();
});
if (device) for (const [scope, label, channel] of [
  ["app", "Notifications", ""], ["channel", "Permissions", "permission"],
]) {
  test(`Android 11 settings for blocked ${scope}`, async ({ page }) => {
    // The test APK has no provider. Simulate its availability only.
    await settings(page, true, { system: { ...device[scope], problem: "" } });
    const warning = page.getByTestId("notification-blocked");
    await expect(warning).toBeVisible();
    await expect(warning).toContainText(`${label} are off`);
    await warning.getByRole("button").click();
    await expect(page.locator("body")).toHaveAttribute("data-channel", channel);
  });
}

test("old host only disables its own projects", async ({ page }) => {
  const sessions = mockupList();
  sessions.machines[0].notifications = false;
  await settings(page, true, { sessions });
  await expect(page.getByText("Update Chord on studio for notifications")).toBeVisible();
  await expect(page.getByRole("switch", { name: "chord" })).toBeDisabled();
  await expect(page.getByRole("switch", { name: "lab" })).toBeEnabled();
});
test("missing services", async ({ page }) => {
  await settings(page, false, { system: { ...system, services: false } });
  await expect(page.getByText("Google Play services missing")).toBeVisible();
});
test("account loses support", async ({ page }) => {
  await settings(page, true, { oldService: true });
  await expect(page.getByText("Notifications need a newer account service")).toBeVisible();
  await page.getByRole("button", { name: "Try again" }).click();
});
const target = {
  machine: STUDIO,
  token: "relay",
  request: "r1",
  title: "Relay",
  harness: "codex",
  project: "chord",
  name: "studio",
};
test("cold tap waits behind lock and opens the live permission above the list", async ({ page }) => {
  const sessions = mockupList();
  if (device) {
    sessions.machines[0].device = device.target.machine;
    for (const row of sessions.sessions) if (row.machine === STUDIO) row.machine = device.target.machine;
  }
  await installFakePhone(page, {
    sessions,
    tapped: device?.tapped,
    gate: "locked",
    unlocks: ["cancelled"],
    resolutions: [device?.target ?? target],
    conversations: {
      relay: {
        snapshot: { ...relaySnapshot(), state: "asking", requests: [ASKS_TO_RUN] },
        history: relayHistory(),
      },
    },
  });
  await page.goto("/");
  await expect(page.getByTestId("locked")).toBeVisible();
  await expect(page.getByText("studio")).toHaveCount(0);
  await page.getByTestId("unlock").click();
  await expect(page.getByTestId("conversation-ask")).toBeInViewport();
  await expect(page.getByTestId("choice-allow")).toBeEnabled();
  await expect(page.getByTestId("conversation-ask").locator(".ask-card")).toBeVisible();
  expect((await heard(page)).calls.some((c) => c.method === "integrated_answer")).toBe(false);
  await page.getByTestId("back").click();
  await expect(page.getByTestId("needs-you")).toContainText("Bound the relay");
});
test("details retry and expiry stay on list", async ({ page }) => {
  await installFakePhone(page, { sessions: mockupList(), resolutions: ["unavailable", "expired"] });
  await page.goto("/");
  const banner = page.getByTestId("notice-message");
  await expect(banner).toContainText("Notification details unavailable");
  await banner.getByRole("button", { name: "Try again" }).click();
  await expect(banner).toContainText("has expired");
});
for (const away of [true, false])
  test(away ? "away has no approvals" : "deleted goes back to list", async ({ page }) => {
    const sessions = mockupList();
    sessions.sessions = [];
    if (away) Object.assign(sessions.machines[0], { follows: "away", state: "offline" });
    await installFakePhone(page, { sessions, resolutions: [target] });
    await page.goto("/");
    if (away) {
      await expect(page.getByTestId("conversation-away")).toContainText("Opens when studio is back");
      await expect(page.getByText(/^chord · .* · Codex$/)).toBeVisible();
    }
    else await expect(page.getByTestId("notice-message")).toContainText("no longer on studio");
    await expect(page.getByTestId("conversation-ask")).toHaveCount(0);
  });

test("without an advertised capability Settings omits Notifications", async ({ page }) => {
  await installFakePhone(page, { sessions: mockupList() });
  await page.goto("/");
  await page.getByTestId("settings-button").click();
  await expect(page.getByTestId("settings-machines")).toContainText("No computers");
  await expect(page.getByTestId("settings-notifications")).toHaveCount(0);
});

for (const kind of ["permission", "question"] as const) {
  test(`a child ${kind} notification opens and answers in the asking session`, async ({ page }) => {
    const sessions = mockupList();
    sessions.machines[0].notifications = true;
    sessions.sessions.push(session("child", "Child", { starter: "relay", waits: kind, running: true }));
    const request = kind === "permission" ? ASKS_TO_RUN : {
      type: "questionAsked" as const, request: "r1", call: null, parent: null,
      questions: [{ question: "Continue?", header: null, multiple: false, secret: false, other: true,
        options: [{ label: "Yes", description: "Continue working" }] }],
    };
    await installFakePhone(page, {
      sessions,
      resolutions: [{ ...target, token: "child", title: "Child" }],
      conversations: {
        relay: {
          snapshot: { ...relaySnapshot(), run: "starter-run", state: "asking", requests: [ASKS_TO_RUN] },
          history: relayHistory(),
        },
        child: {
          snapshot: { ...relaySnapshot(), state: "asking", requests: [request] },
          history: relayHistory(),
        },
      },
    });
    await page.goto("/");
    await expect(page.getByTestId("conversation")).toHaveAttribute("data-token", "child");
    await expect(page.getByTestId("conversation-ask")).toBeInViewport();
    await expect.poll(async () => (await heard(page)).calls.find(c =>
      c.method === "conversation_shown" && c.params.request === "r1"
    )).toMatchObject({ machine: STUDIO, token: "child", params: { open: true, active: true } });
    if (kind === "permission") {
      await page.getByTestId("choice-allow").click();
    } else {
      await page.getByTestId("question-option").click();
      await page.getByTestId("question-send").click();
    }
    await expect(page.getByTestId("conversation-ask")).toHaveCount(0);
    const answers = (await heard(page)).calls.filter(c =>
      c.method === "integrated_answer" || c.method === "integrated_reply"
    );
    expect(answers).toMatchObject([{
      machine: STUDIO, token: "child",
      method: kind === "permission" ? "integrated_answer" : "integrated_reply",
      params: { request: "r1", run: "run-2", ...(kind === "permission" ? { choice: "allow" } : { answers: [["Yes"]] }) },
    }]);
  });
}

test("a stale tap does not select a different live request", async ({ page }) => {
  await installFakePhone(page, {
    sessions: mockupList(),
    resolutions: [{ ...target, request: "gone" }],
    conversations: {
      relay: {
        snapshot: { ...relaySnapshot(), state: "asking", requests: [ASKS_TO_RUN] },
        history: relayHistory(),
      },
    },
  });
  await page.goto("/");
  await expect(page.getByTestId("notice-message")).toContainText("has expired");
  await expect(page.getByTestId("conversation-ask")).toHaveCount(0);
});

test("an expired notification leaves the conversation with the list of steps open", async ({ page }) => {
  const { items } = relayHistory();
  const steps = ["Read", "Write", "Test"].map((text, i) => ({ text, status: i ? "pending" as const : "active" as const }));
  const history = { items: [...items, { at: items[items.length - 1].at + 1, event: { type: "plan" as const, call: null, parent: null, text: null, steps } }], cut: false };
  await installFakePhone(page, {
    sessions: mockupList(),
    resolutions: [{ ...target, request: "gone" }],
    histories: { [`${STUDIO}/relay`]: history },
    conversations: { relay: { snapshot: relaySnapshot(), history, holdSnapshot: true } },
  });
  await page.goto("/");
  await page.getByTestId("step-line").tap();
  await expect(page.getByTestId("step-list")).toBeVisible();
  await endStarts(page);
  await expect(page.getByTestId("notice-message")).toContainText("has expired");
  await expect(page.getByTestId("conversation")).toHaveCount(0);
  await expect(page.getByTestId("session-row").first()).toBeVisible();
});

test("turning off and opting in again preserves choices", async ({ page }) => {
  await settings(page, true);
  await page.getByRole("switch", { name: "Permissions" }).click();
  await page.getByTestId("notification-disable").click();
  await page.getByTestId("notification-enable").click();
  await expect(page.getByRole("switch", { name: "Permissions" })).not.toBeChecked();
});

test("a build without Firebase explains the limitation without offering a retry", async ({ page }) => {
  await settings(page, true, { system: { ...system, problem: "noFcm" } });
  await expect(page.getByRole("heading", { name: "This build of Chord cannot receive notifications" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Try again" })).toHaveCount(0);
  await expect(page.getByTestId("notification-enable")).toHaveCount(0);
});

for (const problem of ["unsupported", "older"] as const) {
  test(`registration reports ${problem} without asking for permission`, async ({ page }) => {
    await settings(page, false, { system: { ...system, enabled: false, problem } });
    const text = problem === "older" ? "Notifications need a newer account service" :
      "This service cannot send notifications to this phone";
    await expect(page.getByRole("heading", { name: text })).toBeVisible();
    await expect(page.getByTestId("notification-enable")).toHaveCount(0);
    await page.getByRole("button", { name: "Try again" }).click();
    await expect(page.locator("body")).toHaveAttribute("data-retry-notices", "requested");
    await expect(page.locator("body")).not.toHaveAttribute("data-prompt", "requested");
  });
}

test("Android refusal is visible on the Settings row", async ({ page }) => {
  await settings(page, true, { system: { ...system, enabled: false } });
  await page.goBack();
  await expect(page.getByTestId("settings-notifications")).toContainText("Off in Android");
});

test("a notice waits for connection and only protects the original turn", async ({ page }) => {
  await page.addInitScript(() => {
    const animate = Element.prototype.animate;
    Element.prototype.animate = function (frames, options) {
      if (this.matches(".ask-card")) {
        document.body.dataset.flashes = String(Number(document.body.dataset.flashes ?? 0) + 1);
      }
      return animate.call(this, frames, options);
    };
  });
  const sessions = mockupList();
  const row = sessions.sessions.find(s => s.token === "relay")!;
  row.unread = true;
  await installFakePhone(page, {
    sessions: { ...sessions, relay: { state: "connecting" } },
    resolutions: [target],
    conversations: { relay: {
      snapshot: { ...relaySnapshot(), state: "asking", requests: [ASKS_TO_RUN] },
      history: relayHistory(),
    } },
  });
  await page.goto("/");
  await expect(page.getByTestId("conversation-reading")).toBeVisible();
  await expect(page.getByTestId("conversation-away")).toHaveCount(0);
  await setSessions(page, sessions);
  await expect(page.getByTestId("choice-allow")).toBeEnabled();
  const reads = async () => (await heard(page)).calls.filter(c => c.method === "sessions_held_read");
  expect(await reads()).toHaveLength(0);
  await page.getByTestId("choice-allow").click();
  await expect.poll(async () => (await heard(page)).calls.some(c => c.method === "integrated_answer")).toBe(true);
  await setSessions(page, { ...sessions, relay: { state: "connecting" } });
  await expect(page.getByTestId("conversation-card")).toBeVisible();
  row.held = false;
  await setSessions(page, sessions);
  await expect(page.getByTestId("conversation-card")).toBeVisible();
  row.held = true;
  row.lastTurn = (row.lastTurn ?? 0) + 1;
  await setSessions(page, sessions);
  await expect.poll(reads).toHaveLength(1);
  await expect(page.locator("body")).toHaveAttribute("data-flashes", "1");
});

for (const hide of [false, true])
  test(hide ? "the phone closes reports in the background" : "the visible permission and the turn after it are reported in front", async ({ page }) => {
    const sessions = mockupList();
    sessions.machines[0].notifications = true;
    await installFakePhone(page, {
      sessions,
      resolutions: [target],
      conversations: { relay: {
        snapshot: { ...relaySnapshot(), state: "asking", requests: [ASKS_TO_RUN] },
        history: relayHistory(),
      } },
    });
    const visibility = (value: string) => page.evaluate(value => {
      Object.defineProperty(document, "visibilityState", { configurable: true, value });
      document.dispatchEvent(new Event("visibilitychange"));
    }, value);
    const last = async () => (await heard(page)).calls.filter(c => c.method === "conversation_shown").at(-1)?.params;
    await page.goto("/");
    await expect(page.getByTestId("conversation-ask")).toBeInViewport();
    await expect.poll(last).toEqual({ open: true, active: true, request: "r1", finished: false, run: "run-2" });
    await page.getByTestId("choice-allow").click();
    await expect(page.getByTestId("conversation-ask")).toHaveCount(0);
    if (hide) {
      await visibility("hidden");
      await expect.poll(last).toEqual({ open: false });
    }
    await tellEvent(page, { type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: null, usage: null });
    await tellEvent(page, { type: "state", state: "idle" });
    if (hide) await visibility("visible");
    await expect(page.getByTestId("conversation-card")).toBeVisible();
    await expect.poll(last).toEqual({ open: true, active: true, request: null, finished: true, run: "run-2" });
    await page.getByTestId("back").click();
    await expect(page.getByTestId("conversation")).toHaveCount(0);
    await expect.poll(last).toEqual({ open: false });
  });

test("a channel for messages not sent that Android blocks is named, without a switch of its own", async ({ page }) => {
  await settings(page, true, { system: { ...system, blocked: ["message"] } });
  await expect(page.getByTestId("notification-blocked")).toContainText("Messages not sent are off");
  await page.getByText("Open system settings").click();
  await expect(page.locator("body")).toHaveAttribute("data-channel", "message");
  await expect(page.getByRole("switch", { name: "Messages not sent" })).toHaveCount(0);
});

for (const away of [false, true])
  test(`a notice of a message not sent opens its conversation at it${away ? ", also while the computer is away" : ""}`, async ({ page }) => {
    const ids = Array.from({ length: 8 }, (_, at) => `${at + 1}`.repeat(8) + "-1111-4111-8111-111111111111");
    const unsent = ids.map((id, at) => ({
      id, at: Date.now() - 73 * 3_600_000, text: `Message ${at + 1}\n\nwith a second line\n\nand a third`, images: [],
      state: "dropped", error: "it waited for the computer for 3 days", alike: 0, doubtful: false, asked: false,
    }));
    const sessions = mockupList();
    if (away) {
      Object.assign(sessions.machines[0], { follows: "away", state: "asleep" });
      for (const row of sessions.sessions) if (row.machine === STUDIO) row.held = false;
    }
    await installFakePhone(page, {
      sessions,
      mail: "waiting",
      tapped: Buffer.from(ids[1].replaceAll("-", ""), "hex").toString("base64url"),
      outgoing: JSON.stringify({ version: 1, boxes: [{ machine: STUDIO, token: "relay", text: "", images: [], missingImages: false, doubts: [], unsent }] }),
      conversations: { relay: { snapshot: relaySnapshot(false), history: relayHistory() } },
    });
    await page.goto("/");
    const message = page.locator(`[data-message="${ids[1]}"]`);
    await expect(message).toBeInViewport({ ratio: 1 });
    await expect(page.locator(`[data-message="${ids[7]}"]`)).not.toBeInViewport();
    await expect(message).toContainText("Not sent. It waited 3 days for studio.");
    const seen = async () => (await heard(page)).mail.flatMap((ask) => ask.ask === "seen" ? ask.messages : []);
    await expect.poll(seen).toEqual(ids);
    const shown = async () => (await heard(page)).calls.filter((call) => call.method === "conversation_shown").at(-1)?.params;
    if (away) await expect.poll(shown).toEqual({ open: false, front: true });
    const folder = process.env.CHORD_PHONE_SHOTS;
    if (folder) for (const colorScheme of ["light", "dark"] as const) {
      await page.emulateMedia({ colorScheme });
      await page.screenshot({ scale: "css", path: `${folder}/not-sent-${away ? "away" : "here"}-${colorScheme}.png` });
    }
    await page.getByTestId("back").click();
    await expect(page.getByTestId("conversation")).toHaveCount(0);
  });

test("details on an unlocked phone can be hidden without turning questions off", async ({page}) => {
  await settings(page, true);
  const details = page.getByRole("switch", { name: "Show details while unlocked" });
  await expect(details).toBeChecked();
  await details.click();
  await expect(details).not.toBeChecked();
  await expect(page.getByRole("switch", {name: "Questions"})).toBeChecked();
});
