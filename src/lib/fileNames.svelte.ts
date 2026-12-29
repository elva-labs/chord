/**
 * The files an agent's answers name: which words of an answer are a file of
 * the folder its session works in, for the thread to make a link of.
 *
 * The files are git's own listing of the folder, as the changes pane and
 * the `@` menu read it, on this machine or another, with what has changed
 * since from the pane's own reads. A name is a file by being in there, so
 * a command that holds a path, or a file that is gone, is no link.
 */

import { core } from "$lib/core";
import type { NamedFile } from "$lib/fileLinks";
import { files, listingOf } from "$lib/files.svelte";
import { pathOn } from "$lib/remote.svelte";

/** The files by path, and each file's name with the paths that end in it. */
interface Index {
  paths: Set<string>;
  byName: Map<string, string[]>;
}

interface Listing extends Index {
  /** The paths as git gave them, to tell a listing that did not change. */
  listed: string[];
}

/** How many folders' listings are kept: the sessions gone between. */
const KEPT = 4;

let listings = $state.raw<ReadonlyMap<string, Listing>>(new Map());
/** The latest read of each folder, so an older answer never lands. */
const reads = new Map<string, number>();

function indexed(paths: string[]): Index {
  const byName = new Map<string, string[]>();
  for (const path of paths) {
    const name = path.slice(path.lastIndexOf("/") + 1);
    const same = byName.get(name);
    if (same === undefined) byName.set(name, [path]);
    else same.push(path);
  }
  return { paths: new Set(paths), byName };
}

/** Every file of the folder the changes pane reads, while it reads them
    all: its own read says what came and went, so none is made here. */
const paneListed = $derived.by(() => {
  const listed = files.readFrom === null ? null : listingOf(files.readFrom);
  return listed === null ? null : indexed(listed);
});

/** What has changed in the folder the changes pane reads. */
const changed = $derived(indexed(files.changed.map((file) => file.path)));

/** Reads the files of `root` again. A folder that cannot be read keeps the
    names it had. */
export async function readNames(root: string): Promise<void> {
  const read = (reads.get(root) ?? 0) + 1;
  reads.set(root, read);
  let listed: string[];
  try {
    listed = await core().gitFiles(root);
  } catch {
    return;
  }
  if (reads.get(root) !== read) return;
  const before = listings.get(root);
  if (before !== undefined && before.listed.length === listed.length && before.listed.every((path, at) => path === listed[at]))
    return;
  const next = new Map(listings);
  next.delete(root);
  next.set(root, { listed, ...indexed(listed) });
  for (const old of [...next.keys()].slice(0, Math.max(0, next.size - KEPT))) next.delete(old);
  listings = next;
}

/** The files of `root`, from the pane's own listing where it has one. */
function namesOf(root: string): Index | null {
  return (files.readFrom === root ? paneListed : null) ?? listings.get(root) ?? null;
}

/** Whether the files of `root` have been read. */
export function namesRead(root: string): boolean {
  return namesOf(root) !== null;
}

/** Whether the changes pane reads every file of `root` itself. */
export function paneReads(root: string): boolean {
  return listingOf(root) !== null;
}

/** The files that came or went in `root` since the last commit, as one
    word to tell a change by; null while the pane does not read it. A
    change within a file leaves it as it was. */
export function cameAndWent(root: string): string | null {
  return files.readFrom === root ? moved : null;
}

const moved = $derived(
  files.changed
    .filter((file) => file.status !== "M")
    .map((file) => `${file.status}${file.path}`)
    .join("\n"),
);

/** Words that may name a file: a path, and after a colon a line, a line
    and a column, or a range of lines. */
const NAMED = /^(.+?)(?::(\d{1,7})(?:-(\d{1,7})|:\d{1,7})?)?$/;

/** `path` in `root` as git writes it, or null for one outside. */
function inside(path: string, root: string): string | null {
  const own = pathOn(root).replace(/\\/g, "/").replace(/\/+$/, "");
  return path.startsWith(`${own}/`) ? path.slice(own.length + 1) : null;
}

/** The file of `root` that `text` names, or null when it names none, or
    more than one. A path is taken from `cwd`, where the agent runs, then
    from the folder itself; a name or the end of a path is the one file
    that ends in it. */
export function fileNamed(text: string, root: string, cwd: string): NamedFile | null {
  const listing = namesOf(root);
  if (listing === null) return null;
  const match = NAMED.exec(text.trim());
  if (match === null) return null;
  const path = found(match[1].replace(/\\/g, "/").replace(/^(?:\.\/)+/, ""), listing, root, cwd);
  if (path === null) return null;
  const from = Number(match[2] ?? 0);
  return { path, lines: from > 0 ? { from, to: Math.max(from, Number(match[3] ?? from)) } : null };
}

function found(name: string, listing: Index, root: string, cwd: string): string | null {
  const now = files.readFrom === root ? changed : null;
  const there = (path: string) => listing.paths.has(path) || now?.paths.has(path) === true;
  if (/^(?:[A-Za-z]:)?\//.test(name)) {
    const path = inside(name, root);
    return path !== null && there(path) ? path : null;
  }
  const at = inside(cwd.replace(/\\/g, "/"), root);
  if (at !== null && there(`${at}/${name}`)) return `${at}/${name}`;
  if (there(name)) return name;
  // A bare word is a file only where it stands at the top.
  if (!/[./]/.test(name)) return null;
  const last = name.slice(name.lastIndexOf("/") + 1);
  const ends = new Set(
    [...(listing.byName.get(last) ?? []), ...(now?.byName.get(last) ?? [])].filter((path) => path.endsWith(`/${name}`)),
  );
  return ends.size === 1 ? [...ends][0] : null;
}

/** Forgets every listing, for tests. */
export function resetNames() {
  listings = new Map();
  reads.clear();
}
