/**
 * Chats: conversations with an agent that belong to no project.
 *
 * Every chat runs in one folder the core names, `chats` under the
 * workbench's home, and a chat is a session whose project is that folder.
 * The folder is never an open project: its conversations are reached from
 * the quick chats bubble, and a chat on screen puts it in front without
 * opening it. Every past chat stays reachable, however old.
 */

import { core } from "$lib/core";
import {
  byActivity,
  everyPast,
  forProject,
  sessions,
  type HistoryEntry,
  type Session,
} from "$lib/sessions.svelte";

/** The folder, and what the window says of it once: why the core could
    not use it, or the files in it the workbench did not write that reach
    every chat. */
export const chats = $state<{
  dir: string | null;
  error: string | null;
  foreign: string[];
}>({ dir: null, error: null, foreign: [] });

let knowDir: (dir: string | null) => void = () => {};
let asked: Promise<string | null> | null = null;
/** Settles with the folder's path once the core has said where it is, or
    with null when it cannot say. */
export const chatsKnown: Promise<string | null> = new Promise((resolve) => (knowDir = resolve));

/** Asks the core for the folder, which it makes when missing. Asked once:
    a later call has the same answer. Without a folder there are no chats,
    and the core's reason is kept for the window to say. */
export function load(): Promise<string | null> {
  asked ??= Promise.resolve()
    .then(() => core().chatsDir())
    .then(
      (folder) => {
        chats.foreign = folder.foreign ?? [];
        return typeof folder.dir === "string" && folder.dir !== "" ? folder.dir : null;
      },
      (error: unknown) => {
        chats.error = error instanceof Error ? error.message : String(error);
        return null;
      },
    )
    .then((dir) => {
      chats.dir = dir;
      knowDir(dir);
      return dir;
    });
  return asked;
}

/** Asks the core again what the folder holds that the workbench did not
    write: a chat it would not start without asking has been told of
    something there since the window last looked. */
export async function lookAgain(): Promise<void> {
  try {
    chats.foreign = (await core().chatsDir()).foreign ?? [];
  } catch {
    // What the window said of the folder stands.
  }
}

/** Whether a path is the chats folder. */
export function isChatsFolder(path: string | null): boolean {
  return path !== null && chats.dir !== null && path === chats.dir;
}

/** Whether a session is a chat. */
export function isChat(session: Session): boolean {
  return isChatsFolder(session.project);
}

/** The chats open as rows, the latest changed first. */
export function chatRows(): Session[] {
  return chats.dir === null ? [] : byActivity(forProject(chats.dir));
}

/** Every past chat not open as a row, the latest written first. */
export function pastChats(): HistoryEntry[] {
  if (chats.dir === null) return [];
  return [...everyPast(chats.dir)].sort((a, b) => b.modified - a.modified);
}

/** How many chats there are: those open as rows and every past one. */
export function chatCount(): number {
  return chatRows().length + pastChats().length;
}

/** Test seam. */
export function resetChats(dir: string | null = null) {
  chats.dir = dir;
  chats.error = null;
  chats.foreign = [];
  asked = dir === null ? null : Promise.resolve(dir);
}
