import { phonePort } from "../../dev-port.js";
import { ASKS_TO_RUN, relaySnapshot, said } from "../../phone/tests/conversations";
import { LAB, STUDIO, machine, session } from "../../phone/tests/lists";
import { installFakePhone, tellEvent } from "../../phone/tests/e2e/fake";
import { scene } from "./capture";
import { open, name, send, say, lighthouse, light } from "./world";

scene("answer-from-the-phone", async (f) => {
  const label = "Dark mode for the dashboard",
    ask = "Add dark mode to the dashboard.";
  const reply = "The dashboard follows the system theme. I’ll build it now.";
  await f.page.setViewportSize({ width: 728, height: 650 });
  await open(f, {}, { open: [lighthouse] });
  await name(f, "int-1", label);
  await send(f, ask);
  await say(f, reply);
  const mobile = await f.page
    .context()
    .browser()!
    .newPage({ viewport: { width: 390, height: 844 }, deviceScaleFactor: 2, isMobile: true, hasTouch: true });
  f.phone = mobile;
  const now = new Date(2027, 0, 1, 9, 41).getTime();
  await mobile.clock.install({ time: now });
  const events = [
    said("m1", ask),
    { type: "turnStarted", messages: ["m1"] },
    { type: "text", block: "a", text: reply, parent: null, done: true },
  ];
  await installFakePhone(mobile, {
    insets: { top: 50, right: 0, bottom: 24, left: 0 },
    sessions: {
      inAccount: true,
      relay: { state: "connected" },
      machines: [machine(STUDIO, "Studio"), machine(LAB, "Laptop")],
      sessions: [
        session("dark", label, {
          project: lighthouse,
          projectName: "lighthouse",
          lastTurn: now - 60000,
          running: true,
        }),
      ],
    },
    appearance: { look: light, themes: [] },
    conversations: {
      dark: {
        snapshot: { ...relaySnapshot(), model: "sonnet" },
        history: { items: events.map((event, n) => ({ at: now - 60000 + n * 9000, event })), cut: false },
      },
    },
  } as never);
  await mobile.goto("http://localhost:" + phonePort());
  await mobile.getByTestId("session-row").first().click();
  await mobile.getByTestId("conversation").waitFor();
  await mobile.clock.runFor(15000);
  await f.hold(12);
  const input = { command: "npm run build", description: "Build the dashboard" };
  const permission = {
    ...ASKS_TO_RUN,
    input,
    description: input.description,
    choices: ASKS_TO_RUN.choices.slice(0, 1).concat(ASKS_TO_RUN.choices.slice(2, 3)),
  };
  const emit = async (event) => f.page.evaluate((event) => window.__integrated.emit("int-1", event), event);
  const tools = [
    { type: "toolStarted", call: "c8", parent: null, name: "Bash", kind: "command" },
    { type: "toolInput", call: "c8", parent: null, input, delta: null, truncated: false },
    permission,
  ];
  for (const event of tools) {
    if (event === permission) await f.page.clock.runFor(12000);
    await emit(event);
  }
  await f.page.clock.runFor(15000);
  await f.focus(616, 453, 1.46);
  await f.hold(9);
  for (const event of tools) {
    if (event === permission) await mobile.clock.runFor(12000);
    await tellEvent(mobile, event);
  }
  const allow = mobile.getByTestId("choice-allow");
  await allow.waitFor();
  await mobile.clock.runFor(15000);
  if (!(await mobile.getByText("In lighthouse on Studio", { exact: false }).first().isVisible()))
    console.warn("This phone build does not name the project on permission cards.");
  await f.focus(830, 490, 1.95);
  await f.hold(14);
  const b = (await allow.boundingBox())!;
  await f.move(758 + ((b.x + b.width / 2) * 296) / 390, 654 - ((844 - b.y - b.height / 2) * 296) / 390, 10);
  await f.hold(2, 14);
  await allow.tap();
  await allow.waitFor({ state: "hidden" });
  await emit({ type: "answered", request: "r1", choice: "allow", answers: null, message: null });
  await f.hold(1, 24);
  await f.hold(13);
  await f.focus(672, 248, 1.5);
  await f.page.clock.runFor(21000);
  await mobile.clock.runFor(21000);
  for (const event of [
    {
      type: "toolFinished",
      changes: [],
      call: "c8",
      parent: null,
      output: "Build complete",
      error: false,
      truncated: false,
    },
    { type: "text", block: "b", text: "**Build passed.** Dark mode is ready.", parent: null, done: true },
    { type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: 42000, usage: null },
  ]) {
    await emit(event);
    await tellEvent(mobile, event);
  }
  await f.page.clock.runFor(15000);
  await mobile.clock.runFor(15000);
});
