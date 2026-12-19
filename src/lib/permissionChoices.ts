import type { Conversation } from "$lib/conversation.svelte";
import type { Choice } from "$lib/runChoices";

/** A mode as the chip and the menu name it: by the agent's own name for a
    mode it offers, and in plain words for one it runs in from its own
    settings, such as `bypassPermissions`, Bypass permissions. */
export function modeName(conversation: Conversation, mode: string): string {
  const offered = conversation.ready?.modes.find((known) => known.value === mode);
  if (offered !== undefined) return offered.name;
  const words = mode
    .replace(/([a-z])([A-Z])/g, "$1 $2")
    .replace(/[-_]+/g, " ")
    .toLowerCase();
  return words.charAt(0).toUpperCase() + words.slice(1);
}

/** The permission boundary's icon, including a mode named by its sandbox. */
export function permissionIcon(at: number | null, mode: string): "lock" | "shield" | "warn" {
  if (at === 5 || (at === null && /\bdanger-full-access$/.test(mode))) return "warn";
  return at === 0 || /\bread-only$/.test(mode) ? "lock" : "shield";
}

/** The word or two the chip has for a mode whose own name is long. */
const SHORT_MODES: Record<string, string> = {
  acceptEdits: "Edits",
  "accept-edits": "Edits",
  bypassPermissions: "Bypass",
  "untrusted, workspace-write": "Ask first",
};

/** A mode as the chip says it; the menu and the chip's title have its
    whole name. */
export function modeWord(conversation: Conversation, mode: string): string {
  return SHORT_MODES[mode] ?? modeName(conversation, mode);
}

/** The modes the agent offers, from the one that may do least to the one
    that may do most, each with its icon. One the session runs in from the
    agent's own configuration, which the agent does not offer and which is
    not to be come back to once left, is at its place among them, or first
    where nothing says how far it goes. */
export function modeChoices(conversation: Conversation, fit: (mode: string) => { about: string | null; standing: number; icon: "lock" | "shield" | "warn" } = () => ({ about: null, standing: -1, icon: "shield" }), sandboxAbout: string | null = null): Choice[] {
  const modes = conversation.ready?.modes ?? [];
  const mode = conversation.settings.mode;
  const listed = modes.map((known) => ({
    value: known.value,
    name: known.name,
    about: known.description,
    on: known.value === mode,
  }));
  if (mode !== null && !modes.some((known) => known.value === mode)) {
    const does = fit(mode).about;
    listed.unshift({
      value: mode,
      name: modeName(conversation, mode),
      about: `${does === null ? "" : `${does}. `}From the agent's own settings. Once another is chosen, it comes back only in a new session.`,
      on: true,
    });
  }
  return listed
    .map((choice) => {
      if (conversation.readsOnly && sandboxAbout !== null && choice.value === "full-access")
        return { ...choice, about: sandboxAbout, icon: "lock" as const };
      const icon = fit(choice.value).icon;
      return { ...choice, icon, ...(icon === "warn" ? { warns: true } : {}) };
    })
    .sort((one, other) => fit(one.value).standing - fit(other.value).standing);
}

