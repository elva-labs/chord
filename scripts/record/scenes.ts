import { scene } from "./capture";
import { open, name, say, harbor, start, request, send, prompt } from "./world";
import { team as exampleTeam, tokens, tell } from "../../tests/e2e/teamRun";

scene("a-team-with-gates", async (f) => {
  const p = f.page;
  const team = structuredClone(exampleTeam);
  team.members[0].models![0].model = "sonnet-5-6";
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
      ({ lead, n, harbor, team }) => {
        const run = window.__runs[lead];
        run.run.team = team;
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
      { lead, n, harbor, team },
    );
    await p.clock.runFor(600);
    await f.hold(frames);
  }
  await step(0, "Building is on hold until Security approves the plan.", 10);
  await f.click(f.id("gate-line-toggle"));
  await f.move(865, 305, 4);
  await f.focus(685, 350, 1.46);
  await step(1, "**Security reviewer** asked for a change. Keep the old name working.", 32);
  await step(2, "**Round 2** · I added a compatibility alias to the plan.", 13);
  await step(3, "**Plan approved.** The Developer is renaming the cache.", 29);
  await step(4, "**Developer** added the alias. All 41 tests pass. Waiting for review.", 12);
  await step(5, "**Reviewer** approved the change.", 11);
  await step(6, "Ready to use **SessionCache**. The old name works for one release.", 11);
  await f.agent(`f.endTurn("${own}")`);
});

import "./dashboard";
scene("ask-for-a-new-look", async (f) => {
  await open(f);
  await name(f);
  await send(f, "How does the new cache look?");
  await say(f, "All 41 tests pass, including the compatibility check.");
  await f.agent('f.endTurn("int-1")');
  await f.hold(6);
  await f.focus(528, 460, 1.7);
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
  await f.hold(8);
  const a = await start(f, "Fix the flaky eviction test", "Run the eviction tests");
  await f.hold(8);
  const b = await start(f, "Check old clients", "Build the legacy client", { harness: "codex" });
  if (b.options.agent !== "codex") throw Error("Expected a Codex session");
  const row = f.page.getByRole("button", { name: /Check old clients GPT-6\.3-Astra/ });
  await row.getByText("GPT-6.3-Astra").first().waitFor();
  await f.focus(239, 167, 2.03, 20);
  await f.move(224, 302, 5);
  await f.hold(17);
  await f.focus(491, 190, 1.58, 18);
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
import "./server";
