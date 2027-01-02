import type { SentImages } from "../../src/outbox.svelte";
import type { ReadHistory } from "../../src/historyParts";
import { readFileSync } from "node:fs";
import type { Page } from "@playwright/test";
import type { Core, IntegratedEventBody, IntegratedHistory, IntegratedSnapshot, IntegratedImage } from "../../src/core";
import type { MailAsk, MailOnward, MailState, AccountHints, AccountSettings, AccountAppearance, ConversationItem, GateState, GateView, Insets, PairingView, ScanEnd, Phone, PhoneCommandState, SessionsList, Stage, Unlocked } from "../../src/phone";

/** A session's conversation as its machine answers it: the snapshot of
    its run, or null where it runs no process until it is started again,
    and what its history holds. */
export interface FakeConversation {
  presentationEvents?: boolean;
  partItems?: number;
  /** The list of steps told with a part that starts after it was made. */
  partPlan?: import("../../src/core").CurrentPlan;
  composerSupport?: boolean;
  images?: Record<string, IntegratedImage>;
  thumbnails?: Record<string, IntegratedImage>;
  imageError?: string;
  snapshot: IntegratedSnapshot | null;
  history: ReadHistory | null;
  journal?: ReadHistory["presentations"];
  browser?: "direct" | "relay" | "sticky" | "paused" | "second" | "elsewhere" | "busy" | "revoked" | "large" | "closed" | "stalled";
  media?: import("../../src/presentations").Presentation[];
  presented?: Record<string, import("../../src/presentations").Copy & { snapshot?: string }>;
  /** What a preview of a file is, where it is not the file itself. */
  previews?: Record<string, import("../../src/presentations").Copy>;
  /** How long each part of a whole file takes, in milliseconds. */
  pace?: number;
  /** Every read of a whole file fails. */
  failFull?: boolean;
  mediaError?: boolean;
  resourceErrors?: Record<string, string>;
  holdResource?: string;
  holdOffset?: number;
  holdPreview?: boolean;
  holdFull?: boolean;
  /** Why the history could not be read, where it could not. */
  historyError?: string;
  /** The machine never answers a send, so the message stays sending. */
  holdSends?: boolean;
  /** The link disappears before a send is acknowledged. */
  loseReply?: boolean;
  /** The link disappears once the agent has an answer, before the phone
      hears so. */
  loseAnswer?: boolean;
  /** Why the machine refuses to withdraw a message. */
  withdrawError?: string;
  /** Why the machine refuses a send, where it does. */
  sendError?: string;
  /** The session starts again only once the spec says so. */
  holdStart?: boolean;
  /** The snapshot is answered only once the spec says so. */
  holdSnapshot?: boolean;
  /** The run of the session's team as a read of it answers, and what
      becomes of the user's answer: taken unless this says otherwise. */
  approvals?: import("../../src/phone").PhoneApprovals;
  decision?: "lose" | "hold" | "untold" | { error: string };
  /** The commands its computer offers a phone, how it answers a run of one,
      which runs unless this says otherwise, and what it says became of one
      it is asked about. `lose` answers nothing, `hold` once the spec says. */
  commands?: {
    folder: string;
    offers: { offer: string; block: string; command: string }[];
    reply?: "lose" | "hold" | "away" | PhoneCommandState;
    became?: "lose" | "hold" | PhoneCommandState;
    /** What is offered is told once the spec says. */
    holdOffers?: boolean;
    /** One taken back is told of at once, and the reply comes once the
        spec says. */
    holdWithdraw?: boolean;
  };
  /** Suppress one completed reply across a lock. */
  lockAfter?: string;
}
/** The code the fake account knows. */
export const GOOD_CODE = "HX4F9KQ2";

/** The folders on the machines, for Open a folder. */
export interface FakeDisk {
  places: import("../../src/projects.svelte").Place[];
  /** What is in each place: its folders, the kind of its refusal, or `hold`,
      which answers once the spec says so. */
  at: Record<string, import("../../src/folders.svelte").Folder[] | string>;
  cut?: boolean;
  projects: import("../../src/projects.svelte").Project[];
  agents: import("../../src/projects.svelte").Option[];
  /** What a folder has for each agent, by its name; `none` for the others. */
  has: Record<string, Record<string, string[]>>;
  trusted?: string[];
  scope: Record<string, string>;
}

/** What a spec sets of the fake phone before the page loads. */
export interface FakePhone {
  disk?: FakeDisk;
  projectReplies?: Record<string, unknown[]>;
  noProjects?: boolean;
  holdNew?: boolean;
  /** A start whose first answer is lost. */
  lostStart?: string;
  histories?: Record<string, ReadHistory>;
  /** The account takes messages. What it answers a deposit with is `mail`
      until the spec sets another with `setMail`; `held` answers nothing. */
  mail?: MailState | "held";
  /** When the account drops what waits there, in milliseconds. */
  expires?: number;
  /** How many images of the message being left there the account has. */
  sentImages?: SentImages;
  /** What the account said of the saved messages with the app closed. */
  said?: MailState;
  /** Where the session of a refused message went, and whether messages may
      be sent on there. */
  moved?: { to: string | null; may: MailOnward };
  outgoing?: string;
  directDenied?: boolean;
  system?:import("../../src/notifications.svelte").System;
  resolutions?:import("../../src/notifications.svelte").Resolution[];
  /** The id of the notice that was tapped. */
  tapped?: string;
  oldService?:boolean;
  accountSettings?: AccountSettings;
  /** What the phone kept of Settings from an earlier run. */
  keptSettings?: AccountSettings;
  /** The account service does not answer until `answerSettings`. */
  settingsHeld?: boolean;
  /** Why the account service cannot be reached. */
  settingsError?: string;
  appearance?: AccountAppearance;
  /** What the account has of the one-time hints. Never read while unset. */
  hints?: AccountHints;
  signOutOffline?: boolean;
  stage?: Stage;
  insets?: Insets;
  /** The iPhone's body text in pixels, 17 at its standard text size. */
  textSize?: number;
  /** Where the lock stands when the page loads; open unless set. */
  gate?: GateState;
  /** The answers to the unlocks in turn; each one after them opens. An
      unlock that opens tells the page the lock is open. */
  unlocks?: Unlocked[];
  /** The lock's settings refuse to open. */
  settingsFail?: boolean;
  /** The sessions list; a phone that follows no account without it. */
  sessions?: SessionsList;
  /** The conversations of the sessions, by token. */
  conversations?: Record<string, FakeConversation>;
  /** Where the pairing stands when the page loads: paired when the
      sessions list is in an account, in none otherwise. */
  pairing?: PairingView;
  /** How a scan ends; it stays open until it is cancelled when unset. */
  scan?: ScanEnd["ended"];
  /** One camera cleanup attempt fails before the platform recovers. */
  scanError?: string;
}

