import { withLoginCore } from "../fakeLogins";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen } from "@testing-library/svelte";
import { tick } from "svelte";
import Settings from "$lib/components/Settings.svelte";
import type { Setup } from "$lib/core";
import { closeSettings, openSettingsAt, settings } from "$lib/settings.svelte";
import { findSettings, settingEntries, tabsShown } from "$lib/settingsList.svelte";
import { closePalette, openCommands, paletteItems, pickItem, setQuery } from "$lib/palette.svelte";
import { hook } from "$lib/hook.svelte";
import { plugins } from "$lib/plugins.svelte";
import { setTheme, theme } from "$lib/theme.svelte";
import { setup } from "$lib/setup.svelte";
import { switches } from "$lib/switches.svelte";

vi.mock("$lib/platform", () => ({ isMac: () => true, isWindows: () => false }));
vi.mock("$lib/persist", () => ({ persist: () => {} }));

const check = (id: string, name: string, signedIn: boolean | null) => ({
  id,
  name,
  binary: id,
  agent: id !== "git",
  path: `/bin/${id}`,
  version: "1.0.0",
  olderThan: null,
  signedIn,
  install: { command: null, link: "https://example.com" },
});
const found = {
  fromLoginShell: true,
  checks: [check("claude-code", "Claude Code", false), check("codex", "Codex", true), check("git", "git", null)],
} as unknown as Setup;

const source = {
  id: "s1",
  kind: "dir",
  location: "/plugins",
  commit: "abc",
  newer: null,
  reference: null,
  known: false,
  error: null,
  plugins: [{ name: "todos", version: null, description: "", enabled: true, run: ["x"], state: "running", hello: null, tools: [], sections: [] }],
};

vi.mock("$lib/core", async (original) => ({
  ...(await original<typeof import("$lib/core")>()),
  core: () =>
    withLoginCore({
      setupChecks: async () => found,
      pluginSources: async () => plugins.sources,
      hookStatusMany: async () => [],
      reviewerStatus: () => new Promise(() => {}),
      reviewerServices: () => new Promise(() => {}),
      harnessManifests: async () => [],
    }),
}));

beforeEach(() => {
  closeSettings();
  closePalette();
  settings.at = null;
  switches.agents = true;
  setup.found = found;
  plugins.sources = [source] as unknown as typeof plugins.sources;
  setTheme("system");
});

/** A row's name as it reads, without the line under it and its mark. */
function nameOf(row: Element): string {
  const name = (row.querySelector(".s-name, .name, .plugin-name") ?? row).cloneNode(true) as Element;
  for (const more of name.querySelectorAll("small, .s-star, code, .version, .plugin-desc, .plugin-meta")) more.remove();
  return name.textContent!.replace(/\s+/g, " ").trim();
}

/** Rows with no entry: what they show is the user's own, one of a list
    found by its tab or heading, or a way to add to one. */
const NOT_LISTED: Record<string, RegExp> = {
  appearance: /^$/,
  sessions: /^(By project|Starts (in|from) .*|Keep listed)$/,
  setup: /^None added$/,
  harnesses: /^(Default|\+ Add account|Every project|Chats|By project|When the rules can’t tell)$/,
  plugins: /^Add a source…$/,
  notifications: /^$/,
};

