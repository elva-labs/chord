/** The tabs of the settings, one on screen at a time. */
export type SettingsTab =
  | "appearance"
  | "sessions"
  | "agents"
  | "setup"
  | "harnesses"
  | "chordAccount"
  | "machines"
  | "plugins"
  | "keys"
  | "notifications";

/**
 * Whether the settings are open. Reached from the native menu, from its
 * accelerator, or from the app's own chord; all three land here, and opening
 * what is open is nothing, so a menu accelerator the webview also saw does
 * not open it twice.
 *
 * The composer's agent list opens them on a new agent, on the Agents tab,
 * "Check setup" in the palette opens them on the Setup tab, and the
 * status bar's account mark on the Chord account tab; a session card
 * that needs a harness account on the Harnesses tab; a machine's
 * update toast or a session's foot on the Your machines tab. A setting
 * picked in the palette opens them at its row.
 */
export const settings = $state({
  open: false,
  /** The settings open on a new agent's form. */
  newAgent: false,
  /** The settings open on the Setup tab. */
  setup: false,
  reviewerProject: null as string | null,
  /** The settings open on the Chord account tab. */
  chordAccount: false,
  /** The settings open on the Harnesses tab. */
  accounts: false,
  /** The settings open on the Your machines tab. */
  machines: false,
  /** The settings open on this tab, at this row, or on the tab's own name. */
  at: null as { tab: SettingsTab; row: string | null } | null,
});

export function openSettings() {
  settings.open = true;
}

export function openNewAgent() {
  settings.newAgent = true;
  settings.open = true;
}

export function openReviewer(project: string) {
  settings.reviewerProject = project;
  settings.open = true;
}

export function openSetup() {
  settings.setup = true;
  settings.open = true;
}

export function openChordAccount() {
  settings.chordAccount = true;
  settings.open = true;
}

export function openAgentAccounts() {
  settings.accounts = true;
  settings.open = true;
}

export function openRemoteMachines() {
  settings.machines = true;
  settings.open = true;
}

export function openSettingsAt(tab: SettingsTab, row: string | null) {
  settings.at = { tab, row };
  settings.open = true;
}

export function closeSettings() {
  settings.open = false;
}
