import { accountPhone, type Phone } from "./phone";
import { lock } from "./gate.svelte";

type Shown = {
  finished: boolean;
  request: string | null;
  // A held row can arrive on either side of the event that changes the card.
  lastTurn?: number | null;
  waits?: string | null;
};

/** Only the mounted conversation can report a visible card. Native lock
    and background callbacks also close it while the page is suspended.
    "front" is a conversation the user looks at with nothing live in it, as
    while its computer is away. */
export function followPresence(source: Phone, machine: string, token: string, shown: () => Shown | "front" | null) {
  return $effect.root(() => observe(accountPhone(source), machine, token, shown));
}

function observe(api: Phone, machine: string, token: string, shown: () => Shown | "front" | null) {
  let visible = $state(document.visibilityState === "visible");
  let active = $state(true);
  let pulse = $state(0);
  let open = false;
  function report(view: Shown | "front" | null) {
    if (!view && !open) return;
    open = !!view;
    if (lock.state !== "open") return;
    const params = view === "front" ? { open: false, front: true } : view
      ? { open: true, active, finished: view.finished, request: view.request }
      : { open: false };
    void api.conversationCall(machine, token, "conversation_shown", params).catch(() => {});
  }

  $effect(() => {
    void pulse;
    report(visible && active ? shown() : null);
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
