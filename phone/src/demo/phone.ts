import type { IntegratedEventBody as Event, IntegratedImage, PermissionChoice } from "../core";
import type { ConversationItem, ConversationMethod, Phone, SessionsList } from "../phone";
import { backgrounds, end, finish, firstReply, machine, nextReply, outcome, sample, session as fresh, text, tool } from "./sample";

const noop = () => {};
const silent = async () => noop;
const unavailable = async (): Promise<never> => { throw new Error("Unavailable in the demo."); };

export function demoPhone(): Phone & { dispose(): void } {
  const sessions = sample();
  const lists = new Set<(list: SessionsList) => void>();
  const listeners = new Set<(item: ConversationItem) => void>();
  const pending = new Map<string, { timer: ReturnType<typeof setTimeout>; deliver: () => void }>();
  const sent = new Set<string>();
  let followed: string | null = null;
  let items: ConversationItem[] = [];
  let closed = false;

  function list(): SessionsList {
    return {
      inAccount: true, relay: { state: "connected" },
      machines: [{ phonePresentations: true, phoneStart: true, device: machine, name: "Sample computer", platform: "macos", state: "online",
        lastSeen: Math.floor(Date.now() / 1000), follows: "held" }],
      sessions: sessions.map(({ row }) => ({ ...row })),
    };
  }

  function call(token: string, method: ConversationMethod | "sessions_held_unread", params: Record<string, unknown> = {}) {
    if (method === "phone_projects") {
      return ["recipes", "website"].map(value => ({
        value, name: value, agents: [{ value: "claude-code", name: "Claude Code" }],
      }));
    }
    if (method === "phone_start") {
      const id = String(params.id);
      if (!sessions.some(s => s.row.token === id)) {
        const created = fresh(id, String(params.text).slice(0, 60), 0, "", 0, []);
        if (params.agent !== "claude-code") throw new Error("Choose an available agent.");
        created.row.harness = params.agent;
        created.row.project = created.row.projectName = String(params.project);
        created.history.items = [];
        sessions.unshift(created);
        call(id, "integrated_send", { message: id, text: params.text });
      }
      return { token: id };
    }
    const session = sessions.find(s => s.row.token === token);
    if (!session || closed) return null;
    const { row, snapshot, history } = session;
    const presentations = token === "theme" ? [{
      id: "looks", caption: backgrounds.caption, at: history.items[3].at,
      files: backgrounds.files.map((name, index) => ({ index, name, size: 900, kind: "page" })),
    }] : [];
    function emit(event: Event) {
      history.items.push({ event, at: Date.now(), model: snapshot.settings.model ?? undefined });
      if (followed !== token) return;
      const item = { machine, token, n: items.length + 1, event: { ...event, id: token } };
      items.push(item);
      listeners.forEach(hear => hear(item));
    }
    function update(running: boolean) {
      row.running = snapshot.turn = running;
      snapshot.state = running ? "working" : "idle";
      row.lastTurn = Date.now();
      lists.forEach(hear => hear(list()));
    }
    function stop(interrupted: boolean) {
      clearTimeout(pending.get(token)?.timer);
      pending.delete(token);
      finishCall();
      emit(end(interrupted));
      update(false);
    }
    function finishCall() {
      if (!session?.openCall) return;
      emit(finish(session.openCall));
      session.openCall = null;
    }
    function reply(words: string, delay: number) {
      update(true);
      const deliver = () => {
        finishCall();
        emit(text("reply-" + history.items.length, words));
        stop(false);
      };
      pending.set(token, { timer: setTimeout(deliver, delay), deliver });
    }
    switch (method) {
      case "integrated_snapshot":
        return structuredClone({ ...snapshot, phoneComposer: true, phoneHarness: { modes: [], compact: false } });
      case "integrated_history":
        return { ...history, presentations, items: history.items.slice() };
      case "phone_presentations":
        return presentations;
      case "phone_presented_file": {
        const dark = params.index === 1;
        const drawing = `<style>
          body{margin:0;background:${dark ? "#000" : "#302c2a"};color:white;font:18px Georgia;padding:24px}
          small{color:#ffcb91;font:14px sans-serif}
          button{display:block;width:100%;padding:24px 0;color:inherit;background:none;border:0;border-top:1px solid #84776e;text-align:left;font:inherit}
          button[aria-pressed=true]{color:#ffcb91}
        </style><small>${dark ? "BLACK" : "WARM GREY"}</small><h1>Recipes</h1>
        ${["Sourdough bread", "Lemon tart", "Berry crumble"].map(name =>
          `<button onclick="this.setAttribute('aria-pressed',this.getAttribute('aria-pressed')!=='true')">${name}</button>`).join("")}`;
        return { mime: "text/html", data: btoa(drawing), total: drawing.length, start: 0, changed: false, digest: String(params.index) };
      }
      case "integrated_configure":
        for (const key of ["mode", "model", "effort"] as const) {
          if (typeof params[key] === "string") snapshot.settings[key] = params[key];
        }
        return { ...snapshot.settings };
      case "integrated_answer":
      case "integrated_reply": {
        const ask = snapshot.requests[0];
        if (!ask || ask.request !== params.request) return null;
        const answers = (params.answers ?? null) as string[][] | null;
        const choice = (params.choice ?? (answers ? "allow" : "deny")) as PermissionChoice;
        snapshot.requests = [];
        row.waits = row.waitsFor = null;
        emit({ type: "answered", request: ask.request, choice, answers, message: typeof params.message === "string" ? params.message : null });
        if (token === "theme") tool("theme", "theme.css", true).forEach(emit);
        reply(outcome(token, choice, answers?.[0]?.[0]), choice === "deny" ? 500 : 1400);
        return null;
      }
      case "integrated_send": {
        const message = String(params.message);
        if (sent.has(message)) return null;
        const waiting = pending.get(token);
        if (waiting) waiting.deliver();
        else if (snapshot.turn) stop(false);
        emit({ type: "message", message, state: "sent", text: String(params.text), images: (params.images ?? []) as IntegratedImage[], error: null });
        emit({ type: "turnStarted", messages: [message] });
        reply(sent.size ? nextReply : firstReply, 1200);
        sent.add(message);
        return null;
      }
      case "integrated_interrupt":
        if (snapshot.turn) stop(true);
        return null;
      case "sessions_held_read":
      case "sessions_held_unread":
        row.unread = method === "sessions_held_unread";
        lists.forEach(hear => hear(list()));
        return null;
      case "integrated_taken":
        return { states: Object.fromEntries([...sent].map(id => [id, "given"])) };
      case "history_images":
        return (params.refs as string[]).map(() => null);
      case "conversation_shown":
      case "integrated_send_now":
      case "integrated_withdraw":
      case "integrated_compact":
      case "sessions_held_resume":
        return null;
      default:
        return method satisfies never;
    }
  }

  return {
    dispose() {
      closed = true;
      pending.forEach(({ timer }) => clearTimeout(timer));
      pending.clear();
      listeners.clear();
      lists.clear();
    },
    pairing: async () => ({ state: "paired", login: null }),
    onPairing: silent, pairCode: unavailable, pairScan: unavailable, pairScanCancel: unavailable,
    pairCancel: unavailable, pairRetry: unavailable, pairReset: unavailable,
    gate: unavailable, onGate: silent, unlock: unavailable, openLockSettings: unavailable,
    stage: async () => ({ issuer: null, production: false }),
    insets: () => ({ top: 0, bottom: 0, left: 0, right: 0 }), onInsets: () => noop, systemBars: noop,
    settings: async () => ({ login: null, name: null, picture: null, devices: [], notifications: null }),
    notifications: async () => null, destination: async () => "unavailable",
    signOut: unavailable, rename: unavailable,
    appearance: async () => ({ look: null, themes: [] }), onAppearance: silent,
    sessions: async () => list(), tryNow: async () => {},
    async onSessions(hear) {
      lists.add(hear);
      return () => lists.delete(hear);
    },
    async conversationFollow(_, token) {
      followed = token;
      items = [];
      return 0;
    },
    async conversationUnfollow(_, token) {
      if (followed === token) followed = null;
    },
    conversationSince: async n => items.slice(n),
    async onConversation(hear) {
      listeners.add(hear);
      return () => listeners.delete(hear);
    },
    async conversationCall<T>(_: string, token: string, method: ConversationMethod, params?: Record<string, unknown>) {
      return call(token, method, params) as T;
    },
    sessionAction: async (_, token, method, params) => call(token, method, params),
  };
}
