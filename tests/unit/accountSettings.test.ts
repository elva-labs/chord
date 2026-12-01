import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen } from "@testing-library/svelte";
import Settings from "$lib/components/Settings.svelte";
import { openSettings } from "$lib/settings.svelte";
import { adoptAccounts, reset as resetAccounts } from "$lib/accounts.svelte";
import { reset as resetHook } from "$lib/hook.svelte";
import { describeHarnesses, forgetHarnesses } from "$lib/harness.svelte";
import type { AccountDirs, HarnessId } from "$lib/core";
import { fakeIntegrated } from "../fakeIntegrated";
import { reset as resetWorkspace } from "$lib/workspace.svelte";

vi.mock("$lib/platform", () => ({ isMac: () => true, isWindows: () => false }));

const sent: unknown[] = [];

vi.mock("$lib/persist", () => ({
  persist: (change: unknown) => {
    sent.push(change);
  },
}));

vi.mock("$lib/core", () => ({
  core: () => ({
    hookStatus: async () => ({ installed: false, settings: "", events: "" }),
    hookStatusMany: async (projects: string[]) =>
      projects.map(() => ({ installed: false, settings: "", events: "" })),
  }),
}));

beforeEach(() => {
  sent.length = 0;
  resetAccounts();
  resetHook();
  resetWorkspace();
  openSettings();
});

/** The accounts as the core hands them to the window. */
function adopt() {
  adoptAccounts({
    list: {
      Both: { directories: { "claude-code": "~/.claude-work", codex: "~/.codex-work" } },
      "Claude alone": { directories: { "claude-code": "~/.claude-solo" } },
      "Codex alone": { directories: { codex: "~/.codex-solo" } },
    },
    everywhere: null,
    overrides: {},
  });
}

/** The card of accounts as drawn, without the comments the framework
    leaves between blocks and the hashes of its scoped styles. */
function card(): string {
  const card = screen.getByTestId("settings-accounts").querySelector(".s-card");
  return (card?.outerHTML ?? "").replace(/<!--[^]*?-->/g, "").replace(/ svelte-[a-z0-9]+/g, "");
}

/** The controls of the form in the order focus moves through them, each
    as what it is, what it is called and what it holds. */
function focusOrder(): string[] {
  const form = screen.getByTestId("account-form");
  return [...form.querySelectorAll("input, button")].map((element) => {
    const parts = [element.tagName.toLowerCase(), element.getAttribute("data-testid") ?? ""];
    const label = element.getAttribute("aria-label");
    if (label !== null) parts.push(`label=${label}`);
    const placeholder = element.getAttribute("placeholder");
    if (placeholder !== null) parts.push(`placeholder=${placeholder}`);
    if (element instanceof HTMLInputElement) parts.push(`value=${element.value}`);
    if ((element as HTMLButtonElement).disabled) parts.push("disabled");
    return parts.join(" ");
  });
}

async function openAccounts() {
  render(Settings);
  await fireEvent.click(screen.getByTestId("settings-tab-accounts"));
}

