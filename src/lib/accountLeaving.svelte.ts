import {
  core,
  type AccountExportProgress,
  type AccountExported,
  type AccountOverview,
} from "$lib/core";
import { adoptOverview, chordAccount, failedWords } from "$lib/chordAccount.svelte";

/**
 * The account's steps that reach every machine or end the account:
 * signing every machine out, exporting what the account holds, and
 * deleting the account.
 *
 * Each asks first: signing out everywhere in its row, deleting in a
 * dialog with the GitHub login typed. Signing out everywhere and deleting
 * can lose their answer; the core settles that by reading the account,
 * and when it cannot tell, nothing has changed here and the step says so
 * with a way to try again. Exporting shows its progress in its row and
 * where the file went once written.
 */

/** Where deleting the account stands in its dialog: the login being
    typed, or the sign-in through GitHub again and the deletion after
    it. */
export type DeleteStage = "type" | "signIn";

/** Where the export stands in its row. */
export type ExportState =
  | { state: "idle" }
  | { state: "running"; progress: AccountExportProgress | null }
  | { state: "done"; exported: AccountExported }
  | { state: "failed"; text: string };

export const leaving = $state({
  /** The question before signing out everywhere is open. */
  everywhereAsked: false,
  /** Signing out everywhere is on its way. */
  everywhereBusy: false,
  /** The last sign-out everywhere got no answer, so whether it went
      through is not known. */
  everywhereUnknown: false,
  everywhereError: null as string | null,
  /** The dialog to delete the account is open. */
  deleteOpen: false,
  deleteStage: "type" as DeleteStage,
  /** The login typed to confirm. */
  typed: "",
  /** The last deletion got no answer, so whether it went through is not
      known. */
  deleteUnknown: false,
  deleteError: null as string | null,
  /** The account was deleted from this machine, said on the signed-out
      page until it is read. */
  deleted: false,
  export: { state: "idle" } as ExportState,
});

/** Opens the question before signing every machine out. */
export function askEverywhere() {
  leaving.everywhereError = null;
  leaving.everywhereUnknown = false;
  leaving.everywhereAsked = true;
}

export function cancelEverywhere() {
  leaving.everywhereAsked = false;
  leaving.everywhereUnknown = false;
  leaving.everywhereError = null;
}

/** Signs every machine out. Done, the overview says so on the card; with
    no answer, the question stays open and says so. */
export async function signOutEverywhere() {
  if (leaving.everywhereBusy) return;
  leaving.everywhereBusy = true;
  leaving.everywhereError = null;
  try {
    const answer = await core().accountSignOutEverywhere();
    if (answer.outcome === "signedOut") {
      leaving.everywhereAsked = false;
      leaving.everywhereUnknown = false;
    } else {
      leaving.everywhereUnknown = true;
    }
    adoptOverview(await core().accountOverview());
  } catch (error) {
    leaving.everywhereError = failedWords("signOut", error);
  } finally {
    leaving.everywhereBusy = false;
  }
}

/** The login the user types to delete the account. */
export function deleteLogin(overview: AccountOverview): string {
  return overview.login ?? "";
}

/** Whether what was typed is the login, as GitHub compares logins. */
export function typedMatches(typed: string, login: string): boolean {
  return login !== "" && typed.trim().toLowerCase() === login.toLowerCase();
}

export function openDelete() {
  leaving.deleteOpen = true;
  leaving.deleteStage = "type";
  leaving.typed = "";
  leaving.deleteUnknown = false;
  leaving.deleteError = null;
}

/** Closes the dialog, ending a sign-in it waits on. A deletion past its
    sign-in goes on, and says so on the page once done. */
export function closeDelete() {
  if (leaving.deleteStage === "signIn") void core().accountSignInCancel().catch(() => {});
  leaving.deleteOpen = false;
  leaving.deleteStage = "type";
  leaving.typed = "";
  leaving.deleteUnknown = false;
  leaving.deleteError = null;
}

/** Deletes the account: a sign-in through GitHub again first, then the
    deletion. Every way it can end leaves the dialog saying what
    happened, but the one that deleted, which closes it. */
