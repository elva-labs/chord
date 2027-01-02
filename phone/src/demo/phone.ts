import type { IntegratedEventBody as Event, IntegratedImage, PermissionChoice } from "../core";
import type { Job } from "../projects.svelte";
import type { ConversationItem, ConversationMethod, Phone, PhoneCommandState, SessionsList } from "../phone";
import { backgrounds, end, finish, firstReply, machine, nextReply, outcome, publish as offered, sample, session as fresh, text, tool } from "./sample";
import { approvedReply, approves, LEAD, readAgain, REVIEWER, roundTold, sampleTeam, waivedReply, waiverTold } from "./team";

const noop = () => {};
const silent = async () => noop;
const unavailable = async (): Promise<never> => { throw new Error("Unavailable in the demo."); };

export function demoPhone(): Phone & { dispose(): void } {
  const team = sampleTeam();
  const sessions = [...sample(), ...team.sessions];
  const lists = new Set<(list: SessionsList) => void>();
  const listeners = new Set<(item: ConversationItem) => void>();
  const pending = new Map<string, { timer: ReturnType<typeof setTimeout>; deliver: () => void; land: () => void }>();
  const sent = new Set<string>();
  const commands = new Map<string, { timer: ReturnType<typeof setTimeout>; ends: (stopped: boolean) => void } | null>();
  let followed: string | null = null;
  let items: ConversationItem[] = [];
  let closed = false;

  const projects = new Set(["recipes", "website"]);
  const folders = ["field-notes", "tide-table", "drawings"];
  const agents = [{ value: "claude-code", name: "Claude Code" }];
  const jobs = new Map<string, Job>();
  const timers = new Map<string, ReturnType<typeof setInterval>>();

  function publish() {
    lists.forEach(hear => hear(list()));
  }

  function advance(job: Job) {
    if (job.state === "cloning") {
      job.percent = Math.min(100, job.percent + 5);
      if (job.percent < 100) return publish();
      clearInterval(timers.get(job.id));
      timers.delete(job.id);
      job.state = "ready";
    }
    projects.add(job.name);
    if (job.text) {
      job.state = "started";
      job.token = job.id;
      const text = job.text;
      job.text = null;
      call("", "phone_start", { id: job.id, agent: job.agent, project: job.name, text });
    }
    publish();
  }

  function project(params: Record<string, unknown>) {
    const { op, url, address, text } = params;
    const id = String(params.id);
    const name = String(params.name);
    const path = String(params.path);
    if (op === "choices") return {
      places: [{ label: "~/dev", path: "~/dev", count: projects.size, home: false }, { label: "~", path: "~", count: 0, home: true }],
      repositories: [], jobs: [...jobs.values()],
    };
    if (op === "folders") {
      const dev = [...folders.filter(name => !projects.has(name)).map(name => ({ name, kind: name === "drawings" ? "folder" : "git" })),
        ...[...projects].map(name => ({ name, kind: "project" }))];
      return { cut: false, folders: path === "~/dev" ? dev : [{ name: "dev", kind: "place", count: projects.size }, { name: "letters", kind: "folder" }] };
    }
    if (op === "folder") return {
      state: "folder", value: name, name, agents, signedOut: false, stamp: name, trusted: [], scope: {},
      has: { "claude-code": name === "field-notes" ? ["CLAUDE.md"] : [] },
    };
    if (op === "open") {
      const had = jobs.get(id);
      if (had) return { ...had };
      const opened: Job = { id, at: Date.now(), name, project: name, path, url: null, agents, signedOut: false, state: "ready",
        agent: String(params.agent), text: String(text), percent: 100, token: null, kind: null };
      jobs.set(id, opened);
      advance(opened);
      return { ...opened };
    }
    if (op === "trustKey") return { state: "trusted" };
    if (op === "check") return { state: "readable", url: address };
    if (op === "target") {
      if (/[/\\]/.test(name) || name === "." || name === "..") return { state: "error", kind: "invalidName" };
      return projects.has(name) ? { state: "project", project: name } : { state: "free" };
    }
    let job = jobs.get(id);
    if (!job && (op === "clone" || op === "make")) {
      if (url && timers.size >= 3) return { state: "error", kind: "tooMany" };
      job = { id, at: Date.now(), name, project: name, path, url: url ? String(url) : null, agents, signedOut: false, state: url ? "cloning" : "ready",
        agent: null, text: null, percent: url ? 0 : 100, token: null, kind: null };
      jobs.set(id, job);
      const created = job;
      if (url) timers.set(id, setInterval(() => advance(created), 750));
      else projects.add(name);
    }
    if (!job) return { state: "error", kind: "unknownJob" };
    if (op === "cancel") {
      clearInterval(timers.get(id));
      timers.delete(id);
      job.state = "cancelled";
    }
    if (op === "remove") {
      jobs.delete(id);
      publish();
      return { state: "removed" };
    }
    if (op === "start") {
      if (job.url && !params.trust) return { state: "error", kind: "trustRequired" };
      if (job.state === "started") return { ...job };
      if (job.state === "failed" && job.percent === 100) {
        job.state = "ready";
        job.kind = null;
      }
      job.agent = String(params.agent);
      job.text = String(text);
      if (job.state === "ready") advance(job);
    }
    publish();
    return { ...job };
  }

  function list(): SessionsList {
    return {
      inAccount: true, relay: { state: "connected" },
      machines: [{ phoneMakeProjects: true, phoneOpenFolders: true, projectJobs: [...jobs.values()].filter(j => j.state !== "started").map(j => ({ ...j })),
        phonePresentations: true, phoneApprovals: true, phoneCommands: true, phoneStart: true, device: machine, name: "Sample computer", platform: "macos", state: "online",
        lastSeen: Math.floor(Date.now() / 1000), follows: "held" }],
      sessions: sessions.map(({ row }) => ({ ...row, ...team.row(row.token) })),
    };
  }

  /** Puts an event at the end of a session's conversation. */
  function tell({ row: { token }, snapshot, history }: (typeof sessions)[number], event: Event) {
    history.items.push({ event, at: Date.now(), model: snapshot.settings.model ?? undefined });
    if (followed !== token) return;
    const item = { machine, token, n: items.length + 1, event: { ...event, id: token } };
    items.push(item);
    listeners.forEach(hear => hear(item));
  }

  function work({ row, snapshot }: (typeof sessions)[number], running: boolean) {
    row.running = snapshot.turn = running;
    snapshot.state = running ? "working" : "idle";
    row.lastTurn = Date.now();
    publish();
  }

  function call(token: string, method: ConversationMethod | "sessions_held_unread", params: Record<string, unknown> = {}) {
    if (method === "phone_project") return project(params);
    if (method === "phone_projects") {
      return [...projects].map(value => ({ value, name: value, agents }));
    }
    if (method === "phone_start") {
      const id = String(params.id);
      if (!sessions.some(s => s.row.token === id)) {
        const created = fresh(id, String(params.text).slice(0, 60), 0, "", 0, []);
        if (params.agent !== "claude-code") throw new Error("Choose an available agent.");
        created.row.harness = params.agent;
        created.row.project = created.row.projectName = String(params.project);
        created.history.items = [];
        for (const job of jobs.values()) {
          if (job.state === "ready" && !job.agent && job.project === created.row.project) jobs.delete(job.id);
        }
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
    const emit = (event: Event) => tell(session, event);
    const update = (running: boolean) => work(session, running);
    function stop(interrupted: boolean) {
      const late = pending.get(token);
      clearTimeout(late?.timer);
      pending.delete(token);
      late?.land();
      finishCall();
      emit(end(interrupted));
      update(false);
    }
    function finishCall() {
      if (!session?.openCall) return;
      emit(finish(session.openCall));
      session.openCall = null;
    }
    /** Says something to the agent, as the user or its lead does. */
    function say(message: string, words: string, to = session!) {
      tell(to, { type: "message", message, state: "sent", text: words, images: [], error: null });
      tell(to, { type: "turnStarted", messages: [message] });
    }
    /** `land` is what others do meanwhile, which happens though the turn is
        stopped; `ends` what the turn itself brings about. */
    function reply(words: string, delay: number, ends = noop, land = noop) {
      update(true);
      const deliver = () => {
        ends();
        finishCall();
        emit(text("reply-" + history.items.length, words));
        stop(false);
      };
      pending.set(token, { timer: setTimeout(deliver, delay), deliver, land });
    }
    /** Runs the command the agent offered, a line at a time. The agent goes
        on once it has ended, however it did. */
    function command(id: string) {
      let output = "";
      const at = (state: "running" | "done" | "stopped"): Extract<Event, { type: "command" }> =>
        ({ type: "command", command: id, state, text: offered.command, exitCode: state === "done" ? 0 : null, output: state === "running" ? null : output, truncated: false, error: null });
      function ends(stopped: boolean) {
        clearTimeout(commands.get(id)?.timer);
        commands.set(id, null);
        snapshot.commands = snapshot.commands?.filter(({ command }) => command !== id);
        pending.get(token)?.deliver();
        emit(at(stopped ? "stopped" : "done"));
        emit({ type: "turnStarted", messages: [] });
        reply(stopped ? offered.stopped : offered.reply, 1400);
      }
      const print = ([line, ...rest]: string[]) => {
        commands.set(id, { ends, timer: setTimeout(() => {
          if (line === undefined) return ends(false);
          output += line;
          emit({ type: "commandOutput", command: id, delta: line });
          print(rest);
        }, 900) });
      };
      snapshot.commands = [...snapshot.commands ?? [], at("running")];
      emit(at("running"));
      print(offered.output);
    }
    function told(id: string): PhoneCommandState {
      return commands.has(id) ? { state: commands.get(id) ? "running" : "ended", reason: null } : { state: "notRun", reason: null };
    }
    switch (method) {
      case "phone_command_offers":
        return {
          conversation: token, run: snapshot.run, folder: "~/dev/" + row.project,
          offers: token === "links" ? [{ offer: "publish", block: offered.block, index: 0, command: offered.command }] : [],
        };
      case "phone_command_run": {
        const id = String(params.id);
        if (!commands.has(id)) command(id);
        return told(id);
      }
      case "phone_command_state":
        return told(String(params.id));
      case "integrated_stop_command":
        commands.get(String(params.command))?.ends(true);
        return null;
      case "integrated_snapshot":
        return structuredClone({ ...snapshot, phoneCommands: true, phoneComposer: true, phoneHarness: { modes: [], compact: false } });
      case "integrated_history":
        return { ...history, presentations, items: history.items.slice() };
      case "phone_approvals":
        if (!team.has(token)) throw new Error("This session has no team.");
        return team.detail();
      case "phone_approvals_allow_round":
      case "phone_approvals_waive": {
        if (!team.has(token)) throw new Error("This session has no team.");
        // The lead takes the answer, whichever of the team's sessions is open.
        if (token !== LEAD) return call(LEAD, method, params);
        const message = method + String(params.gate);
        // A reply on its way comes before what the answer makes the lead say.
        const answer = () => { pending.get(LEAD)?.deliver(); };
        if (method === "phone_approvals_waive") {
          team.waive(params);
          answer();
          say(message, waiverTold);
          reply(waivedReply, 1400, team.handOver);
          return { waived: true };
        }
        team.allow(params);
        answer();
        say(message, roundTold);
        const reviewer = sessions.find(s => s.row.token === REVIEWER)!;
        pending.get(REVIEWER)?.deliver();
        say("round", readAgain, reviewer);
        work(reviewer, true);
        reply(approvedReply, 3000, team.handOver, () => {
          team.approve();
          // Someone may have stopped the Reviewer or written to it since.
          if (!reviewer.snapshot.turn || pending.has(REVIEWER)) return;
          tell(reviewer, text("round-read", approves));
          tell(reviewer, end());
          work(reviewer, false);
        });
        return { allowed: true, told: true, lead: LEAD, message, text: roundTold };
      }
      case "phone_browser": return {state:"closed"};
      case "phone_presentation_follow": return [];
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
        publish();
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
      timers.forEach(timer => clearInterval(timer));
      pending.forEach(({ timer }) => clearTimeout(timer));
      commands.forEach(run => clearTimeout(run?.timer));
      pending.clear();
      listeners.clear();
      lists.clear();
    },
    pairing: async () => ({ state: "paired", login: null }),
    onPairing: silent, pairCode: unavailable, pairScan: unavailable, pairScanCancel: unavailable,
    pairConfirm: unavailable, pairCancel: unavailable, pairRetry: unavailable, pairReset: unavailable,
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
