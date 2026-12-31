import { core, type ConductAsking, type ConductClaim, type ConductQuestion, type PermissionChoice, type SessionHereRow } from "$lib/core";
import { sayError } from "$lib/flash.svelte";
import { hostOf } from "$lib/remotePath";
import type { Session } from "$lib/sessions.svelte";
import type { Ask } from "$lib/conductor.svelte";
import type { Ask as Settings } from "$lib/settingsTools.svelte";
import type { TrustPlace } from "$lib/trust";

const gateIds = new WeakMap<object, string>();
export function gateId(folder: TrustPlace) {
  let id = gateIds.get(folder);
  if (!id) gateIds.set(folder, id = crypto.randomUUID());
  return id;
}

export type Card = { settings: Omit<Settings, "request"> } | { trust: NonNullable<Ask["trust"]> } | { folder: TrustPlace; gate?: string };
export type Published = ConductQuestion & { mark: string; card?: Card };

interface Showing {
  question: ConductQuestion;
  opened: Promise<ConductClaim>;
  finish: (allow: boolean) => void;
  busy?: boolean;
}

const pending = new Map<object, Showing>();
const late = "This question has already been answered or closed.";

/** Window actions stay here. Only the displayed facts and choices travel. */
export function publish(owner: object, row: Session, card: Card, finish: Showing["finish"], start?: Ask) {
  const project = row.project;
  if (hostOf(project) || pending.has(owner)) return;
  const kind = "settings" in card ? "settings" : "folder" in card ? "folder" : "trust";
  const line = kind === "settings" ? "Change settings" : "Trust this folder?";
  const question: ConductQuestion = {
    request: `conduct-${crypto.randomUUID()}`, call: `desktop-${crypto.randomUUID()}`,
    session: row.token, project: start?.project ?? project, from: project, kind, card: "folder" in card ? { ...card, gate: gateId(card.folder) } : card,
    title: line, line, fact: "", caller: start?.caller, prompt: start?.prompt ?? "",
    worktree: start?.worktree ?? false, account: null, harness: row.agent,
    choices: [
      { choice: "allow", label: kind === "settings" ? "Allow" : kind === "folder" ? "Trust and start" : "Trust", remembers: null, message: false },
      { choice: "deny", label: kind === "settings" ? "Don't allow" : kind === "folder" ? "Not now" : "Don't trust", remembers: null, message: false },
    ],
  };
  const opened = core().conductAsking(question.call, project, true, question).catch(() => false);
  const showing = { question, opened, finish };
  pending.set(owner, showing);
  return () => {
    if (pending.get(owner) === showing) pending.delete(owner);
    void opened.then(() => acknowledge(question));
  };
}

function acknowledge(q: ConductQuestion) {
  return core().conductAsking(q.call, q.from, false, undefined, q.request, true).catch(() => {});
}

function settle(owner: object, showing: Showing, choice: PermissionChoice) {
  if (pending.get(owner) !== showing) return;
  pending.delete(owner);
  showing.finish(choice === "allow");
}

export function desktopChoice(news: ConductAsking) {
  if (news.host || !news.choice) return;
  for (const [owner, showing] of pending) {
    const q = showing.question;
    if (news.id === q.call && news.session === q.session && news.request === q.request &&
        q.choices.some(o => o.choice === news.choice)) {
      settle(owner, showing, news.choice);
      return;
    }
  }
}

export function claimLocal(owner: object, allow: boolean, local: () => void) {
  const showing = pending.get(owner);
  if (!showing) return local();
  if (showing.busy) return;
  showing.busy = true;
  const q = showing.question;
  void showing.opened.then(async opened => {
    const result = opened === true ? await core().conductAsking(q.call, q.from, false, undefined, q.request) : true;
    if (result !== true || pending.get(owner) !== showing) sayError(late);
    if (result === true) settle(owner, showing, allow ? "allow" : "deny");
    else if (result && typeof result === "object") settle(owner, showing, result.phone);
  }).catch(error => sayError(String(error))).finally(() => showing.busy = false);
}

export function questions(row: Session | null): Published[] {
  const held = row?.fromMachineList;
  if (!row || !held || !hostOf(row.project) || held.token !== row.token || held.project !== row.project) return [];
  return [...held.conduct ?? [], ...held.desktopQuestions ?? []].filter(q => q.session === row.token && q.mark) as Published[];
}

export async function answerThere(row: Session, q: Published, choice: PermissionChoice) {
  const held = row.fromMachineList;
  const host = hostOf(row.project);
  const run = q.kind === "folder" ? `${host}#folder-${q.request}` : held?.run;
  const open = questions(row).find(one => one.mark === q.mark && one.request === q.request);
  if (!host || !run || hostOf(run) !== host || !open?.choices.some(o => o.choice === choice)) return sayError(late);
  try {
    await core().integratedAnswer(run, q.request, choice, undefined, q.mark);
  } catch (error) {
    if (!String(error).includes("not waiting")) return sayError(String(error));
    sayError(late);
  }
  if (held && row.fromMachineList === held) removeQuestion(held, q.mark);
}

function removeQuestion(held: SessionHereRow, mark: string) {
  held.conduct = held.conduct?.filter(q => q.mark !== mark);
  held.desktopQuestions = held.desktopQuestions?.filter(q => q.mark !== mark);
}

/** The host supplies the exact offer and wording, including any standing
    choice that only its settings can grant. */
export function remoteAsk(q: Published): Ask {
  return {
    remote: q, questionId: q.request, caller: q.caller ?? "",
    request: { id: q.call, caller: q.session, session: q.session, tool: "start", arguments: {}, cwd: q.from },
    project: q.project, prompt: q.prompt, worktree: q.worktree, outside: null, login: null,
    round: null, named: null, once: true, trust: q.card && "trust" in q.card ? q.card.trust : undefined,
  };
}
