import { describe, expect, it, vi } from "vitest";
import { flushSync } from "svelte";
import { fireEvent, render, screen } from "@testing-library/svelte";
import { Conversation } from "$lib/conversation.svelte";
import type { IntegratedEventBody } from "$lib/core";
import type { QuestionDraft, RequestAnswers } from "$lib/requestAsk";
import RequestCard from "$lib/components/conversation/RequestCard.svelte";

// The card of a permission or a question answers only through what the
// window gives it, so a window without the desktop's stores can draw it.

function given() {
  return {
    answer: vi.fn(),
    openPage: vi.fn(),
    reply: vi.fn(),
    draft: vi.fn((): QuestionDraft => ({ picked: [], own: [] })),
    keepDraft: vi.fn(),
  } satisfies RequestAnswers;
}

function asked(event: IntegratedEventBody) {
  const conversation = new Conversation();
  conversation.apply(event);
  flushSync();
  return { conversation, request: conversation.requests[0] };
}

function card(event: IntegratedEventBody, answers: RequestAnswers) {
  const { conversation, request } = asked(event);
  render(RequestCard, {
    request,
    conversation,
    agent: "Claude",
    who: null,
    root: "/home/ada/dev/one",
    armed: true,
    id: "row-1",
    answers,
  });
}

describe("RequestCard", () => {
  it("answers a permission with the choice picked, through the answers it is given", async () => {
    const answers = given();
    card(
      {
        type: "permissionAsked",
        request: "p-1",
        call: null,
        parent: null,
        tool: "Bash",
        input: { command: "cargo test" },
        truncated: false,
        description: null,
        path: null,
        readsOnly: false,
        choices: [
          { choice: "allow", remembers: null, message: false },
          { choice: "deny", remembers: null, message: false },
        ],
      },
      answers,
    );
    expect(screen.getByTestId("permission-dock")).toHaveAttribute("aria-label", "Claude is waiting for you");
    await fireEvent.click(screen.getByTestId("choice-allow"));
    expect(answers.answer).toHaveBeenCalledWith("p-1", "allow", undefined);
  });

  it("keeps a question's picks through what it is given, and sends them", async () => {
    const answers = given();
    card(
      {
        type: "questionAsked",
        request: "q-1",
        call: null,
        parent: null,
        questions: [
          {
            question: "Which ones?",
            header: "Pick",
            multiple: true,
            optional: false,
            other: false,
            secret: false,
            options: [
              { label: "One", description: null },
              { label: "Two", description: null },
            ],
          },
        ],
      } as IntegratedEventBody,
      answers,
    );
    const [, two] = screen.getAllByTestId("question-option");
    await fireEvent.click(two);
    expect(answers.keepDraft).toHaveBeenLastCalledWith("q-1", expect.any(Array), { picked: [["Two"]], own: [""] });
    await fireEvent.click(screen.getByTestId("question-send"));
    expect(answers.reply).toHaveBeenCalledWith("q-1", [["Two"]]);
  });

  it("draws a request given in place of another afresh, with none of its picks", async () => {
    const answers = given();
    const question = (request: string) =>
      ({
        type: "questionAsked",
        request,
        call: null,
        parent: null,
        questions: [
          {
            question: "Which ones?",
            header: "Pick",
            multiple: true,
            optional: false,
            other: false,
            secret: false,
            options: [
              { label: "One", description: null },
              { label: "Two", description: null },
            ],
          },
        ],
      }) as IntegratedEventBody;
    const first = asked(question("q-1"));
    const second = asked(question("q-2"));
    const props = {
      conversation: first.conversation,
      agent: "Claude",
      who: null,
      root: "/home/ada/dev/one",
      armed: true,
      id: "row-1",
      answers,
    };
    const { rerender } = render(RequestCard, { ...props, request: first.request });
    await fireEvent.click(screen.getAllByTestId("question-option")[1]);
    expect(answers.keepDraft).toHaveBeenLastCalledWith("q-1", expect.any(Array), { picked: [["Two"]], own: [""] });
    await rerender({ ...props, conversation: second.conversation, request: second.request });
    expect(answers.draft).toHaveBeenLastCalledWith("q-2");
    await fireEvent.click(screen.getAllByTestId("question-option")[0]);
    expect(answers.keepDraft).toHaveBeenLastCalledWith("q-2", expect.any(Array), { picked: [["One"]], own: [""] });
  });
});

for (const touch of [false, true]) for (const who of [null, { name: "Worker", step: null, where: "/work" }]) it(`remembered rules reveal direction controls and zero-width characters (touch ${touch}, other session ${who !== null})`, () => {
  const { conversation, request } = asked({ type: "permissionAsked", request: "p", call: null, parent: null, tool: "Bash", input: { command: "test" }, truncated: false, description: null, path: null, readsOnly: false, choices: [{ choice: "allowSession", remembers: "scope\u202eend\u200b", message: false }] });
  const app = render(RequestCard, { request, conversation, agent: "Claude", who, root: "/work", armed: true, id: "rule", answers: given(), touch });
  expect(app.getAllByTestId("unseen-character")).toHaveLength(2);
  expect(app.getByTestId("choice-means").textContent).not.toContain("\u202e");
});

for (const touch of [false, true]) it(`Escape from deny preserves desktop words and clears touch words (touch ${touch})`, async () => {
  const { conversation, request } = asked({ type: "permissionAsked", request: "deny", call: null, parent: null, tool: "Bash", input: { command: "test" }, truncated: false, description: null, path: null, readsOnly: false, choices: [{ choice: "deny", remembers: null, message: true }] });
  const app = render(RequestCard, { request, conversation, agent: "Claude", who: null, root: "/work", armed: true, id: "deny", answers: given(), touch });
  await fireEvent.click(app.getByTestId("choice-deny"));
  await fireEvent.input(app.getByTestId("deny-words"), { target: { value: "Keep these words" } });
  await fireEvent.keyDown(app.getByTestId("deny-words"), { key: "Escape" });
  await fireEvent.click(app.getByTestId("choice-deny"));
  expect(app.getByTestId("deny-words")).toHaveValue(touch ? "" : "Keep these words");
});
