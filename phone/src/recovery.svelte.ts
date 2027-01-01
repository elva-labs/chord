import { SvelteMap } from "svelte/reactivity";
import type { FollowedMachine, SessionsList } from "./phone";

// Discovery asks again at 1, 3 and 7 seconds. Allow a ten-second peer
// probe and two seconds for the first retry and its reply.
export const GRACE = 12_000;

// A connection must outlast the first two retry pauses (one and two
// seconds) before another loss starts a separate interruption.
const STABLE = 3000;
let foreground = $state(0);

export class Grace {
  #elapsed = $state(false);
  #timer: ReturnType<typeof setTimeout> | undefined;
  #stable = $state<ReturnType<typeof setTimeout>>();

  constructor() { this.restart(); }

  get pending() { return !this.#elapsed && this.#stable === undefined; }

  restart(wait = GRACE) {
    clearTimeout(this.#timer);
    this.#elapsed = false;
    this.#timer = setTimeout(() => { this.#elapsed = true; }, wait);
  }

  recovered(finish: () => void) {
    this.#stable ??= setTimeout(() => {
      clearTimeout(this.#timer);
      finish();
    }, STABLE);
  }

  interrupted() {
    clearTimeout(this.#stable);
    this.#stable = undefined;
  }

  cancel() {
    clearTimeout(this.#timer);
    clearTimeout(this.#stable);
  }
}

/** A notice belongs to one open conversation and one uninterrupted read. */
export function delayedNotice(current: () => boolean) {
  const active = $derived(current());
  let grace = $state<Grace>();
  $effect(() => {
    void foreground;
    const next = active ? new Grace() : undefined;
    grace = next;
    return () => next?.cancel();
  });
  return () => active && grace?.pending === false;
}

type Drop = { opening: boolean; grace: Grace; since: number; previous?: FollowedMachine; rows: SessionsList["sessions"] };

/** Only the list's rendering uses retained rows. Calls, retries and the
 * outbox always see the current follow. */
export class Display {
  #drops = new SvelteMap<string, Drop>();
  #relay = $state<Grace>();

  #left?: { held: Set<string>; offline: Set<string> };
  #discovered = false;
  #returnUntil = 0;

  leave(list: SessionsList | null) {
    if (!list || this.#left) return;
    const held = new Set<string>();
    const offline = new Set<string>();
    for (const m of list.machines) {
      if (list.relay.state === "connected" && m.follows === "held") held.add(m.device);
      if (m.state === "offline" && !this.pending(m.device)) offline.add(m.device);
    }
    this.#left = { held, offline };
  }

  resume() {
    foreground++;
    this.#returnUntil = Date.now() + GRACE;
    this.#relay?.restart();
    for (const [device, drop] of this.#drops) {
      if (drop.opening) {
        drop.grace.restart();
        continue;
      }
      if (!drop.previous || this.#left?.offline.has(device)) continue;
      if (this.#left?.held.has(device) || Date.now() - drop.since < 180_000) drop.grace.restart();
    }
    this.#left = undefined;
  }

  clear() {
    this.#left = undefined;
    this.#discovered = false;
    this.#returnUntil = 0;
    for (const drop of this.#drops.values()) drop.grace.cancel();
    this.#drops.clear();
    this.#relay?.cancel();
    this.#relay = undefined;
  }

  update(list: SessionsList, before: SessionsList | null) {
    const reconnecting = ["starting", "connecting", "waiting", "signed_out"].includes(list.relay.state);
    if (!list.inAccount || (!reconnecting && list.relay.state !== "connected")) {
      this.clear();
      return;
    }
    if (!reconnecting) this.#discovered = true;
    if (reconnecting) {
      this.#relay ??= new Grace();
      this.#relay.interrupted();
    } else this.#relay?.recovered(() => { this.#relay = undefined; });
    const waiting = new Set<string>();
    for (const machine of list.machines) {
      if (machine.follows === "update" || !["looking", "offline", "online"].includes(machine.state)) continue;
      if (!reconnecting && machine.follows === "held") continue;
      waiting.add(machine.device);
    }
    if (reconnecting) {
      const listed = new Set(list.machines.map(m => m.device));
      for (const machine of before?.machines ?? []) {
        if (!listed.has(machine.device)) waiting.add(machine.device);
      }
      for (const device of this.#drops.keys()) {
        if (!listed.has(device)) waiting.add(device);
      }
    }
    for (const [device, drop] of this.#drops) {
      if (waiting.has(device)) continue;
      if (list.machines.some(m => m.device === device && m.follows === "held")) {
        drop.grace.recovered(() => this.#drops.delete(device));
      } else {
        drop.grace.cancel();
        this.#drops.delete(device);
      }
    }
    for (const device of waiting) {
      const current = this.#drops.get(device);
      const previous = before?.relay.state === "connected"
        ? before.machines.find(m => m.device === device && m.follows === "held") : undefined;
      const grace = current?.grace ?? new Grace();
      grace.interrupted();
      const opening = list.machines.some(m => m.device === device && m.state === "online" && m.follows === "connecting");
      if (current && !previous) {
        const remaining = this.#returnUntil - Date.now();
        if (opening && !grace.pending && remaining > 0) grace.restart(remaining);
        current.opening = opening;
        continue;
      }
      const rows = previous && before ? before.sessions.filter(s => s.machine === device) : [];
      this.#drops.set(device, { opening, grace, previous, rows, since: Date.now() });
    }
  }

  /** No status is known yet when discovery starts without saved rows. */
  unknown(device: string) {
    return this.pending(device) && !this.previous(device);
  }

  reaching(list: SessionsList, device: string | null) {
    return (!this.#discovered && this.#relay?.pending) || list.machines.some(m =>
      (device === null || m.device === device) &&
      !this.previous(m.device) && (m.state === "looking" || m.follows === "connecting" || this.unknown(m.device)));
  }

  retained(device: string, token: string) {
    const drop = this.#drops.get(device);
    return drop?.grace.pending ? drop.rows.find(row => row.token === token) : undefined;
  }

  previous(device: string) {
    return this.#drops.get(device)?.previous;
  }

  pending(device: string) {
    return this.#drops.get(device)?.grace.pending ?? false;
  }

  list(raw: SessionsList | null): SessionsList | null {
    if (!raw) return null;
    const machines = raw.machines.map(machine => {
      const drop = this.#drops.get(machine.device);
      if (!drop?.grace.pending) return machine;
      return drop.previous ?? machine;
    });
    let sessions = raw.sessions;
    for (const [device, drop] of this.#drops) {
      if (!drop.grace.pending || !drop.previous) continue;
      if (!machines.some(m => m.device === device)) machines.push(drop.previous);
      sessions = [...sessions.filter(s => s.machine !== device), ...drop.rows];
    }
    return { ...raw, machines, sessions, relay: this.#relay?.pending ? { state: "connected" } : raw.relay };
  }
}
