/**
 * The settings by name, for the palette to find: every tab, and every row
 * whose name is the app's own. Rows that are the user's own things, a
 * project, an account, a machine or an agent, are found by their tab or the
 * heading they stand under, and each shortcut by the command it runs.
 *
 * An entry is called what its row is called, so whoever picks it sees that
 * name again where they land, and it says what the row is set to. The other
 * words a setting is looked for by are not shown. A row that is not drawn
 * now has no entry.
 */

import { ACCOUNT_SHOWN, chordAccount } from "$lib/chordAccount.svelte";
import { NO_COMPACT_AT, STARTED_COMPACT_AT, compactAt, type CompactChoice } from "$lib/compactAt.svelte";
import { compact } from "$lib/compact.svelte";
import type { HarnessId } from "$lib/core";
import { HARNESSES, capsOf, harnessLabel, listedInSettings } from "$lib/harness.svelte";
import { hintsOn } from "$lib/hints.svelte";
import { hook } from "$lib/hook.svelte";
import { PRESET_LABELS, keys } from "$lib/keys.svelte";
import { chosenFor } from "$lib/lastChosen.svelte";
import { modeName } from "$lib/modeFit";
import { modelLabel, offeredModels } from "$lib/models";
import { notify } from "$lib/notify.svelte";
import { plugins } from "$lib/plugins.svelte";
import { INACTIVE_AFTER, projects } from "$lib/projects.svelte";
import { kindFor } from "$lib/sessionKind.svelte";
import { effortName, ownWords } from "$lib/settingChoices";
import type { SettingsTab } from "$lib/settings.svelte";
import { setup } from "$lib/setup.svelte";
import { row as setupRow } from "$lib/setupRows";
import { startAsk } from "$lib/startAsk.svelte";
import { switches } from "$lib/switches.svelte";
import { textSizeWords } from "$lib/textSize.svelte";
import { INTERFACE_FONTS, LOOKS, PALETTES, TERMINAL_FONTS, theme, type ThemeChoice } from "$lib/theme.svelte";
import { userStyles } from "$lib/userStyles.svelte";
import { wrap } from "$lib/wrap.svelte";

export interface TabEntry {
  name: SettingsTab;
  label: string;
}

/** The tabs in the order the arrows walk them: the list, then the foot. */
export const SETTINGS_TABS: TabEntry[] = [
  { name: "appearance", label: "Appearance" },
  { name: "sessions", label: "Sessions" },
  { name: "agents", label: "Agents" },
  { name: "setup", label: "Setup" },
  { name: "harnesses", label: "Harnesses" },
  { name: "machines", label: "Your machines" },
  { name: "plugins", label: "Plugins" },
  { name: "keys", label: "Keys" },
  { name: "notifications", label: "Notifications" },
  ...(ACCOUNT_SHOWN ? [{ name: "chordAccount", label: "Chord account" } as const] : []),
];

/** The tabs shown: the Agents tab only while agents are switched on. */
export function tabsShown(): TabEntry[] {
  return SETTINGS_TABS.filter((item) => item.name !== "agents" || switches.agents);
}

export const THEMES: { choice: ThemeChoice; label: string; hint: string }[] = [
  { choice: "system", label: "System", hint: "Follows the desktop" },
  { choice: "light", label: "Light", hint: "" },
  { choice: "dark", label: "Dark", hint: "" },
];

/** What new sessions of an agent start on, as its row says it. */
export function chosenLine(agent: HarnessId): string {
  const kept = chosenFor(agent);
  const parts = [
    kept.model === undefined ? null : modelLabel(agent, kept.model),
    // A terminal takes no effort from the workbench.
    kept.effort === undefined
      ? null
      : kindFor(agent) === "terminal"
        ? `${effortName(kept.effort)} in conversations`
        : effortName(kept.effort),
    kept.mode === undefined ? null : modeName(agent, kept.mode),
    ...ownWords(kept.agentSettings ?? {}),
  ].filter((part) => part !== null);
  return parts.length === 0 ? "Its own defaults" : parts.join(" · ");
}

/** A choice as the field shows it: a figure with separators between its
    thousands, None for the harness's own limit, and empty where none
    was made, which the placeholder then shows. */
export function shownTokens(choice: CompactChoice): string {
  if (choice === null) return "";
  return choice === NO_COMPACT_AT ? "None" : choice.toLocaleString("en");
}

