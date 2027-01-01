import { test, expect, type Page } from "@playwright/test";
import { readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { Film } from "./capture";
import { name, say, request, start } from "./world";
import { phonePort } from "../../dev-port.js";
import { installFakeCore, startNew } from "../../tests/e2e/fake";
import { tokens, tell } from "../../tests/e2e/teamRun";
import { STARTERS } from "../../src/lib/teamStarters";
import { relaySnapshot, said } from "../../phone/tests/conversations";
import { STUDIO, machine, session } from "../../phone/tests/lists";
import { installFakePhone, setConversation, setPairing, tellEvent } from "../../phone/tests/e2e/fake";

// The takes of "Last Light": one Monday in Porto, the day after its clocks changed.
const dir = process.env.CHORD_TAKES!;
const ASK = "Make a page that tells me when to go outside. Two ideas first.";
const BUILD = "Build the strip.";
const TITLE = "Last Light";
const QUESTION = "Which one should I build?";
const FINDING = "Sunset is an hour early. The clocks changed yesterday.";
const HOST = "chord://attic";
const THERE = HOST + "/home/ada/last-light";
const team = structuredClone(STARTERS.find((t) => t.name === "Ship with checks")!);
const look = () => ({ appearance: "light", look: "modern", palette: "mono", backgrounds: {}, cards: {} });
const at = (h: number, m: number) => new Date(2027, 2, 29, h, m).getTime();
const page = "file://" + resolve("scripts/record/last-light/index.html");

test.use({ viewport: { width: 900, height: 471 }, deviceScaleFactor: 4, timezoneId: "Europe/Lisbon", locale: "en-GB" });
class Take extends Film {
  constructor(p: Page) {
    super(p, p, dir);
  }
  async hold() {}
  async focus() {}
  async click(target: any) {
    await target.click();
  }
}
async function snap(p: Page, key: string) {
  await p.evaluate(() => document.fonts.ready.then(() => true));
  const words = await p.locator("body").innerText();
  const bad = /\bfake\b|sample-only-42|\bloading[.…]|\/Users\//i.exec(words);
  if (bad) throw Error(`Check visible text in ${key}: ${bad[0]}`);
  await p.screenshot({ path: join(dir, key + ".png"), animations: "disabled", caret: "initial" });
}
/** Keeps where things stand on a take, for the camera and the pointer. */
async function mark(key: string, what: Record<string, any>) {
  const boxes: Record<string, unknown> = {};
  for (const [k, loc] of Object.entries(what)) boxes[k] = await loc.boundingBox();
  writeFileSync(join(dir, key + ".json"), JSON.stringify(boxes));
}
async function desk(p: Page, time: number, { files = [] as string[], status = [] as any[] } = {}) {
  const f = new Take(p);
  await p.clock.install({ time });
  const identity = { remote: "example.invalid/ada/last-light" };
  const attic = {
    device: "d-attic", machine: "attic", name: "attic", platform: "linux", state: "online", choosable: true,
    chordVersion: "1.0.0", lastSeen: time / 1000,
    projects: [{ path: "/home/ada/last-light", name: "last-light", identity, inactive: false }], rows: [],
  };
  await installFakeCore(p, {
    open: [THERE], fixture: { files, status }, projectIdentities: { [THERE]: { identity } },
    settings: { integrated: ["claude-code"], teams: [team], ...look() },
  } as never);
  await p.addInitScript((attic) => {
    localStorage.setItem("fake.relay", JSON.stringify({ relay: { state: "connected" }, machines: [attic] }));
    localStorage.setItem("fake.machineLists", JSON.stringify([attic]));
    localStorage.setItem("fake.hosting", JSON.stringify({ open: true, answered: true }));
  }, attic);
  await p.goto("/");
  await f.id("start-agent").click({ timeout: 60000 });
  await startNew(p);
  await f.id("conversation").waitFor();
  await p.evaluate(() =>
    (window as any).__setAccountOverview?.({ signedIn: true, login: "ada", keys: "held", sync: { state: "running" }, machineName: "Laptop", lastSynced: Date.now() }),
  );
  return f;
}
/** The sidebar shows the server's sessions, and the files stay shut. */
async function tidy(f: Take, files = false) {
  await f.id("machine-chip").filter({ hasText: "attic" }).click();
  if (!files) await f.page.keyboard.press("ControlOrMeta+\\");
  await f.page.clock.runFor(600);
}
async function sent(f: Take, text: string) {
  await f.id("composer-input").fill(text);
  await f.page.keyboard.press("Enter");
  await f.page.waitForFunction(() => (window as any).__integrated.calls.some((c: any) => c.method === "send"));
  const own = "int-" + (await f.page.evaluate(() => (window as any).__integrated.calls.filter((c: any) => c.method === "start").length));
  await name(f, own, TITLE);
  await f.agent(`f.startTurn("${own}")`);
  return own;
}

test("ask", async ({ browser, baseURL }) => {
  const p = await browser.newPage({ baseURL, viewport: { width: 458, height: 420 }, deviceScaleFactor: 6 });
  const f = await desk(p, at(8, 52));
  const input = f.id("composer-input");
  await input.click();
  const from = "Make a page that".length;
  await p.keyboard.insertText(ASK.slice(0, from));
  for (let i = from; i <= ASK.length; i++) {
    if (i > from) await p.keyboard.insertText(ASK[i - 1]);
    await snap(p, "ask" + i);
  }
  await mark("ask", { input });
  await p.close();
});

test("window", async ({ page: p }) => {
  const f = await desk(p, at(8, 53));
  const own = await sent(f, ASK);
  await tidy(f);
  await p.clock.runFor(4000);
  await snap(p, "window0");
  await say(f, "I’ll draw two ideas: a dial and a strip.", own);
  await p.clock.runFor(600);
  await snap(p, "window1");
  await f.agent(`f.startTool("${own}","Write",{file_path:"ideas/dial.html"},{kind:"edit"})`);
  await p.clock.runFor(1500);
  await snap(p, "window2");
  await f.agent(`f.startTool("${own}","Write",{file_path:"ideas/strip.html"},{kind:"edit"})`);
  await p.clock.runFor(1500);
  await snap(p, "window3");
});

test("pair", async ({ page: p }) => {
  await p.setViewportSize({ width: 620, height: 640 });
  const f = await desk(p, at(8, 57));
  await p.evaluate(() => {
    const now = Date.now() / 1000;
    const one = (id: string, label: string, platform: string, current: boolean) => ({ id, label, platform, version: "1.0.0", registered: 0, lastSeen: now, current, addedBy: null });
    (window as any).__setAccountMachines([one("here", "Laptop", "macos", true), one("d-attic", "attic", "linux", false)]);
  });
  await p.keyboard.press("ControlOrMeta+,");
  await f.id("settings-tab-machines").click();
  await p.getByText("Add a computer, server or phone").click();
  for (const key of ["add-phone", "phone-start"]) await f.id(key).click();
  await f.id("phone-qr").waitFor();
  await p.evaluate(() => (window as any).__phone({ status: "request", code: null, qr: null, name: "Pixel 9", platform: "android", version: "1.0.0", asked: Math.floor(Date.now() / 1000) }));
  await f.id("phone-digits").click();
  await p.clock.runFor(1500);
  for (let i = 0; i <= 6; i++) {
    if (i) await p.keyboard.type("482913"[i - 1]);
    await p.clock.runFor(100);
    await f.id("phone-digits").scrollIntoViewIfNeeded();
    await snap(p, "pair" + i);
  }
  await expect(f.id("phone-digits")).toHaveValue(/482\s?913/);
  await mark("pair", { digits: f.id("phone-digits"), add: f.id("phone-add"), request: f.id("phone-request") });
});

/** The two ideas as the agent draws them, one under the other, as the viewer shows them and as the card's small copy. */
async function ideas(browser: any) {
  const shots: Buffer[] = [];
  for (const deviceScaleFactor of [5, 1.6]) {
    const tab = await browser.newPage({ viewport: { width: 390, height: 406 }, deviceScaleFactor });
    await tab.goto(page.replace("index.html", "ideas.html"));
    await tab.evaluate(() => document.fonts.ready.then(() => (window as any).ideas()));
    shots.push(await tab.screenshot(shots.length ? { type: "jpeg", quality: 58 } : { path: join(dir, "ideas.png") }));
    await tab.close();
  }
  if (shots[1].length > 24 * 1024) throw Error("The card's copy is too large: " + shots[1].length);
  return { full: shots[0], small: shots[1] };
}
test("phone", async ({ browser }) => {
  const drawn = await ideas(browser);
  const m = await browser.newPage({ viewport: { width: 390, height: 780 }, deviceScaleFactor: 5, isMobile: true, hasTouch: true, timezoneId: "Europe/Lisbon" });
  const now = at(10, 36);
  await m.clock.install({ time: now });
  const caption = "Two ideas for Last Light";
  const media = { id: "two", caption, at: now, files: [{ index: 0, name: "ideas.png", kind: "image", size: drawn.small.length }] };
  const events = [
    said("m1", ASK),
    { type: "turnStarted", messages: ["m1"] },
    { type: "text", block: "a", text: "Here are two ideas.", parent: null, done: true },
    { type: "toolStarted", call: "tool", parent: null, name: "mcp__chord__present", kind: "mcp" },
    { type: "toolInput", call: "tool", parent: null, delta: null, truncated: false, input: { files: ["ideas.png"], caption } },
    { type: "toolFinished", call: "tool", parent: null, changes: [], output: "", error: false, truncated: false },
  ];
  const conversation = {
    snapshot: { ...relaySnapshot(), model: "sonnet" },
    media: [media],
    presented: { "two/0": { mime: "image/jpeg", digest: "two", data: drawn.small.toString("base64"), changed: false } },
    history: { presentations: [media], items: events.map((event, n) => ({ at: now - 5000 + n * 1000, event })), cut: false },
  };
  await installFakePhone(m, {
    insets: { top: 34, right: 0, bottom: 20, left: 0 },
    scan: "joined",
    pairing: { state: "unpaired", ended: null },
    sessions: {
      inAccount: true,
      relay: { state: "connected" },
      machines: [machine(STUDIO, "attic", { platform: "linux", phonePresentations: true, follows: "held", state: "online" } as any)],
      sessions: [session("ll", TITLE, { project: "/home/ada/last-light", projectName: "last-light", lastTurn: now, running: false, unread: true, held: true, waits: "question", waitsFor: QUESTION } as any)],
    },
    appearance: { look: look(), themes: [] },
    conversations: { ll: conversation },
  } as never);
  await m.goto("http://localhost:" + phonePort());
  const id = (key: string) => m.getByTestId(key);
  await id("scan").waitFor();
  await id("scan").tap();
  await setPairing(m, { state: "joined", digits: "482 913", desktop: "Laptop", phone: "Pixel 9", trouble: false } as any);
  await id("digits").waitFor();
  // The phone takes the account's look once it is in; until then its own accent would be the film's only green.
  const plain = await m.addStyleTag({ content: "html { filter: grayscale(1) }" });
  await snap(m, "digits");
  await plain.evaluate((style) => (style as HTMLElement).remove());
  await mark("digits", { digits: id("digits") });
  await setPairing(m, { state: "paired", login: null } as any);
  await id("session-row").waitFor();
  await m.clock.runFor(600);
  await snap(m, "list");
  await mark("list", { row: id("session-row") });
  await id("session-row").tap();
  await id("presentation-card").locator("img").waitFor();
  await m.clock.runFor(1500);
  await snap(m, "card");
  await mark("card", { card: id("presentation-card") });
  conversation.presented["two/0"] = { mime: "image/png", digest: "two-full", data: drawn.full.toString("base64"), changed: false };
  await setConversation(m, "ll", conversation as never);
  await id("presentation-card").tap();
  const image = m.locator("img:visible").last();
  await image.waitFor();
  await m.clock.runFor(1000);
  await snap(m, "viewer");
  await mark("viewer", { image });
  await id("media-close").tap();
  await tellEvent(m, { type: "questionAsked", request: "q1", call: null, parent: null, questions: [{ question: QUESTION, header: TITLE, multiple: false, secret: false, other: true, options: ["A. Dial", "B. Strip"].map((label) => ({ label, description: "" })) }] } as any);
  await id("question-option").last().waitFor();
  await m.clock.runFor(1000);
  await snap(m, "question");
  await mark("question", { a: id("question-option").first(), b: id("question-option").last(), send: id("question-send") });
  await id("question-option").last().tap();
  await m.clock.runFor(500);
  await snap(m, "chosen");
  await m.close();
});

/** Picks the team in the composer and sends the work to it. */
async function led(f: Take, shots: boolean) {
  const p = f.page;
  await f.id("composer-input").click();
  if (shots) await snap(p, "team0");
  await p.locator("[data-testid=more-chip]:visible").click();
  await f.id("more-option").filter({ hasText: "Agent" }).click();
  const option = f.id("agent-option").filter({ hasText: team.name });
  await option.scrollIntoViewIfNeeded();
  if (shots) await option.hover();
  await p.clock.runFor(400);
  if (shots) {
    await snap(p, "team1");
    await mark("team1", { option });
  }
  await option.click();
  await p.clock.runFor(400);
  await f.id("composer-input").click();
  for (let i = 0; i <= BUILD.length; i++) {
    if (i) await p.keyboard.insertText(BUILD[i - 1]);
    if (shots) await snap(p, "build" + i);
  }
  if (shots) await mark("team2", { input: f.id("composer-input") });
  const own = await sent(f, BUILD);
  return { own, token: (await tokens(p)).at(-1)!, members: [] } as Run;
}
const STEPS = ["Here is the plan.", "**Plan approved.** Building the strip.", "Built. The reviewers read it now.", "Changes asked for. " + FINDING, "**Round 2.** Fixed and tested.", "**Approved.** Handed over."];
type Run = { own: string; token: string; members: { agent: string; token: string; id: string }[] };
/** Starts a member of the team for the lead. */
async function member(f: Take, run: Run, agent: string, brief: string) {
  const child = await start(f, agent, brief, {}, "integrated-session-" + run.own.slice(4), THERE);
  run.members.push({ agent, token: child.options.token, id: child.id });
}
async function ended(f: Take, run: Run) {
  await f.agent(`f.endTurn("${run.members.at(-1)!.id}")`);
}
/** Takes the run to a step: 0 plan, 1 build, 2 review, 3 refused, 4 round 2, 5 handed over. */
async function step(f: Take, run: Run, n: number, time: number, words = STEPS[n]) {
  const p = f.page;
  if (n) await ended(f, run);
  const next = [["Security reviewer", "Review the plan"], ["Developer", "Build the strip"], ["Reviewer", "Review the change"], null, ["Reviewer", "Review round 2"], null][n];
  if (next) await member(f, run, next[0], next[1]);
  await say(f, words, run.own);
  const gate = (who: string, when: "plan" | "change", standing: string, asks = 0) => ({ who, when, standing, asks });
  const gates = [
    gate("Security reviewer", "plan", n ? "approved" : "waiting"),
    gate("Cloud architect", "plan", "notNeeded"),
    gate("Security reviewer", "change", n < 2 ? "notNeeded" : n < 3 ? "waiting" : "approved"),
    gate("Reviewer", "change", n < 2 ? "notNeeded" : n < 5 ? "waiting" : "approved", n > 2 ? 1 : 0),
  ];
  // The reasons are the core's own words for each standing.
  const reasons = gates.map((g) => (g.standing === "approved" ? `${g.who} approved the ${g.when}` : g.asks ? `${g.who} asked for changes to the ${g.when}` : `${g.who} has not approved the ${g.when} yet`));
  await tell(p, run.token, { members: run.members, plan: true, changed: n >= 2, gates, handedOver: n >= 5 ? { line: "Last Light", at: Math.floor(time / 1000) } : null });
  await p.evaluate(
    ({ token, by, team, n, THERE, FINDING, time, reasons }) => {
      const r = (window as any).__runs[token];
      r.run.team = team;
      r.run.folder = r.places[0].folder = THERE;
      r.plan.text = "Build B. Strip.";
      r.gates.forEach((g: any, i: number) => (g.reason = reasons[i]));
      if (n >= 3)
        r.gates[3].verdict = { id: 1, gate: 4, token: by, agent: "Reviewer", agentVersion: null, on: "4be19c07", plan: null, folder: null, base: null, brief: "", approved: n >= 5, findings: n >= 5 ? "" : FINDING, followUps: "", tree: null, at: Math.floor(time / 1000) };
      (window as any).__runChanged({ lead: token });
    },
    { token: run.token, by: run.members.at(-1)!.token, team, n, THERE, FINDING, time, reasons },
  );
  await p.clock.runFor(800);
}
test("run", async ({ page: p }) => {
  const f = await desk(p, at(12, 40));
  await tidy(f);
  const run = await led(f, true);
  await p.clock.runFor(3000);
  await step(f, run, 0, at(12, 44));
  await snap(p, "run0");
  await step(f, run, 1, at(12, 50));
  await snap(p, "run1");
});
/** A window as wide as half the picture needs it. */
async function narrow(browser: any, baseURL: string | undefined, width: number, height: number) {
  return browser.newPage({ baseURL, viewport: { width, height }, deviceScaleFactor: 4, timezoneId: "Europe/Lisbon", locale: "en-GB" }) as Promise<Page>;
}
test("gate", async ({ browser, baseURL }) => {
  const p = await narrow(browser, baseURL, 900, 560);
  const f = await desk(p, at(12, 50));
  await tidy(f);
  const run = await led(f, false);
  const toggle = f.id("gate-line-toggle").filter({ visible: true });
  // The conversation is as tall as the crop over the message box.
  const keep = async (key: string) => {
    await p.setViewportSize({ width: 458, height: 556 });
    await p.mouse.move(0, 0);
    await p.clock.runFor(600);
    await snap(p, key);
    await mark(key, { line: f.id("gate-line") });
    await p.setViewportSize({ width: 900, height: 560 });
  };
  for (const [n, time] of [[0, at(12, 50)], [1, at(12, 56)], [2, at(14, 52)]] as const) {
    await step(f, run, n, time);
    if (n > 1) await keep("gate" + n);
  }
  await step(f, run, 3, at(15, 20));
  await toggle.click();
  await p.setViewportSize({ width: 270, height: 560 });
  await f.id("gate-open").last().click();
  await p.clock.runFor(600);
  await p.mouse.move(0, 0);
  // Only the record: the app behind it would show cut in the crop.
  const alone = await p.addStyleTag({ content: "body * { visibility: hidden } [role=dialog], [role=dialog] * { visibility: visible }" });
  await snap(p, "record");
  await alone.evaluate((style) => (style as HTMLElement).remove());
  const finding = p.getByText(FINDING, { exact: true }).last();
  await mark("record", { finding, open: p.getByText("Open session").last() });
  await p.keyboard.press("Escape");
  await p.clock.runFor(600);
  await p.evaluate(() => (document.activeElement as HTMLElement)?.blur());
  await p.setViewportSize({ width: 900, height: 560 });
  await toggle.click();
  await step(f, run, 4, at(15, 40));
  await keep("gate4");
  await step(f, run, 5, at(16, 4));
  await f.agent(`f.endTurn("${run.own}")`);
  await toggle.click();
  await keep("gate5");
  await p.close();
});
/** Ready for a wide shot: the sessions folded, the last of the conversation in view. */
async function wide(f: Take) {
  await tidy(f, true);
  await f.page.keyboard.press("ControlOrMeta+b");
  await f.page.clock.runFor(600);
}
/** Takes the pane as it opens beside the conversation, a step of its own movement at a time, and then as it stands. */
async function opening(f: Take, key: string, ask: () => Promise<void>) {
  const p = f.page, still = async (name: string) => {
    await p.evaluate(() => (document.activeElement as HTMLElement)?.blur());
    await snap(p, name);
  };
  await p.mouse.move(0, 0);
  await p.clock.pauseAt(await p.evaluate(() => Date.now() + 1000));
  await still(key + 0);
  await ask();
  const moving = () => p.locator("[data-moving]").count(), width = () => p.evaluate(() => document.querySelector("[data-testid=conversation]")!.getBoundingClientRect().width);
  const from = await width();
  let n = 0;
  for (let i = 0; i < 400 && n < 30; i++) {
    await p.clock.runFor(n ? 17 : 8);
    if (!n && Math.abs((await width()) - from) < 1) continue;
    await still(key + ++n);
    if (!(await moving())) break;
  }
  if (n < 6 || (await moving())) throw Error("The pane did not open step by step: " + n);
  await p.clock.runFor(1500);
  await p.waitForTimeout(300);
  await still(key + "open");
  return { steps: n, still };
}
const keep = (key: string, what: unknown) => writeFileSync(join(dir, key + ".json"), JSON.stringify(what));
const boxOf = (p: Page, id: string) => p.evaluate((id) => { const r = [...document.querySelectorAll(`[data-testid="${id}"]`)].map((e) => e.getBoundingClientRect()).find((r) => r.width)!; return { x: r.x, y: r.y, width: r.width, height: r.height }; }, id);
/** What the developer has made: two new files. */
const made = { files: ["index.html", "light.js"], status: [["index.html", 84], ["light.js", 131]].map(([path, add]) => ({ path, status: "A", add, del: 0, binary: false })) };
test("media", async ({ browser, baseURL }) => {
  const p = await narrow(browser, baseURL, 1120, 606);
  const f = await desk(p, at(12, 56), made);
  await wide(f);
  const run = await led(f, false);
  for (const n of [0, 1]) await step(f, run, n, at(12, 56));
  const file = THERE + "/index.html";
  // The page before it has drawn anything; the cut lays its columns over it.
  await p.evaluate((file) => ((window as any).__pages = { [file]: "<style>html{background:#0c0d12}body{margin:0;height:100vh}</style>" }), file);
  const { steps } = await opening(f, "media", () => request(f, "present", { files: [file], caption: TITLE }, "integrated-session-" + run.own.slice(4), THERE));
  const page = await boxOf(p, "media-page");
  keep("media", { steps, page });
  await pages(browser, "open", page.width, page.height, [890], { early: true, live: true });
  await p.close();
});
test("shown", async ({ browser, baseURL }) => {
  const p = await narrow(browser, baseURL, 1260, 656);
  const f = await desk(p, at(18, 20), made);
  await wide(f);
  const run = await led(f, false);
  for (const n of [0, 1, 2, 3, 4, 5]) await step(f, run, n, at(16, 4));
  await say(f, "Opening the page.", run.own);
  const { steps, still } = await opening(f, "shown", () => request(f, "browser", { tool: "browser_open", arguments: { url: "http://attic.local:4080/" } }, "integrated-session-" + run.own.slice(4), THERE));
  const page = await p.evaluate(() => (window as any).__browser.rect);
  await say(f, "Stepping through the day.", run.own);
  await p.clock.runFor(1500);
  await still("shownstep");
  await say(f, "Right, hour by hour.", run.own);
  await f.agent(`f.endTurn("${run.own}")`);
  await p.clock.runFor(1500);
  await still("shownright");
  keep("shown", { steps, page });
  await pages(browser, "day", page.width, page.height, [450, 480, 540, 600, 660, 720, 780, 840, 900, 960, 1020, 1080, 1100]);
  await p.close();
});
/** The page itself at minutes of the film's day. `early` is the version the reviewer refused, which takes January's clocks for the whole year. */
async function pages(browser: any, key: string, width: number, height: number, minutes: number[], { early = false, live = false } = {}) {
  const tab: Page = await browser.newPage({ viewport: { width: Math.round(width), height: Math.round(height) }, deviceScaleFactor: width > 1000 ? 1 : 3 });
  if (early)
    await tab.route("**/light.js", (route) => {
      const source = readFileSync("scripts/record/last-light/light.js", "utf8");
      const body = source.replace("+ offsetAt(place.zone, t);", "+ offsetAt(place.zone, Date.UTC(local.getUTCFullYear(), 0, 1));");
      if (body === source) throw Error("The early version is the same as the right one");
      return route.fulfill({ contentType: "text/javascript", body });
    });
  for (const m of minutes) {
    // Porto keeps UTC+1 on the film's day.
    await tab.goto(page + "?at=" + new Date(Date.UTC(2027, 2, 29, 0, live ? m - 60 : 720)).toISOString());
    await tab.evaluate(() => document.fonts.ready.then(() => true));
    if (!live) await tab.evaluate((m) => (window as any).setTime(m), m);
    await tab.screenshot({ path: join(dir, key + m + ".png") });
  }
  await tab.close();
}
test("pages", async ({ browser }) => {
  await pages(browser, "early", 457, 502, [1140], { early: true });
  await pages(browser, "right", 457, 502, [1140]);
  await pages(browser, "full", 1920, 1080, [1153], { live: true });
});
