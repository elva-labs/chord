import type { FileEntry } from "$lib/files.svelte";

/**
 * Turns a flat list of paths into a folder tree.
 *
 * Pure on purpose: the shape of a tree over a few hundred paths is the part
 * worth testing, and it needs no DOM to check. Phase 2 hands this the real
 * `git status` and `git ls-files` output and nothing here changes.
 */

export interface TreeNode {
  /** Display name. Carries a slash when a chain of folders was compressed. */
  name: string;
  /** Full path from the repository root. Unique, so it doubles as the key. */
  path: string;
  dir: boolean;
  children: TreeNode[];
  /** Files only. */
  entry?: FileEntry;
  /** True if this file changed, or if any file beneath this folder did. */
  hasChange: boolean;
  /** Folders only: how many changed files are beneath. */
  changes?: number;
  /** Folders only: whether the folder opens of itself, with no choice of
      the user's kept for it: see `OPEN_AT_MOST`. */
  opens?: boolean;
  /** Folders only, when a chain was compressed into this row: the path of
      every folder in it, outermost first, ending with `path`. A fold kept
      for any of them holds for the row, whichever shape the tree takes. */
  chain?: string[];
}

export interface Row {
  node: TreeNode;
  depth: number;
  /** Where the row stands among the rows of its folder, from 1, and how
      many those are: what a screen reader announces of a tree it is shown
      only part of. */
  pos: number;
  size: number;
}

function emptyDir(name: string, path: string): TreeNode {
  return { name, path, dir: true, children: [], hasChange: false };
}

/** Folders before files, then alphabetical. The order a file tree is read in. */
function sortNodes(nodes: TreeNode[]) {
  nodes.sort((a, b) => {
    if (a.dir !== b.dir) return a.dir ? -1 : 1;
    return a.name.localeCompare(b.name);
  });
  for (const node of nodes) if (node.dir) sortNodes(node.children);
}

/** More changed files than this beneath a folder, and the folder stays
    closed until opened, and so does every folder in it: a folder of
    thousands of new files is one row, not thousands, and opening it shows
    its own entries. A folder decides by what it holds only when no folder
    around it holds more than this. */
export const OPEN_AT_MOST = 200;

/** Counts the changes beneath each folder and settles which open of
    themselves: those holding a change, with no more than `OPEN_AT_MOST`
    beneath them or beneath any folder they are in. */
function markChanges(node: TreeNode): number {
  if (!node.dir) {
    node.hasChange = node.entry?.status != null;
    return node.hasChange ? 1 : 0;
  }
  let count = 0;
  for (const child of node.children) count += markChanges(child);
  node.changes = count;
  node.hasChange = count > 0;
  return count;
}

function markOpens(node: TreeNode, flooded: boolean) {
  if (!node.dir) return;
  const over = flooded || (node.changes ?? 0) > OPEN_AT_MOST;
  node.opens = node.hasChange && !over;
  for (const child of node.children) markOpens(child, over);
}

/**
 * Collapses a chain of folders with a single folder inside into one row, so a
 * path like src/lib/components reads as one line rather than three that each
 * carry no information. The same thing VS Code and GitHub do.
 */
function compress(nodes: TreeNode[]): TreeNode[] {
  return nodes.map((node) => {
    if (!node.dir) return node;
    let current = node;
    while (current.children.length === 1 && current.children[0].dir) {
      const only = current.children[0];
      current = {
        ...current,
        name: `${current.name}/${only.name}`,
        path: only.path,
        children: only.children,
        chain: [...(current.chain ?? [current.path]), only.path],
      };
    }
    return { ...current, children: compress(current.children) };
  });
}

export function buildTree(entries: FileEntry[]): TreeNode[] {
  const roots: TreeNode[] = [];
  const dirs = new Map<string, TreeNode>();

  for (const entry of entries) {
    const segments = entry.path.split("/");
    const filename = segments.pop()!;

    let siblings = roots;
    let prefix = "";
    for (const segment of segments) {
      prefix = prefix === "" ? segment : `${prefix}/${segment}`;
      let dir = dirs.get(prefix);
      if (!dir) {
        dir = emptyDir(segment, prefix);
        dirs.set(prefix, dir);
        siblings.push(dir);
      }
      siblings = dir.children;
    }

    siblings.push({
      name: filename,
      path: entry.path,
      dir: false,
      children: [],
      entry,
      hasChange: entry.status != null,
    });
  }

  sortNodes(roots);
  for (const root of roots) {
    markChanges(root);
    markOpens(root, false);
  }
  return compress(roots);
}

/** The rows actually on screen, in order, given which folders are open. */
export function flatten(
  nodes: TreeNode[],
  isOpen: (node: TreeNode) => boolean,
  depth = 0,
): Row[] {
  const rows: Row[] = [];
  const walk = (level: TreeNode[], at: number) => {
    level.forEach((node, index) => {
      rows.push({ node, depth: at, pos: index + 1, size: level.length });
      if (node.dir && isOpen(node)) walk(node.children, at + 1);
    });
  };
  walk(nodes, depth);
  return rows;
}

/** The folder a path sits in, or null at the top level. */
export function parentOf(path: string): string | null {
  const cut = path.lastIndexOf("/");
  return cut === -1 ? null : path.slice(0, cut);
}