export interface SettingEntry {
  /** What its row carries as `data-setting`, or null for the tab itself. */
  row: string | null;
  tab: SettingsTab;
  label: string;
  /** Where it is: its tab's name, or Settings for a tab. */
  where: string;
  /** What it is set to, or nothing where a word does not say it. */
  value: string;
  words: string;
}

const TAB_WORDS: Record<SettingsTab, string> = {
  appearance: "look",
  sessions: "",
  agents: "teams roles",
  setup: "install",
  harnesses: "agents cli",
  machines: "phone mobile pair server computer remote machine ssh",
  plugins: "extension",
  keys: "shortcut keyboard binding keybinding chord",
  notifications: "",
  chordAccount: "sign in out login logout sync github",
};

const onOff = (on: boolean) => (on ? "On" : "Off");

function accountValue(): string {
  if (!chordAccount.overview.loaded) return "";
  return chordAccount.overview.signedIn ? "Signed in" : "Not signed in";
}

type Row = [tab: SettingsTab, row: string, label: string, value: string, words: string];

/** The rows of every tab, in the order the tabs draw them. */
function rows(): Row[] {
  const listed = listedInSettings();
  const planner = HARNESSES.find((id) => capsOf(id).offersStepTools);
  const compacts = HARNESSES.some((id) => capsOf(id).compactsAtFigure);
  const found = setup.found;
  const checks = [...HARNESSES.map((id) => ({ id, label: harnessLabel(id) })), { id: "git", label: "git" }].filter(
    ({ id }) => found === null || found.checks.some((check) => check.id === id),
  );
  return [
    ["appearance", "mode", "Light or dark", THEMES.find(({ choice }) => choice === theme.choice)?.label ?? "", "mode theme night system"],
    ["appearance", "look", "Look", LOOKS.find(({ name }) => name === theme.look)?.label ?? "", "style modern terminal"],
    [
      "appearance",
      "colour",
      "Colour",
      PALETTES.find(({ name }) => name === theme.palette)?.label ?? theme.themes[theme.palette]?.label ?? "",
      `color accent theme ${PALETTES.map(({ label }) => label).join(" ")}`,
    ],
    ["appearance", "compact", "Compact window", onOff(compact.on), "mode hide sessions pane"],
    ["appearance", "wrap", "Wrap long lines in the editor", onOff(wrap.on), "word wrap"],
    ["appearance", "textSize", "Conversation text size", textSizeWords(), "font zoom larger smaller bigger"],
    ["appearance", "terminalFont", "Terminal font", TERMINAL_FONTS.find(({ name }) => name === theme.mono)?.label ?? "", `text typeface mono ${TERMINAL_FONTS.map(({ label }) => label).join(" ")}`],
    ["appearance", "interfaceFont", "Interface font", INTERFACE_FONTS.find(({ name }) => name === theme.sans)?.label ?? "", `text typeface sans ${INTERFACE_FONTS.map(({ label }) => label).join(" ")}`],
    ["appearance", "background", "Background image", Object.hasOwn(theme.backgrounds ?? {}, theme.palette) ? "On" : "None", "wallpaper picture"],
    ["appearance", "styles", "Custom styles", onOff(userStyles.on), "css"],
    ...listed.map((id): Row => [
      "sessions",
      `runs:${id}`,
      `How ${harnessLabel(id)} runs`,
      kindFor(id) === "integrated" ? "In Chord" : "In a terminal",
      "in chord terminal",
    ]),
    ["sessions", "hooks", "Let sessions talk to Chord", onOff(hook.everywhere), "hooks status"],
    ["sessions", "notes", "Keep notes", onOff(switches.notes), "memory"],
    ...(planner === undefined
      ? []
      : [["sessions", "steps", `Let ${harnessLabel(planner)} list its steps`, onOff(switches.steps), "todo plan"] as Row]),
    ["sessions", "agentsOn", "Agents and teams", onOff(switches.agents), "roles review approval"],
    ...listed.map((id): Row => [
      "sessions",
      `startsOn:${id}`,
      `Start ${harnessLabel(id)} on`,
      chosenLine(id),
      `model effort default ${offeredModels(id).map(({ label }) => label).join(" ")}`,
    ]),
    ["sessions", "askStart", "Ask before a session starts another", startAsk.every ? "Every time" : "Outside its project", "permission allow"],
    ...(compacts
      ? ([
          ["sessions", "compactAt:own", "Compact my sessions at", shownTokens(compactAt.own) || "Default", "context tokens"],
          [
            "sessions",
            "compactAt:started",
            "Compact started sessions at",
            shownTokens(compactAt.started) || STARTED_COMPACT_AT.toLocaleString("en"),
            "context tokens",
          ],
        ] as Row[])
      : []),
    [
      "sessions",
      "inactiveAfter",
      "Fold inactive projects after",
      INACTIVE_AFTER.find(({ choice }) => choice === projects.inactiveAfter)?.label ?? "",
      "hide old",
    ],
    ...checks.map(({ id, label }): Row => {
      const check = found?.checks.find((one) => one.id === id);
      const signIn = check?.path != null && check.signedIn === false;
      const value =
        found === null || check === undefined
          ? ""
          : check.path === null
            ? "Not found"
            : signIn
              ? "Not signed in"
              : check.signedIn
                ? "Signed in"
                : (setupRow(check, found).version ?? "");
      // The row of an agent that is signed in has nothing to sign in with.
      return ["setup", `setup:${id}`, label, value, `installed version${signIn ? " sign in login" : ""}`];
    }),
    ["harnesses", "accounts", "Accounts", "", "login sign in profile"],
    ["harnesses", "whichAccount", "Which account", "", "login"],
    ["harnesses", "commandReview", "Command review", "", "reviewer permission auto allow safety"],
    ["harnesses", "endpoints", "Your own endpoints and bridges", "", "api proxy url"],
    ...plugins.sources.flatMap((source) =>
      source.plugins.map((plugin): Row => [
        "plugins",
        `plugin:${source.id}:${plugin.name}`,
        plugin.name,
        onOff(plugin.enabled),
        "plugin",
      ]),
    ),
    ["keys", "preset", "Preset", keys.preset === "custom" ? "Custom" : PRESET_LABELS[keys.preset], "vim shortcut keyboard"],
    ["notifications", "notifications", "System notifications", onOff(notify.notifications), "alert banner message"],
    ["notifications", "chime", "Chime", onOff(notify.chime), "sound bell mute"],
    ["notifications", "hints", "Hints", onOff(hintsOn()), "tips"],
  ];
}

