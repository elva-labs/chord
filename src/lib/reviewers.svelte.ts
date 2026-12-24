import { SvelteMap, SvelteSet } from "svelte/reactivity";
import { core, type ListedReviewer, type ReviewerContext, type ReviewerGrant, type ReviewerPin,
  type ReviewerRoute, type ReviewerStatus } from "./core";
import { hostOf } from "./remotePath";

// Dismissal belongs to the window, even when a new thread is laid from history.
export const dismissedOutages = new SvelteSet<string>();
export const reviewerOutages = new SvelteMap<string | null, ReviewerPin>();
const reads = new Map<string | null, symbol>();

// A slow read started before a choice changed cannot restore an old label.
async function readStatus(project: string, cached = false) {
  const host = hostOf(project);
  const ticket = Symbol();
  reads.set(host, ticket);
  try {
    const status = await (cached ? core().reviewerStatus(project, { cached: true }) : core().reviewerStatus(project));
    if (reads.get(host) === ticket && !(status.supported && status.pending)) {
      if (status.supported && status.choice.kind === "automatic" && status.outage)
        reviewerOutages.set(host, status.outage);
      else reviewerOutages.delete(host);
    }
    return status;
  } finally {
    if (reads.get(host) === ticket) reads.delete(host);
  }
}

/** A notice can be replayed and a review can come from a different login.
    Only the machine can say whether the outage still holds. */
export function checkOutage(project: string) {
  return readStatus(project, true).catch(() => undefined);
}

const attachedByCore = new WeakMap<ReturnType<typeof core>, Set<string | null>>();

export function restoreOutage(project: string) {
  const host = hostOf(project);
  const attached = attachedByCore.get(core()) ?? new Set<string | null>();
  attachedByCore.set(core(), attached);
  if (attached.has(host)) return;
  attached.add(host);
  void checkOutage(project).then(status => {
    if (!status) attached.delete(host);
  });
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
  grant: ReviewerGrant | null;
  order: number | null;
  reason: string;
}

export function routeReason(r: ReviewerRoute) {
  return r.unavailable || (r.failure === "signedOut" ? "Sign in and refresh." :
    r.failure === "offline" ? "Offline. Reconnect and refresh." :
    r.failure === "limited" || r.limited.length ? "Usage limit reached. Wait for it to reset." : "");
}

// A saved grant can outlive the route listing. Discovery supplies names,
// never the list to replace when the user changes a permission.
export function hostedAccounts({ hosted, inactive, routes }: ReviewerStatus): HostedAccount[] {
  const saved = hosted.map((grant, order) => {
    const route = routes.find(r => sameLogin(r, grant));
    const unconfirmed = inactive.some(g => sameLogin(g, grant) && g.identity === grant.identity);
    const why = (route && routeReason(route)) || (unconfirmed || !route
      ? "Chord can’t check who is signed in. Refresh to check again." : "");
    return {
      route: grant.route, account: grant.account, grant, order,
      label: loginName(route ?? { ...grant, name: grant.route }),
      reason: why ? "On, but not in use. " + why : "",
    };
  });
  const off = routes.filter(r => !r.local && !hosted.some(g => sameLogin(g, r))).map(r => ({
    route: r.route, account: r.account, label: loginName(r), grant: r.grant, order: null,
    reason: routeReason(r) || (r.grant ? "" : "Sign in and refresh."),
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
    failure === "signedOut" ? (pin?.route.startsWith("service:") ? "Edit the endpoint and enter its key." : "Sign in and refresh.") :
    failure === "limited" ? "Usage limit reached. Wait for it to reset." :
    failure === "offline" ? "Reconnect and refresh." :
    timeout ? "Wait for the pause to end or choose another reviewer." :
    pause ? "Check the route and try again." : reason ? "Check the route or choose another reviewer." : "";
  const name = pin ? [route ? loginName(route) : [pin.route, pin.account].filter(Boolean).join(" · "), pin.model].join(" · ") : "";
  const active = !!pin && !reason && !failure && (!auto || !!automatic.pin);
  const local = !!pin && !!route?.localModels.includes(pin.model);
  const detail = [
    auto && automatic.reason !== "No model is recommended yet." ? automatic.reason : "",
    !active && name ? name + "." : "",
    reason, advice,
    active && route ? local ? (route.route.startsWith("service:") ? destination(route, services) : "Only this local model") + " reviews unresolved commands." :
      destination(route, services) + " receives commands, paths and your latest request." :
      "Chord asks about unresolved commands.",
  ].filter(Boolean).join(" ");
  return { name, active, local, detail, pin, route, changed };
}

// Each mounted machine owns its reads. A late reply cannot populate another machine's page.
export class Reviewers {
  status = $state.raw<ReviewerStatus | null>(null);
  services = $state.raw<ListedReviewer[]>([]);
  rows = $state.raw<HostedAccount[]>([]);
  busy = $state(false);
  saving = $state(false);
  unsupported = $state(false);
  error = $state("");
  serviceError = $state("");
  readError = $state("");

  constructor(readonly project: string) {}

  private routes: ReviewerRoute[] = [];
  private generation = 0;

  async refresh(write?: () => Promise<unknown>, source: "page" | "service" | "existing" | "poll" = "page") {
    if (this.busy) return false;
    const generation = ++this.generation;
    // A provider scan must not hold up the next withdrawal. A later write
    // supersedes any scan that was still reading the previous settings.
    if (source !== "poll") {
      this.busy = true;
      this.saving = !!write;
      this.error = this.serviceError = "";
    }
    try {
      if (write) await write();
    } catch (e) {
      this[source === "service" ? "serviceError" : "error"] = e instanceof Error ? e.message : String(e);
    }
    try {
      const cached = source === "existing" && !this.error;
      const status = await readStatus(this.project, cached);
      if (generation !== this.generation) return false;
      this.unsupported = !status.supported || !status.hosted || !status.inactive;
      if (status.supported && !this.unsupported) {
        if (!status.pending && !cached) {
          const services = await core().reviewerServices(this.project);
          if (generation !== this.generation) return false;
          this.services = services;
        }
        this.status = status;
        // Pending discovery still returns the exact saved permissions.
        // Keep the last listing for the labels, never for the switch state.
        if (!status.pending) this.routes = status.routes;
        const rows = hostedAccounts({ ...status, routes: this.routes });
        const position = (r: HostedAccount) => {
          const index = this.rows.findIndex(old => sameLogin(old, r));
          return index < 0 ? this.rows.length : index;
        };
        this.rows = rows.sort((a, b) => position(a) - position(b));
      }
      this.readError = "";
    } catch {
      if (generation !== this.generation) return false;
      this.readError = hostOf(this.project)
        ? "Can't reach this machine. Check the connection and click Refresh."
        : "Couldn't check reviewers. Click Refresh to try again.";
    } finally {
      if (generation === this.generation) this.busy = this.saving = false;
    }
    return !this.serviceError && !this.error && !this.readError && !this.unsupported;
  }
}
