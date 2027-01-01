import { startNew } from "../../tests/e2e/fake";
import { scene, type Film } from "./capture";
import { open, name, send, say, prompt, request, title, harbor, lighthouse } from "./world";

async function history(f: Film) {
  await open(f);
  await name(f);
  for (const [text, answer] of [
    [title, "I renamed it to SessionCache."],
    ["Remove the old name.", "I removed TokenCache."],
    ["Check old clients.", "The legacy build fails. It still imports TokenCache."],
  ]) {
    const field = f.id("composer-input");
    await field.fill(text);
    await field.press("Enter");
    await f.id("user-message").filter({ hasText: text }).waitFor();
    await f.agent(`f.turn("int-1",${JSON.stringify(answer)})`);
    await f.page.clock.runFor(25000);
  }
  await f.hold(12);
}
scene("rewind", async (f) => {
  await history(f);
  const p = f.page;
  await f.focus(510, 421, 1.62);
  await p.keyboard.press("Escape");
  await p.keyboard.press("Escape");
  const row = f.id("back-menu-row").nth(1);
  await row.waitFor();
  await f.hold(11);
  await f.click(row);
  const choice = f.id("back-choices-row").first();
  await choice.waitFor();
  await f.hold(11);
  await f.click(choice);
  await f.id("rewound").waitFor();
  await f.move(761, 355);
  await f.hold(5);
  await p.keyboard.press("ControlOrMeta+a");
  await f.type("Keep an alias.");
});

scene("fork", async (f) => {
  await history(f);
  await f.focus(250, 180, 1.7);
  await f.click(f.id("session-row"), "right");
  await f.hold(8);
  await f.click(f.id("session-menu-fork"));
  await f.id("fork-line-go").filter({ visible: true }).waitFor();
  await f.hold(7);
  await f.focus(494, 454, 1.59, 15);
  await f.hold(11);
  const id = await prompt(f, "Try an alias");
  await say(f, "The old client builds with the alias.", id);
  await f.agent(`f.endTurn("${id}")`);
});

scene("goal", async (f) => {
  await open(f);
  await name(f);
  await send(f, "Check the cache rename.");
  await say(f, "The old client fails to build.");
  await f.agent('f.endTurn("int-1")');
  await f.hold(7);
  await f.focus(500, 452, 1.64);
  await f.click(f.id("more-chip").filter({ visible: true }));
  await f.click(f.id("more-option").filter({ hasText: "Goal" }));
  await f.id("goal-objective").waitFor();
  await f.type("Pass all 41 tests");
  await f.page.keyboard.press("Enter");
  await f.id("goal-line").waitFor();
  await f.hold(8);
  await prompt(f, "Fix it");
  await say(f, "I restored the alias. All 41 tests pass.");
  await f.page.evaluate(
    (project) =>
      window.__goalEngine(project, window.__goalAsks[0].conversation, {
        status: "met",
        metCheck: { reason: "All 41 tests pass.", at: Math.floor(Date.now() / 1000) },
        tokensUsed: 18400,
        secondsUsed: 128,
      }),
    harbor,
  );
  await f.agent('f.endTurn("int-1")');
  await f.click(f.id("goal-toggle"));
});

scene("secret", async (f) => {
  await open(f);
  await name(f);
  await send(f, "Check the staging deployment.");
  await say(f, "I’ll need a read-only token to check the build logs.");
  await f.hold(12);
  await request(f, "secret", { name: "STAGING_TOKEN", why: "Read the staging build logs." }, "int-1");
  await f.id("secret-field").waitFor();
  await f.focus(500, 434, 1.7);
  await f.hold(9);
  await f.click(f.id("secret-field"));
  await f.type("sample-only-42");
  await f.hold(6);
  await f.click(f.id("secret-give"));
  await f.id("secret-field").waitFor({ state: "hidden" });
  await say(f, "The staging build passed. All 41 tests ran.");
  await f.agent('f.endTurn("int-1")');
});

const dashboard = "Dark mode for the dashboard";
async function two(f: Film) {
  await open(f);
  await name(f);
  await send(f, title);
  await say(f, "SessionCache is ready to test.");
  await f.agent('f.endTurn("int-1")');
  await f.page.locator(`[data-row="project:${lighthouse}"]`).getByTestId("project-new-session").click();
  await startNew(f.page);
  await name(f, "int-2", dashboard);
  await send(f, "Add dark mode to the dashboard.", "int-2");
  await say(f, "I’ll build the new dashboard to check the colours.", "int-2");
  await f.id("session-row").filter({ hasText: title }).click();
  await f.page.mouse.move(660, 410);
}
scene("next-waiting", async (f) => {
  await two(f);
  await f.hold(10);
  await f.agent('f.ask("int-2","Bash",{command:"npm run build"})');
  await f.page.clock.runFor(1500);
  await f.move(297, 229);
  await f.focus(318, 277, 1.58);
  await f.hold(9);
  f.key = "⌘ .";
  await f.hold(5);
  await f.page.keyboard.press("ControlOrMeta+.");
  const allow = f.page.getByText("Allow once", { exact: false }).filter({ visible: true }).first();
  await allow.waitFor();
  await f.focus(500, 432, 1.6);
  await f.hold(12);
  f.key = "";
  await f.click(f.id("choice-allow").filter({ visible: true }));
  await say(f, "The new dashboard builds successfully.", "int-2");
  await f.agent('f.endTurn("int-2")');
  await f.hold(7);
});
scene("tools-notify", async (f) => {
  await two(f);
  await prompt(f, "Run the tests");
  await f.hold(6);
  await f.click(f.id("session-row").filter({ hasText: dashboard }));
  await f.hold(9);
  await say(f, "All 41 tests passed.");
  await f.agent('f.endTurn("int-1")');
  await request(f, "notify", { text: "All 41 tests passed." });
  await f.id("session-note").first().waitFor();
  await f.focus(256, 165, 1.75);
  await f.hold(15);
  await f.click(f.id("session-row").filter({ hasText: title }));
  await f.focus();
  await f.move(745, 365);
});

scene("quick-chats", async (f) => {
  await open(f);
  await name(f);
  await send(f, title);
  await say(f, "I’ll check the old clients while the tests run.");
  await f.hold(7);
  await f.click(f.id("quick-chats-bubble"));
  const chat = f.id("quick-chats-window");
  await chat.getByTestId("composer-input").waitFor();
  const box = (await chat.boundingBox())!;
  await f.focus(box.x + box.width / 2, box.y + box.height / 2, Math.min(1.48, 670 / box.height));
  await f.type("What is LRU?");
  await f.page.keyboard.press("Enter");
  await f.page.waitForFunction(() => window.__integrated.calls.some((c) => c.text === "What is LRU?"));
  await f.hold(7);
  await f.agent(
    'f.turn("int-2","**Least recently used.** A full cache evicts the entry that has gone longest without a lookup.")',
  );
  await chat.getByText("Least recently used.", { exact: false }).first().waitFor();
  await f.hold(19);
  await f.click(chat.getByRole("button", { name: "Close", exact: true }));
  await chat.waitFor({ state: "hidden" });
  await say(f, "All 41 tests pass.");
  await f.agent('f.endTurn("int-1")');
});
