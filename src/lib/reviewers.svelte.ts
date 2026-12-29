import { windowStorage } from "$lib/windowStorage";
import { SvelteMap, SvelteSet } from "svelte/reactivity";
import { core, type ListedReviewer, type ReviewerChoice, type ReviewerContext, type ReviewerGrant, type ReviewerPin,
  type ReviewerRoute, type ReviewerStatus } from "$lib/core";
import { hostOf } from "./remotePath";

// Dismissal belongs to the window, even when a new thread is laid from history.
export const dismissedOutages = new SvelteSet<string>();
export const reviewerOutages = new SvelteMap<string | null, ReviewerPin>();

type StatusRead = ReturnType<ReturnType<typeof core>["reviewerStatus"]>;
interface Machine {
  reading?: StatusRead;
  preview?: Preview;
  scan?: symbol;
  restored: boolean;
  attached: boolean;
}
const machines = new WeakMap<ReturnType<typeof core>, Map<string | null, Machine>>();

function machine(host: string | null) {
  const client = core();
  let hosts = machines.get(client);
  if (!hosts) machines.set(client, hosts = new Map());
  let state = hosts.get(host);
  if (!state) hosts.set(host, state = { restored: false, attached: false });
  return state;
}

// A conversation can share a settings read. A write needs its own fresh
// result, even if an earlier read of the same host is still in flight.
async function readStatus(project: string, cached = false, share = false) {
  const host = hostOf(project);
  const state = machine(host);
  if (share && state.reading) return state.reading;
  const read = cached ? core().reviewerStatus(project, { cached: true }) : core().reviewerStatus(project);
  state.reading = read;
  try {
    const status = await read;
    if (state.reading === read && !(status.supported && status.pending)) {
      if (status.supported && status.choice.kind === "automatic" && status.outage)
        reviewerOutages.set(host, status.outage);
      else reviewerOutages.delete(host);
      if (state.attached) state.restored = true;
    }
    return status;
  } finally {
    if (state.reading === read) state.reading = undefined;
  }
}

export function checkOutage(project: string) {
  return readStatus(project, true, true).catch(() => undefined);
}

export function restoreOutage(project: string, entering = false) {
  const state = machine(hostOf(project));
  state.attached = true;
  if (entering) state.restored = false;
  if (!state.restored) return checkOutage(project);
}

export function reviewerDisconnected(host: string) {
  const state = machine(host);
  state.reading = undefined;
  state.restored = false;
  reviewerOutages.delete(host);
}

export function reviewerReconnected(host: string) {
  if (machine(host).attached) void restoreOutage(host + "/");
}

export function sameLogin(a: ReviewerContext, b: ReviewerContext) {
  return a.route === b.route && a.account === b.account;
}

export function loginName(r: ReviewerContext & { name: string }) {
  return r.name + (r.account ? " · " + r.account : r.route.startsWith("service:") ? "" : " · Default");
}

export function modelPin(r: ReviewerRoute, model: string): ReviewerPin {
  return { route: r.route, account: r.account, binding: r.binding, model };
}

export interface HostedAccount extends ReviewerContext {
  label: string;
  removed?: boolean;
  grant: ReviewerGrant | null;
  order: number | null;
  reason: string;
}

export function routeReason(r: ReviewerRoute) {
  return r.unavailable || (r.failure === "signedOut" ? "Sign in and check again." :
    r.failure === "offline" ? "Offline. Reconnect and check again." :
    r.failure === "limited" || (r.limited.length && r.models.every(model => r.limited.includes(model))) ? "Usage limit reached. Wait for it to reset." : "");
}

// A saved grant can outlive the route listing. Discovery supplies names,
// never the list to replace when the user changes a permission.
export function hostedAccounts({ hosted, inactive, routes }: ReviewerStatus): HostedAccount[] {
  const saved = hosted.map((grant, order) => {
    const route = routes.find(r => sameLogin(r, grant));
    const unconfirmed = inactive.some(g => sameLogin(g, grant) && g.identity === grant.identity);
    const why = (route && routeReason(route)) || (unconfirmed || !route
      ? "Chord can’t check who is signed in. Check again." : "");
    return {
      route: grant.route, account: grant.account, grant, order,
      label: loginName(route ?? { ...grant, name: grant.route }),
      reason: why ? "On, but not in use. " + why : "",
    };
  });
  const off = routes.filter(r => !r.local && !hosted.some(g => sameLogin(g, r))).map(r => ({
    route: r.route, account: r.account, label: loginName(r), grant: r.grant, order: null,
    reason: routeReason(r) || (r.grant ? "" : "Sign in and check again."),
  }));
  return [...saved, ...off];
}

