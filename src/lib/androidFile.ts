/**
 * The Android app's file on a release: its name, which releases attach one,
 * and where a phone fetches it. The release workflow takes the name from
 * here, through `scripts/android-file.mjs`, and a test holds the versions
 * its Android job runs for against `attachesAndroid`. Nothing here asks the
 * network, so an address given is one the version alone promises.
 */

/** Every release, newest first. */
export const RELEASES = "https://github.com/elva-labs/chord/releases";

/** The file's name on the release of `version`, which has no `v` first. */
export function androidFile(version: string): string {
  return `Chord.Android.preview.${version}.arm64.apk`;
}

/** Whether the release of `version` has the file: the stable
    ones and the betas do. */
export function attachesAndroid(version: string): boolean {
  return /^\d+\.\d+\.\d+(-beta\.\d+)?$/.test(version);
}

/** The address of this app's own version of the Android file, or null where
    there is none: a development build, a version not read yet, or one whose
    release attaches no file. */
export function androidAddress(version: string | null, development: boolean): string | null {
  if (development || version === null || !attachesAndroid(version)) return null;
  return `${RELEASES}/download/v${version}/${androidFile(version)}`;
}
