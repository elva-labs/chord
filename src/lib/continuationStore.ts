import type { SessionStoreData, SessionStoreChange } from "$lib/core";

type Change = Extract<SessionStoreChange, { op: "continuation" }>;
let write: (project: string, change: Change) => void = () => {};
let take: (host: string | null, data: SessionStoreData) => void = () => {};

export function writeContinuation(project: string, change: Change) { write(project, change); }
export function receiveContinuations(host: string | null, data: SessionStoreData) { take(host, data); }
export function onContinuationWrite(handler: typeof write) { write = handler; }
export function onContinuationSnapshot(handler: typeof take) { take = handler; }
