import { scene } from "./capture";
import { open, name, say, harbor, start, request, send, prompt, show, diagram } from "./world";
import { team, tokens, tell } from "../../tests/e2e/teamRun";

scene("a-team-with-gates", async (f) => {
  const p = f.page;
  await open(f, { teams: [team] });
  await p.keyboard.press("ControlOrMeta+\\");
  await p.locator("[data-testid=more-chip]:visible").click();
  await f.id("more-option").filter({ hasText: "Agent" }).click();
  await f.id("agent-option").filter({ hasText: team.name }).click();
  await f.id("composer-input").fill("Rename TokenCache to SessionCache.");
  await p.keyboard.press("Enter");
  await p.waitForFunction(() => window.__integrated.calls.some((c) => c.method === "send"));
  const lead = (await tokens(p)).at(-1)!;
  const id = await p.evaluate(() => window.__integrated.calls.filter((c) => c.method === "start").length);
  const own = "int-" + id;
  await name(f, own);
  await f.agent(`f.startTurn("${own}")`);
  await p.clock.runFor(45000);
  const plan = { who: "Security reviewer", when: "plan" as const };
  const change = { who: "Reviewer", when: "change" as const };
  const members = [];
  let child;
  async function step(n: number, text: string, frames: number) {
    if ([1, 4, 5].includes(n)) await f.agent(`f.endTurn("${child.id}")`);
    const role = { 0: plan.who, 3: "Developer", 4: change.who }[n];
    if (role) {
      child = await start(
        f,
        role,
        ["Review the plan", "Build the alias", "Review the change"][members.length],
        {},
        "integrated-session-" + id,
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
        n === 6
          ? { line: "SessionCache with a compatibility alias", at: Math.floor(Date.now() / 1000) }
          : null,
    });
    await p.evaluate(
      ({ lead, n, harbor }) => {
        const run = window.__runs[lead];
        run.run.folder = run.places[0].folder = harbor;
        run.plan.version = n < 2 ? 1 : 2;
        run.plan.text = "Rename TokenCache to SessionCache." + (n < 2 ? "" : " Keep a deprecated alias.");
        run.gates[0].reason =
          [
            "Waiting for Security reviewer",
            "Security reviewer asked for changes",
            "Reviewing the revised plan",
          ][n] ?? "Plan approved";
        if (n === 6) run.handedOver.at = Math.floor(Date.now() / 1000);
        window.__runChanged({ lead });
      },
      { lead, n, harbor },
    );
    await p.clock.runFor(600);
    await f.hold(frames);
  }
  await step(0, "Building is on hold until Security approves the plan.", 10);
  await f.click(f.id("gate-line-toggle"));
  await f.move(865, 305);
  await step(1, "**Security reviewer** asked for a change. Keep the old name working.", 18);
  await step(2, "**Round 2** · I added a compatibility alias to the plan.", 15);
  await step(3, "**Plan approved.** The Developer is renaming the cache.", 15);
  await step(4, "**Developer** added the alias. All 41 tests pass. Waiting for review.", 17);
  await step(5, "**Reviewer** approved the change.", 12);
  await step(6, "Ready to use **SessionCache**. The old name works for one release.", 2);
  await f.agent(`f.endTurn("${own}")`);
});

scene("agent-uses-the-app", async (f) => {
  await open(f);
  await name(f);
  await send(f, "Can we rename TokenCache without breaking clients?");
  await say(f, "Yes. We can keep the old name as an alias for one release.");
  await f.agent('f.endTurn("int-1")');
  await f.hold(7);
  await prompt(f, "Add the alias");
  await say(f, "I kept both names pointing to one cache.");
  await show(
    f,
    "src/lib.rs",
    `mod cache;

pub use cache::SessionCache;

/// Use SessionCache for new code.
#[deprecated(note = "use SessionCache")]
pub type TokenCache = SessionCache;

pub mod client;
pub mod server;`,
    6,
    7,
    "Older clients still compile.",
  );
  await f.move(805, 315);
  await f.hold(25);
  await diagram(
    f,
    "flowchart TD; A[Legacy client] --> B[TokenCache]; B -->|alias| C[SessionCache]; D[New client] --> C",
    "One cache, two names",
  );
  await say(f, "Both clients pass the same tests.");
  await f.agent('f.endTurn("int-1")');
  await f.move(620, 460);
  await f.hold(12);
});

scene("ask-for-a-new-look", async (f) => {
  await open(f);
  await name(f);
  await send(f, "How does the new cache look?");
  await say(f, "All 41 tests pass, including the compatibility check.");
  await f.agent('f.endTurn("int-1")');
  await prompt(f, "make it warmer");
  await say(f, "I’d use a honey background with terracotta accents.");
  await f.hold(11);
  await request(f, "settings", {
    tool: "theme_save",
    arguments: {
      name: "honey",
      label: "Honey",
      reason: "Warm paper and terracotta accents.",
      light: { bg: "#ffe1b5", accent: "#a33c21", ink: "#422318" },
      dark: { accent: "#ffc67a" },
    },
  });
  await f.id("settings-allow").waitFor();
  await f.page.clock.runFor(800);
  await f.hold(19);
  await f.click(f.id("settings-allow"));
  await f.page.locator("html[data-palette=honey]").waitFor();
  await f.move(765, 425);
  await f.agent('f.endTurn("int-1")');
});

scene("agents-start-agents", async (f) => {
  await open(
    f,
    { integrated: ["claude-code", "codex"] },
    { agents: ["claude-code", "codex"], integrable: ["claude-code", "codex"] },
  );
  await name(f);
  await send(f, "Check the cache rename with two agents.");
  await say(f, "I’ll ask Claude to test eviction and Codex to check old clients.");
  await f.hold(12);
  const a = await start(f, "Fix the flaky eviction test", "Run the eviction tests");
  await f.hold(11);
  const b = await start(f, "Check old clients", "Build the legacy client", { harness: "codex" });
  if (b.options.agent !== "codex") throw Error("Expected a Codex session");
  await f.click(f.id("board-fold"));
  await f.move(240, 260);
  await f.hold(10);
  for (const [child, line] of [
    [a, "Eviction passed 20 runs."],
    [b, "The legacy client builds with a deprecation warning."],
  ]) {
    await say(f, line, child.id);
    await say(f, (child === a ? "**Claude** · " : "**Codex** · ") + line);
    await f.agent(`f.endTurn("${child.id}")`);
    await f.hold(10);
  }
  await say(
    f,
    "**Both checks passed.** Eviction passed 20 runs. The old client still builds and warns callers to use SessionCache.",
  );
  await f.agent('f.endTurn("int-1")');
});
import "./phone";
import "./move";
import "./sessions";
import "./tools";
import "./stills";
