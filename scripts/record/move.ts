import { transfer } from "./transfer";
import { scene } from "./capture";
import { harbor, title, say, prompt } from "./world";
scene("move-to-another-computer", async (f) => {
  const p = f.page;
  await transfer(
    f,
    harbor,
    title,
    "I renamed the cache on Laptop. Three files are still uncommitted.",
    "Fix the flaky eviction test",
    "macos",
  );
  await f.hold(9);
  await f.focus(300, 192, 1.6);
  await f.click(f.id("session-row").filter({ hasText: title }), "right");
  await f.click(f.id("session-menu-move-to"));
  await f.hold(9);
  await f.click(f.id("session-menu-move-to-d-studio"));
  await f.id("move-text").filter({ visible: true }).waitFor();
  await f.focus(496, 447, 1.58, 20);
  await f.hold(9);
  await p.evaluate(() => (window.__taking = null));
  await f.id("moved-here").filter({ visible: true }).waitFor();
  await f.hold(7);
  const id = await prompt(f, "Run tests");
  await f.agent(`window.check=f.startTool("${id}","Bash",{command:"cargo test"},{kind:"command"})`);
  await p.clock.runFor(8000);
  await f.hold(9);
  await p.clock.runFor(28000);
  await f.agent(`f.finishTool("${id}",window.check,"41 passed")`);
  await say(f, "All 41 tests passed on Studio with your local changes.", id);
  await f.agent(`f.endTurn("${id}")`);
});
