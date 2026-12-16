import { describe, expect, it } from "vitest";
import type { AccountClash, AccountWaiting } from "$lib/core";
import {
  bothName,
  clashLede,
  clashLines,
  singleWords,
  answerWords,
  answeredWords,
  happened,
  offerWords,
  waitingWords,
  rowLine,
  rowName,
  shown,
  teamLines,
  whenWords,
  withContext,
  workflowLines,
} from "$lib/accountChanges";
import { chordAccount } from "$lib/chordAccount.svelte";

const NOW = Date.UTC(2026, 11, 2, 12, 0, 0);

function waiting(fields: Partial<AccountWaiting>): AccountWaiting {
  return {
    kind: "agent",
    id: "r1",
    name: "Reviewer",
    from: "d1",
    fromLabel: "Mac mini",
    at: NOW - 20 * 60_000,
    incoming: null,
    here: null,
    changed: [],
    digest: "x",
    ...fields,
  };
}

const AGENT = { title: "Reviewer", model: null, effort: null, readsOnly: true };
const PROMPT_HERE = [
  "You review a change before it is merged.",
  "Read the whole diff before you comment.",
  "Point out style problems as well as bugs.",
  "End with one line: merge, or what must change first.",
].join("\n");
const PROMPT_THERE = [
  "You review a change before it is merged.",
  "Read the whole diff before you comment.",
  "Leave style to the formatter. Point out bugs, missing tests",
  "and anything that would surprise the next reader.",
  "End with one line: merge, or what must change first.",
].join("\n");

const prompt = waiting({
  here: { ...AGENT, description: PROMPT_HERE },
  incoming: { ...AGENT, description: PROMPT_THERE },
  changed: ["description"],
});

describe("a change's row", () => {
  it("names what happened, where and when", () => {
    expect(rowName(prompt)).toBe("Reviewer");
    expect(rowLine(prompt, NOW)).toBe("Its description changed on Mac mini, 20 minutes ago");
    const flow = waiting({ kind: "workflow", name: "Ship a release", incoming: { name: "Ship a release" }, at: NOW - 30 * 3_600_000 });
    expect(rowLine(flow, NOW)).toBe("New on Mac mini, yesterday");
    expect(rowLine(waiting({ here: AGENT, at: null, fromLabel: null }), NOW)).toBe("Removed on another machine");
  });

  it("names hooks and plugins, which have no name of their own", () => {
    const hooks = waiting({ kind: "hooks", id: "main", name: null, incoming: { everywhere: true }, here: { everywhere: false }, changed: ["everywhere"] });
    expect(happened(hooks)).toBe("on");
    expect(rowName(hooks)).toBe("Hooks in every project");
    expect(rowLine(hooks, NOW)).toBe("Turned on from Mac mini, 20 minutes ago");
    expect(answerWords(hooks)).toEqual({ use: "Turn them on here", keep: "Leave them off" });
    const plugins = waiting({ kind: "plugins", id: "main", name: null, incoming: { "tools/lint": { on: true } }, here: {}, changed: ["tools/lint"] });
    expect(rowName(plugins)).toBe("lint");
    expect(answerWords(plugins)).toEqual({ use: "Turn it on here", keep: "Leave it off" });
  });

  it("says a removal as removed on that machine", () => {
    const gone = waiting({ here: AGENT, incoming: null });
    expect(happened(gone)).toBe("removed");
    expect(answerWords(gone)).toEqual({ use: "Remove it here", keep: "Keep mine" });
    expect(answeredWords(gone, false)).toEqual({ line: "Reviewer stays here", sub: "It is gone on Mac mini" });
  });

  it("says what was kept once answered", () => {
    expect(answeredWords(prompt, true)).toEqual({ line: "Reviewer uses Mac mini's description", sub: null });
    expect(answeredWords(prompt, false)).toEqual({ line: "Reviewer stays as it was here", sub: "Mac mini keeps its own" });
    expect(answeredWords(prompt, true, false)).toEqual({
      line: "Reviewer is not changed here",
      sub: "The change from Mac mini no longer waited, so nothing was used",
    });
  });

  it("counts time in words", () => {
    expect(whenWords(NOW, NOW)).toBe("just now");
    expect(whenWords(NOW - 60_000, NOW)).toBe("a minute ago");
    expect(whenWords(NOW - 3 * 3_600_000, NOW)).toBe("3 hours ago");
    expect(whenWords(NOW - 3 * 86_400_000, NOW)).toBe("3 days ago");
  });
});

describe("the offer", () => {
  it("names the machine when every change is from one", () => {
    const flow = waiting({ kind: "workflow", id: "w", name: "Ship", incoming: { name: "Ship" } });
    const hooks = waiting({ kind: "hooks", id: "main", name: null, incoming: { everywhere: true }, here: { everywhere: false } });
    expect(offerWords([prompt, flow, hooks])).toEqual({
      what: "3 changes from Mac mini wait for you",
      fact: "An agent's description, a new workflow and hooks turned on. This machine keeps what it had until you say yes.",
    });
  });

  it("says other machines when they differ", () => {
    expect(offerWords([prompt, waiting({ id: "b", fromLabel: "Air" })]).what).toBe(
      "2 changes from your other machines wait for you",
    );
    expect(offerWords([prompt]).what).toBe("A change from Mac mini waits for you");
  });

  it("names what waits and where from, for the account's popover", () => {
    expect(waitingWords([prompt])).toBe("An agent's description, from Mac mini. It is not used here until you approve it.");
  });

  it("names a machine called the same as this one the other", () => {
    const here = chordAccount.overview.machineName;
    chordAccount.overview.machineName = "Mac mini";
    try {
      expect(offerWords([prompt]).what).toBe("A change from the other Mac mini waits for you");
      expect(waitingWords([prompt])).toBe(
        "An agent's description, from the other Mac mini. It is not used here until you approve it.",
      );
      expect(rowLine(prompt, NOW)).toBe("Its description changed on the other Mac mini, 20 minutes ago");
    } finally {
      chordAccount.overview.machineName = here;
    }
  });
});

