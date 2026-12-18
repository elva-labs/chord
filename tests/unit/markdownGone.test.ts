import { withLoginCore } from "../fakeLogins";
import { describe, expect, it, vi } from "vitest";
import { cleanup, render, screen } from "@testing-library/svelte";
import { tick } from "svelte";

vi.mock("$lib/core", () => ({ core: () => withLoginCore({}) }));

import Markdown from "$lib/components/conversation/Markdown.svelte";

// A thread draws only the turns near the view, so a reply can leave the
// page in the moment it was drawn, before its code blocks have their Copy
// and its commands their Run. One mounted after that is never unmounted,
// and keeps the conversation it belongs to for as long as the window runs.

const TEXT = "Try `! ls -la`, or this:\n\n```ts\nconst value = 1;\n```\n";

describe("a reply that leaves the page", () => {
  it("has a Copy and a Run while it stays", async () => {
    const { container } = render(Markdown, { text: TEXT, onrun: () => {} });
    expect(await screen.findByTestId("copy-code")).toBeInTheDocument();
    expect(container.querySelectorAll("[data-testid='run-command']")).toHaveLength(1);
  });

  it("has nothing mounted in it when it goes as soon as it is drawn", async () => {
    const { unmount } = render(Markdown, { text: TEXT, onrun: () => {} });
    const block = document.querySelector("div.code[data-copy-host='code']")!;
    const command = document.querySelector("[data-run]")!;
    const around = command.parentElement!;
    unmount();
    // What waited for the text to be drawn has run once these have.
    for (let turn = 0; turn < 5; turn++) await tick();
    expect(block.querySelectorAll("button")).toHaveLength(0);
    expect(around.querySelectorAll("button")).toHaveLength(0);
    cleanup();
  });
});