/** What the page did through the fakes, read back by a spec. */
export interface Heard {
  draw?: import("../../src/phone").DrawTiming;
  /** What the account has of the one-time hints now. */
  hints?: AccountHints;
  bars: boolean[];
  /** Whether text is selected, by an iPhone's page's last word. */
  selecting?: boolean;
  outgoing?: string | null;
  /** What the page asked of the account's mailbox. */
  mail: MailAsk[];
  opened: string[];
  unlocks: number;
  settings: number;
  /** Calls refused because the lock was not open. */
  refused: number;
  /** How often Try now was pressed. */
  tried: number;
  /** The calls made of conversations, in turn. */
  calls: { machine: string; token: string; method: string; params: Record<string, unknown> }[];
  /** The conversation followed, as `machine/token`, or null. */
  followed: string | null;
  /** The codes typed, as the page sent them. */
  codes: string[];
  scans: number;
  /** How often the camera was put away. */
  scanCancels: number;
  pairCancels: number;
}

const BRIDGE = readFileSync(new URL("../../src-tauri/src/iphone_bridge.js", import.meta.url), "utf8");

/** Whether the spec runs in WebKit, where the page is an iPhone's. */
export const onIphone = (page: Page) => page.context().browser()!.browserType().name() === "webkit";

/**
 * Puts a fake behind both of the phone's seams before the app loads: the
 * core it shares with the desktop, as `__CHORD_PHONE_CORE__`, and what
 * only a phone does, as `__CHORD_PHONE__`. The insets can be moved later
 * with `moveInsets`, as Android moves them.
 *
 * In WebKit the page has the app's own bridge of the iPhone, and the fake
 * leaves the screen to it: the insets are set where the bridge reads them,
 * on the elements a browser gives no safe area, and the keyboard by the call
 * the app's Swift makes.
 *
 * The function is serialised into the page, so it refers to nothing outside
 * itself.
 */