export function accountChange(before: ReviewerGrant[], row: HostedAccount, move: "toggle" | number, insert = before.length) {
  const hosted = before.slice();
  if (row.order !== null) {
    const [grant] = hosted.splice(row.order, 1);
    if (move !== "toggle") hosted.splice(row.order + move, 0, grant);
  } else if (row.grant) hosted.splice(insert, 0, row.grant);
  return { hosted_before: before, hosted };
}

export function destination(route: ReviewerContext, services: ListedReviewer[]) {
  const entry = services.find(s => s.route === route.route);
  return entry ? entry.kind === "bridge" ? entry.program : entry.url :
    route.route.startsWith("service:") ? route.route : "This account";
}

export function current(status: ReviewerStatus, services: ListedReviewer[] = []) {
  const { choice, automatic, pause } = status;
  const auto = choice.kind === "automatic";
  const pin = choice.kind === "pinned" ? choice.pin : auto ? automatic.pin ?? status.outage : null;
  const route = pin && status.routes.find(r => sameLogin(r, pin));
  const changed = pin && route && (pin.binding ?? null) !== route.binding;
  const failure = changed ? "changed" : pause?.failure ?? (pin && route?.limited.includes(pin.model) ? "limited" : route?.failure);
  const timeout = auto && automatic.reason === "The preferred hosted reviewer timed out.";
  const reason = timeout && failure === "timedOut" ? "" : changed ? "This route has changed." : pause ? "Paused. " + pause.reason :
    pin && !route ? "This route is no longer available." : route?.unavailable ?? "";
  const advice = failure === "changed" ? "Choose the reviewer again." :
    failure === "signedOut" ? (pin?.route.startsWith("service:") ? "Edit the endpoint and enter its key." : "Sign in and check again.") :
    failure === "limited" ? "Usage limit reached. Wait for it to reset." :
    failure === "offline" ? "Reconnect and check again." :
    timeout ? "Wait for the pause to end or choose another reviewer." :
    pause ? "Check the route and try again." : reason ? "Check the route or choose another reviewer." : "";
  const name = pin ? [route ? loginName(route) : [pin.route, pin.account].filter(Boolean).join(" · "), pin.model].join(" · ") : "";
  const active = !!pin && !reason && !failure && (!auto || !!automatic.pin);
  const local = !!pin && !!route?.localModels.includes(pin.model);
  const who = route && (route.route.startsWith("service:") ? destination(route, services) : loginName(route));
  const detail = active && who
    ? local ? `${who} reviews commands locally. No account quota is used.`
      : `${who} sees the command, its paths and your latest message, and its quota is used.`
    : failure === "signedOut" && route && !pause && !route.route.startsWith("service:")
      ? `${who} is signed out, so Chord asks you.`
      : [auto && automatic.reason !== "No model is recommended yet." ? automatic.reason : "",
          reason, advice, "Chord asks you. No model is used."].filter(Boolean).join(" ");
  return { name, active, local, detail, pin, route, changed };
}

// A preview can populate a menu, never a permission or a pin binding.
// Keep provider messages, addresses and login identities out of storage.
function preview(status: ReviewerStatus, count: number) {
  const { choice } = status;
  const view = current(status);
  return {
    count,
    kind: choice.kind,
    pin: choice.kind === "pinned"
      ? { route: choice.pin.route, account: choice.pin.account, model: choice.pin.model } : null,
    routes: status.routes.map(({ route, account, name, models }) => ({ route, account, name, models })),
    outcome: view.active && view.route ? view.route.route.startsWith("service:")
      ? loginName(view.route) + (view.local ? " · Local" : " · May use quota") : view.detail
      : view.pin ? "Unavailable" : "Chord asks you. No model is used.",
  };
}
type Preview = ReturnType<typeof preview>;

function cacheKey(project: string) {
  return "chord.reviewers.v1:" + (hostOf(project) ?? "local");
}

function restore(project: string) {
  const state = machine(hostOf(project));
  try {
    const data: Preview = JSON.parse(windowStorage.getItem(cacheKey(project)) ?? "null");
    if (data && ["rules", "automatic", "pinned"].includes(data.kind) &&
        typeof data.outcome === "string" && Number.isInteger(data.count) &&
        (data.kind !== "pinned" || typeof data.pin?.model === "string") &&
        Array.isArray(data.routes) && data.routes.every(r => typeof r.route === "string" &&
          typeof r.name === "string" && (r.account === null || typeof r.account === "string") &&
          Array.isArray(r.models) && r.models.every(m => typeof m === "string")) &&
        new Set(data.routes.map(r => JSON.stringify([r.route, r.account]))).size === data.routes.length)
      return state.preview = data;
  } catch { /* Storage is optional. */ }
  return state.preview;
}

// Each mounted machine owns its reads. A late reply cannot populate another machine's page.
export class Reviewers {
  status = $state.raw<ReviewerStatus | null>(null);
  services = $state.raw<ListedReviewer[]>([]);
  rows = $state.raw<HostedAccount[]>([]);
  busy = $state(false);
  saving = $state(false);
  canWithdraw = $state(false);
  unsupported = $state(false);
  error = $state("");
  serviceError = $state("");
  readError = $state("");