/** Every setting there is now: the tabs, then the rows. */
export function settingEntries(): SettingEntry[] {
  const tabs = tabsShown();
  return [
    ...tabs.map(({ name, label }) => ({
      row: null,
      tab: name,
      label,
      where: "Settings",
      value: name === "chordAccount" ? accountValue() : "",
      words: TAB_WORDS[name],
    })),
    ...rows().map(([tab, row, label, value, words]) => ({
      row,
      tab,
      label,
      where: tabs.find(({ name }) => name === tab)?.label ?? "",
      value,
      words,
    })),
  ];
}

/** The most settings listed for one query. */
export const SETTINGS_LISTED = 8;

/** How well a setting answers what is typed, the lower the better, or null
    where a word typed is nowhere in it: the name begins with it, each word
    begins one of the name's, or one of the words beside it, or is inside
    one. The word that fits worst decides. */
function fit(entry: SettingEntry, query: string): number | null {
  const name = entry.label.toLowerCase();
  if (name.startsWith(query)) return 0;
  const words = entry.words.toLowerCase();
  const begins = (text: string, word: string) => text.split(/[^\p{L}\p{N}]+/u).some((one) => one.startsWith(word));
  let worst = 0;
  for (const word of query.split(/\s+/)) {
    const at = begins(name, word) ? 1 : begins(words, word) ? 2 : name.includes(word) || words.includes(word) ? 3 : null;
    if (at === null) return null;
    worst = Math.max(worst, at);
  }
  return worst;
}

/** The settings a query finds, the best first, from its second letter. */
export function findSettings(query: string): SettingEntry[] {
  const typed = query.trim().toLowerCase();
  if (typed.length < 2) return [];
  return settingEntries()
    .map((entry) => ({ entry, at: fit(entry, typed) }))
    .filter((one): one is { entry: SettingEntry; at: number } => one.at !== null)
    .sort((a, b) => a.at - b.at)
    .slice(0, SETTINGS_LISTED)
    .map(({ entry }) => entry);
}
