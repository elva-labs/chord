import { accountPhone, type Phone } from "./phone";
import { lock } from "./gate.svelte";

type Shown = {
  finished: boolean;
  terminal?: boolean;
  request: string | null;
  // A held row can arrive on either side of the event that changes the card.
  lastTurn?: number | null;
  waits?: string | null;
};

/** Only the mounted conversation can report a visible card. Native lock
    and background callbacks also close it while the page is suspended.
    "front" is a conversation the user looks at with nothing live in it, as
    while its computer is away. */
export function followPresence(source: Phone, machine: string, token: string, shown: () => Shown | "front" | null, run?: () => string | null) {
  return $effect.root(() => observe(accountPhone(source), machine, token, shown, run));
}

function observe(api: Phone, machine: string, token: string, shown: () => Shown | "front" | null, run?: () => string | null) {
  let visible = $state(document.visibilityState === "visible");
  let active = $state(true);
  let pulse = $state(0);
  let open = false;
  let terminal = false;
  function report(view: Shown | "front" | null) {
    if (!view && !open) return;
    open = !!view;
    if (lock.state !== "open") return;
    const params = view === "front" ? { open: false, front: true } : view
      ? { open: true, active, finished: view.finished, request: view.request }
      : { open: false };
    if (view) terminal = view !== "front" && !!view.terminal;
    const id = view && !terminal && run?.();
    void api.conversationCall(machine, token, "conversation_shown", terminal ? { ...params, terminal: true } : id ? { ...params, run: id } : params).catch(() => {});
  }

  $effect(() => {
    void pulse;
    const view = visible ? shown() : null;
    report(active ? view : view && run?.() ? "front" : null);
  });

  $effect(() => {
    let idle: ReturnType<typeof setTimeout>;
    function input() {
      active = true;
      clearTimeout(idle);
      idle = setTimeout(() => { active = false; }, 180_000);
    }
    function visibility() {
      visible = document.visibilityState === "visible";
      if (visible) input();
      else report(null);
    }
    input();
    const events = ["pointerdown", "keydown", "wheel", "touchmove"];
    for (const event of events) window.addEventListener(event, input, true);
    document.addEventListener("visibilitychange", visibility);
    // Native resume can follow the page's visibility change.
    const resumed = api.onForeground?.(() => { pulse++; });
    const timer = setInterval(() => { if (visible && active) pulse++; }, 10_000);
    return () => {
      void resumed?.then(stop => stop());
      clearInterval(timer);
      clearTimeout(idle);
      document.removeEventListener("visibilitychange", visibility);
      for (const event of events) window.removeEventListener(event, input, true);
      report(null);
    };
  });
}
