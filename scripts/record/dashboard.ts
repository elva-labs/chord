import { createServer } from "node:http";
import { readFileSync } from "node:fs";
import { once } from "node:events";
import { scene } from "./capture";
import { open, name, request, lighthouse, prompt, say, show, diagram } from "./world";

const source = `const root = document.documentElement;
const btn = document.querySelector("button");

btn.onclick = () => {
  const dark = root.classList.toggle("dark");
  btn.innerText = dark ? "☀ Light" : "☾ Dark";
};`;

scene("agent-uses-the-app", async (f) => {
  const p = f.page;
  await open(
    f,
    {},
    {
      open: [lighthouse],
      fixture: {
        files: ["theme.js", "index.html"],
        status: [{ path: "theme.js", status: "M", add: 5, del: 1, binary: false }],
      },
    },
  );
  await name(f, "int-1", "Dark mode for the dashboard");
  await f.id("browser-fold").click();
  await f.hold(7);
  await f.focus(510, 450, 1.52);
  await prompt(f, "Add dark mode");
  await f.focus();
  await say(f, "The switch changes the theme and updates its label.");
  await show(f, "theme.js", source, 4, 7, "One click switches the dashboard theme.", lighthouse);
  await f.focus(804, 195, 1.64);
  await f.hold(16);
  await diagram(
    f,
    "flowchart TD; A[Light dashboard] -->|Dark| B[Dark dashboard]; B -->|Light| A",
    "Switch in either direction",
    undefined,
    lighthouse,
  );
  await f.hold(18);
  await say(f, "I’ll click Dark in the browser to check it.");
  const server = createServer((req, res) => {
    const js = req.url === "/theme.js";
    res.setHeader("Content-Type", (js ? "text/javascript" : "text/html") + "; charset=utf-8");
    res.end(js ? source : readFileSync("scripts/record/dashboard.html"));
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const tab = await p.context().newPage();
  try {
    const url = "http://127.0.0.1:" + server.address().port;
    const call = (tool: string, args: object) =>
      request(f, "browser", { tool, arguments: args }, "integrated-session-1", lighthouse);
    await call("browser_open", { url });
    await f.id("browser-fold-agent").waitFor();
    await p.locator("[data-moving]").waitFor({ state: "detached" });
    await p.waitForFunction(() => window.__browser?.showing);
    const rect = await p.evaluate(() => window.__browser.rect);
    await tab.setViewportSize({ width: Math.round(rect.width), height: Math.round(rect.height) });
    await tab.goto(url);
    const toggle = tab.getByRole("button");
    await toggle.waitFor();
    await f.overlay(tab, rect);
    await f.focus(770, 355, 1.46);
    await f.hold(12);
    const b = (await toggle.boundingBox())!;
    await f.move(rect.x + b.x + b.width / 2, rect.y + b.y + b.height / 2);
    await f.hold(2, 12);
    await p.exposeFunction("clickDashboard", () => toggle.click());
    await p.evaluate(() => {
      const core = window.__CHORD_CORE__;
      const click = core.browserClick;
      core.browserClick = async (id, ref) => {
        await click(id, ref);
        await window.clickDashboard();
      };
    });
    await call("browser_click", { ref: "e1" });
    await tab.locator("html.dark").waitFor();
    await f.overlay(tab, rect);
    await f.hold(1, 21);
    await f.hold(15);
    await say(f, "Dark mode works. The switch now offers Light.");
    await f.agent('f.endTurn("int-1")');
  } finally {
    await tab.close();
    server.close();
  }
});
