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

export const images: Presentation = {
  id: "pictures", at: NOW, caption: null,
  files: [0, 1, 2].map(index => ({ index, name: index + ".png", size: 40, kind: "image" })),
};

export function pictures(shape: "nested" | "changed" | "direct" | "absent") {
  const parent = shape === "nested" ? "helper" : null;
  const events: IntegratedEventBody[] = [{ type: "turnStarted", messages: [] }];
  events.push(text("first", "Preparing pictures."));
  if (parent) events.push({ type: "toolStarted", parent: null, call: parent, name: "Agent", kind: "agent" });
  if (shape !== "absent") {
    const call = "pictures-call";
    const input = { files: images.files.map(file => "/gallery/" + file.name) };
    events.push({ type: "toolStarted", parent, call, kind: "mcp", name: shape === "changed" ? "present" : "mcp__chord__present" },
      { type: "toolInput", parent, call, input: shape === "changed" ? { arguments: input } : input, delta: null, truncated: false });
    const done = finish(call);
    if (done.type === "toolFinished") done.parent = parent;
    events.push(done);
  }
  if (parent) events.push(finish(parent));
  return [...events, text("last", "Pictures ready."), end()].map((event, i) => ({ event, at: NOW + 2 * i - (shape === "absent" ? 3 : 6) }));
}
