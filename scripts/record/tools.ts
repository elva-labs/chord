import { scene } from "./capture";
import { open, name, send, say, prompt, request, diagram, show } from "./world";

scene("tools-show", async (f) => {
  await open(
    f,
    {},
    {
      fixture: {
        files: ["src/client.rs"],
        status: [{ path: "src/client.rs", status: "M", add: 6, del: 1, binary: false }],
      },
    },
  );
  await name(f, "int-1", "Migrate to the new API");
  await send(f, "Where is the retry delay set?");
  await f.hold(8);
  await say(f, "The delay doubles after each retry.");
  await show(
    f,
    "src/client.rs",
    `use std::time::Duration;

fn retry_delay(n: u32) -> Duration {
    let ms = 100 * 2u64.pow(n.min(6));
    Duration::from_millis(ms)
}

fn retry(status: u16) -> bool {
    matches!(status, 429 | 503)
}`,
    4,
    5,
    "Start at 100 ms and double up to 6.4 s.",
  );
  await f.agent('f.endTurn("int-1")');
  await f.focus(795, 187, 1.66);
  await f.hold(12);
  const cell = async (n) => (await f.id("viewer").locator(`tr[data-line="${n}"] td.text`).boundingBox())!;
  const a = await cell(8),
    b = await cell(10);
  await f.move(a.x + 2, a.y + a.height / 2);
  await f.page.mouse.down();
  await f.hold(1, 12);
  await f.move(b.x + 55, b.y + b.height / 2);
  await f.page.mouse.up();
  await f.page.waitForFunction(
    () => window.__selection?.selection?.from === 8 && window.__selection.selection.to === 10,
  );
  await f.hold(8);
  await f.focus(310, 412, 1.52, 16);
  await prompt(f, "And these?");
  await say(f, "Lines 8–10 limit retries to **429** (too many requests) and **503** (service unavailable).");
  await f.agent('f.endTurn("int-1")');
});

scene("tools-present", async (f) => {
  await open(f);
  await name(f);
  await send(f, "Show me the request flow and latency.");
  await f.hold(10);
  await say(f, "A cache hit skips the database. Here’s the difference.");
  await f.hold(11);
  await diagram(
    f,
    "flowchart TD; A[Request] --> B[Cache]; B -->|miss| C[Database]; B -->|hit| D[Reply]",
    "Request latency",
    `<style>body{font:14px system-ui;color:#203b45;margin:16px}div{background:#08796f;border-radius:4px;height:14px;margin:6px 0 12px}</style>
    <b>Median latency</b><br><br>Cache hit · 12 ms<div style="width:15%"></div>Cache miss · 80 ms<div style="background:#456696"></div>`.replaceAll(
      "·",
      "&middot;",
    ),
  );
  await f.id("media-page").waitFor();
  await f.page.locator("[data-moving]").waitFor({ state: "detached" });
  await f.focus(781, 245, 1.52);
  await f.hold(14);
  await f.focus(765, 432, 1.59);
  await f.click(f.id("media-fold"));
  await f.move(941, 470);
  await f.agent('f.endTurn("int-1")');
});

scene("tools-terminal", async (f) => {
  await open(f);
  await name(f, "int-1", "Dark mode for the dashboard");
  await send(f, "Open a dev server for me.");
  await f.hold(10);
  await say(f, "Press Enter in the terminal to start the dashboard.");
  await request(f, "terminal", { command: "npm run dev" });
  const p = f.page;
  await p.waitForFunction(() => window.__written?.some(([, data]) => data === "npm run dev"));
  const slot = p.locator("[data-testid=terminal-slot].on");
  await slot.waitFor();
  await p.locator("[data-moving]").waitFor({ state: "detached" });
  const echo = (words) =>
    p.evaluate((words) => window.__outputs[window.__written[0][0]](new TextEncoder().encode(words)), words);
  await echo("npm run dev");
  await f.agent('f.endTurn("int-1")');
  await f.hold(12);
  await f.focus(275, 462, 1.62);
  await f.click(slot);
  f.key = "↵";
  await f.hold(6);
  await p.keyboard.press("Enter");
  await p.waitForFunction(() => window.__written.some(([, data]) => data === "\r"));
  await echo("\r\n\r\n> harbor dev\r\n> vite\r\n");
  await f.hold(8);
  f.key = "";
  await echo("\r\n  VITE  ready in 382 ms\r\n\r\n  ➜  Local:   http://localhost:5173/\r\n");
  await f.move(822, 400);
});