export async function deleteAccount() {
  const login = deleteLogin(chordAccount.overview);
  if (leaving.deleteStage !== "type" || !typedMatches(leaving.typed, login)) return;
  leaving.deleteError = null;
  leaving.deleteUnknown = false;
  leaving.deleteStage = "signIn";
  try {
    const answer = await core().accountDelete(leaving.typed.trim());
    switch (answer.outcome) {
      case "deleted":
        leaving.deleteOpen = false;
        leaving.typed = "";
        leaving.deleted = true;
        break;
      case "cancelled":
        leaving.deleteError = "Not deleted. The sign-in with GitHub was cancelled.";
        break;
      case "otherLogin":
        leaving.deleteError =
          answer.login === null
            ? "Not deleted. You signed in to another Chord account in the browser."
            : `Not deleted. You signed in as ${answer.login}, not ${login}.`;
        break;
      case "unknown":
        leaving.deleteUnknown = true;
        break;
    }
  } catch (error) {
    leaving.deleteError = failedWords("delete", error);
  } finally {
    leaving.deleteStage = "type";
  }
  adoptOverview(await core().accountOverview());
}

export function deletedRead() {
  leaving.deleted = false;
}

/** The window's date, as the export's name says it. */
export function today(now: Date = new Date()): string {
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
}

/** Exports what the account holds into the Downloads folder, the row
    following it as it goes. */
export async function exportData() {
  if (leaving.export.state === "running") return;
  leaving.export = { state: "running", progress: null };
  let stop = () => {};
  try {
    stop = await core().onAccountExportProgress((progress) => {
      if (leaving.export.state === "running") leaving.export = { state: "running", progress };
    });
    const exported = await core().accountExport(today());
    leaving.export = exported === null ? { state: "idle" } : { state: "done", exported };
  } catch (error) {
    leaving.export = { state: "failed", text: failedWords("export", error) };
  } finally {
    stop();
  }
}

export async function cancelExport() {
  await core()
    .accountExportCancel()
    .catch(() => {});
}

export function showExport() {
  if (leaving.export.state !== "done") return;
  void core()
    .revealPath(leaving.export.exported.path)
    .catch(() => {});
}

/** A size in the words the export's row uses. */
export function sizeWords(bytes: number): string {
  if (bytes >= 1e9) return `${(bytes / 1e9).toFixed(1)} GB`;
  if (bytes >= 1e6) return `${(bytes / 1e6).toFixed(1)} MB`;
  if (bytes >= 1e3) return `${Math.round(bytes / 1e3)} KB`;
  return `${bytes} bytes`;
}

/** What the export is doing, in a line. */
export function progressWords(progress: AccountExportProgress | null): string {
  if (progress === null) return "Reading your account";
  const of = (noun: string, one: string) =>
    progress.total === null
      ? `${progress.done} ${progress.done === 1 ? one : noun}`
      : `${progress.done} of ${progress.total} ${noun}`;
  switch (progress.stage) {
    case "account":
      return "Reading your account";
    case "settings":
      return `Fetching settings, ${of("records", "record")}`;
    case "history":
      return `Fetching earlier versions, ${of("versions", "version")}`;
    case "transcripts":
      return `Fetching transcripts, ${of("sessions", "session")}`;
    case "writing":
      return "Writing the file";
  }
}

/** The name the system's file manager goes by, for "Show in". */
export function fileManager(platform: string = navigator.platform): string {
  if (/mac/i.test(platform)) return "Finder";
  if (/win/i.test(platform)) return "Explorer";
  return "Files";
}

/** Test seam. */
export function resetLeaving() {
  leaving.everywhereAsked = false;
  leaving.everywhereBusy = false;
  leaving.everywhereUnknown = false;
  leaving.everywhereError = null;
  leaving.deleteOpen = false;
  leaving.deleteStage = "type";
  leaving.typed = "";
  leaving.deleteUnknown = false;
  leaving.deleteError = null;
  leaving.deleted = false;
  leaving.export = { state: "idle" };
}