describe("what a row opens to", () => {
  it("shows a prompt's lines taken out and put in, with a little around them", () => {
    const change = shown(prompt);
    expect(change.lines.map((line) => line.kind)).toEqual(["ctx", "ctx", "del", "add", "add", "ctx"]);
    expect(change.facts).toEqual([]);
    expect(change.note).toBe("Model, effort and files did not change");
  });

  it("leaves out the kept lines far from a change", () => {
    const before = "a\nb\nc\nd\ne\nf\ng\nh";
    const after = "a\nb\nc\nd\ne\nf\ng\nH";
    expect(withContext(before, after, 1)).toEqual([
      { kind: "gap", text: "" },
      { kind: "ctx", text: "g" },
      { kind: "del", text: "h" },
      { kind: "add", text: "H" },
    ]);
  });

  it("shows a changed model beside the one here", () => {
    const model = waiting({
      here: { ...AGENT, description: "x" },
      incoming: { ...AGENT, description: "x", model: { harness: "claude-code", model: "opus" } },
      changed: ["model"],
    });
    const change = shown(model);
    expect(change.lines).toEqual([]);
    expect(change.facts).toEqual([{ label: "Model", here: "Session's model", incoming: "Opus" }]);
    expect(change.note).toBe("Effort and files did not change");
  });

  it("lays a workflow's steps out as lines", () => {
    const flow = {
      name: "Ship",
      orchestrator: { agent: "claude-code", model: "opus" },
      steps: [
        { kind: "work", name: "Build", models: [{ agent: "codex", model: "default" }], parallel: 2 },
        { kind: "review", name: "Check", models: [], backTo: "Build", limit: 3 },
      ],
    };
    expect(workflowLines(flow)).toEqual([
      "Starts on Opus",
      "1. Build: work on Codex, 2 at once",
      "2. Check: review on any model, back to Build at most 3 times",
    ]);
    const change = shown(waiting({ kind: "workflow", name: "Ship", incoming: flow }));
    expect(change.lines.every((line) => line.kind === "add")).toBe(true);
  });

  it("lays a team out as members and gates", () => {
    expect(
      teamLines({ name: "T", members: [{ agent: "Reviewer" }], gates: [{ who: "Reviewer", when: "plan", touches: ["src"] }] }),
    ).toEqual(["Member: Reviewer", "Gate: Reviewer approves the plan touching src"]);
  });

  it("names a team's lead, who plans and who builds, and a change of builder alone", () => {
    expect(
      teamLines({
        name: "T",
        lead: { agent: "Developer", models: [{ harness: "claude-code", model: "opus" }] },
        plan: "Researcher",
        build: "Tester",
        members: [{ agent: "Researcher" }, { agent: "Tester" }],
        gates: [],
      }),
    ).toEqual(["Lead: Developer on Opus", "Plans: Researcher", "Builds: Tester", "Member: Researcher", "Member: Tester"]);
    // As this version writes a team the lead builds for: startOnly off.
    expect(teamLines({ name: "T", startOnly: false, members: [{ agent: "Tester" }], gates: [] })).toEqual([
      "Builds: the lead",
      "Member: Tester",
    ]);
    const moved = waiting({
      kind: "team",
      name: "T",
      incoming: { name: "T", members: [{ agent: "Tester" }], gates: [], startOnly: false },
      here: { name: "T", build: "Tester", members: [{ agent: "Tester" }], gates: [] },
      changed: ["build", "startOnly"],
    });
    expect(rowLine(moved, NOW)).toBe("Its builder changed on Mac mini, 20 minutes ago");
  });

  it("lists plugins turned on by id with where they come from", () => {
    const plugins = waiting({
      kind: "plugins",
      name: null,
      incoming: { "tools/lint": { on: true, location: "https://example.com/tools" } },
      here: {},
      changed: ["tools/lint"],
    });
    expect(shown(plugins).plugins).toEqual([{ id: "tools/lint", location: "https://example.com/tools" }]);
  });
});

describe("joining", () => {
  const clash: AccountClash = {
    kind: "agent",
    id: "r",
    name: "Reviewer",
    here: { title: "Reviewer", description: "One\nTwo\nThree\nFour\nFive\nSix\nSeven\n" },
    account: { title: "Reviewer", description: "One\nLeave style to the formatter." },
  };

  it("names the settings that differ", () => {
    expect(singleWords(["look", "key-chords", "prefs"])).toBe("look, key chords and preferences");
  });

  it("names this machine's copy as the core renames it", () => {
    expect(bothName(clash, "MacBook Air")).toBe("Reviewer (MacBook Air)");
  });

  it("shows a copy in a few lines", () => {
    expect(clashLines(clash, "account")).toEqual(["One", "Leave style to the formatter."]);
    expect(clashLines(clash, "here", 4)).toEqual(["One", "Two", "Three", "and 4 more lines"]);
  });

  it("says one clash by name and more by count", () => {
    expect(clashLede([clash])).toEqual({
      title: "A name is used on both sides",
      line: "This machine and your account each have an agent called Reviewer, and they differ. Everything else from both sides is kept as it is.",
    });
    expect(clashLede([clash, { ...clash, id: "s" }]).title).toBe("Names are used on both sides");
  });
});
