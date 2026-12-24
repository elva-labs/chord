import { SvelteMap, SvelteSet } from "svelte/reactivity";
import { core, type ListedReviewer, type ReviewerContext, type ReviewerGrant, type ReviewerPin,
  type ReviewerRoute, type ReviewerStatus } from "./core";
import { hostOf } from "./remotePath";

// Dismissal belongs to the window, even when a new thread is laid from history.
export const dismissedOutages = new SvelteSet<string>();
export const reviewerOutages = new SvelteMap<string | null, ReviewerPin>();
const reads = new Map<string | null, symbol>();

// A slow read started before a choice changed cannot restore an old label.
async function readStatus(project: string) {
  const host = hostOf(project);
  const ticket = Symbol();
  reads.set(host, ticket);
  try {
    const status = await core().reviewerStatus(project);
    if (reads.get(host) === ticket) {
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
export function checkOutage(project: string, review?: ReviewerContext) {
  const outage = reviewerOutages.get(hostOf(project));
  if (review && (!outage || !sameLogin(outage, review))) return;
  return readStatus(project).catch(() => undefined);
}

export function sameLogin(a: ReviewerContext, b: ReviewerContext) {
  return a.route === b.route && a.account === b.account;
}

export function loginName(r: ReviewerRoute) {
  return r.name + (r.account ? " · " + r.account : r.route.startsWith("service:") ? "" : " · Default");
}

export function modelPin(r: ReviewerRoute, model: string): ReviewerPin {
  return { route: r.route, account: r.account, binding: r.binding, model };
}

export function enabled(routes: ReviewerRoute[]) {
  return routes.filter(r => r.order !== null).sort((a, b) => a.order! - b.order!);
}

export function accountReason(route: ReviewerRoute) {
  if (route.order !== null && (route.inactive || !route.grant || route.unavailable)) {
    const why = route.inactive || route.unavailable || "Chord can’t check who is signed in. Refresh to check again.";
    return "On, but not in use. " + why;
  }
  return !route.grant ? route.unavailable ?? "Sign in and refresh." : "";
}

export function accountChange(routes: ReviewerRoute[], route: ReviewerRoute, move: "toggle" | number) {
  const list = enabled(routes);
  const hosted_before: ReviewerGrant[] = list.map(r => r.grant!);
  const index = list.indexOf(route);
  if (index >= 0) list.splice(index, 1);
  if (move !== "toggle") list.splice(index + move, 0, route);
  else if (index < 0) list.push(route);
  return { hosted_before, hosted: list.map(r => r.grant!) };
}

export function current(status: ReviewerStatus) {
  const { choice, automatic, pause } = status;
  const auto = choice.kind === "automatic";
  const pin = choice.kind === "pinned" ? choice.pin : auto ? automatic.pin ?? status.outage : null;
  const route = pin && status.routes.find(r => sameLogin(r, pin));
  const changed = pin && route && (pin.binding ?? null) !== route.binding;
  const failure = changed ? "changed" : pause?.failure ?? (pin && route?.limited.includes(pin.model) ? "limited" : route?.failure);
  const reason = changed ? "This route has changed." : pause ? "Paused. " + pause.reason :
    pin && !route ? "This route is no longer available." : route?.unavailable ?? "";
  const advice = failure === "changed" ? "Choose the reviewer again." :
    failure === "signedOut" ? (pin?.route.startsWith("service:") ? "Edit the endpoint and enter its key." : "Sign in and refresh.") :
    failure === "limited" ? "Usage limit reached. Wait for it to reset." :
    failure === "offline" ? "Reconnect and refresh." :
    pause ? "Check the route and try again." : reason ? "Check the route or choose another reviewer." : "";
  const name = pin ? [route ? loginName(route) : [pin.route, pin.account].filter(Boolean).join(" · "), pin.model].join(" · ") : "";
  const active = !!pin && !reason && !failure && (!auto || !!automatic.pin);
  const local = !!pin && !!route?.localModels.includes(pin.model);
  const detail = [
    auto && automatic.reason !== "No model is recommended yet." ? automatic.reason : "",
    !active && name ? name + "." : "",
    reason, advice,
    active ? local ? "Only this local model reviews unresolved commands." : "This account receives commands, paths and your latest request." :
      "Chord asks about unresolved commands.",
  ].filter(Boolean).join(" ");
  return { name, active, local, detail, pin, route, changed };
}

// Each mounted machine owns its reads. A late reply cannot populate another machine's page.
export class Reviewers {
  status = $state.raw<ReviewerStatus | null>(null);
  services = $state.raw<ListedReviewer[]>([]);
  busy = $state(false);
  unsupported = $state(false);
  error = $state("");
  serviceError = $state("");
  readError = $state("");

  constructor(readonly project: string) {}

  async refresh(write?: () => Promise<unknown>, service = false) {
    if (this.busy) return false;
    this.busy = true;
    this.error = this.serviceError = this.readError = "";
    try {
      if (write) await write();
    } catch (e) {
      this[service ? "serviceError" : "error"] = e instanceof Error ? e.message : String(e);
    }
    try {
      const status = await readStatus(this.project);
      this.unsupported = !status.supported;
      if (status.supported) {
        this.status = status;
        this.services = await core().reviewerServices(this.project);
      }
    } catch (e) {
      this.readError = e instanceof Error ? e.message : String(e);
    } finally {
      this.busy = false;
    }
    return !this.serviceError && !this.error && !this.readError && !this.unsupported;
  }
}
