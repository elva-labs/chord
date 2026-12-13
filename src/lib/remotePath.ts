/**
 * Where a path or a pty id points: a plain path is on this machine,
 * `ssh://user@host/path` on a machine reached over ssh, and
 * `chord://<machine id>/path` on one of the account's machines, reached
 * through the relay. A host is what comes before the path: `user@host`
 * for ssh, and the whole `chord://<machine id>` for the relay. Nothing
 * here reads a store, so any module may use it.
 */

export const SCHEME = "ssh://";

/** The start of a path on one of the account's machines. */
export const CHORD = "chord://";

export function isRemote(path: string): boolean {
  return path.startsWith(SCHEME) || path.startsWith(CHORD);
}

/** Whether a host is one of the account's machines, reached through the
    relay, rather than one ssh reaches. */
export function isRelayHost(host: string): boolean {
  return host.startsWith(CHORD);
}

/** The start every path and pty id on a host shares. */
export function rootOf(host: string): string {
  return isRelayHost(host) ? host : `${SCHEME}${host}`;
}

/** The host a path or a pty id is on, or null for one here. */
export function hostOf(path: string): string | null {
  const scheme = path.startsWith(SCHEME) ? SCHEME : path.startsWith(CHORD) ? CHORD : null;
  if (scheme === null) return null;
  const rest = path.slice(scheme.length);
  const end = rest.search(/[/#]/);
  const host = end === -1 ? rest : rest.slice(0, end);
  return scheme === CHORD ? `${CHORD}${host}` : host;
}

/** The path on the machine, without the host. */
export function pathOn(path: string): string {
  const host = hostOf(path);
  if (host === null) return path;
  const rest = path.slice(rootOf(host).length);
  return rest.startsWith("/") ? rest : "/";
}

/** One directory up, staying on the machine; null at its root. */
export function parentOf(path: string): string | null {
  const host = hostOf(path);
  if (host === null) return null;
  const on = pathOn(path).replace(/\/+$/, "");
  if (on === "") return null;
  const cut = on.lastIndexOf("/");
  return `${rootOf(host)}${cut <= 0 ? "/" : on.slice(0, cut)}`;
}

