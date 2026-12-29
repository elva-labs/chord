import type { Page } from "@playwright/test";
import { PROJECT, installFakeCore } from "./fake";
import { longHistory } from "./longHistory";

/**
 * A desktop that quit with many sessions at work, made up in the size of a
 * real one: 24 conversations that ran, two of them with histories of about
 * 7 MB and the rest up to 1 MB, one that has started about a thousand
 * others since finished, and a session store of about 1.4 MB, which the
 * core sends whole to the window with every change of it.
 */
export const OPEN = 24;
export const CHILDREN = 1000;
/** What the session store keeps beside the open sessions. */
const KEPT = { names: 3200, tokens: 1550, starters: 1750, links: 730, models: 810 };

export const idOf = (n: number) => `00000000-0000-4000-8000-${String(n).padStart(12, "0")}`;
/** The conversation on screen at the quit, which started the others. */
export const FRONT = idOf(0);

/** `putAway`: the finished sessions were put away, and are no longer among
    the project's own. `links`: the session store marks the started ones as
    still the front session's. `openStarted`: the front session started the
    three open rows after it as well. */
export async function quitWithMany(page: Page, options: { scale?: number; putAway?: boolean; links?: boolean; openStarted?: boolean } = {}) {
  const scale = options.scale ?? 1;
  const now = Math.floor(Date.now() / 1000);
  const past = Array.from({ length: Math.round(KEPT.names * scale) }, (_, n) => ({
    id: idOf(n),
    modified: now - 60 * n,
    size: 1000,
    title: `Work item ${n}`,
    agent: n < OPEN && n % 5 === 4 ? "codex" : "claude-code",
  }));
  await installFakeCore(page, {
    open: [PROJECT],
    transcripts: past.slice(0, Math.round((CHILDREN + 300) * scale) + OPEN),
    agents: ["claude-code", "codex"],
    integrable: ["claude-code", "codex"],
    settings: { integrated: ["claude-code", "codex"] },
  });
  await page.addInitScript(`window.__longHistory = ${longHistory.toString()};`);
  await page.addInitScript(
    ({ project, OPEN, CHILDREN, KEPT, scale, putAway, links, openStarted }) => {
      const idOf = (n: number) => `00000000-0000-4000-8000-${String(n).padStart(12, "0")}`;
      const tokenOf = (n: number) => `10000000-0000-4000-8000-${String(n).padStart(12, "0")}`;
      const upTo = (n: number) => Array.from({ length: Math.round(n * scale) }, (_, at) => at);
      const w = window as unknown as {
        __longHistory: (options: { start: number; turns?: number }) => { event: { type: string } }[];
        __integrated: {
          transcript(id: string, items: unknown[], agent?: string): void;
          subscribe(handler: (event: { type: string }) => void): () => void;
        };
        __CHORD_CORE__: Record<string, (...args: never[]) => Promise<unknown>>;
        __costs: Record<string, { count: number; bytes: number; ms: number; most: number }>;
      };
      const costs: typeof w.__costs = (w.__costs = {});
      const timed = (name: string, text: string, handle: (value: never) => void) => {
        const from = performance.now();
        handle(JSON.parse(text) as never);
        const took = performance.now() - from;
        const cost = (costs[name] ??= { count: 0, bytes: 0, ms: 0, most: 0 });
        cost.count += 1;
        cost.bytes += text.length;
        cost.ms += took;
        cost.most = Math.max(cost.most, took);
      };

      const row = (n: number) => ({
        project,
        id: idOf(n),
        agent: n % 5 === 4 ? "codex" : "claude-code",
        startIn: null,
        model: null,
        account: null,
        kind: "integrated",
        handle: `int-before-${n}`,
        token: tokenOf(n),
        spoken: true,
        ran: true,
      });
      const theirs = upTo(KEPT.starters).filter((n) => n >= OPEN || (openStarted && n > 0 && n < 4)).map(idOf);
      const store: Record<string, unknown> & { revision: number } = {
        version: 1,
        revision: 1,
        mine: { [project]: upTo(putAway ? OPEN / scale : CHILDREN + 300).map(idOf) },
        names: Object.fromEntries(upTo(KEPT.names).map((n) => [idOf(n), `Work item ${n} with a name of the usual length for one`])),
        ownNames: [],
        placeholderNames: [],
        tokens: Object.fromEntries(upTo(KEPT.tokens).map((n) => [idOf(n), { token: tokenOf(n), project }])),
        versions: Object.fromEntries(upTo(KEPT.names).map((n) => [idOf(n), 3])),
        tokenVersions: Object.fromEntries(upTo(KEPT.tokens).map((n) => [idOf(n), 1])),
        // Past sessions that went on from one another, by twos.
        continuations: Object.fromEntries(
          upTo(KEPT.links).map((n) => {
            const at = Math.round((CHILDREN + 400) * scale) + n * 2;
            return [idOf(at), { from: idOf(at + 1), back: null, took: null }];
          }),
        ),
        quarantined: [],
        goals: {},
        goalChecks: {},
        forks: {},
        tombstones: {},
        desktop: {
          rows: { open: upTo(OPEN / scale).map(row), active: idOf(0), waiting: true, version: "1.0.0-test", run: "run-before", savedAt: 1 },
          waiting: {},
          models: upTo(KEPT.models).map((n) => [idOf(n), "claude-code", "claude-opus-5-6", "high", {}, false, project]),
          starters: Object.fromEntries(theirs.map((id) => [id, tokenOf(0)])),
          ...(links ? { links: Object.fromEntries(theirs.map((id) => [id, true])) } : {}),
        },
      };
      // Two long histories, the front one's among them, and the rest short.
      upTo(OPEN / scale).forEach((n) => {
        const turns = Math.max(3, Math.round((n < 2 ? 340 : 4 + ((n * 7) % 40)) * scale));
        const items = w.__longHistory({ start: Date.now() - 5 * 86_400_000, turns });
        for (const item of items as { event: { images?: unknown[] } }[]) if (item.event.images) item.event.images = [];
        w.__integrated.transcript(idOf(n), items, n % 5 === 4 ? "codex" : "claude-code");
      });

      // The store in memory, its changes applied and told as the core does.
      let told: ((event: never) => void) | null = null;
      const core = w.__CHORD_CORE__;
      const table = (name: string) => store[name] as Record<string, never>;
      const desktop = ((window as unknown as { __desktopWrites: { writes: number; told: number } }).__desktopWrites = { writes: 0, told: 0 });
      const updates: string[] = ((window as unknown as { __storeUpdates: string[] }).__storeUpdates = []);
      core.sessionStoreGet = (async () => ({ stored: true, data: JSON.parse(JSON.stringify(store)) })) as never;
      core.sessionStoreHandOver = core.sessionStoreGet;
      core.onSessionStoreChanged = (async (handler: typeof told) => {
        told = handler;
        return () => {};
      }) as never;
      const tell = () => {
        const text = JSON.stringify({ data: store });
        setTimeout(() => told && timed("session_store_changed", text, told));
      };
      core.sessionStoreUpdate = (async (_: string, change: Record<string, never> & { op: string; id: string }) => {
        updates.push(change.op);
        // Each answer crosses from the core's process, after the news of the
        // change it made.
        await new Promise((resolve) => setTimeout(resolve, 5));
        const before = store.revision;
        const bump = (name: string, id: string) => ((table(name) as Record<string, number>)[id] = ((table(name) as Record<string, number>)[id] ?? 0) + 1);
        if (change.op === "desktop") {
          // The window's own record is told to nobody where the starts it
          // names stay as they were, and its answer says only that it is
          // kept.
          const starts = (desktop: unknown) => JSON.stringify((desktop as { starters?: unknown }).starters);
          const same = starts(store.desktop) === starts(change.snapshot);
          store.desktop = change.snapshot;
          store.revision += 1;
          desktop.writes += 1;
          if (!same) {
            desktop.told += 1;
            tell();
          }
          return { conflict: false, revision: store.revision };
        }
        if (change.op === "setToken") {
          const next = { token: change.token, project: change.project, ...(change.team ? { team: change.team } : {}) };
          if (JSON.stringify(table("tokens")[change.id]) !== JSON.stringify(next)) {
            table("tokens")[change.id] = next as never;
            bump("tokenVersions", change.id);
            store.revision += 1;
          }
        } else if (change.op === "setName") {
          if (table("names")[change.id] !== change.name) {
            table("names")[change.id] = change.name;
            bump("versions", change.id);
            store.revision += 1;
          }
        } else if (change.op === "adopt") {
          const list = ((table("mine") as Record<string, string[]>)[change.project] ??= []);
          if (!list.includes(change.id)) {
            list.push(change.id);
            bump("versions", change.id);
            store.revision += 1;
          }
        } else if (change.op === "removeTokens") {
          for (const id of change.ids as string[])
            if (table("tokens")[id] !== undefined) {
              delete table("tokens")[id];
              bump("tokenVersions", id);
              store.revision += 1;
            }
        } else if (change.op === "continuation") {
          table("continuations")[change.id] = { from: change.from, back: change.back, took: change.took } as never;
          store.revision += 1;
        }
        if (store.revision !== before) tell();
        return { conflict: false, revision: store.revision, data: JSON.parse(JSON.stringify(store)) };
      }) as never;

      // An agent's process takes its time to come up, so the sessions do so
      // a few at a time over the whole start.
      const start = core.integratedStart;
      core.integratedStart = (async (options: never) => {
        await new Promise((resolve) => setTimeout(resolve, 250));
        return start(options);
      }) as never;

      // Each session's events, one evaluation each, as the core has the
      // page run them.
      const subscribe = w.__integrated.subscribe.bind(w.__integrated);
      core.onIntegratedEvent = (async (handler: (event: never) => void) =>
        subscribe((event) => {
          const text = JSON.stringify(event);
          setTimeout(() => timed(`integrated_event:${event.type}`, text, handler));
        })) as never;
      const history = core.integratedHistory;
      core.integratedHistory = (async (of: never) => {
        const read = await history(of);
        const text = JSON.stringify(read);
        const cost = (costs["reply:integrated_history"] ??= { count: 0, bytes: 0, ms: 0, most: 0 });
        cost.count += 1;
        cost.bytes += text.length;
        return JSON.parse(text);
      }) as never;
    },
    { project: PROJECT, OPEN, CHILDREN, KEPT, scale, putAway: options.putAway === true, links: options.links === true, openStarted: options.openStarted === true },
  );
}