describe("the settings by name", () => {
  it("name every tab, and every row as the tab draws it", async () => {
    render(Settings);
    expect(settingEntries().filter((entry) => entry.row === null).map((entry) => entry.tab)).toEqual(
      tabsShown().map((tab) => tab.name),
    );
    for (const [tab, unlisted] of Object.entries(NOT_LISTED)) {
      screen.getByTestId(`settings-tab-${tab}`).click();
      await tick();
      const entries = settingEntries().filter((entry) => entry.tab === tab && entry.row !== null);
      for (const entry of entries) {
        const row = document.querySelector(`[data-setting="${CSS.escape(entry.row!)}"]`);
        expect(row, `${entry.label} has a row`).not.toBeNull();
        expect(nameOf(row!)).toBe(entry.label);
      }
      for (const row of document.querySelectorAll(".s-row:not([data-setting]), .row:not([data-setting])"))
        expect(nameOf(row), `a row of ${tab}`).toMatch(unlisted);
      expect(new Set(entries.map((entry) => entry.row))).toEqual(
        new Set([...document.querySelectorAll<HTMLElement>("[data-setting]")].map((row) => row.dataset.setting)),
      );
    }
    // The rest of the keys are commands, found by what they do.
    screen.getByTestId("settings-tab-keys").click();
    await tick();
    expect(nameOf(document.querySelector("[data-setting='preset']")!)).toBe("Preset");
  });

  it("are found by the words they go by", () => {
    const first = (query: string) => findSettings(query)[0]?.label;
    expect(first("dark")).toBe("Light or dark");
    expect(first("chime")).toBe("Chime");
    expect(first("hints")).toBe("Hints");
    expect(first("key")).toBe("Keys");
    expect(first("phone")).toBe("Your machines");
    expect(first("server")).toBe("Your machines");
    expect(first("shortcut")).toBe("Keys");
    expect(first("text size")).toBe("Conversation text size");
    expect(first("compact")).toBe("Compact window");
    expect(findSettings("font").map((entry) => entry.label).sort()).toEqual([
      "Conversation text size",
      "Interface font",
      "Terminal font",
    ]);
    expect(findSettings("keep listed")).toEqual([]);
  });

  it("are found by the other words people know them by", () => {
    const labels = (query: string) => findSettings(query).map((entry) => entry.label);
    for (const [query, label] of [
      ["compact mode", "Compact window"],
      ["ssh", "Your machines"],
      ["mobile", "Your machines"],
      ["pair", "Your machines"],
      ["opus", "Start Claude Code on"],
      ["sonnet", "Start Claude Code on"],
      ["jetbrains", "Terminal font"],
      ["reviewer", "Command review"],
      ["mute", "Chime"],
      ["sign out", "Chord account"],
      ["keybinding", "Keys"],
    ])
      expect(labels(query), query).toContain(label);
  });

  it("join from the second letter, at most eight", () => {
    expect(findSettings("c")).toEqual([]);
    expect(findSettings(" c ")).toEqual([]);
    expect(findSettings("co")).toHaveLength(8);
    expect(findSettings("zzzz")).toEqual([]);
  });

  it("find for sign in the account first, and only an agent not signed in", () => {
    const labels = findSettings("sign in").map((entry) => entry.label);
    expect(labels[0]).toBe("Chord account");
    expect(labels).toContain("Claude Code");
    expect(labels).not.toContain("Codex");
  });

  it("have no Agents tab while agents are off", () => {
    switches.agents = false;
    expect(settingEntries().some((entry) => entry.tab === "agents")).toBe(false);
  });

  it("say what they are set to as it changes", () => {
    expect(findSettings("dark")[0].value).toBe("System");
    setTheme("dark");
    expect(findSettings("dark")[0].value).toBe("Dark");
  });

  it("follow the commands in the palette, and open rather than change", () => {
    openCommands();
    setQuery("text");
    const items = paletteItems();
    const at = items.findIndex((item) => item.kind === "setting");
    expect(at).toBeGreaterThan(0);
    expect(items.slice(at).every((item) => item.kind === "setting")).toBe(true);

    setQuery("dark");
    const [item] = paletteItems();
    expect(item).toMatchObject({ kind: "setting", label: "Light or dark", detail: "Appearance", end: "System" });
    const outcome = pickItem(item);
    expect(outcome.type).toBe("close");
    if (outcome.type === "close") outcome.then();
    expect(settings.open).toBe(true);
    expect(settings.at).toEqual({ tab: "appearance", row: "mode" });
    expect(theme.choice).toBe("system");
  });

  it("come before the commands when what is typed is a setting's name", () => {
    openCommands();
    for (const typed of ["text size", "Text  Size ", "conversation text"]) {
      setQuery(typed);
      expect(paletteItems()[0]).toMatchObject({ kind: "setting", label: "Conversation text size", group: "Settings" });
    }
    setQuery("text size");
    expect(paletteItems()[1]).toMatchObject({ kind: "action", action: "zoom.reset", group: "Commands" });
    // One word that both hold keeps the commands first.
    for (const typed of ["text", "size", "usual size"]) {
      setQuery(typed);
      expect(paletteItems()[0]).toMatchObject({ kind: "action", group: null });
    }
  });

  it("are opened at the row, with the keyboard on its control", async () => {
    openSettingsAt("notifications", "chime");
    render(Settings);
    await vi.waitFor(() => expect(screen.getByTestId("chime")).toHaveFocus());
    expect(document.querySelector("[data-lit]")).toHaveAttribute("data-setting", "chime");
    expect(screen.getByTestId("settings-tab-notifications")).toHaveAttribute("aria-current", "page");
  });

  it("wait for a control that is busy before the keyboard goes to it", async () => {
    hook.busy = true;
    try {
      openSettingsAt("sessions", "hooks");
      render(Settings);
      await vi.waitFor(() => expect(document.querySelector("[data-lit]")).toHaveAttribute("data-setting", "hooks"));
      expect(screen.getByTestId("settings-tab-sessions")).toHaveFocus();
    } finally {
      hook.busy = false;
    }
    const control = document.querySelector("[data-setting='hooks'] [role='switch']");
    await vi.waitFor(() => expect(control).toHaveFocus());
  });
});