  preview = $state.raw<Preview>();
  constructor(readonly project: string) {
    this.preview = restore(project);
  }

  private routes: ReviewerRoute[] = [];
  private generation = 0;

  // The confirmation describes one destination or one ordered set of grants.
  // A different answer needs its own confirmation, even under the same label.
  async verify(shown: ReviewerStatus, choice: ReviewerChoice) {
    const fresh = await readStatus(this.project);
    const changed = "The reviewer changed. Choose it again.";
    if (!fresh.supported || fresh.pending) throw new Error(changed);
    if (choice.kind === "automatic") {
      if (JSON.stringify(shown.hosted) !== JSON.stringify(fresh.hosted) ||
          JSON.stringify(shown.inactive) !== JSON.stringify(fresh.inactive)) throw new Error(changed);
    } else if (choice.kind === "pinned") {
      const pin = choice.pin;
      const before = shown.routes.find(r => sameLogin(r, pin));
      const after = fresh.routes.find(r => sameLogin(r, pin));
      if (!before || !after || after.binding !== pin.binding || before.binding !== pin.binding ||
          !after.grant || before.grant?.identity !== after.grant.identity ||
          before.localModels.includes(pin.model) !== after.localModels.includes(pin.model))
        throw new Error(changed);
      if (pin.route.startsWith("service:")) {
        const listed = await core().reviewerServices(this.project);
        if (!listed.some(s => s.route === pin.route) ||
            destination(pin, listed) !== destination(pin, this.services)) throw new Error(changed);
      }
    }
  }

  async refresh(write?: () => Promise<unknown>, source: "page" | "rules" | "service" | "existing" | "enable" | "withdraw" | "poll" = "page") {
    if (this.busy && !(source === "withdraw" && this.canWithdraw) && !(source === "rules" && !this.saving)) return false;
    const generation = ++this.generation;
    const state = machine(hostOf(this.project));
    const scan = Symbol();
    state.scan = scan;
    // A provider scan must not hold up the next withdrawal. A later write
    // supersedes any scan that was still reading the previous settings.
    if (source !== "poll") {
      this.busy = true;
      this.saving = !!write;
      // An enable still in discovery must pass the core's hosted_before
      // check again after a withdrawal. Neither write is ever replayed.
      this.canWithdraw = !write || source === "enable";
      this.error = this.serviceError = "";
    }
    try {
      if (write) await write();
    } catch (e) {
      if (generation !== this.generation) return false;
      this[source === "service" ? "serviceError" : "error"] = e instanceof Error ? e.message : String(e);
    }
    try {
      if (generation !== this.generation) return false;
      const cached = (source === "rules" || source === "existing" || source === "withdraw") && !this.error;
      const [status, services] = await Promise.all([
        readStatus(this.project, cached),
        cached ? this.services : core().reviewerServices(this.project).catch(() => null),
      ]);
      if (generation !== this.generation) return false;
      this.unsupported = !status.supported || !status.hosted || !status.inactive;
      if (status.supported && !this.unsupported) {
        if (!status.pending && !cached) {
          if (!services) throw new Error("Cannot list services");
          this.services = services;
        }
        // Changing the mode can invalidate discovery without invalidating the
        // saved choice. Retain menu labels only until the next full scan.
        if (state.scan === scan && (!status.pending || status.choice.kind === "rules")) {
          const next = preview(status, this.services.length);
          if (status.pending && this.preview) {
            next.routes = this.preview.routes;
            next.count = this.preview.count;
          }
          this.preview = state.preview = next;
          try { windowStorage.setItem(cacheKey(this.project), JSON.stringify(state.preview)); }
          catch { /* The in-memory preview still works. */ }
        }
        this.status = status;
        // Pending discovery still returns the exact saved permissions.
        // Keep the last listing for the labels, never for the switch state.
        if (!status.pending) this.routes = status.routes;
        const rows = hostedAccounts({ ...status, routes: this.routes });
        // A missing login keeps its place until the page closes. Only
        // the user's arrows may put another switch under the pointer.
        const existing = this.rows.map(old => {
          const index = rows.findIndex(row => sameLogin(old, row));
          return index >= 0 ? rows.splice(index, 1)[0] :
            { ...old, grant: null, order: null, removed: true, reason: "" };
        });
        this.rows = [...existing, ...rows];
      }
      this.readError = "";
    } catch {
      if (generation !== this.generation) return false;
      this.readError = hostOf(this.project)
        ? "Can't reach this machine. Check the connection."
        : "Couldn't check reviewers. Check again to retry.";
    } finally {
      if (generation === this.generation) this.busy = this.saving = this.canWithdraw = false;
    }
    return !this.serviceError && !this.error && !this.readError && !this.unsupported;
  }
}
