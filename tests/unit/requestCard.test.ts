import { describe, expect, it, vi } from "vitest";
import { flushSync } from "svelte";
import { fireEvent, render, screen } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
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

  type Offers = Extract<IntegratedEventBody, { type: "permissionAsked" }>["choices"];
  const offers = (...choices: Offers[number]["choice"][]): Offers =>
    choices.map((choice) => ({ choice, remembers: choice.startsWith("allow") && choice !== "allow" ? "Bash(ls:*)" : null, message: false }));
  const permission = (choices: Offers, more: object = {}) =>
    ({
      type: "permissionAsked",
      request: "p-1",
      call: null,
      parent: null,
      tool: "Bash",
      input: { command: "ls" },
      truncated: false,
      description: null,
      path: null,
      readsOnly: false,
      choices,
      ...more,
    }) as IntegratedEventBody;
  const press = (key: string) => fireEvent.keyDown(document.activeElement!, { key });
  const conduct = { title: "Planner wants to start a session", caller: "Planner", fact: "", prompt: "Go" };

  // Whatever a request offers, and in whatever order, the digits mean the
  // same: 2 and 4 never refuse, 3 and 5 never allow.
  const kinds: [string, Offers, object][] = [
    ["with every answer", offers("allow", "allowSession", "allowAlways", "deny", "cancel"), {}],
    ["without the session's", offers("allow", "deny", "allowAlways", "cancel"), {}],
    ["with yes and no alone", offers("allow", "deny"), {}],
    ["with no first", offers("deny", "allow"), {}],
    ["that can stop the turn and not always allow", offers("allow", "allowSession", "deny", "cancel"), {}],
    ["to open a page", offers("allow", "deny"), { page: "https://example.com/sign-in" }],
    ["to start a session", offers("allow", "allowAlways", "deny"), { conduct }],
    ["for another round", offers("allow", "deny"), { conduct }],
  ];
  const KEYS = { allow: "1", allowSession: "2", deny: "3", allowAlways: "4", cancel: "5" } as const;
  for (const [name, choices, more] of kinds)
    for (const key of ["0", "1", "2", "3", "4", "5", "6", "9"])
      it(`takes ${key} for its own answer or none, in a request ${name}`, async () => {
        vi.useFakeTimers();
        try {
          const answers = given();
          card(permission(choices, more), answers);
          screen.getByTestId("choice-allow").focus();
          const offer = choices.find((each) => KEYS[each.choice] === key);
          await press(key);
          flushSync();
          if (offer === undefined) {
            expect(screen.getByTestId("choice-means").textContent?.trim()).toBe(
              `There is no ${key} here. ${"page" in more ? "Skip" : "Don't allow"} is 3.`,
            );
            await vi.advanceTimersByTimeAsync(1_000);
            await press(key);
            expect(answers.answer).not.toHaveBeenCalled();
            expect(answers.openPage).not.toHaveBeenCalled();
            return;
          }
          if (!("conduct" in more) && (offer.choice === "allowAlways" || offer.choice === "cancel")) {
            expect(answers.answer).not.toHaveBeenCalled();
            await vi.advanceTimersByTimeAsync(1_000);
            await press(key);
          }
          if ("page" in more && offer.choice === "allow") expect(answers.openPage).toHaveBeenCalledTimes(1);
          else expect(answers.answer.mock.calls.map((call) => call[1])).toEqual([offer.choice]);
        } finally {
          vi.useRealTimers();
        }
      });

  it("forgets the digit it said something of once the keyboard is on another answer", async () => {
    vi.useFakeTimers();
    try {
      const answers = given();
      card(permission(offers("allow", "deny", "allowAlways")), answers);
      screen.getByTestId("choice-allow").focus();
      await press("2");
      flushSync();
      expect(screen.getByTestId("choice-means")).toHaveTextContent("There is no 2 here. Don't allow is 3.");
      await press("ArrowRight");
      flushSync();
      expect(screen.getByTestId("choice-means")).toHaveTextContent("Refuses this call and the turn goes on.");
      await press("4");
      await vi.advanceTimersByTimeAsync(1_000);
      flushSync();
      expect(screen.getByTestId("choice-means")).toHaveTextContent("Press 4 again to take it.");
      await press("ArrowLeft");
      flushSync();
      // Marked anew, not taken.
      await press("4");
      expect(answers.answer).not.toHaveBeenCalled();
      await vi.advanceTimersByTimeAsync(1_000);
      await press("4");
      expect(answers.answer).toHaveBeenCalledTimes(1);
    } finally {
      vi.useRealTimers();
    }
  });

  it("counts the digits anywhere on the card but in a field, and a click gives the keyboard to the card itself", async () => {
    const answers = given();
    const choices = offers("allow", "deny");
    choices[1].message = true;
    card(permission(choices, { input: { command: "ls", timeout: 5 } }), answers);
    await userEvent.click(screen.getByTestId("permission-object"));
    expect(document.activeElement).toBe(screen.getByTestId("permission-dock"));
    await press("2");
    flushSync();
    expect(screen.getByTestId("choice-means")).toHaveTextContent("There is no 2 here. Don't allow is 3.");
    expect(document.activeElement).toBe(screen.getByTestId("permission-dock"));
    screen.getByTestId("permission-whole").focus();
    await press("3");
    const words = await screen.findByTestId("deny-words");
    await vi.waitFor(() => expect(document.activeElement).toBe(words));
    expect(await press("1")).toBe(true);
    expect(answers.answer).not.toHaveBeenCalled();
  });

  const every = offers("allow", "allowSession", "deny", "allowAlways", "cancel");

  for (const [passed, open] of [["choice-allowSession", false], ["choice-allowAlways", true]] as const)
    for (const key of [" ", "{Enter}", "no dont do that"])
      it(`answers nothing for "${key}" after a click that passed over ${passed}`, async () => {
        vi.useFakeTimers();
        const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
        try {
          const answers = given();
          card(permission(every), answers);
          if (open) await user.click(screen.getByTestId("choice-more"));
          await vi.advanceTimersByTimeAsync(1_000);
          await user.hover(screen.getByTestId(passed));
          await user.click(screen.getByTestId("permission-object"));
          expect(document.activeElement).toBe(screen.getByTestId("permission-dock"));
          await user.keyboard(key);
          expect(document.activeElement).toBe(screen.getByTestId("permission-dock"));
          expect(answers.answer).not.toHaveBeenCalled();
        } finally {
          vi.useRealTimers();
        }
      });

  it("goes from a clicked card to the answers by Tab and the arrows, never to where the pointer passed", async () => {
    const answers = given();
    card(permission(every), answers);
    const dock = screen.getByTestId("permission-dock");
    for (const [key, at] of [
      // The fold that shows the whole request comes first.
      ["{Tab}{Tab}", "choice-allow"],
      ["{ArrowDown}", "choice-allow"],
      ["{ArrowRight}", "choice-allow"],
      ["{Home}", "choice-allow"],
      ["{ArrowUp}", "choice-more"],
      ["{ArrowLeft}", "choice-more"],
      ["{End}", "choice-more"],
    ]) {
      screen.getByTestId("choice-allow").focus();
      await userEvent.hover(screen.getByTestId("choice-allowSession"));
      await userEvent.click(screen.getByTestId("permission-object"));
      expect(document.activeElement).toBe(dock);
      await userEvent.keyboard(key);
      expect(document.activeElement, key).toBe(screen.getByTestId(at));
    }
    await userEvent.keyboard("{Home}{Enter}");
    expect(answers.answer.mock.calls.map((call) => call[1])).toEqual(["allow"]);
  });

  for (const opened of ["3 on the card", "3 on an answer", "Enter on Don't allow", "a click on Don't allow"])
    it(`allows nothing for Space or Enter after Esc from the words opened by ${opened}`, async () => {
      const answers = given();
      const choices = offers("allow", "deny");
      choices[1].message = true;
      card(permission(choices), answers);
      const dock = screen.getByTestId("permission-dock");
      if (opened === "3 on the card") await userEvent.click(screen.getByTestId("permission-object"));
      else if (opened === "3 on an answer") screen.getByTestId("choice-allow").focus();
      else screen.getByTestId("choice-deny").focus();
      if (opened.startsWith("3")) await userEvent.keyboard("3");
      else if (opened.startsWith("Enter")) await userEvent.keyboard("{Enter}");
      else await userEvent.click(screen.getByTestId("choice-deny"));
      await vi.waitFor(() => expect(document.activeElement).toBe(screen.getByTestId("deny-words")));
      await userEvent.keyboard("{Escape}");
      expect(screen.queryByTestId("deny-words")).toBeNull();
      expect(document.activeElement).toBe(dock);
      await userEvent.keyboard(" {Enter}");
      expect(document.activeElement).toBe(dock);
      expect(answers.answer).not.toHaveBeenCalled();
      await userEvent.keyboard("{ArrowDown}");
      expect(document.activeElement).toBe(screen.getByTestId("choice-allow"));
    });

  it("leaves the keyboard on the card after a click on an answer it does not take yet", async () => {
    const answers = given();
    const { conversation, request } = asked(permission(offers("allow", "deny")));
    render(RequestCard, { request, conversation, agent: "Claude", who: null, root: "/work", armed: false, id: "s1", answers });
    await userEvent.click(screen.getByTestId("choice-allow"));
    expect(document.activeElement).toBe(screen.getByTestId("permission-dock"));
    expect(answers.answer).not.toHaveBeenCalled();
  });

  it("marks an answer behind More from a clicked card, for the same digit alone to take", async () => {
    vi.useFakeTimers();
    const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
    try {
      const answers = given();
      card(permission(every), answers);
      await user.click(screen.getByTestId("permission-object"));
      await user.keyboard("4");
      await vi.advanceTimersByTimeAsync(1_000);
      expect(screen.getByTestId("choice-allowAlways")).toHaveClass("marked");
      expect(screen.getByTestId("choice-means")).toHaveTextContent("Press 4 again to take it.");
      await user.keyboard(" {Enter}");
      expect(answers.answer).not.toHaveBeenCalled();
      await user.keyboard("4");
      expect(answers.answer.mock.calls.map((call) => call[1])).toEqual(["allowAlways"]);
    } finally {
      vi.useRealTimers();
    }
  });

  it("gives the keyboard to a question's card by a click, where a lone question's options are counted", async () => {
    const question = { question: "Which one?", header: null, multiple: false, optional: false, other: false, secret: false,
      options: [{ label: "One", description: null }, { label: "Two", description: null }] };
    const ask = (questions: object[]) => ({ type: "questionAsked", request: "q-1", call: null, parent: null, questions }) as IntegratedEventBody;
    const answers = given();
    card(ask([question]), answers);
    await userEvent.click(screen.getByText("Which one?"));
    expect(document.activeElement).toBe(screen.getByTestId("question-dock"));
    await userEvent.keyboard(" {Enter}3");
    expect(answers.reply).not.toHaveBeenCalled();
    await userEvent.keyboard("{ArrowDown}");
    expect(document.activeElement).toBe(screen.getAllByTestId("question-option")[0]);
    await userEvent.click(screen.getByText("Which one?"));
    await userEvent.keyboard("2");
    expect(answers.reply.mock.calls).toEqual([["q-1", [["Two"]]]]);
  });

  it("picks nothing by a digit on the card of several questions", async () => {
    const question = (text: string) => ({ question: text, header: null, multiple: false, optional: false, other: false, secret: false,
      options: [{ label: "One", description: null }, { label: "Two", description: null }] });
    const answers = given();
    card({ type: "questionAsked", request: "q-1", call: null, parent: null, questions: [question("First?"), question("Second?")] } as IntegratedEventBody, answers);
    await userEvent.click(screen.getByText("Second?"));
    expect(document.activeElement).toBe(screen.getByTestId("question-dock"));
    await userEvent.keyboard("2{Enter}");
    expect(answers.keepDraft).not.toHaveBeenCalled();
    expect(answers.reply).not.toHaveBeenCalled();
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