export async function installFakePhone(page: Page, options: FakePhone = {}) {
  await page.addInitScript({ content: readFileSync(new URL("../../src-tauri/src/frame_guard.js", import.meta.url), "utf8") });
  await page.route("http://chordpage.localhost/frame", route => route.fulfill({
    contentType:"text/html; charset=utf-8",
    headers:{"Content-Security-Policy":readFileSync(new URL("../../src-tauri/src/page-policy.txt",import.meta.url),"utf8").trim()},
    body:readFileSync(new URL("../../src-tauri/src/page-shell.html",import.meta.url),"utf8"),
  }));
  const iphone = onIphone(page);
  if (iphone) {
    // The bridge needs the document's element, which the app's web view has
    // made by the time it runs it and a browser's init script does not.
    const moved = `window.__MOVE_INSETS__(${JSON.stringify(options.insets ?? { top: 0, right: 0, bottom: 0, left: 0 })});
      window.__SIZE_TEXT__(${options.textSize ?? 17})`;
    await page.route("/", async (route) => {
      const response = await route.fetch();
      const body = (await response.text()).replace("<head>", () => `<head><script>${BRIDGE};${moved}</script>`);
      await route.fulfill({ response, body });
    });
  }
  await page.addInitScript(({ options, iphone }: { options: FakePhone; iphone: boolean }) => {
    if (window !== window.top) return;
    const heard: Heard = { mail: [], bars: [], opened: [], unlocks: 0, settings: 0, refused: 0, tried: 0, calls: [], followed: null, codes: [], scans: 0, scanCancels: 0, pairCancels: 0 };
    const conversations = options.conversations ?? {};
    const histories = options.histories ?? {};
    const copies = new Map<string, import("../../src/presentations").Copy>();
    const pictures = new Map<string, IntegratedImage>();
    heard.outgoing = options.outgoing ?? null;
    const appearanceListeners = new Set<() => void>();
    /** The reads of Settings under way, each ended by the spec. */
    const held: (() => void)[] = [];
    const items: ConversationItem[] = [];
    const itemListeners = new Set<(item: ConversationItem) => void>();
    let machine = "";
    let token = "";
    /** The starts under way, each ended by the spec. */
    const starts: (() => void)[] = [];
    const notRunning = { message: "The session is not running." };
    const tellItem = (said: Pick<ConversationItem, "event" | "again" | "presentation">) => {
      const item: ConversationItem = { n: items.length + 1, machine, token, ...said };
      items.push(item);
      if (gate !== "open") return;
      for (const listener of itemListeners) listener(item);
    };
    const tellEvent = (event: IntegratedEventBody) => tellItem({ event: { ...event, id: "run-2" } });
    /** How the messages left in the account stand there. */
    const mailed: Record<string, MailState> = {};
    /** Those of them that answer a request. */
    const answers = new Set<string>();
    /** Those the machine used. */
    const used = new Set<string>();
    const requireOpen = () => {
      if (gate === "open") return;
      heard.refused += 1;
      throw { message: "Chord is locked." };
    };
    let accepted: unknown;
    const admitted = new Set<string>();
    const answer = async (device: string, of: string, method: string, params: Record<string, unknown>, listed = false): Promise<unknown> => {
      if (method === "phone_project") {
        const replies = options.projectReplies?.[String(params.op)];
        const reply = replies?.shift();
        if (reply === "hold") {
          await new Promise<void>(resolve => starts.push(resolve));
          return replies?.shift();
        }
        if (reply === "drop") throw { message: "The connection closed.", unsure: true };
        const lose = reply === "lose";
        if (reply && !lose) return reply;
        const disk = options.disk;
        if (disk && params.op === "choices") return { places: disk.places, repositories: [], jobs: [] };
        if (disk && params.op === "folders") {
          if (disk.at[String(params.path)] === "hold") await new Promise<void>(resolve => starts.push(resolve));
          const at = disk.at[String(params.path)];
          return at === undefined ? { state: "error", kind: "invalidPlace" } : typeof at === "string" ? { state: "error", kind: at } : { folders: at, cut: disk.cut === true };
        }
        if (disk && params.op === "folder") {
          const at = disk.at[String(params.path)];
          if (!Array.isArray(at) || !at.some(folder => folder.name === params.name)) return { state: "error", kind: "gone" };
          return {
            state: "folder", value: params.path + "/" + params.name, name: params.name, agents: disk.agents, signedOut: false,
            stamp: "stamp-" + params.name, has: disk.has[String(params.name)] ?? disk.has.none, trusted: disk.trusted ?? [], scope: disk.scope,
          };
        }
        if (disk && params.op === "open") {
          const token = "opened-" + params.id;
          if (!sessions.sessions.some(row => row.token === token)) {
            sessions.sessions.unshift({
              token, machine: device, project: params.path + "/" + params.name, projectName: String(params.name), title: String(params.text),
              harness: String(params.agent), started: Date.now(), lastTurn: Date.now(), running: true, live: true, unread: false, terminal: false,
              waits: null, waitsFor: null, held: true,
            });
            const run = Object.values(conversations)[0];
            if (run) conversations[token] = structuredClone(run);
          }
          for (const listener of sessionListeners) listener(structuredClone(sessions));
          if (lose) throw { message: "The connection closed.", unsure: true };
          return { id: params.id, at: Date.now(), path: params.path, name: params.name, project: params.path + "/" + params.name, url: null,
            state: "started", percent: 100, agent: params.agent, text: null, token, kind: null, agents: disk.agents, signedOut: false };
        }
        if (params.op === "trustKey") return { state: "trusted" };
        if (params.op === "target") return { state: "free" };
        if (params.op === "choices") return {
          places: [{ path: "/dev", label: "~/dev", count: 1, home: false }, { path: "/work", label: "~/work", count: 2, home: false },
            { path: "/home", label: "~", count: 0, home: true }],
          repositories: device === sessions.machines[0].device ? [] : [
            { name: "recipes", remote: "github.com/team/recipes", address: "team/recipes" },
            { name: "invoices", remote: "git.harbor.example/team/invoices", address: "git@git.harbor.example:team/invoices" },
          ], jobs: [],
        };
        if (params.op === "check") return { state: "readable", url: params.address };
        const host = sessions.machines.find(m => m.device === device)!;
        const before = host.projectJobs?.find(j => j.id === params.id);
        if (!before && ["start", "cancel", "remove"].includes(String(params.op))) return { state: "error", kind: "unknownJob" };
        if (!before && params.op === "clone" && (host.projectJobs ?? []).filter(j => j.state === "cloning").length >= 3)
          return { state: "error", kind: "tooMany" };
        const job = before ? { ...before } : {
          id: String(params.id), at: Date.now(), path: String(params.path), project: params.path + "/" + params.name,
          name: String(params.name), url: params.url ? String(params.url) : null,
          state: params.url ? "cloning" as const : "ready" as const, percent: params.url ? 64 : 100,
          agent: null, text: null, kind: null, token: null, signedOut: false, agents: [{ value: "claude-code", name: "Claude Code" }],
        };
        if (params.op === "cancel") Object.assign(job, { state: "cancelled" });
        if (params.op === "start") Object.assign(job, {
          text: params.text, agent: params.agent, state: job.percent === 100 ? "starting" : "cloning", kind: null,
        });
        host.projectJobs = (host.projectJobs ?? []).filter(j => j.id !== job.id);
        if (params.op !== "remove") host.projectJobs.push(job);
        for (const listener of sessionListeners) listener(structuredClone(sessions));
        if (lose) throw { message: "The connection closed.", unsure: true };
        return params.op === "remove" ? { state: "removed" } : job;
      }
      if (method === "phone_projects" && options.disk) return options.disk.projects;
      if (method === "phone_projects") {
        const jobs = sessions.machines.find(m => m.device === device)?.projectJobs ?? [];
        return [
          ...jobs.filter(job => job.percent === 100).map(job => ({ value: job.project, name: job.name, agents: job.agents })),
          ...(options.noProjects ? [] : ["shop", "empty"]).map(name => ({
            name, value: "/" + name, agents: [{ value: "codex", name: "Codex" }, { value: "claude-code", name: "Claude Code" }],
          })),
        ];
      }
      if (method === "phone_start" && options.lostStart) {
        if (accepted === params.id) return { token: options.lostStart };
        accepted = params.id;
        throw { message: "The connection closed.", unsure: true };
      }
      if (method === "phone_start" && options.holdNew) {
        await new Promise<void>(resolve => starts.push(resolve));
        return { token: "tok" };
      }
      if (method === "phone_start") throw { message: "Review folder trust on this computer first.", refused: true };
      if (method === "phone_command_state") {
        const became = conversations[of]?.commands?.became ?? { state: "notRun", reason: null };
        if (became === "lose") throw { message: "The connection closed.", unsure: true };
        if (became !== "hold") return structuredClone(became);
        await new Promise<void>((resolve) => starts.push(resolve));
        return { state: "notRun", reason: null };
      }
      const writes = ["integrated_send", "sessions_held_resume", "integrated_snapshot", "integrated_history"].includes(method);
      const destination = JSON.stringify([device, of]);
      if (writes && sessions.inAccount && sessions.sessions.some((row) => row.machine === device && row.token === of)) admitted.add(destination);
      if (!listed && !(writes && admitted.has(destination)) && (device !== machine || of !== token)) throw { message: "That conversation is not open." };
      const followed = conversations[of];
      if (followed === undefined) throw { message: "The machine is not reachable." };
      const told = device === machine && of === token;
      switch (method) {
        case "conversation_shown":
          return null;
        case "phone_presentation_follow": {
          const rows = followed.journal ?? [];
          return rows.slice(rows.findIndex(row => row.id === params.after) + 1);
        }
        case "phone_browser": {
          if (params.stop) return null;
          if (!followed.browser) throw Error("Unknown method");
          const calls = heard.calls.filter(c=>c.method===method);
          if(followed.browser==="busy") throw {message:"The browser is busy."};
          if(followed.browser==="revoked") throw {message:"This conversation is unavailable."};
          if(followed.browser==="elsewhere" || (followed.browser==="large" && calls.length%2===0)) return {state:followed.browser};
          if (followed.browser === "closed" || (followed.browser === "stalled" && calls.length === 1))
            return {state:followed.browser};
          if (followed.browser==="direct" && calls.length===1) throw Error("busy");
          if (!params.offset && !params.dy && calls.filter(c => c.params.visit === params.visit).length > 1)
            return {state:"waiting"};
          if (followed.browser==="sticky" && Number(params.dy)<0) return {state:"waiting"};
          if ((followed.browser === "relay" || followed.browser === "sticky") && params.dy)
            await new Promise<void>(resolve => window.addEventListener("refill", () => resolve(), { once:true }));
          const canvas = document.createElement("canvas");
          canvas.width = Number(params.width);
          canvas.height = Number(params.height) * (followed.browser === "relay" ? 2 : 1);
          const ctx = canvas.getContext("2d")!;
          ctx.fillStyle = "#fffaf3"; ctx.fillRect(0,0,canvas.width,canvas.height);
          ctx.fillStyle = "#33241b"; ctx.font = "bold 22px sans-serif";
          ctx.fillText("Ferries to Vinga",20,42);
          ctx.font = "16px sans-serif";
          for (let i=0;i<32;i++) {
            ctx.fillText(String(i%24).padStart(2,"0")+":15",20,92+i*60);
            ctx.fillText("Pier "+(i%4+1),canvas.width-84,92+i*60);
          }
          const jpeg = canvas.toDataURL("image/jpeg").split(",")[1];
          if (params.offset) return {state:"part",jpeg:jpeg.slice(Number(params.offset)),more:false};
          const more = followed.browser === "relay";
          return {state:"frame",address:"localhost:5173/new",bottom:followed.browser==="sticky" || !!params.dy,
            details:{title:"Ferries to Vinga",paused:followed.browser==="paused",leader:followed.browser!=="second",
              areas:followed.browser==="sticky"?[{left:0,right:1,start:0,end:2,up:false,down:true}]:[]},
            jpeg:more ? jpeg.slice(0,512) : jpeg,more,top:params.dy,tall:more,direct:followed.browser==="direct"};
        }
        case "phone_presentations":
          if (followed.mediaError) throw Error();
          return params.history ? followed.journal ?? followed.history?.presentations : followed.media ?? [];
        case "phone_presented_file": {
          if (followed.holdFull && !params.preview) {
            await new Promise<void>(resolve => window.addEventListener("release-full", () => resolve(), { once: true }));
          }
          if (followed.holdPreview && params.preview) {
            await new Promise<void>(resolve => window.addEventListener("release-preview", () => resolve(), { once: true }));
          }
          const error = params.path && followed.resourceErrors?.[String(params.path)];
          if (error) throw { refused: true, message: error };
          if ((followed.holdResource || followed.holdOffset) && params.path === followed.holdResource && params.offset === (followed.holdOffset ?? 0)) {
            await new Promise<void>(resolve => window.addEventListener("release-resource", () => resolve(), { once: true }));
          }
          if (followed.pace && !params.preview) await new Promise(resolve => setTimeout(resolve, followed.pace));
          // It can have changed while this part was on its way.
          if (conversations[of]?.failFull && !params.preview) throw { message: "The file could not be read." };
          const name = [params.id, params.index, params.path].filter(v => v !== undefined).join("/");
          const file = (params.preview ? followed.previews?.[name] : undefined) ?? followed.presented?.[name];
          if (!file) throw { refused:true, message:"This file is not available to the phone." };
          const start = params.knownDigest && params.knownDigest !== file.digest ? 0 : Number(params.offset);
          const total = file.data.length / 4 * 3 - (file.data.endsWith("==") ? 2 : file.data.endsWith("=") ? 1 : 0);
          const unchanged = !start && params.knownDigest === file.digest;
          return { ...file, start, total, unchanged,
            data: unchanged ? undefined : file.data.slice(start / 3 * 4, start / 3 * 4 + 32768) };
        }
        case "phone_command_offers":
          if (!followed.commands) throw { message: "This session takes no commands.", refused: true };
          if (followed.commands.holdOffers) await new Promise<void>((resolve) => starts.push(resolve));
          return { conversation: "conv", run: followed.snapshot?.run ?? null, folder: followed.commands.folder, offers: followed.commands.offers.map((offer, index) => ({ ...offer, index })) };
        case "phone_command_run": {
          const { reply, offers = [] } = followed.commands ?? {};
          if (reply === "lose") throw { message: "The connection closed.", unsure: true };
          if (reply === "away") throw { message: "The machine is not reachable." };
          if (typeof reply === "object") return structuredClone(reply);
          if (reply === "hold") await new Promise<void>((resolve) => starts.push(resolve));
          tellEvent({ type: "command", command: params.id as string, state: "running", text: offers.find(({ offer }) => offer === params.offer)!.command, exitCode: null, output: null, truncated: false, error: null });
          return { state: "running", reason: null };
        }
        case "integrated_stop_command":
          tellEvent({ type: "command", command: params.command as string, state: "stopped", text: "", exitCode: null, output: null, truncated: false, error: null });
          return null;
        case "phone_approvals":
          if (!followed.approvals) throw { message: "This team's run is no longer available.", refused: true };
          return structuredClone(followed.approvals);
        case "phone_approvals_allow_round":
        case "phone_approvals_waive": {
          const { decision } = followed;
          if (decision === "lose") throw { message: "The connection closed.", unsure: true };
          if (decision === "hold") await new Promise<void>((resolve) => starts.push(resolve));
          if (typeof decision === "object") throw { message: decision.error, refused: true };
          if (method === "phone_approvals_waive") return { waived: true };
          const text = "I allowed Reviewer another round on the change.";
          return { allowed: true, told: decision !== "untold", lead: followed.approvals?.lead, message: "8f14e45f-ceea-467f-a8d2-3e1b1c1d1a11", text };
        }
        case "history_images":
          if (followed.imageError) throw { message: followed.imageError };
          if (typeof params.picture === "string") {
            const image = (params.full ? followed.images : followed.thumbnails)?.[params.picture];
            if (!image) return null;
            const start = params.offset as number;
            return { mediaType: image.mediaType, data: image.data.slice(start, start + 32768), total: image.data.length };
          }
          return (params.refs as string[]).map((ref) => followed.images?.[ref] ?? null);
        case "integrated_snapshot":
          if (followed.holdSnapshot) await new Promise<void>((resolve) => starts.push(resolve));
          if (followed.snapshot === null) throw notRunning;
          return followed.snapshot === null ? null : { ...followed.snapshot, phoneCommands: followed.commands !== undefined, phoneComposer: followed.composerSupport !== false, phoneHarness: { modes: [], compact: true } };
        case "integrated_answer":
        case "integrated_reply": {
          if (followed.snapshot === null) throw notRunning;
          if (params.run !== followed.snapshot.run) throw { message: "The session has started again since." };
          followed.snapshot.requests = followed.snapshot.requests.filter((ask) => ask.request !== params.request);
          if (params.answer) used.add(params.answer as string);
          if (followed.loseAnswer) throw { message: "The connection closed.", unsure: true };
          tellEvent({ type: "answered", request: params.request, choice: params.choice ?? "allow", answers: params.answers ?? null, message: params.message ?? null } as IntegratedEventBody);
          return null;
        }
        case "integrated_interrupt": {
          if (followed.snapshot === null || params.run !== followed.snapshot.run) throw notRunning;
          followed.snapshot.turn = false;
          const row = sessions.sessions.find((row) => row.machine === device && row.token === of);
          if (row) row.running = false;
          for (const listener of sessionListeners) listener(sessions);
          if (told) tellEvent({ type: "turnEnded", outcome: "interrupted", error: null, totalCostUsd: null, durationMs: null, usage: null });
          return null;
        }
        case "integrated_history": {
          if (followed.historyError !== undefined) throw { message: followed.historyError };
          if (followed.history && followed.partItems && params.part !== undefined) {
            const items = followed.history.items;
            const request = params.part as { before?: string; after?: string };
            const cursor = request.before ?? request.after;
            const at = cursor === undefined ? -1 : items.findIndex((_, i) => `item-${i}` === cursor);
            const missing = cursor !== undefined && at < 0;
            const end = request.before && !missing ? at : request.after && !missing ? Math.min(items.length, at + 1 + followed.partItems) : items.length;
            const start = request.after && !missing ? at + 1 : Math.max(0, end - followed.partItems);
            return { presentations: followed.history.presentations, items: items.slice(start, end), cut: followed.history.cut || start > 0, ...(followed.partPlan && !cursor ? { plan: followed.partPlan } : {}),
              part: { ids: items.slice(start, end).map((_, i) => `item-${start + i}`), before: start > 0, after: end < items.length, missing, shortened: false } };
          }
          return followed.history;
        }
        case "integrated_send": {
          if (followed.snapshot === null) throw notRunning;
          if (followed.holdSends) return new Promise(() => {});
          if (followed.loseReply) throw { message: "The connection closed.", unsure: true };
          if (followed.sendError !== undefined) throw { message: followed.sendError };
          if (!told) return null;
          const queued = followed.snapshot.turn;
          tellEvent({
            type: "message",
            message: params.message as string,
            state: queued ? "queued" : "sent",
            error: null,
            text: params.text as string,
            images: (params.images as never[]) ?? [],
          });
          return null;
        }
        case "integrated_taken":
          return { states: Object.fromEntries((params.messages as string[]).filter((id) => used.has(id)).map((id) => [id, "given"])) };
        case "integrated_withdraw":
          if (sessions.machines.some((row) => row.device === device && row.state === "asleep")) throw { message: "The machine is not reachable." };
          if (used.has(params.message as string)) throw { message: "that answer was used already", refused: true };
          if (followed.withdrawError !== undefined) throw { message: followed.withdrawError, refused: true };
          if (followed.commands) {
            tellEvent({ type: "command", command: params.message as string, state: "withdrawn", text: "", exitCode: null, output: null, truncated: false, error: null });
            if (followed.commands.holdWithdraw) await new Promise<void>((resolve) => starts.push(resolve));
            return null;
          }
          tellEvent({ type: "message", message: params.message as string, state: "withdrawn", error: null, text: null, images: [] });
          return null;
        case "integrated_compact": return null;
        case "integrated_configure": {
          if (followed.snapshot === null) throw notRunning;
          const settings = { ...followed.snapshot.settings, ...params };
          followed.snapshot.settings = settings;
          return settings;
        }
        case "sessions_held_resume":
          if (followed.snapshot !== null) throw { message: "The session runs already." };
          if (followed.holdStart) await new Promise<void>((resolve) => starts.push(resolve));
          followed.snapshot = {
            state: "idle",
            turn: false,
            settings: { model: null, mode: null, effort: null },
            efforts: [],
            ready: null,
            requests: [],
            messages: [],
            limits: null,
          };
          return { id: "run-2", machine: device, token: of };
        default:
          return null;
      }
    };
    let insets: Insets = options.insets ?? { top: 0, right: 0, bottom: 0, left: 0 };
    const listeners = new Set<(insets: Insets) => void>();
    let gate: GateState = options.gate ?? "open";
    const unlocks = [...(options.unlocks ?? [])];
    const gateListeners = new Set<(view: GateView) => void>();
    const tell = (view: GateView) => {
      gate = view.state;
      for (const listener of gateListeners) listener(view);
    };
    let sessions: SessionsList = options.sessions ?? { inAccount: false, relay: { state: "signed_out" }, machines: [], sessions: [] };
    const sessionListeners = new Set<(list: SessionsList) => void>();
    let pairing: PairingView =
      options.pairing ?? (sessions.inAccount ? { state: "paired", login: null } : { state: "unpaired", ended: null });
    const pairingListeners = new Set<(view: PairingView) => void>();
    const tellPairing = (view: PairingView) => {
      // The sealed outbox belongs to one pairing, even while the old
      // sessions list is still on screen.
      if (pairing.state === "paired" && (view.state !== "paired" || view.account !== pairing.account)) {
        heard.outgoing = null;
        pictures.clear();
        copies.clear();
      }
      pairing = view;
      if (view.state !== "paired") delete options.keptSettings;
      if (gate !== "open") return;
      for (const listener of pairingListeners) listener(view);
    };
    const joined: PairingView = { state: "joined", digits: null, desktop: null, phone: "Pixel 9", trouble: false };
    let endScan: ((end: ScanEnd) => void) | null = null;
    const refuseLocked = () => {
      if (gate === "open") return;
      heard.refused += 1;
      throw { message: "Chord is locked." };
    };
    const core: Core = {
      async openUrl(url) {
        heard.opened.push(url);
      },
      async copyText() {},
      async historyImages(of, refs) {
        return phone.conversationCall(of.project, of.session, "history_images", { refs });
      },
    };
    let pending=options.tapped ?? (options.resolutions ? "opaque" : null);
    if(options.system || pending || options.directDenied)window.ChordSystem={
      directDenied: () => !!options.directDenied,
      allowDirect: () => {
        options.directDenied = false;
        window.dispatchEvent(new Event("chord-local"));
      },
      insets:()=>"{}",bars:()=>{},
      noticeState:()=>JSON.stringify(options.system ?? { services: true, enabled: true, blocked: [] }),
      retryNotices:()=>document.body.dataset.retryNotices="requested",
      allowNotices:()=>document.body.dataset.prompt="requested",
      noticeSettings:kind=>document.body.dataset.channel=kind,
      pendingNotice:()=>pending,
      consumedNotice:()=>pending=null,
    };
    const phone: Phone = {
      async notifications(save){
        requireOpen();
        const prefs=options.accountSettings?.notifications;
        if(!prefs || options.oldService)return null;
        if(save)prefs.choices=save;
        return structuredClone(prefs);
      },
      async destination(){requireOpen();return options.resolutions!.shift()!;},
      async presentedCache(machine, token, id, _preview, copy) {
        requireOpen();
        const key = JSON.stringify([machine, token, id]);
        if (copy) copies.set(key, copy);
        return copies.get(key) ?? null;
      },
      async pictureCache(machine, token, id, full, image) {
        requireOpen();
        const key = JSON.stringify([machine, token, id, full]);
        if (image) pictures.set(key, image);
        return pictures.get(key) ?? null;
      },
      async historyCache(machine, token, history) { requireOpen(); const key = `${machine}/${token}`; if (history) { histories[key] = history; return null; } return histories[key] ?? null; },
      ...(options.mail === undefined ? {} : { async mail(ask) {
        heard.mail.push(ask);
        const answer = async (): Promise<MailState> => {
          while (options.mail === "held") await new Promise((resolve) => setTimeout(resolve, 20));
          return options.mail as MailState;
        };
        switch (ask.ask) {
          case "leaves": return true;
          case "seal": requireOpen(); if (ask.answer) answers.add(ask.message); return { from: "phone", written: Math.floor(ask.written / 1000) };
          case "said": return options.said ? Object.fromEntries(ask.messages.map((id) => [id, mailed[id] ??= options.said!])) : {};
          case "deposit": {
            const now = await answer();
            return now === "waiting" ? (mailed[ask.message] ??= "waiting") : now;
          }
          case "takeBack": {
            const now = await answer();
            if (now !== "waiting") return now;
            return mailed[ask.message] === "taken" ? "taken" : (mailed[ask.message] = "taken-back");
          }
          case "stands": requireOpen(); return Object.fromEntries(ask.messages.filter((id) => mailed[id]).map((id) => [id, { state: mailed[id], sessionGone: false, ...(mailed[id] === "waiting" && options.expires ? { expires: options.expires } : {}), ...(answers.has(id) && mailed[id] === "refused" ? { requestOver: true } : {}), ...(options.moved && mailed[id] === "refused" ? { moved: { to: options.moved.to } } : {}) }]));
          case "onward": requireOpen(); return options.moved?.may ?? "gone";
          case "orphans": requireOpen(); return [];
          case "sent": return options.sentImages ?? null;
          case "sealed": return ask.messages.filter((id) => mailed[id]);
          default: return null;
        }
      } } satisfies Pick<Phone, "mail">),
      async outgoing(words) { if (words !== undefined) { heard.outgoing = words; return null; } requireOpen(); return heard.outgoing ?? null; },
    onAppearance: async (heard) => { appearanceListeners.add(heard); return () => { appearanceListeners.delete(heard); }; },
    async appearance() { requireOpen(); return options.appearance ?? { look: null, themes: [] }; },
    async hints(change) {
      requireOpen();
      const has = options.hints;
      if (has === undefined) return null;
      if (change && (window as unknown as { __REFUSE_HINTS__?: boolean }).__REFUSE_HINTS__) throw { message: "No room." };
      if (change?.on !== undefined) has.on = change.on;
      if (change?.shown !== undefined && !has.shown.includes(change.shown)) has.shown.push(change.shown);
      heard.hints = structuredClone(has);
      return structuredClone(has);
    },
    async settings() {
      requireOpen();
      if (options.settingsHeld) await new Promise<void>((resolve) => held.push(resolve));
      if (options.settingsError) throw { message: options.settingsError };
      // The app answers null where the service has no notifications.
      return structuredClone({ notifications: null, ...(options.accountSettings ?? { name: "Sample Person", login: "sample", picture: null, devices: [] }) });
    },
    async keptSettings() { requireOpen(); return options.keptSettings ?? null; },
    async rename(name) { requireOpen(); const current = options.accountSettings?.devices.find(d => d.current); if (current) current.name = name; },
      async signOut() { requireOpen(); tellPairing({ state: "unpaired", ended: options.signOutOffline ? "sign-out-offline" : "signed-out" }); },
      async gate() {
        return { state: gate, ask: false };
      },
      async onGate(listener) {
        gateListeners.add(listener);
        return () => gateListeners.delete(listener);
      },
      async unlock() {
        heard.unlocks += 1;
        if (gate !== "locked") return "not-locked";
        const answer = unlocks.shift() ?? "opened";
        if (answer === "opened") tell({ state: "open", ask: false });
        return answer;
      },
      async openLockSettings() {
        heard.settings += 1;
        if (options.settingsFail) throw new Error("no settings");
      },
      async stage() {
        if (gate !== "open") {
          heard.refused += 1;
          throw { message: "Chord is locked." };
        }
        return options.stage ?? { issuer: "https://chord.elva.land/", production: true };
      },
      async sessions() {
        if (gate !== "open") {
          heard.refused += 1;
          throw { message: "Chord is locked." };
        }
        return sessions;
      },
      async onSessions(listener) {
        sessionListeners.add(listener);
        return () => sessionListeners.delete(listener);
      },
      async tryNow() {
        heard.tried += 1;
      },
      async conversationDrawn(timing) { heard.draw = timing; },
      async conversationFollow(device, followed) {
        requireOpen();
        admitted.add(JSON.stringify([device, followed]));
        machine = device;
        token = followed;
        heard.followed = `${device}/${followed}`;
        return conversations[token]?.presentationEvents ? { n: items.length, presentationEvents: true } : items.length;
      },
      async conversationUnfollow(device, followed) {
        if (device !== machine || followed !== token) return;
        token = "";
        heard.followed = null;
      },
      async conversationSince(n) {
        requireOpen();
        return items.slice(n);
      },
      async onConversation(listener) {
        itemListeners.add(listener);
        return () => itemListeners.delete(listener);
      },
      async sessionAction(device, of, method, params) {
        requireOpen();
        heard.calls.push({ machine: device, token: of, method: method as never, params });
        const row = sessions.sessions.find((row) => row.machine === device && row.token === of);
        if (!row) throw { message: "That session is no longer listed." };
        if (method === "sessions_held_read" || method === "sessions_held_unread") {
          row.unread = method === "sessions_held_unread";
          for (const listener of sessionListeners) listener(sessions);
        } else await answer(device, of, method, params, true);
        if (conversations[of]?.lockAfter === method) {
          delete conversations[of].lockAfter;
          tell({ state: "locked", ask: false });
          throw { completed: true };
        }
        return null;
      },
      async conversationCall(device, of, method, params = {}) {
        requireOpen();
        heard.calls.push({ machine: device, token: of, method, params });
        const result = await answer(device, of, method, params);
        if (conversations[of]?.lockAfter === method) {
          delete conversations[of].lockAfter;
          tell({ state: "locked", ask: false });
          throw { completed: true };
        }
        return result as never;
      },
      async pairing() {
        refuseLocked();
        return pairing;
      },
      async onPairing(listener) {
        pairingListeners.add(listener);
        return () => pairingListeners.delete(listener);
      },
      async pairCode(code) {
        refuseLocked();
        heard.codes.push(code);
        // The account's answer comes after a moment, as over a network.
        await new Promise((resolve) => setTimeout(resolve, 150));
        if (code !== "HX4F9KQ2") {
          throw { message: "That code is not known or has run out. Add a phone again on your desktop for a new one." };
        }
        tellPairing(joined);
        return joined;
      },
      async pairScan() {
        if (options.scanError) {
          const message = options.scanError;
          delete options.scanError;
          throw { message };
        }
        refuseLocked();
        heard.scans += 1;
        const end = options.scan;
        if (end === "joined") {
          tellPairing(joined);
          return { ended: "joined", view: joined };
        }
        if (end !== undefined) return { ended: end } as ScanEnd;
        return new Promise<ScanEnd>((resolve) => (endScan = resolve));
      },
      async pairScanCancel() {
        heard.scanCancels += 1;
        endScan?.({ ended: "cancelled" });
        endScan = null;
      },
      async pairConfirm(number, added) {
        refuseLocked();
        if (pairing.state !== "confirm" || pairing.number !== number) throw new Error("No confirmation pending");
        tellPairing(added ? { state: "paired", login: null } : { state: "unpaired", ended: null });
        return pairing;
      },
      async pairCancel() {
        refuseLocked();
        heard.pairCancels += 1;
        tellPairing({ state: "unpaired", ended: null });
        return pairing;
      },
      async pairRetry() {
        refuseLocked();
        tellPairing({ state: "unpaired", ended: "removed" });
        return pairing;
      },
      async pairReset() {
        refuseLocked();
        tellPairing({ state: "unpaired", ended: null });
        return pairing;
      },
      insets: () => insets,
      onInsets(listener) {
        listeners.add(listener);
        return () => listeners.delete(listener);
      },
      systemBars(dark) {
        heard.bars.push(dark);
      },
    };
    const page = window as unknown as Record<string, unknown>;
    if (iphone) {
      for (const own of ["insets", "onInsets", "systemBars"]) delete (phone as unknown as Record<string, unknown>)[own];
      const handler = (heard: (said: boolean) => void) => ({ postMessage: heard });
      page.webkit = { messageHandlers: {
        chordNotices: { postMessage(action: string) {
          if (action === "ready") {
            (window.ChordSystem as unknown as { notices(on: boolean, id: string, asked: boolean | null): void })
              .notices(options.system?.enabled ?? true, pending ?? "", options.system?.asked ?? null);
          } else if (action === "allow") document.body.dataset.prompt = "requested";
          else if (action === "settings") document.body.dataset.channel = "";
          else if (action === pending) pending = null;
        } },
        chordBars: handler((dark) => heard.bars.push(dark)),
        chordSelecting: handler((selecting) => (heard.selecting = selecting)),
      } };
    }
    page.__CHORD_PHONE_CORE__ = core;
    page.__CHORD_PHONE__ = phone;
    page.__HEARD__ = heard;
    page.__TELL_GATE__ = tell;
    page.__SET_SESSIONS__ = (next: SessionsList) => {
      sessions = next;
      if (gate !== "open") return;
      for (const listener of sessionListeners) listener(next);
    };
    page.__SET_MAIL__ = (next: MailState | "held", all?: MailState) => {
      options.mail = next;
      if (all) for (const id of Object.keys(mailed)) mailed[id] = all;
    };
    page.__SET_MOVED__ = (moved: FakePhone["moved"]) => { options.moved = moved; };
    page.__TELL_ITEM__ = tellItem;
    page.__TELL_EVENT__ = tellEvent;
    page.__SET_CONVERSATION__ = (token: string, next: FakeConversation) => { conversations[token] = next; };
    page.__TELL_AGAIN__ = () => tellItem({ again: "missed" });
    page.__ANSWER_SETTINGS__ = () => {
      options.settingsHeld = false;
      held.splice(0).forEach((end) => end());
    };
    page.__SET_DISK__ = (disk: FakeDisk) => { options.disk = disk; };
    page.__END_STARTS__ = () => starts.splice(0).forEach((end) => end());
    page.__SET_PAIRING__ = tellPairing;
    page.__SET_APPEARANCE__ = (value: AccountAppearance) => {
      options.appearance = value;
      if (gate === 'open') for (const listener of appearanceListeners) listener();
    };
    page.__SIZE_TEXT__ = (size: number) => {
      document.querySelector<HTMLElement>("[data-text-size]")!.style.width = `${size}px`;
    };
    page.__MOVE_INSETS__ = (next: Insets) => {
      insets = next;
      if (iphone) {
        for (const side of ["top", "right", "bottom", "left"] as const)
          document.querySelector<HTMLElement>(`[data-safe-area="${side}"]`)!.style.width = `${next[side]}px`;
        (window.ChordSystem as unknown as { keyboardCovers(height: number): void }).keyboardCovers(next.keyboard ?? 0);
        return;
      }
      for (const listener of listeners) listener(next);
    };
  }, { options, iphone });
}