describe("the accounts in the settings", () => {
  it("draws a row for the harnesses' own and one for each account", async () => {
    adopt();
    await openAccounts();
    const rows = screen.getAllByTestId("account-row");
    expect(rows.map((row) => row.getAttribute("data-account"))).toEqual([
      "",
      "Both",
      "Claude alone",
      "Codex alone",
    ]);
    expect(rows.map((row) => row.textContent?.replace(/\s+/g, " ").trim())).toEqual([
      "DefaultClaude Code ~/.claude · Codex ~/.codex",
      "BothClaude Code ~/.claude-work · Codex ~/.codex-work Remove",
      "Claude aloneClaude Code ~/.claude-solo Remove",
      "Codex aloneCodex ~/.codex-solo Remove",
    ]);
    await expect(card()).toMatchFileSnapshot("../fixtures/account-settings/rows.html");
  });

  it("offers a directory for each harness from the name, each opened to edit", async () => {
    await openAccounts();
    await fireEvent.click(screen.getByTestId("account-add-open"));
    expect(focusOrder()).toEqual([
      "input account-name placeholder=Work value=",
      "button account-claude-edit label=Change the Claude Code directory",
      "button account-codex-edit label=Change the Codex directory",
      "button account-add disabled",
      "button account-cancel",
    ]);
    await expect(card()).toMatchFileSnapshot("../fixtures/account-settings/form-empty.html");

    await fireEvent.input(screen.getByTestId("account-name"), { target: { value: "Elva Labs" } });
    expect(screen.getByTestId("account-claude")).toHaveTextContent("~/.claude-elva-labs");
    expect(screen.getByTestId("account-codex")).toHaveTextContent("~/.codex-elva-labs");
    await fireEvent.click(screen.getByTestId("account-codex-edit"));
    expect(focusOrder()).toEqual([
      "input account-name placeholder=Work value=Elva Labs",
      "button account-claude-edit label=Change the Claude Code directory",
      "input account-codex-dir label=The Codex directory value=~/.codex-elva-labs",
      "button account-add",
      "button account-cancel",
    ]);
    await expect(card()).toMatchFileSnapshot("../fixtures/account-settings/form-named.html");

    await fireEvent.click(screen.getByTestId("account-claude-edit"));
    await fireEvent.input(screen.getByTestId("account-claude-dir"), { target: { value: "  " } });
    await fireEvent.input(screen.getByTestId("account-codex-dir"), { target: { value: "" } });
    await fireEvent.submit(screen.getByTestId("account-form"));
    expect(screen.getByTestId("account-problem")).toHaveTextContent(
      "An account needs a directory for at least one harness.",
    );
    expect(sent).toEqual([]);

    await fireEvent.input(screen.getByTestId("account-codex-dir"), { target: { value: " ~/.codex-elva " } });
    await fireEvent.submit(screen.getByTestId("account-form"));
    expect(screen.queryByTestId("account-form")).toBeNull();
    expect(sent).toEqual([
      {
        accounts: {
          list: { "Elva Labs": { directories: { codex: "~/.codex-elva" } } },
          everywhere: null,
          overrides: {},
        },
      },
    ]);
  });
});

describe("the accounts in the settings with a third harness described", () => {
  afterEach(() => {
    forgetHarnesses();
    describeHarnesses(fakeIntegrated().harnesses());
  });

  it("draws a directory and a pencil for it after the others, in the order described", async () => {
    const today = fakeIntegrated().harnesses();
    forgetHarnesses();
    describeHarnesses([
      ...today,
      { ...today[1], id: "third" as HarnessId, product: "Third", name: "Third", binary: "third", dirVar: "THIRD_HOME", defaultDir: ".third" },
    ]);
    adoptAccounts({
      list: { Work: { directories: { "claude-code": "~/.claude-work", third: "~/.third-work" } as AccountDirs } },
      everywhere: null,
      overrides: {},
    });
    await openAccounts();
    expect(screen.getAllByTestId("account-row").map((row) => row.textContent?.replace(/\s+/g, " ").trim())).toEqual([
      "DefaultClaude Code ~/.claude · Codex ~/.codex · Third ~/.third",
      "WorkClaude Code ~/.claude-work · Third ~/.third-work Remove",
    ]);
    await fireEvent.click(screen.getByTestId("account-add-open"));
    await fireEvent.input(screen.getByTestId("account-name"), { target: { value: "Lab" } });
    await fireEvent.click(screen.getByTestId("account-third-edit"));
    expect(focusOrder()).toEqual([
      "input account-name placeholder=Work value=Lab",
      "button account-claude-edit label=Change the Claude Code directory",
      "button account-codex-edit label=Change the Codex directory",
      "input account-third-dir label=The Third directory value=~/.third-lab",
      "button account-add",
      "button account-cancel",
    ]);
    await fireEvent.input(screen.getByTestId("account-third-dir"), { target: { value: "/srv/third" } });
    await fireEvent.submit(screen.getByTestId("account-form"));
    expect(sent).toEqual([
      {
        accounts: {
          list: {
            Work: { directories: { "claude-code": "~/.claude-work", third: "~/.third-work" } },
            Lab: { directories: { "claude-code": "~/.claude-lab", codex: "~/.codex-lab", third: "/srv/third" } },
          },
          everywhere: null,
          overrides: {},
        },
      },
    ]);
  });
});
