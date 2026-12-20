import { SvelteMap } from "svelte/reactivity";
import type { FollowedMachine, SessionsList } from "./phone";

// Discovery asks again at 1, 3 and 7 seconds. Allow a ten-second peer
// probe and two seconds for the first retry and its reply.
export const GRACE = 12_000;

/** One continuous interruption. Repeated reports leave its deadline alone. */
export class Grace {
  pending = $state(true);
  #timer = setTimeout(() => { this.pending = false; }, GRACE);

  cancel() {
    clearTimeout(this.#timer);
  }
}

/** A notice belongs to one open conversation and one uninterrupted read. */
export function delayedNotice(current: () => boolean) {
  const active = $derived(current());
  let grace = $state<Grace>();
  $effect(() => {
    const next = active ? new Grace() : undefined;
    grace = next;
    return () => next?.cancel();
  });
  return () => active && grace?.pending === false;
}

type Drop = { grace: Grace; previous?: FollowedMachine; rows: SessionsList["sessions"] };

/** Only the list's rendering uses retained rows. Calls, retries and the
 * outbox always see the current follow. */
export class Display {
  #drops = new SvelteMap<string, Drop>();
  #relay = $state<Grace>();

  clear() {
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
    if (reconnecting) this.#relay ??= new Grace();
    else {
      this.#relay?.cancel();
      this.#relay = undefined;
    }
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
      if (!waiting.has(device)) {
        drop.grace.cancel();
        this.#drops.delete(device);
      }
    }
    for (const device of waiting) {
      if (this.#drops.has(device)) continue;
      const previous = before?.machines.find(m => m.device === device && m.follows === "held");
      const rows = previous && before ? before.sessions.filter(s => s.machine === device) : [];
      this.#drops.set(device, { grace: new Grace(), previous, rows });
    }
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
