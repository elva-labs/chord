import type { ConductQuestion } from "../src/core";

export function question(session: string, request: string, kind: ConductQuestion["kind"] = "start"): ConductQuestion & { mark: string } {
  const round = kind !== "start";
  return {
    session, request, kind, mark: request + "-mark", call: request + "-call",
    from: "/work/api", project: "/work/chord", account: "Work", harness: "codex",
    title: round ? "Planner wants another round of Review" : "Planner wants to start a session",
    line: "Claude wants to start a session in chord under Work",
    prompt: "Check how the relay handles a reconnect.", worktree: true,
    fact: "In /work/chord, in a worktree of its own. Under the project's account, Work.",
    choices: [
      { choice: "allow", label: round ? "Allow one more" : "Allow once", remembers: null, message: false },
      ...(!round ? [{ choice: "allowAlways" as const, label: "Always allow in this project", remembers: "Any session in api can start sessions in chord under the Work account without asking again.", message: false }] : []),
      { choice: "deny", label: round ? "Stop here" : "Don't allow", remembers: null, message: false },
    ],
  };
}
