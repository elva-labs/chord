import type { IntegratedEventBody, IntegratedHistory, IntegratedSnapshot } from "../src/core";
import { NOW } from "./lists";

/**
 * The conversation the mockup draws, "Bound the relay's frame queue": a
 * finished turn that changed two files and ran four commands, and a turn
 * that runs on the host's side. As its machine answers it: the history its
 * agent keeps and the snapshot of its run.
 */

const SECOND = 1000;
const MINUTE = 60 * SECOND;

type Item = IntegratedHistory["items"][number];

export const READY: Extract<IntegratedEventBody, { type: "ready" }> = {
  type: "ready",
  sessionId: "conv-relay",
  model: "opus",
  mode: null,
  effort: "high",
  version: "2.1.0",
  models: [
    { value: "opus", name: "Opus", description: "The most capable, for hard work", efforts: ["low", "medium", "high", "xhigh", "max"] },
    { value: "sonnet", name: "Sonnet", description: "Fast and capable, for every day", efforts: ["low", "medium", "high"] },
    { value: "haiku", name: "Haiku", description: "The fastest, for quick answers", efforts: [] },
  ],
  modes: [],
  efforts: ["low", "medium", "high", "xhigh", "max"],
  commands: [],
};

export function said(message: string, text: string, state: "sent" | "queued" = "sent"): IntegratedEventBody {
  return { type: "message", message, state, error: null, text, images: [] };
}

function tool(call: string, kind: "command" | "edit", input: unknown, output: string, path?: string): IntegratedEventBody[] {
  return [
    { type: "toolStarted", call, parent: null, name: kind === "edit" ? "Edit" : "Bash", kind },
    { type: "toolInput", call, parent: null, delta: null, input, truncated: false },
    {
      type: "toolFinished",
      call,
      parent: null,
      output,
      error: false,
      truncated: false,
      changes:
        path === undefined
          ? []
          : [{ path, kind: "update", to: null, content: null, truncated: false, hunks: [{ oldStart: 1, oldLines: 1, newStart: 1, newLines: 2, lines: ["-a", "+a", "+b"] }] }],
    },
  ];
}

function text(block: string, words: string): IntegratedEventBody {
  return { type: "text", block, parent: null, text: words, done: true };
}

/** Items a few seconds apart from `at`, ending at `end` where given. */
function spread(at: number, events: IntegratedEventBody[], end?: number): Item[] {
  const step = end === undefined ? SECOND : (end - at) / Math.max(1, events.length - 1);
  return events.map((event, n) => ({ at: Math.round(at + n * step), event, ...(event.type === "turnStarted" ? { model: "opus" } : {}) }));
}

const FIRST = "The relay keeps every frame for a reader that stopped reading. Bound it, and say what happens to a host's held-back output.";
const SECOND_ASK = "Also bound the host side the same way and run the relay tests.";

/** The first turn, finished. */
function firstTurn(at: number): Item[] {
  return spread(
    at,
    [
      said("m1", FIRST),
      { type: "turnStarted", messages: ["m1"] },
      text("b1", "The queue in `relay/frames.rs` grows without limit while a reader is slow. I'll cap it at 256 frames and drop the reader past that, so it reconnects and resyncs."),
      ...tool("c1", "edit", { file_path: "relay/frames.rs" }, "ok", "relay/frames.rs"),
      ...tool("c2", "edit", { file_path: "relay/held.rs" }, "ok", "relay/held.rs"),
      ...tool("c3", "command", { command: "cargo build -p relay" }, "ok"),
      ...tool("c4", "command", { command: "cargo test -p relay frames" }, "ok"),
      ...tool("c5", "command", { command: "cargo test -p relay held" }, "ok"),
      ...tool("c6", "command", { command: "cargo clippy -p relay" }, "ok"),
      text("b2", "Held-back output on a host is capped at 4 MB; past that the oldest is dropped and the reader is told it missed some."),
      { type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: 190 * SECOND, usage: null },
    ],
    at + 190 * SECOND,
  );
}

/** The second turn, running since `at`. */
function runningTurn(at: number): Item[] {
  return spread(at, [
    said("m2", SECOND_ASK),
    { type: "turnStarted", messages: ["m2"] },
    text("b3", "Doing the host side now: `HeldOutput` takes the same cap."),
    ...tool("c7", "edit", { file_path: "host/held.rs" }, "ok", "host/held.rs"),
    { type: "toolStarted", call: "c8", parent: null, name: "Bash", kind: "command" },
    { type: "toolInput", call: "c8", parent: null, delta: null, input: { command: "cargo test -p relay" }, truncated: false },
    { type: "context", used: 76_000, size: 200_000 },
  ]);
}

/** The history of the relay session while its second turn runs. */
export function relayHistory(): IntegratedHistory {
  return { items: [...firstTurn(NOW - 20 * MINUTE), ...runningTurn(NOW - 72 * SECOND)], cut: false };
}

/** The history of the relay session once its second turn is done. */
export function relayDone(): IntegratedHistory {
  const items = relayHistory().items;
  const last = items[items.length - 1].at;
  return {
    items: [
      ...items,
      { at: last + 2 * MINUTE, event: { type: "toolFinished", call: "c8", parent: null, output: "test result: ok", error: false, truncated: false, changes: [] } },
      { at: last + 2 * MINUTE, event: text("b4", "Both sides are capped and the relay tests pass.") },
      {
        at: last + 2 * MINUTE,
        event: { type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: 124 * SECOND, usage: null },
      },
    ],
    cut: false,
  };
}

/** The snapshot of the relay session's run, working on its second turn,
    or at rest where `working` is false. */
export function relaySnapshot(working = true): IntegratedSnapshot {
  return {
    run: "run-2",
    state: working ? "working" : "idle",
    turn: working,
    settings: { model: "opus", mode: null, effort: "high" },
    efforts: READY.efforts,
    ready: READY,
    requests: [],
    messages: [],
    limits: null,
  };
}

/** A permission the running turn waits on: to run the relay's tests. */
export const ASKS_TO_RUN: Extract<IntegratedEventBody, { type: "permissionAsked" }> = {
  type: "permissionAsked",
  request: "r1",
  call: "c8",
  parent: null,
  tool: "Bash",
  description: "Runs the relay tests.",
  input: { command: "cargo test -p chord-core relay::", description: "Runs the relay's tests." },
  readsOnly: false,
  choices: [
    { choice: "allow", remembers: null, message: false },
    { choice: "allowSession", remembers: "Allow cargo test for this session", message: false },
    { choice: "deny", remembers: null, message: true },
    { choice: "allowAlways", remembers: "Allow cargo test in this project", message: false },
  ],
} as never;
