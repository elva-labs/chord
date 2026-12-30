import { isMac } from "$lib/platform";
import { chatRows } from "$lib/chats.svelte";
import type { Session } from "$lib/sessions.svelte";

export const quickChats = $state({ open: false, focused: false, key: null as string | null, request: 0, returnTo: null as string | null, returnProject: null as string | null, requestedKey: null as string | null, requestedNew: false });

/** A click resolves attention before the last conversation used. */
export function clickChat(rows: Session[] = chatRows(), last = quickChats.key): Session | null {
  return rows.find(s => s.needsUser || s.needs === "permission") ?? rows.find(s => s.unread) ??
    rows.find(s => s.key === last) ?? rows[0] ?? null;
}

export function toggleQuickChats() { quickChats.request += 1; }

/** Starts a new chat in the window, whatever chat it showed last. */
export function newQuickChat() { quickChats.requestedNew = true; quickChats.request += 1; }

export function windowKey(e: Pick<KeyboardEvent, "key" | "metaKey" | "ctrlKey" | "altKey" | "shiftKey">, mac = isMac(), listShift = false): "new" | "list" | null {
  if (!(mac ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey) || e.altKey) return null;
  if (e.key.toLowerCase() === "n" && !e.shiftKey) return "new";
  return e.key.toLowerCase() === "k" && e.shiftKey === listShift ? "list" : null;
}

export function floatChat(key: string) { quickChats.requestedKey = key; quickChats.request += 1; }