export async function heard(page: Page): Promise<Heard> {
  return page.evaluate(() => (window as unknown as { __HEARD__: Heard }).__HEARD__);
}

export async function moveInsets(page: Page, insets: Insets) {
  await page.evaluate((insets) => (window as unknown as { __MOVE_INSETS__: (i: Insets) => void }).__MOVE_INSETS__(insets), insets);
}

/** Chooses a text size on the iPhone. */
export async function sizeText(page: Page, size: number) {
  await page.evaluate((size) => (window as unknown as { __SIZE_TEXT__: (s: number) => void }).__SIZE_TEXT__(size), size);
}

/**
 * Draws the page's text at the share the bridge told. A desktop's WebKit has
 * no `-webkit-text-size-adjust`, so its effect is made here: every size a
 * style sheet sets in pixels or rem is multiplied, and those in em or percent
 * follow what they stand in. Called once a page, as it multiplies again.
 */
export async function drawTextSize(page: Page) {
  await page.evaluate(() => {
    const share = parseFloat(document.documentElement.style.getPropertyValue("--text-size")) / 100;
    const times = (size: string) => (/(em|%|inherit)$/.test(size) && !size.endsWith("rem") ? size : `calc(${size} * ${share})`);
    const sized = (rules: CSSRuleList) => {
      for (const rule of rules) {
        if ("cssRules" in rule) sized(rule.cssRules as CSSRuleList);
        const style = (rule as CSSStyleRule).style;
        if (!style) continue;
        const size = style.getPropertyValue("font-size") || style.getPropertyValue("font").match(/[\d.]+(px|rem)|var\(--[a-z]+-size\)/)?.[0];
        if (size) style.setProperty("font-size", times(size), style.getPropertyPriority("font-size"));
        const line = style.getPropertyValue("line-height");
        if (line.endsWith("px")) style.setProperty("line-height", times(line), style.getPropertyPriority("line-height"));
      }
    };
    for (const sheet of document.styleSheets) sized(sheet.cssRules);
    window.dispatchEvent(new Event("chord-insets"));
  });
}

