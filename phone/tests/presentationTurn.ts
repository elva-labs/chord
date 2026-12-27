import type { IntegratedEventBody } from "../src/core";
import { end, finish, text, tool } from "../src/demo/sample";
import type { Presentation } from "../src/presentations";
import { NOW } from "./lists";

export const journal: Presentation[] = ["Ferry times", "Pier map"].map((caption, i) => ({
  id: String(i), caption, at: NOW + i, files: [{ index: 0, name: i + ".md", size: 40, kind: "document" }],
}));

export function turn(live: boolean): IntegratedEventBody[] {
  const events: IntegratedEventBody[] = [{ type: "turnStarted", messages: [] }];
  for (const { id: call, caption } of journal) {
    events.push(...tool("work" + call, "ls"));
    events.push({ type: "toolStarted", parent: null, call, kind: "mcp", name: "mcp__chord__present" });
    const input = { files: ["/work/" + call + ".md"], caption };
    const source = JSON.stringify(input);
    const base = { type: "toolInput", parent: null, call, truncated: false } as const;
    if (live) {
      for (const delta of [source.slice(0, 12), source.slice(12)]) events.push({ ...base, delta, input: null });
      if (call === "1") events.push({ ...base, delta: null, truncated: true, input: null });
    } else events.push({ ...base, delta: null, input: call === "0" ? input : source });
    events.push(finish(call));
  }
  return [...events, text("closing", live ? "Both files are ready." : "Saved reply."), end()];
}
