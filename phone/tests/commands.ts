import type { IntegratedEventBody } from "../src/core";
import type { FollowedMachine, ListedSession, PhoneCommandState, SessionsList } from "../src/phone";
import type { FakeConversation } from "./e2e/fake";
import { READY, relaySnapshot, said } from "./conversations";
import { machine, NOW, session, STUDIO } from "./lists";

export const FOLDER = "/Users/me/work/weather-log";
export const LOGIN = "gcloud auth login";
export const CI = "npm ci";
export const DRY = "npm run release -- --dry-run";
export const SEND = "rsync -az --delete --exclude node_modules --exclude .env dist/ deploy@files.example:/srv/weather-log/ && ssh deploy@files.example 'systemctl restart weather-log && journalctl -u weather-log -n 40'";
/** A command taller than any sheet. */
export const VERY = "rsync -az --delete " + ["node_modules", ".env", ".git", "coverage", "tmp", "notes", "fixtures/large", "scripts/local", "docs/drafts", "*.map", "*.log", "*.bak", "stations/raw", "stations/2024", "stations/2025", "charts/preview", "charts/raw", "tests/output", "tests/shots", "tools/bench", "plans", "old", "vendor/cache", "public/tiles", "public/fonts/src", "deploy/keys", "deploy/local", "*.tmp", "*.orig", "*.sqlite"].map((x) => `--exclude '${x}'`).join(" ") + " dist/ deploy@files.example:/srv/weather-log/ && ssh deploy@files.example 'systemctl restart weather-log && journalctl -u weather-log -n 40'";
const ANSWER = `The build passes. It has to be signed in to Google Cloud first, and that happens in a browser, so it is yours to run: \`! ${LOGIN}\`\n\nThen these two. The second takes a minute.\n\n\`\`\`\n! ${CI}\n! ${DRY}\n\`\`\`\n\nIf the dry run is clean, this sends it out:\n\n\`\`\`\n! ${SEND}\n\`\`\``;

export const text = (block: string, words: string): IntegratedEventBody => ({ type: "text", block, parent: null, text: words, done: true });
export const end: IntegratedEventBody = { type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: 41_000, usage: null };
export const command = (id: string, state: "queued" | "running" | "done" | "stopped" | "failed" | "dropped" | "withdrawn", words: string, over: Partial<Extract<IntegratedEventBody, { type: "command" }>> = {}): IntegratedEventBody =>
  ({ type: "command", command: id, state, text: words, exitCode: null, output: null, truncated: false, error: null, ...over });

export const offer = (command: string, over: Partial<{ offer: string; block: string }> = {}) => ({ offer: `offer-${command}`, block: "b1", command, ...over });
export const NOT_RUN = (reason: PhoneCommandState["reason"]): PhoneCommandState => ({ state: "notRun", reason });

/** A session whose agent offered four commands in its last reply. */
export function offering({ answer = ANSWER, more = [], commands = {}, snapshot = {} }: { answer?: string; more?: IntegratedEventBody[]; commands?: Partial<NonNullable<FakeConversation["commands"]>> | null; snapshot?: object | null } = {}): FakeConversation {
  const events = [said("m1", "Get the release ready."), { type: "turnStarted", messages: ["m1"] } as IntegratedEventBody, text("b1", answer), end, ...more];
  return {
    snapshot: snapshot === null ? null : { ...relaySnapshot(false), ready: READY, ...snapshot },
    history: { cut: false, items: events.map((event, n) => ({ at: NOW - 6 * 60_000 + n * 9000, event, ...(event.type === "turnStarted" ? { model: "opus" } : {}) })) },
    ...(commands === null ? {} : { commands: { folder: FOLDER, offers: [LOGIN, CI, DRY, SEND].map((words) => offer(words)), ...commands } }),
  };
}

export function offeringList(over: Partial<FollowedMachine> = {}, row: Partial<ListedSession> = {}): SessionsList {
  return {
    inAccount: true, relay: { state: "connected" },
    machines: [machine(STUDIO, "studio", { phoneCommands: true, ...over })],
    sessions: [session("rel", "Get the release ready", { projectName: "weather-log", project: FOLDER, lastTurn: NOW - 5 * 60_000, ...row })],
  };
}

/** The computer out of reach. */
export const gone = (over: Partial<FollowedMachine> = {}) => offeringList({ state: "offline", follows: "away", phoneCommands: undefined, ...over }, { held: false, live: false });