/** Tells the page the lock moved, as the app's Rust does. */
export async function tellGate(page: Page, view: GateView) {
  await page.evaluate((view) => (window as unknown as { __TELL_GATE__: (v: GateView) => void }).__TELL_GATE__(view), view);
}

/** Gives the page a new sessions list, as the app's Rust does when it
    changes. A locked page is told nothing. */
export async function setSessions(page: Page, list: SessionsList) {
  await page.evaluate(
    (list) => (window as unknown as { __SET_SESSIONS__: (l: SessionsList) => void }).__SET_SESSIONS__(list),
    list,
  );
}

/** Tells the page an event of the conversation it follows, as the app's
    Rust does when its machine sends one. */
export async function tellEvent(page: Page, event: IntegratedEventBody) {
  await page.evaluate(
    (event) => (window as unknown as { __TELL_EVENT__: (e: IntegratedEventBody) => void }).__TELL_EVENT__(event),
    event,
  );
}

/** Tells the page to read its conversation again, as the app's Rust does
    once a machine is back that could not send what came meanwhile. */
export async function tellAgain(page: Page) {
  await page.evaluate(() => (window as unknown as { __TELL_AGAIN__: () => void }).__TELL_AGAIN__());
}

/** Lets go the starts and snapshots the machine holds. */
export async function setDisk(page: Page, disk: FakeDisk) {
  await page.evaluate((disk) => (window as unknown as { __SET_DISK__: (disk: FakeDisk) => void }).__SET_DISK__(disk), disk);
}

