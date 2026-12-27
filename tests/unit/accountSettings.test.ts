import { withLoginCore } from "../fakeLogins";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import Settings from "$lib/components/Settings.svelte";
import { openSettings, openAgentAccounts, openReviewer } from "$lib/settings.svelte";
import { adoptAccounts, reset as resetAccounts } from "$lib/accounts.svelte";
import { reset as resetHook } from "$lib/hook.svelte";
import { describeHarnesses, forgetHarnesses } from "$lib/harness.svelte";
import type { AccountDirs, HarnessId } from "$lib/core";
import { fakeIntegrated } from "../fakeIntegrated";
import { reset as resetWorkspace } from "$lib/workspace.svelte";

vi.mock("$lib/platform", () => ({ isMac: () => true, isWindows: () => false }));

const sent: unknown[] = [];

vi.mock("$lib/persist", () => ({
  flush: async () => null,
  persist: (change: unknown) => {
    sent.push(change);
  },
}));

vi.mock("$lib/core", () => ({
  core: () => withLoginCore({
    reviewerStatus: async () => ({ supported: false }),
    reviewerServices: async () => [],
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
  const card = screen.getByTestId("settings-harnesses").querySelector(".s-card");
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
  await fireEvent.click(screen.getByTestId("settings-tab-harnesses"));
}

describe("account login controls", () => {
  it("shows the login chosen for every harness and Edit on saved accounts", async () => {
    adopt(); await openAccounts();
    const rows = screen.getAllByTestId("account-row");
    expect(rows.map(row => row.getAttribute("data-account"))).toEqual(["", "Both", "Claude alone", "Codex alone"]);
    expect(screen.getAllByTestId("account-edit")).toHaveLength(3);
    expect(rows[1]).toHaveTextContent("Claude Code");
    expect(rows[2]).toHaveTextContent("No login chosen");
  });

  it("names a shared login's owner and the other accounts in plain English", async () => {
    adoptAccounts({ list: {
      Personal: { directories: { "claude-code": "~/shared" }, own: ["codex"] },
      "Side projects": { directories: { "claude-code": "~/shared" }, own: ["codex"] },
    }, everywhere: null, overrides: {} });
    await openAccounts();
    await fireEvent.click(screen.getByTestId("account-add-open"));
    await waitFor(() => expect(screen.getByTestId("account-codex-login")).toHaveTextContent("Use Default’s login, as Personal and Side projects do"));
    expect(screen.getByTestId("account-claude-login")).toHaveTextContent("Use Personal’s login, as Side projects does");
  });

  it("starts on Default and requires one separate login before Add", async () => {
    await openAccounts(); await fireEvent.click(screen.getByTestId("account-add-open"));
    await fireEvent.input(screen.getByTestId("account-name"), { target: { value: "Side projects" } });
    expect(screen.getByTestId("account-add")).toBeDisabled();
    expect(screen.getByTestId("account-needs-separate")).toHaveTextContent("not Default");
    expect(screen.queryByTestId("account-codex-dir")).toBeNull();
    await fireEvent.change(screen.getByTestId("account-claude-login"), { target: { value: "separate" } });
    expect(screen.getByTestId("account-claude-dir")).toHaveValue("~/.claude-side-projects");
    expect(screen.getByTestId("account-add")).toBeEnabled();
    await fireEvent.submit(screen.getByTestId("account-form"));
    await vi.waitFor(() => expect(screen.queryByTestId("account-form")).toBeNull());
    expect(sent[0]).toMatchObject({ accounts: { list: { "Side projects": { directories: { "claude-code": "~/.claude-side-projects" }, own: ["codex"] } } } });
  });

  it("offers a third described harness using the same native login controls", async () => {
    const today = fakeIntegrated().harnesses();
    describeHarnesses([...today, { ...today[1], id: "third" as HarnessId, product: "Third", name: "Third", binary: "third", dirVar: "THIRD_HOME", defaultDir: ".third" }]);
    try {
      await openAccounts(); await fireEvent.click(screen.getByTestId("account-add-open"));
      expect(screen.getByTestId("account-third-login")).toHaveValue("use:");
      await fireEvent.change(screen.getByTestId("account-third-login"), { target: { value: "separate" } });
      await fireEvent.input(screen.getByTestId("account-name"), { target: { value: "Lab" } });
      expect(screen.getByTestId("account-third-dir")).toHaveValue("~/.third-lab");
    } finally { forgetHarnesses(); describeHarnesses(today); }
  });
});


it.each([() => openAgentAccounts(), () => openReviewer("")])("lands both openers on Harnesses", async open => {
  open();
  render(Settings);
  expect(screen.getByTestId("settings-tab-harnesses")).toHaveAttribute("aria-current", "page");
  expect(screen.queryByTestId("settings-tab-accounts")).toBeNull();
  expect(screen.getByTestId("account-add-open")).toBeVisible();
  expect(screen.getByTestId("command-review")).toBeVisible();
});
