/**
 * Where a path or a pty id points: a plain path is on this machine, and
 * `chord://<machine id>/path` on one of the account's machines, reached
 * through the relay. A host is the whole start its paths share,
 * `chord://<machine id>`. Nothing here reads a store, so any module may
 * use it.
 *
 * `ssh://user@name/path` is a project kept from when Chord reached
 * machines over ssh. It is on another machine, so it is never taken for a
 * path here, and nothing reaches it.
 */

/** The start of a path on one of the account's machines. */
export const CHORD = "chord://";

/** The start of a path kept from when Chord reached machines over ssh. */
export const SSH = "ssh://";

export function isRemote(path: string): boolean {
  return path.startsWith(CHORD) || path.startsWith(SSH);
}

/** Whether a path or a host is kept from ssh, which nothing reaches. */
export function isFromSsh(path: string): boolean {
  return path.startsWith(SSH);
}

/** The host a path or a pty id is on, or null for one here. */
export function hostOf(path: string): string | null {
  return /^(?:chord|ssh):\/\/[^/#]*/.exec(path)?.[0] ?? null;
}

/** The path on the machine, without the host. */
export function pathOn(path: string): string {
  const host = hostOf(path);
  if (host === null) return path;
  const rest = path.slice(host.length);
  if (/^\/(?:[A-Za-z]:\\|\\\\)/.test(rest)) return rest.slice(1);
  return rest.startsWith("/") ? rest : "/";
}

/** A path as a project's machine names it, as the window names it: with the
    project's host put on it. One that names its machine already is as it
    was. */
export function besideProject(project: string, path: string): string {
  const host = hostOf(project);
  if (host === null || isRemote(path)) return path;
  return path.startsWith("/") ? `${host}${path}` : `${host}/${path}`;
}

/** A path as an agent running at `from` can use it: bare where both are on
    one machine, and with its host where it is on another. */
export function asSeenFrom(from: string, path: string): string {
  const host = hostOf(path);
  return host !== null && host === hostOf(from) ? pathOn(path) : path;
}

/** One directory up, staying on the machine; null at its root. */
export function parentOf(path: string): string | null {
  return isRemote(path) ? folderAbove(path) : null;
}

/** One level up on either computer, keeping the separator on a drive root. */
export function folderAbove(path: string): string | null {
  const host = hostOf(path) ?? "";
  const native = path.slice(host.length);
  const windows = /^\/?[A-Za-z]:[\\/]/.test(native) || /^\/?\\\\/.test(native);
  const on = native.replace(windows ? /[\\/]+$/ : /\/+$/, "");
  if (/^\/?\\\\[^\\]+\\[^\\]+$/.test(on)) return null;
  const cut = Math.max(on.lastIndexOf("/"), windows ? on.lastIndexOf("\\") : -1);
  if (cut < 0 || /^\/?[A-Za-z]:$/.test(on)) return null;
  const parent = on.slice(0, cut);
  return host + (parent === "" || /^\/?[A-Za-z]:$/.test(parent) ? on.slice(0, cut + 1) : parent);
}
