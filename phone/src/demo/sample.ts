import type { IntegratedEventBody as Event, IntegratedHistory, IntegratedSnapshot, PermissionChoice } from "../core";
import type { ListedSession } from "../phone";

export const backgrounds = {
  files: ["Warm grey.html", "Black.html"], caption: "Two backgrounds for the recipe book",
};
export const machine = "sample";
export const firstReply = "This is a prepared reply. Your message stayed on this phone, and no agent read it. With your own computer paired, the agent in this session answers here.";
/** What the agent leaves to the user, and what comes of it. */
export const publish = {
  command: "npm run publish", block: "about",
  output: ["Building 24 pages\n", "Sending 3 changed files\n", "The site is online.\n"],
  reply: "The site is online, and I opened both links there. They work.",
  stopped: "You stopped it, so the site is online as it was, with the broken links.",
};
export const nextReply = "Another prepared reply. Nothing was sent.";

export function outcome(token: string, choice: PermissionChoice, answer?: string) {
  if (token === "packages") return choice === "deny"
    ? "Then I'll leave the tests to you. The packages are updated, but not tested."
    : "All 42 tests pass with the new packages. Nothing broke.";
  const start = !answer ? "I went with warm grey, which is closest to the light theme."
    : answer === "Black" || answer === "Warm grey" ? answer + " it is." : "Thanks, that settles it.";
  return start + " The dark theme is in and follows the phone's setting. I checked every page, and all text is easy to read.";
}

export function text(block: string, words: string): Event {
  return { type: "text", block, parent: null, text: words, done: true };
}

export function end(interrupted = false): Event {
  return { type: "turnEnded", outcome: interrupted ? "interrupted" : "done", error: null, durationMs: null, usage: null, totalCostUsd: null };
}

export function finish(call: string, path?: string): Event {
  return {
    type: "toolFinished", call, parent: null, output: "Done", error: false, truncated: false,
    changes: path ? [{ path, kind: "update", to: null, content: null, truncated: false, hunks: [] }] : [],
  };
}

export function tool(call: string, value: string, edit = false, running = false): Event[] {
  return [
    { type: "toolStarted", call, parent: null, name: edit ? "Edit" : "Bash", kind: edit ? "edit" : "command" },
    { type: "toolInput", call, parent: null, delta: null, input: edit ? { file_path: value } : { command: value }, truncated: false },
    ...running ? [] : [finish(call, edit ? value : undefined)],
  ];
}

type Request = IntegratedSnapshot["requests"][number];

export function session(token: string, title: string, minutes: number, prompt: string, ageMinutes: number, steps: Event[], ask?: Request) {
  const now = Date.now();
  const project = token === "links" ? "website" : "recipes";
  const started = now - ageMinutes * 60_000;
  const row: ListedSession = {
    token, machine, title, project, projectName: project, harness: "claude-code", started,
    lastTurn: now - minutes * 60_000, running: token === "start", live: true, held: true,
    terminal: false, unread: false, run: token,
    waits: ask ? ask.type === "questionAsked" ? "question" : "permission" : null,
    waitsFor: ask ? ask.type === "questionAsked" ? ask.questions[0].question : "Wants to run npm test" : null,
  };
  const events: Event[] = [
    { type: "message", message: token, state: "sent", text: prompt, images: [], error: null },
    { type: "turnStarted", messages: [token] },
    ...steps, { type: "context", used: 42000, size: 200000 },
    ...ask ? [ask] : row.running ? [] : [end()],
  ];
  // The About page edit takes half a minute between tool start and finish.
  const elapsed = (index: number) => index * 6000 + (token === "links" && index >= 4 ? 18000 : 0);
  const history: IntegratedHistory = {
    cut: false,
    items: events.map((event, i) => ({
      event, at: started + elapsed(i), model: "opus",
    })),
  };
  const efforts = ["low", "medium", "high"];
  const settings = { model: "opus", mode: "default", effort: "high" };
  const snapshot: IntegratedSnapshot = {
    run: token, state: ask ? "asking" : row.running ? "working" : "idle", turn: !!ask || !!row.running,
    settings, efforts, requests: ask ? [ask] : [], messages: [], limits: null,
    ready: {
      type: "ready", sessionId: token, ...settings, version: null, efforts,
      models: ["Opus", "Sonnet", "Haiku"].map(name => ({ value: name.toLowerCase(), name, description: null, efforts })),
      modes: [
        { value: "default", name: "Ask first", description: "Ask before changing files." },
        { value: "acceptEdits", name: "Accept edits", description: "Allow changes to files." },
      ],
      commands: [{ name: "review", description: "Review changes", skill: false, builtin: true, hint: null, source: null }],
    },
  };
  const openCall = token === "start" ? "build" : ask?.call ?? null;
  return { row, history, snapshot, openCall };
}

export function sample() {
  return [
    session("theme", "Add a dark theme", 2, "Add a dark theme that follows the phone's setting.", 4, [
      text("intro", "The colours are all in one file, `theme.css`, so this is a small change. One thing to settle first."),
      { type: "toolStarted", call: "looks", parent: null, name: "mcp__chord__present", kind: "mcp" },
      { type: "toolInput", call: "looks", parent: null, input: backgrounds, delta: null, truncated: false },
      finish("looks"),
    ], {
      type: "questionAsked", request: "theme", call: null, parent: null,
      questions: [{
        header: "Dark theme", question: "Which dark background?", multiple: false, secret: false, other: true,
        options: [
          { label: "Warm grey", description: "Close to the paper look of the light theme." },
          { label: "Black", description: "Saves battery on most phones." },
        ],
      }],
    }),
    session("packages", "Update the packages", 5, "Update the packages and check that nothing broke.", 6, [
      ...tool("update", "npm update"), ...tool("lock", "package-lock.json", true),
      text("updated", "Three packages had newer versions. They are updated, and the tests come next."),
      ...tool("tests", "npm test", false, true),
    ], {
      type: "permissionAsked", request: "packages", call: "tests", parent: null, tool: "Bash",
      description: "Runs the tests with the new packages.", input: { command: "npm test" },
      path: null, truncated: false, readsOnly: false,
      choices: [
        { choice: "allow", remembers: null, message: false },
        { choice: "allowSession", remembers: "Allow npm test for this session", message: false },
        { choice: "deny", remembers: null, message: true },
      ],
    }),
    session("start", "Make the start page faster", 1, "The start page feels slow. Find out why and fix it.", 1.4, [
      text("pictures", "Most of the time goes to the pictures. They load at full size, so I'm making smaller copies."),
      ...tool("images", "pictures.ts", true), ...tool("build", "npm run build", false, true),
    ]),
    session("search", "Search by ingredient", 48, "Let people search recipes by ingredient.", 50, [
      text("index", "I'll add an index of ingredients and use it in the search field."),
      ...tool("index", "ingredients.ts", true), ...tool("field", "search.ts", true), ...tool("check", "npm test"),
      text("result", "Search now finds recipes by ingredient:\n\n- `tomato` finds 12 recipes\n- `tomato basil` finds the 4 that use both\n\nThe tests pass."),
    ]),
    session("links", "Fix the broken links", 1500, "Find the broken links on the site and fix them.", 1500, [
      ...tool("links", "about.html", true), text(publish.block, `Two links were broken, both on the About page. They work again.\n\nPutting the site online is yours to do: \`! ${publish.command}\``),
    ]),
  ];
}
