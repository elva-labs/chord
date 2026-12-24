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
export function checkOutage(project: string, review?: ReviewerContext) {
  const outage = reviewerOutages.get(hostOf(project));
  if (review && (!outage || !sameLogin(outage, review))) return;
  return readStatus(project).catch(() => undefined);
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

// A saved grant can outlive the route listing. Discovery supplies names,
// never the list to replace when the user changes a permission.
export function hostedAccounts({ hosted, inactive, routes }: ReviewerStatus): HostedAccount[] {
  const saved = hosted.map((grant, order) => {
    const route = routes.find(r => sameLogin(r, grant));
    const unconfirmed = inactive.some(g => sameLogin(g, grant) && g.identity === grant.identity);
    const why = route?.unavailable || (unconfirmed || !route
      ? "Chord can’t check who is signed in. Refresh to check again." : "");
    return {
      route: grant.route, account: grant.account, grant, order,
      label: loginName(route ?? { ...grant, name: grant.route }),
      reason: why ? "On, but not in use. " + why : "",
    };
  });
  const off = routes.filter(r => !r.local && !hosted.some(g => sameLogin(g, r))).map(r => ({
    route: r.route, account: r.account, label: loginName(r), grant: r.grant, order: null,
    reason: r.grant ? "" : r.unavailable ?? "Sign in and refresh.",
  }));
  return [...saved, ...off];
}

export function accountChange(before: ReviewerGrant[], row: HostedAccount, move: "toggle" | number) {
  const hosted = before.slice();
  if (row.order !== null) {
    const [grant] = hosted.splice(row.order, 1);
    if (move !== "toggle") hosted.splice(row.order + move, 0, grant);
  } else if (row.grant) hosted.push(row.grant);
  return { hosted_before: before, hosted };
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
      this.unsupported = !status.supported || !status.hosted || !status.inactive;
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
