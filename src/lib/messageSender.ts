import type { MessageSender } from "$lib/coreTypes";
import type { Sender } from "$lib/threadHost";

/** Display names are plain bounded text, including data from older peers. */
export function senderName(name: string): string {
  return Array.from(name.replace(/[\p{Cc}\u061c\u200e\u200f\u202a-\u202e\u2066-\u2069]/gu, "")).slice(0, 100).join("");
}

export function messageSender(message: { sender?: MessageSender | null }): Sender | null {
  const from = message.sender;
  if (from == null) return null;
  if (from.kind === "chord") return { id: null, key: null, name: "Chord", workbench: true };
  if (from.kind === "plugin") return { id: null, key: null, name: `the ${senderName(from.name)} plugin`, plugin: true };
  return { id: null, key: null, name: senderName(from.name) || "another session" };
}
