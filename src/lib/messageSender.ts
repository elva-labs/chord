import type { MessageSender } from "$lib/coreTypes";
import type { Sender } from "$lib/threadHost";

/** Display names are plain bounded text, including data from older peers. */
export function senderName(name: string): string {
  return Array.from(name.replace(/[\p{Cc}\u00ad\u034f\u0600-\u0605\u061c\u06dd\u070f\u0890-\u0891\u08e2\u115f-\u1160\u17b4-\u17b5\u180b-\u180f\u200b-\u200f\u202a-\u202e\u2060-\u206f\u3164\ufe00-\ufe0f\ufeff\uffa0\ufff0-\ufffb\u{110bd}\u{110cd}\u{13430}-\u{1343f}\u{1bca0}-\u{1bca3}\u{1d173}-\u{1d17a}\u{e0000}-\u{e0fff}]/gu, "")).slice(0, 100).join("");
}

export function messageSender(message: { sender?: MessageSender | null }): Sender | null {
  const from = message.sender;
  if (from == null) return null;
  if (from.kind === "chord") return { id: null, key: null, name: "Chord", workbench: true };
  if (from.kind === "plugin") return { id: null, key: null, name: `the ${senderName(from.name)} plugin`, plugin: true };
  return { id: null, key: null, name: senderName(from.name) || "another session" };
}