export async function endStarts(page: Page) {
  await page.evaluate(() => (window as unknown as { __END_STARTS__: () => void }).__END_STARTS__());
}

/** Tells the page the pairing moved, as the app's Rust does. A locked page
    is told nothing. */
export async function setPairing(page: Page, view: PairingView) {
  await page.evaluate((view) => (window as unknown as { __SET_PAIRING__: (v: PairingView) => void }).__SET_PAIRING__(view), view);
}

export async function setAppearance(page: Page, value: AccountAppearance) {
  await page.evaluate(value => (window as unknown as { __SET_APPEARANCE__: (v: AccountAppearance) => void }).__SET_APPEARANCE__(value), value);
}


export async function setConversation(page: Page, token: string, conversation: FakeConversation) {
  await page.evaluate(({ token, conversation }) => (window as unknown as { __SET_CONVERSATION__: (token: string, conversation: FakeConversation) => void }).__SET_CONVERSATION__(token, conversation), { token, conversation });
}

/** Lets the account service answer the reads of Settings it was holding. */
export async function answerSettings(page: Page) {
  await page.evaluate(() => (window as unknown as { __ANSWER_SETTINGS__: () => void }).__ANSWER_SETTINGS__());
}

/** Sets what the account answers from here on, and how every message it
    holds stands. */
export async function setMail(page: Page, next: MailState | "held", all?: MailState) {
  await page.evaluate(({ next, all }) => (window as unknown as { __SET_MAIL__: (next: string, all?: string) => void }).__SET_MAIL__(next, all), { next, all });
}

/** Has the session of the messages the account holds have moved, whose
    computer then refuses them. */
export async function setMoved(page: Page, moved: NonNullable<FakePhone["moved"]>) {
  await page.evaluate((moved) => (window as unknown as { __SET_MOVED__: (moved: unknown) => void }).__SET_MOVED__(moved), moved);
}

/** Keeps the half second without taps from ending until it is let go, so a
    slow machine cannot tap too late. */
export async function holdRest(page: Page) {
  await page.evaluate(() => {
    const real = window.setTimeout;
    const held: (() => void)[] = [];
    window.setTimeout = ((run: () => void, after?: number, ...rest: unknown[]) =>
      after === 500 ? (held.push(run), 0) : real(run, after, ...rest)) as typeof window.setTimeout;
    (window as unknown as { letGo: () => void }).letGo = () => {
      window.setTimeout = real;
      for (const run of held) run();
    };
  });
}
export const letGo = (page: Page) => page.evaluate(() => (window as unknown as { letGo: () => void }).letGo());
