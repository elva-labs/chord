/** Chord's versions, ordered as semantic versions are: by their numbers,
    a pre-release before the release it leads to, and pre-releases of one
    release by their dotted parts, numbers by value and before words. Build
    metadata after `+` is ignored, and a missing number counts as 0. */

type Parsed = { main: number[]; pre: string[] | null };

function parse(version: string): Parsed {
  const bare = version.trim().replace(/^v/, "").split("+", 1)[0];
  const cut = bare.indexOf("-");
  const main = cut === -1 ? bare : bare.slice(0, cut);
  const pre = cut === -1 ? null : bare.slice(cut + 1).split(".");
  return { main: main.split(".").map((part) => Number.parseInt(part, 10) || 0), pre };
}

const NUMBER = /^\d+$/;

function comparePart(a: string, b: string): number {
  const aNumber = NUMBER.test(a);
  const bNumber = NUMBER.test(b);
  if (aNumber && bNumber) return Math.sign(Number(a) - Number(b));
  if (aNumber !== bNumber) return aNumber ? -1 : 1;
  return a < b ? -1 : a > b ? 1 : 0;
}

const VERSION = /^v?\d+(\.\d+)*(-[0-9a-z-]+(\.[0-9a-z-]+)*)?(\+.*)?$/i;

/** Whether `version` reads as a version, and so can be ordered. */
export function isVersion(version: string | null): version is string {
  return version !== null && VERSION.test(version.trim());
}

/** Below 0 where `a` comes before `b`, above 0 where after, 0 where they
    are the same release. */
export function compareVersions(a: string, b: string): number {
  const x = parse(a);
  const y = parse(b);
  for (let i = 0; i < Math.max(x.main.length, y.main.length); i++) {
    const diff = (x.main[i] ?? 0) - (y.main[i] ?? 0);
    if (diff !== 0) return Math.sign(diff);
  }
  if (x.pre === null || y.pre === null) return x.pre === y.pre ? 0 : x.pre === null ? 1 : -1;
  for (let i = 0; i < Math.max(x.pre.length, y.pre.length); i++) {
    if (x.pre[i] === undefined) return -1;
    if (y.pre[i] === undefined) return 1;
    const diff = comparePart(x.pre[i], y.pre[i]);
    if (diff !== 0) return diff;
  }
  return 0;
}

/** Whether `version` is an older release than `than`. Where either does
    not read as a version, it is not older. */
export function olderThan(version: string | null, than: string | null): boolean {
  return isVersion(version) && isVersion(than) && compareVersions(version, than) < 0;
}
