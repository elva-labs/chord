import { accountPhone, type Phone, type FollowedMachine } from "./phone";
import { current, home, push } from "./route.svelte";

export const kinds = { question: "Questions", permission: "Permissions", finished: "Finished turns" };
export type Kind = keyof typeof kinds;
export type Choices = { on: boolean; machines: string[]; projects: Record<string, string[]> } & Partial<
  Record<Kind, boolean | null>
>;
export type Project = { host: string; name: string; ids: string[] };
export type Preferences = { unsupported?: boolean; choices: Choices; projects: Project[] };
export type System = { problem?: "" | "older" | "unsupported"; services: boolean; enabled: boolean; blocked: Kind[] };
export type Destination = {
  focused?: boolean;
  machine: string;
  token: string;
  request: string | null;
  name: string | null;
  title: string;
  project: string | null;
};
export type Resolution = Destination | "expired" | "unavailable";

export function outdated(machine: FollowedMachine) {
  return (
    machine.notifications === false ||
    machine.follows === "update" ||
    ["update", "app_update"].includes(machine.state)
  );
}

export function toggle(values: string[], ids: string[]) {
  return values.some((v) => ids.includes(v)) ? values.filter((v) => !ids.includes(v)) : [...values, ...ids];
}

export function notificationStore(source: Phone) {
  const api = accountPhone(source);
  const state = $state<{ data?: Preferences | null; busy: boolean; error: boolean; system: System }>({
    busy: false,
    error: false,
    system: { services: true, enabled: true, blocked: [] },
  });
  function refresh() {
    if (window.ChordSystem?.noticeState) state.system = JSON.parse(window.ChordSystem.noticeState());
  }
  async function load(save?: Choices) {
    if (state.busy) return;
    const optingIn = save?.on && !state.data?.choices.on;
    if (save && state.data) state.data.choices = save;
    state.busy = true;
    state.error = false;
    try {
      state.data = await api.notifications!(save);
      if (optingIn && !state.system.enabled && state.data && !state.data.unsupported && !state.system.problem) window.ChordSystem?.allowNotices();
    } catch {
      state.error = true;
    } finally {
      state.busy = false;
    }
  }
  return {
    state,
    load,
    refresh,
    change(edit: (choices: Choices) => void) {
      if (!state.data || state.busy) return;
      const choices = $state.snapshot(state.data.choices);
      edit(choices);
      return load(choices);
    },
  };
}

export const notice = $state<{ message: string; retry?: () => void }>({ message: "" });
export function message(text = "", retry?: () => void) {
  notice.message = text;
  notice.retry = retry;
}

export function followNotices(source: Phone) {
  const api = accountPhone(source);
  let stopped = false;
  let active: string | undefined;
  async function open(id: string) {
    if (stopped || active === id) return;
    active = id;
    message();
    const result = await api.destination!(id).catch(() => "unavailable" as const);
    if (stopped || active !== id) return;
    window.ChordSystem?.consumedNotice(id);
    const show = () => {
      if (stopped || active !== id) return;
      active = undefined;
      if (result === "expired") message("This notification has expired. Open a session from the list.");
      else if (result === "unavailable")
        message(
          "Notification details unavailable. Check your connection and try again.",
          () => void open(id),
        );
      else push({ screen: "session", machine: result.machine, token: result.token, notice: result });
    };
    if (current().screen === "sessions") show();
    else {
      window.addEventListener("popstate", show, { once: true });
      home();
    }
  }
  function check() {
    const id = window.ChordSystem?.pendingNotice?.();
    if (id) void open(id);
  }
  check();
  window.addEventListener("chord-notifications", check);
  return () => {
    stopped = true;
    message();
    window.removeEventListener("chord-notifications", check);
  };
}
