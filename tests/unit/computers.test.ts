import { beforeEach, describe, expect, it } from "vitest";
import {
  callSettled,
  clients,
  conductedElsewhere,
  conductsHere,
  elsewhere,
  heardAsking,
  heardConductedThere,
  heardSized,
  here,
  othersNamed,
  resetSizes,
  sizedElsewhere,
  theOtherOn,
  waitsThere,
} from "$lib/computers.svelte";
import { Conversation } from "$lib/conversation.svelte";
import type { By } from "$lib/core";
import { fakeIntegrated } from "../fakeIntegrated";

const LAPTOP: By = { client: "c-laptop", label: "laptop" };
const STUDIO: By = { client: "c-studio", label: "studio" };
const M1 = "11111111-1111-4111-8111-111111111111";
const M2 = "22222222-2222-4222-8222-222222222222";

beforeEach(() => {
  clients.me = LAPTOP;
  clients.byHost = {};
  resetSizes();
});

describe("the window a terminal is sized for", () => {
  it("is said where it is another computer's, with its size, and not where it is this one's", () => {
    const id = "chord://lab#pty-1";
    expect(sizedElsewhere(id)).toBeNull();
    expect(sizedElsewhere(null)).toBeNull();
    heardSized({ id, cols: 90, rows: 20, by: STUDIO });
    expect(sizedElsewhere(id)).toEqual({ cols: 90, rows: 20, label: "studio" });
    expect(sizedElsewhere("chord://lab#pty-2")).toBeNull();
    heardSized({ id, cols: 120, rows: 40, by: LAPTOP });
    expect(sizedElsewhere(id)).toBeNull();
  });
});

describe("a call another computer carries out", () => {
  it("is found by its session, tool and arguments in any order, and says while it waits there", () => {
    clients.byHost["chord://lab"] = [
      { ...LAPTOP, since: 1 },
      { ...STUDIO, since: 2 },
    ];
    heardConductedThere({
      id: "c-9",
      tool: "start",
      arguments: { prompt: "Fix it", project: "/p", deadline: 5 },
      cwd: "chord://lab/p",
      session: "tok",
      conductor: STUDIO.client,
    });
    const args = { project: "/p", prompt: "Fix it" };
    expect(conductedElsewhere("tok", "start", args)).toEqual({ label: "studio", waiting: false });
    expect(conductedElsewhere("other", "start", args)).toBeNull();
    expect(conductedElsewhere("tok", "send", args)).toBeNull();
    expect(conductedElsewhere("tok", "start", { ...args, prompt: "Else" })).toBeNull();
    heardAsking({ id: "c-9", asking: true, conductor: STUDIO.client, session: "tok", host: "chord://lab" });
    expect(conductedElsewhere("tok", "start", args)).toEqual({ label: "studio", waiting: true });
    // Handed to this window, it is carried out here.
    callSettled("c-9");
    expect(conductedElsewhere("tok", "start", args)).toBeNull();
  });
});

describe("which computer an action came from", () => {
  it("names another computer and nothing for this one or none", () => {
    expect(elsewhere(STUDIO)).toBe("studio");
    expect(elsewhere(LAPTOP)).toBeNull();
    expect(elsewhere(undefined)).toBeNull();
    // A desktop's own core, or an older one, names no client.
    expect(elsewhere({ client: "", label: "" })).toBeNull();
    expect(elsewhere({ client: "c-box", label: "" })).toBe("another computer");
    expect(here(LAPTOP)).toBe(true);
  });

  it("names the one other computer a refusal came from, and no guess where several are", () => {
    expect(theOtherOn("chord://lab")).toBe("another computer");
    clients.byHost["chord://lab"] = [
      { ...LAPTOP, since: 1 },
      { ...STUDIO, since: 2 },
    ];
    expect(theOtherOn("chord://lab")).toBe("studio");
    expect(othersNamed("chord://lab")).toBe("studio");
    clients.byHost["chord://lab"].push({ client: "c-box", label: "box", since: 3 });
    expect(theOtherOn("chord://lab")).toBe("another computer");
    expect(othersNamed("chord://lab")).toBe("studio and box");
    expect(theOtherOn(null)).toBe("another computer");
  });
});

