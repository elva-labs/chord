import { scene, type Film } from "./capture";
import { open, name, send, say, request, fixture, harbor, lighthouse, title } from "./world";

async function expand(f: Film) {
  const grip = f.page.getByRole("separator", { name: "Resize the sections under the tree" });
  const box = (await grip.boundingBox())!;
  const x = box.x + box.width / 2,
    y = box.y + box.height / 2;
  await f.page.mouse.move(x, y);
  await f.page.mouse.down();
  await f.page.mouse.move(x, y - 84, { steps: 8 });
  await f.page.mouse.up();
  await f.page.mouse.move(660, 410);
}

async function setup(f: Film, settings = {}) {
  await open(f, settings);
  await name(f);
  await send(f, title);
  await say(f, "I’ll rename TokenCache to SessionCache and keep the old name working for one release.");
  await f.page.mouse.move(660, 410);
}
scene("settings.png", async (f) => {
  await f.page.setViewportSize({ width: 800, height: 491 });
  await setup(f);
  await f.page.keyboard.press("ControlOrMeta+,");
  await f.id("settings-tab-appearance").click();
  await f.focus(530, 325, 1.035, 1);
});

scene("plugin-fold.png", async (f) => {
  await setup(f);
  await say(f, "Three files changed. The new name and the alias both pass all 41 tests.");
  await f.agent('f.endTurn("int-1")');
  await f.page.evaluate(
    ({ project, status }) =>
      window.__pluginSection({
        source: "git",
        plugin: "git",
        section: "status",
        title: "Git",
        detail: "main, 2 ahead",
        project,
        rows: status.map(({ path, add, del }) => ({
          id: path,
          label: path,
          detail: `Modified  +${add} −${del}`,
          state: "idle",
          actions: [],
          default: null,
        })),
        actions: ["Commit", "Pull", "Push", "Stash", "Fetch", "Refresh"].map((label) => ({
          id: label.toLowerCase(),
          label,
          input: null,
        })),
        folded: false,
        order: 0,
      }),
    { project: harbor, status: fixture.status },
  );
  await f.id("plugin-fold").click();
  await expand(f);
  await f.id("plugin-actions-more").click();
  await f.id("plugin-menu-action").first().waitFor();
  await f.focus(803, 449, 1.68, 1);
});

scene("orchestrator-ask.png", async (f) => {
  await setup(f);
  await say(f, "I’ll check whether the dashboard uses the old name.");
  await request(f, "conduct", {
    tool: "start",
    arguments: {
      project: lighthouse,
      prompt: "Check the dashboard for uses of TokenCache.",
      name: "Dark mode for the dashboard",
    },
  });
  await f.id("conduct-allow").waitFor();
  await f.page.clock.runFor(900);
  await f.focus(497, 369, 1.66, 1);
});

scene("orchestrator-board.png", async (f) => {
  const workflow = {
    name: "Cache checks",
    orchestrator: { agent: "claude-code", model: "sonnet" },
    steps: [{ kind: "work", name: "Test", models: [{ agent: "claude-code", model: "sonnet" }], parallel: 2 }],
  };
  await setup(f, { agentsOn: false, workflows: { list: [workflow], default: workflow.name, overrides: {} } });
  await say(f, "I’ll run the eviction tests here and check the dashboard in lighthouse.");
  for (const [project, label, prompt] of [
    [harbor, "Fix the flaky eviction test", "Run the eviction test 20 times"],
    [lighthouse, "Dark mode for the dashboard", "Check the dashboard build"],
  ]) {
    await request(f, "conduct", { tool: "start", arguments: { project, name: label, prompt, step: "Test" } });
    if (project === lighthouse) await f.id("conduct-allow").click();
    await f.id("started-session").filter({ hasText: label }).waitFor();
  }
  await f.agent(
    'f.startTurn("int-2"); f.startTurn("int-3");f.startTool("int-2","Bash",{command:"cargo test eviction"},{kind:"command"});f.startTool("int-3","Bash",{command:"npm run build"},{kind:"command"})',
  );
  await f.id("board-fold").click();
  await f.id("board-row").first().waitFor();
  await expand(f);
  await f.page.clock.runFor(23000);
  await f.focus(788, 435, 1.66, 1);
});
