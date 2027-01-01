import { installFakeCore, startNew, DEFAULT_FIXTURE } from "../../tests/e2e/fake";
import type { Film } from "./capture";
export const harbor = "/home/ada/dev/harbor",
  lighthouse = "/home/ada/dev/lighthouse",
  tidepool = "/home/ada/dev/tidepool";
export const light = {
  appearance: "light",
  look: "modern",
  palette: "mono",
  backgrounds: { mono: { dots: [{ hue: 235, chroma: 0.6 }], harmony: "single", strength: 0.75, grain: 0 } },
  cards: { mono: 0.15 },
};
export const title = "Rename the token cache";
export const fixture = {
  ...DEFAULT_FIXTURE,
  status: [
    { path: "src/cache/mod.rs", status: "M", add: 18, del: 6, binary: false },
    { path: "src/lib.rs", status: "M", add: 2, del: 2, binary: false },
    { path: "tests/cache.rs", status: "M", add: 31, del: 8, binary: false },
  ],
};
export async function open(f: Film, settings = {}, options = {}, init?: () => Promise<void>) {
  const p = f.page;
  await p.clock.install({ time: new Date(2027, 0, 1, 9, 41) });
  await installFakeCore(p, {
    open: [harbor, lighthouse, tidepool],
    fixture,
    settings: { integrated: ["claude-code"], ...light, ...settings },
    ...options,
  });
  await init?.();
  await p.goto("/");
  await f.id("start-agent").click({ timeout: 45000 });
  // Give the recording its own model catalogue before the first session starts.
  await p.evaluate(() => {
    const core = window.__integrated;
    const emit = core.emit.bind(core);
    core.emit = (id, event) => {
      if (event.type === "ready") {
        const rename = (model: string) => {
          if (model === "claude-sonnet-5-5") return "claude-sonnet-5-6";
          if (model === "gpt-5-codex") return "gpt-6.3-astra";
          return model;
        };
        event = {
          ...event,
          model: rename(event.model),
          models: event.models.map((m) =>
            m.value === "gpt-5-codex" ? { ...m, value: rename(m.value), name: "GPT-6.3-Astra" } : m,
          ),
        };
      }
      emit(id, event);
    };
  });
  await startNew(p);
  await f.id("conversation").waitFor();
}
export async function name(f: Film, id = "int-1", label = title) {
  await f.agent(`f.emit("${id}",{type:"titled",title:${JSON.stringify(label)}})`);
}
export async function say(f: Film, text: string, id = "int-1") {
  await f.agent(
    `f.emit("${id}",{type:"text",block:crypto.randomUUID(),parent:null,text:${JSON.stringify(text)},done:true})`,
  );
}
export async function send(f: Film, text: string, id = "int-1") {
  await f.agent(`f.send("${id}",crypto.randomUUID(),${JSON.stringify(text)});f.startTurn("${id}")`);
  await f.page.clock.runFor(15000);
}
export async function request(
  f: Film,
  tool: string,
  payload: object,
  session = "integrated-session-1",
  cwd = harbor,
) {
  await f.page.evaluate(
    ({ tool, payload, session, cwd }) => {
      window["__" + tool + "Request"]({ id: crypto.randomUUID(), cwd, session, ...payload });
    },
    { tool, payload, session, cwd },
  );
}
export async function start(
  f: Film,
  label: string,
  prompt: string,
  extra = {},
  session = "integrated-session-1",
  project = harbor,
) {
  await request(
    f,
    "conduct",
    { tool: "start", arguments: { project, name: label, prompt, ...extra } },
    session,
    project,
  );
  const allow = f.id("conduct-once");
  await allow
    .or(f.id("started-session").filter({ hasText: label }))
    .first()
    .waitFor();
  if (await allow.isVisible()) {
    await f.page.clock.runFor(1200);
    await f.focus(510, 442, 1.6);
    await f.hold(12);
    await f.click(allow);
  }
  await f.id("started-session").filter({ hasText: label }).first().waitFor();
  const child = await f.page.evaluate(() => window.__integrated.calls.findLast((c) => c.method === "start"));
  await f.agent(`f.startTurn("${child.id}")`);
  return child;
}
export async function prompt(f: Film, words: string) {
  const input = f.id("composer-input").filter({ visible: true });
  await f.click(input);
  await f.type(words);
  await f.page.keyboard.press("Enter");
  await f.page.waitForFunction(
    (words) => window.__integrated.calls.some((c) => c.method === "send" && c.text === words),
    words,
  );
  const id = await f.page.evaluate(() => window.__integrated.calls.findLast((c) => c.method === "send").id);
  await f.agent(`f.startTurn("${id}")`);
  await f.page.clock.runFor(25000);
  return id;
}
export async function show(
  f: Film,
  file: string,
  source: string,
  from: number,
  to: number,
  note: string,
  project = harbor,
) {
  await f.page.evaluate(({ file, source }) => window.__disk.write(file, source), { file, source });
  await request(f, "show", { path: project + "/" + file, from, to, note }, "integrated-session-1", project);
  await f.id("viewer-note").waitFor();
  await f.page.locator("[data-moving]").waitFor({ state: "detached" });
  await f.page.clock.runFor(1200);
}
export async function diagram(f: Film, source: string, caption: string, chart?: string, project = harbor) {
  const file = project + "/docs/flow.mmd",
    page = project + "/docs/latency.html";
  await f.page.evaluate(
    ({ file, source, page, chart }) => {
      window.__diagrams = { [file]: source };
      window.__pages = { [page]: chart };
    },
    { file, source, page, chart },
  );
  await request(
    f,
    "present",
    { files: chart ? [file, page] : [file], caption },
    "integrated-session-1",
    project,
  );
  await f.id("media-diagram").locator("img").waitFor();
  await f.page.clock.runFor(1200);
}