describe("an agent's calls several computers hear", () => {
  it("are carried out here only where they name no conductor or this one", () => {
    expect(conductsHere({})).toBe(true);
    expect(conductsHere({ conductor: "c-laptop" })).toBe(true);
    expect(conductsHere({ conductor: "c-studio" })).toBe(false);
  });

  it("say a session waits on the user on the computer that asks, until it is answered", () => {
    clients.byHost["chord://lab"] = [
      { ...LAPTOP, since: 1 },
      { ...STUDIO, since: 2 },
    ];
    const asking = { id: "c-1", asking: true, conductor: "c-studio", session: "lead", host: "chord://lab" };
    heardAsking(asking);
    expect(waitsThere("lead")).toBe("studio");
    heardAsking({ ...asking, asking: false });
    expect(waitsThere("lead")).toBeNull();
    // This window's own asks are its own to draw.
    heardAsking({ ...asking, conductor: "c-laptop" });
    expect(waitsThere("lead")).toBeNull();
    heardAsking({ ...asking, id: "c-2" });
    callSettled("c-2");
    expect(waitsThere("lead")).toBeNull();
  });
});

/** A conversation that hears a session's events as a window does, with
    what is done while `as` names a computer done on that one. */
function heard() {
  const fake = fakeIntegrated();
  const conversation = new Conversation(() => 1_000);
  fake.subscribe((event) => {
    const { id: _id, ...body } = event;
    conversation.apply(body as Parameters<Conversation["apply"]>[0]);
  });
  const id = fake.start({ agent: "claude-code", project: "/repo", model: "sonnet" }).id;
  return {
    fake,
    conversation,
    id,
    as: (who: By | undefined) => {
      fake.by = who ?? null;
    },
  };
}

describe("a conversation that keeps where each action came from", () => {
  it("keeps the computer a message came from, and not the one that took it back", () => {
    const { fake, conversation, id, as } = heard();
    as(STUDIO);
    fake.send(id, M1, "from studio");
    fake.turn(id, "answered");
    expect(conversation.messages[M1].by).toEqual(STUDIO);
    as(undefined);
    fake.send(id, M2, "from here");
    expect(conversation.messages[M2].by).toBeUndefined();
  });

  it("keeps the computer a permission and a question were answered on", () => {
    const { fake, conversation, id, as } = heard();
    fake.startTurn(id);
    const call = fake.startTool(id, "Bash", { command: "npm test" });
    const asked = fake.ask(id, "Bash", { command: "npm test" }, { call });
    as(STUDIO);
    fake.answer(id, asked, "allow");
    const step = conversation.entries
      .flatMap((entry) => (entry.kind === "agent" ? entry.parts : []))
      .find((part) => part.kind === "tool" && part.call === call);
    expect(step?.kind === "tool" ? step.answer : null).toEqual({ choice: "allow", message: null, by: STUDIO });
    const question = fake.question(id, [{ question: "Every client?", header: "Reset", options: [], multiple: false }]);
    fake.reply(id, question, [["Every client"]]);
    const part = conversation.entries
      .flatMap((entry) => (entry.kind === "agent" ? entry.parts : []))
      .find((one) => one.kind === "question");
    expect(part?.kind === "question" ? [part.outcome, part.by] : null).toEqual(["answered", STUDIO]);
  });

  it("keeps the computer that stopped it", async () => {
    const { fake, conversation, id, as } = heard();
    as(STUDIO);
    fake.stop(id);
    await expect.poll(() => conversation.ended?.by).toEqual(STUDIO);
  });

  it("keeps the computer that took it back on the line it leaves", () => {
    const { fake, conversation, id } = heard();
    fake.send(id, M1, "first");
    fake.turn(id, "answered");
    fake.send(id, M2, "second");
    fake.turn(id, "answered");
    expect(conversation.rewound(M2, 2_000, STUDIO)).toEqual([M2]);
    expect(conversation.entries.find((entry) => entry.kind === "rewound")).toMatchObject({ by: STUDIO });
  });
});
