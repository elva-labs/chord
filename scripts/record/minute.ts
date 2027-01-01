import { transfer } from "./transfer";
import { test, expect, type Page, type Locator } from "@playwright/test";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { Film } from "./capture";
import { open, name, send, say, request, show, lighthouse, light, start } from "./world";
import { phonePort } from "../../dev-port.js";
import { relaySnapshot, said } from "../../phone/tests/conversations";
import { STUDIO, machine, session } from "../../phone/tests/lists";
import { installFakePhone, setPairing, setSessions, tellEvent } from "../../phone/tests/e2e/fake";
import { team as exampleTeam, tokens, tell } from "../../tests/e2e/teamRun";

const dir = process.env.CHORD_TAKES!;
const ask = "Show me two mockups of dark mode for the dashboard.";
const title = "Dark mode";
const reply = "I’ll draw two versions of the same dashboard.";

const dashboard = readFileSync("scripts/record/dashboard.html", "utf8");
const black = dashboard
  .replace("#0e1931", "#161616")
  .replace("#192b47", "#262626")
  .replace("#344966", "#49443f")
  .replace("#46dec1", "#f2b56b")
  .replace("#edf5ff", "#fff6eb");
const source = readFileSync("scripts/record/theme.js", "utf8");
const fixture = {
  files: ["theme.js", "index.html"],
  status: [{ path: "theme.js", status: "M", add: 5, del: 1, binary: false }],
};
const project = { open: [lighthouse], fixture };
const path = (key: string) => join(dir, key + ".png");
async function snap(p: Page, key: string) {
  await p.evaluate(() => document.fonts.ready.then(() => true));
  const words = await p.locator("body").innerText();
  if (/\bfake\b|sample-only-42|\bloading[.…]|\/Users\/|\/home\//i.test(words))
    throw Error("Check visible text in " + key);
  await p.screenshot({ path: path(key), animations: "disabled", caret: "hide" });
}
async function point(target: Locator, key: string) {
  const b = (await target.boundingBox())!;
  writeFileSync(join(dir, key + ".json"), JSON.stringify([b.x + b.width / 2, b.y + b.height / 2]));
}
class Take extends Film {
  constructor(p: Page) {
    super(p, p, dir);
  }
  // The compositor times camera and pointer movement independently of the app.
  async hold() {}
  async focus() {}
  async click(target: Locator) {
    await target.click();
  }
}
test("desk and phone", async ({ page: p, browser }) => {
  const f = new Take(p);
  await open(f, {}, { ...project, fixture: { files: fixture.files, status: [] } }, () =>
    p.addInitScript(() => {
      localStorage.setItem("fake.hosting", JSON.stringify({ open: true, answered: true }));
      localStorage.setItem("fake.relay", JSON.stringify({ relay: { state: "connected" }, machines: [] }));
    }),
  );
  await name(f, "int-1", title);
  const input = f.id("composer-input");
  await input.click();
  await point(input, "input");
  for (let i = 0; i <= ask.length; i++) {
    if (i) await p.keyboard.insertText(ask[i - 1]);
    await snap(p, "type" + i);
  }
  await p.keyboard.press("Enter");
  await p.waitForFunction(() => window.__integrated.calls.some((c) => c.method === "send"));
  await f.agent('f.startTurn("int-1")');
  await p.clock.runFor(12000);
  await snap(p, "sent");
  await say(f, reply);
  await f.agent('f.startTool("int-1","Write",{file_path:"mockups.html"},{kind:"edit"})');
  await p.clock.runFor(1500);
  await snap(p, "draw");
  await p.evaluate(() => {
    window.__setAccountMachines([
      {
        id: "here",
        label: "Laptop",
        platform: "macos",
        version: "1.0.0",
        registered: 0,
        lastSeen: Date.now() / 1000,
        current: true,
        addedBy: null,
      },
    ]);
    window.__setAccountOverview({
      signedIn: true,
      login: "lighthouse",
      keys: "held",
      sync: { state: "running" },
      machineName: "Laptop",
      lastSynced: Date.now(),
    });
  });
  await p.keyboard.press("ControlOrMeta+,");
  for (const key of ["settings-tab-machines", "add-phone", "phone-start"]) await f.id(key).click();
  await f.id("phone-qr").waitFor();
  await p.clock.runFor(800);
  // The QR modules encode the demo code at example.invalid, using the core's qrcode crate.
  const rows = readFileSync("scripts/record/phone-qr.txt", "utf8").trim().split("\n");
  const qr = {
    size: rows.length,
    path: rows
      .map((row, y) => Array.from(row, (bit, x) => (bit === "1" ? `M${x} ${y}h1v1h-1z` : "")).join(""))
      .join(""),
  };
  await p.evaluate((qr) => window.__phone({ qr }), qr);
  await snap(p, "qr");
  const m = await browser.newPage({
    viewport: { width: 390, height: 720 },
    deviceScaleFactor: 2,
    isMobile: true,
    hasTouch: true,
  });
  const now = new Date(2027, 0, 1, 9, 42).getTime();
  await m.clock.install({ time: now });
  const caption = "Dark mode, two ways";
  const media = {
    id: "two",
    caption,
    at: now,
    files: [{ index: 0, name: "mockups.html", kind: "page", size: 5000 }],
  };
  const previews = [];
  for (const [label, html] of [
    ["A: Night blue", dashboard],
    ["B: Warm black", black],
  ]) {
    const tab = await browser.newPage({ viewport: { width: 400, height: 354 }, deviceScaleFactor: 2 });
    await tab.setContent(
      html.split("<script type=")[0].replace("<html", '<html class="dark"').replace("☾ Dark", "☀ Light"),
    );
    previews.push(
      "<section><h2>" +
        label +
        '</h2><img width="100%" src="data:image/png;base64,' +
        (await tab.screenshot()).toString("base64") +
        '"></section>',
    );
    await tab.close();
  }
  const html =
    '<meta name="viewport" content="width=device-width"><style>body{margin:0;background:#f4f6fa;font:16px system-ui;color:#112445}header,h2{font-size:21px;padding:20px;margin:0}img{display:block}section{min-height:545px}section:last-child{min-height:485px}</style><header>Lighthouse dashboard<br>Night blue or Warm black?</header>' +
    previews.join("");
  media.files[0].size = Buffer.byteLength(html);
  const events = [
    said("m1", ask),
    { type: "turnStarted", messages: ["m1"] },
    { type: "text", block: "a", text: "Both mockups are ready.", parent: null, done: true },
    { type: "toolStarted", call: "tool", parent: null, name: "mcp__chord__present", kind: "mcp" },
    {
      type: "toolInput",
      call: "tool",
      parent: null,
      delta: null,
      truncated: false,
      input: { files: ["mockups.html"], caption },
    },
    {
      type: "toolFinished",
      call: "tool",
      parent: null,
      changes: [],
      output: "",
      error: false,
      truncated: false,
    },
  ];
  const sessions = {
    inAccount: true,
    relay: { state: "connected" },
    machines: [machine(STUDIO, "Laptop", { phonePresentations: true, follows: "held", state: "online" })],
    sessions: [
      session("dark", title, {
        project: lighthouse,
        projectName: "lighthouse",
        lastTurn: now,
        running: true,
        held: true,
      }),
    ],
  } as const;
  await installFakePhone(m, {
    scan: "joined",
    pairing: { state: "unpaired", ended: null },
    sessions,
    appearance: { look: light, themes: [] },
    conversations: {
      dark: {
        snapshot: { ...relaySnapshot(), model: "sonnet" },
        media: [media],
        presented: {
          "two/0": {
            mime: "text/html",
            digest: "two",
            data: Buffer.from(html).toString("base64"),
            changed: false,
          },
        },
        history: {
          presentations: [media],
          items: events.map((event, n) => ({ at: now - 5000 + n * 1000, event })),
          cut: false,
        },
      },
    },
  } as never);
  await m.goto("http://localhost:" + phonePort());
  const id = (key: string) => m.getByTestId(key);
  async function tap(key: string, loc = id(key)) {
    await loc.waitFor();
    await point(loc, key);
    await loc.tap();
    await m.clock.runFor(500);
  }
  await id("scan").waitFor();
  await snap(m, "scan");
  await tap("scan");
  await setPairing(m, {
    state: "joined",
    digits: "482 913",
    desktop: "Laptop",
    phone: "Pixel 9",
    trouble: false,
  });
  await id("digits").waitFor();
  await snap(m, "digits");
  await p.evaluate(() =>
    window.__phone({
      status: "request",
      code: null,
      qr: null,
      name: "Pixel 9",
      platform: "android",
      version: "1.0.0",
      asked: Math.floor(Date.now() / 1000),
    }),
  );
  await f.id("phone-digits").click();
  await p.clock.runFor(600);
  for (let i = 0; i <= 6; i++) {
    if (i) await p.keyboard.type("482913"[i - 1]);
    await snap(p, "pair" + i);
  }
  await expect(f.id("phone-digits")).toHaveValue(/482\s?913/);
  await point(f.id("phone-add"), "add");
  await f.id("phone-add").click();
  await p.evaluate(() => window.__phone({ status: "added", device: "pixel" }));
  await expect(f.id("phone-said")).toContainText("is in your account");
  await snap(p, "added");
  await setPairing(m, { state: "paired", login: null });
  await id("session-row").waitFor();
  await snap(m, "list");
  await setSessions(m, {
    ...sessions,
    machines: [...sessions.machines],
    sessions: [
      {
        ...sessions.sessions[0],
        running: false,
        unread: true,
        waits: "question",
        waitsFor: "Which should I build?",
      },
    ],
  });
  await m.clock.runFor(600);
  await snap(m, "alert");
  await tap("session-row");
  await id("presentation-card").waitFor();
  await expect(id("page-preview")).toContainText("Lighthouse");
  await snap(m, "ready");
  await tap("presentation-card");
  const inner = m.frameLocator("iframe[data-testid=presented-page]").frameLocator("iframe");
  const label = inner.getByText("B: Warm black");
  await label.waitFor();
  await inner
    .locator("img")
    .evaluateAll((imgs) => Promise.all(imgs.map((i) => (i as HTMLImageElement).decode())));
  for (let i = 0; i <= 40; i++) {
    await label.evaluate(
      (el, t) => {
        const doc = el.ownerDocument;
        doc.defaultView!.scrollTo(
          0,
          (doc.documentElement.scrollHeight - doc.documentElement.clientHeight) * t,
        );
      },
      (1 - Math.cos((i * Math.PI) / 40)) / 2,
    );
    await snap(m, "scroll" + i);
  }
  await tap("media-close");
  await tellEvent(m, {
    type: "questionAsked",
    request: "q1",
    call: null,
    parent: null,
    questions: [
      {
        question: "Which should I build?",
        header: "Dark mode",
        multiple: false,
        secret: false,
        other: true,
        options: ["A: Night blue", "B: Warm black"].map((label) => ({ label, description: "" })),
      },
    ],
  });
  await id("question-option").last().waitFor();
  await m.clock.runFor(1000);
  await snap(m, "question");
  await tap("choice", id("question-option").last());
  await snap(m, "chosen");
  await tap("question-send");
  await id("question-send").waitFor({ state: "hidden" });
  await tellEvent(m, {
    type: "text",
    block: "b",
    text: "I’ll build B: Warm black.",
    parent: null,
    done: true,
  });
  await m.clock.runFor(1200);
  await expect(m.getByText("B: Warm black", { exact: true }).first()).toBeVisible();
  await snap(m, "answer");
  await m.close();
});

test("team", async ({ page }) => {
  const f = new Take(page);
  const p = f.page;
  const team = structuredClone(exampleTeam);
  team.members[0].models![0].model = "sonnet-5-6";
  await open(f, { teams: [team] }, project);
  await name(f, "int-1", title);
  await p.keyboard.press("ControlOrMeta+\\");
  await p.locator("[data-testid=more-chip]:visible").click();
  await f.id("more-option").filter({ hasText: "Agent" }).click();
  await f.id("agent-option").filter({ hasText: team.name }).click();
  await f.id("composer-input").fill("Build B: Warm black.");
  await p.keyboard.press("Enter");
  await p.waitForFunction(() => window.__integrated.calls.some((c) => c.method === "send"));
  const lead = (await tokens(p)).at(-1)!;
  const id = await p.evaluate(() => window.__integrated.calls.filter((c) => c.method === "start").length);
  const own = "int-" + id;
  await name(f, own, "Warm black");
  await f.agent(`f.startTurn("${own}")`);
  await p.clock.runFor(45000);
  const plan = { who: "Security reviewer", when: "plan" as const };
  const change = { who: "Reviewer", when: "change" as const };
  const members = [];
  let child;
  async function step(n: number, text: string) {
    if ([1, 4, 5].includes(n)) await f.agent(`f.endTurn("${child.id}")`);
    const role = { 0: plan.who, 3: "Developer", 4: change.who }[n];
    if (role) {
      child = await start(
        f,
        role,
        ["Review the plan", "Build Warm black", "Review the change"][members.length],
        {},
        "integrated-session-" + id,
        lighthouse,
      );
      members.push({ agent: role, token: child.options.token });
    }
    await say(f, text, own);
    await tell(p, lead, {
      members,
      plan: true,
      changed: n >= 4,
      gates: [
        { ...plan, asks: n ? 1 : 0, standing: n >= 3 ? "approved" : "waiting" },
        { ...change, standing: n >= 5 ? "approved" : n >= 4 ? "waiting" : "notNeeded" },
      ],
      handedOver:
        n === 6 ? { line: "Warm black with contrast checks", at: Math.floor(Date.now() / 1000) } : null,
    });
    await p.evaluate(
      ({ lead, n, lighthouse, team }) => {
        const run = window.__runs[lead];
        run.run.team = team;
        run.run.folder = run.places[0].folder = lighthouse;
        run.plan.version = n < 2 ? 1 : 2;
        run.plan.text = "Build B: Warm black." + (n < 2 ? "" : " Check text contrast.");
        run.gates[0].reason =
          [
            "Waiting for Security reviewer",
            "Security reviewer asked for changes",
            "Reviewing the revised plan",
          ][n] ?? "Plan approved";
        if (n === 6) run.handedOver.at = Math.floor(Date.now() / 1000);
        window.__runChanged({ lead });
      },
      { lead, n, lighthouse, team },
    );
    await p.clock.runFor(600);
    await snap(p, "gate" + n);
  }
  await p.setViewportSize({ width: 1060, height: 760 });
  await step(0, "Reviewing the plan.");
  await f.id("gate-line-toggle").click();
  await step(1, "**Changes requested.** Check text contrast.");
  await step(2, "**Round 2.** Added a contrast check.");
  await step(3, "**Plan approved.** Developer is building Warm black.");
  await step(4, "**Developer** finished. Contrast passes.");
  await step(5, "**Reviewer** approved the change.");
  await step(6, "Warm black is ready.");
});
test("switch", async ({ page: p }) => {
  const f = new Take(p);
  await open(f, {}, project);
  await name(f, "int-1", title);
  await f.id("browser-fold").click();
  await send(f, ask);
  await say(f, "I’ll build B: Warm black.");
  await p.clock.runFor(15000);
  await snap(p, "build");
  await f.agent('window.edit=f.startTool("int-1","Write",{file_path:"theme.js"},{kind:"edit"})');
  await p.clock.runFor(2000);
  await snap(p, "editing");
  await f.agent('f.finishTool("int-1",window.edit,"Updated theme.js")');
  await show(f, "theme.js", source, 4, 7, "One click switches the dashboard theme.", lighthouse);
  await snap(p, "code");
  const tab = await p.context().newPage();
  const url = "http://127.0.0.1:4080/";
  await tab.route(url + "**", (route) =>
    route.fulfill(
      route.request().url().endsWith("theme.js")
        ? { contentType: "text/javascript; charset=utf-8", body: source }
        : { contentType: "text/html; charset=utf-8", body: black },
    ),
  );
  const call = (tool: string, args: object) =>
    request(f, "browser", { tool, arguments: args }, "integrated-session-1", lighthouse);
  await call("browser_open", { url });
  await f.id("browser-fold-agent").waitFor();
  await p.locator("[data-moving]").waitFor({ state: "detached" });
  await p.waitForFunction(() => window.__browser?.showing);
  const rect = await p.evaluate(() => window.__browser.rect);
  writeFileSync(join(dir, "rect.json"), JSON.stringify(rect));
  await tab.setViewportSize({ width: Math.round(rect.width), height: Math.round(rect.height) });
  await tab.goto(url);
  const button = tab.getByRole("button");
  await point(button, "toggle");
  await snap(p, "browser");
  await snap(tab, "day");
  await p.exposeFunction("clickDashboard", () => button.click());
  await p.evaluate(() => {
    const core = window.__CHORD_CORE__,
      click = core.browserClick;
    core.browserClick = async (id, ref) => {
      await click(id, ref);
      await window.clickDashboard();
    };
  });
  await call("browser_click", { ref: "e1" });
  await tab.locator("html.dark").waitFor();
  await expect(button).toContainText("Light");
  await snap(tab, "night");
});
test("terminal", async ({ page: p }) => {
  const f = new Take(p);
  await open(f, {}, project);
  await name(f, "int-1", title);
  const command = "chord-remote sign-in";
  await request(f, "terminal", { command }, "integrated-session-1", lighthouse);
  await p.waitForFunction(() => window.__written?.length);
  await p.locator("[data-moving]").waitFor({ state: "detached" });
  const echo = async (words: string) => {
    await p.evaluate(
      (words) => window.__outputs[window.__written[0][0]](new TextEncoder().encode(words)),
      words,
    );
    await p.clock.runFor(250);
  };
  await echo("\r\x1b[2KStudio $ " + command);
  await snap(p, "command");
  await p.keyboard.press("Enter");
  await echo('\r\nThis machine is signed in to the account and registered as "Studio".\r\n');
  await snap(p, "registered");
});
test("move", async ({ page: p }) => {
  const f = new Take(p);
  await transfer(f, lighthouse, title, "Warm black is ready.", "Check contrast", "linux");
  await snap(p, "both");
  for (const [key, loc] of [
    ["menu", f.id("session-row").filter({ hasText: title })],
    ["move", f.id("session-menu-move-to")],
    ["studio", f.id("session-menu-move-to-d-studio")],
  ] as const) {
    await point(loc, key);
    await loc.click({ button: key === "menu" ? "right" : "left" });
    await p.clock.runFor(300);
    if (key !== "studio") await snap(p, key);
  }
  await f.id("move-text").filter({ visible: true }).waitFor();
  await p.evaluate(() => (window.__taking = null));
  await f.id("moved-here").filter({ visible: true }).waitFor();
  await p.clock.runFor(1000);
  await expect(f.id("moved-here").filter({ visible: true })).toContainText("Studio");
  await snap(p, "moved");
});
for (const [i, settings] of [
  {},
  { appearance: "dark" },
  { appearance: "dark", look: "terminal", palette: "teal" },
].entries()) {
  test("look " + i, async ({ page: p }) => {
    const f = new Take(p);
    await open(f, settings, project);
    await name(f, "int-1", title);
    await send(f, ask);
    await say(f, reply);
    for (const label of ["Check contrast", "Test the switch"]) {
      await request(
        f,
        "conduct",
        { tool: "start", arguments: { name: label, project: lighthouse, prompt: label } },
        "integrated-session-1",
        lighthouse,
      );
      await f.id("started-session").filter({ hasText: label }).waitFor();
    }
    await f.agent('f.startTurn("int-2");f.startTurn("int-3")');
    await p.mouse.move(0, 0);
    await p.clock.runFor(21000);
    await snap(p, "look" + i);
  });
}
