import { accountPhone, type Phone, type FollowedMachine } from "./phone";
import { writtenTo } from "./outbox.svelte";
import { whenHome, push } from "./route.svelte";

export const kinds = { question: "Questions", permission: "Permissions", finished: "Finished turns" };
export type Kind = keyof typeof kinds;
/** What Android can turn off by itself. Messages not sent have no switch here. */
export const channels = { ...kinds, message: "Messages not sent" };
export type Channel = keyof typeof channels;
export type Choices = { on: boolean; text?: boolean; machines: string[]; projects: Record<string, string[]> } & Partial<
  Record<Kind, boolean | null>
>;
export type Project = { host: string; name: string; ids: string[] };
export type Preferences = { unsupported?: boolean; choices: Choices; projects: Project[] };
export type System = { problem?: "" | "older" | "unsupported" | "noFcm"; services: boolean; enabled: boolean; blocked: Channel[];
  /** Whether the system has asked the user to allow notifications. Missing
      where the app cannot tell. */
  asked?: boolean | null };
/** What the bridge says of the phone's own side, null where it says nothing. */
export function noticeSystem(): System | null {
  const told = window.ChordSystem?.noticeState?.();
  return told === undefined ? null : JSON.parse(told);
}

/** Whether a notification of a turn done on `machine` can still be had by
    turning notifications on: they are off, and the account service, this
    phone and the computer can all do them. Notifications nobody was asked
    about read as off in the system too, and are not blocked. */
export function canNotify(choices: Preferences | null | undefined, machine: FollowedMachine | undefined): boolean {
  if (!choices || choices.unsupported || choices.choices.on) return false;
  if (machine !== undefined && outdated(machine)) return false;
  const system = noticeSystem();
  if (system === null || system.problem || !system.services || system.blocked.includes("finished")) return false;
  return system.enabled || system.asked === false;
}

export type PresentedNotice = {
  id: string;
  row?: import("./presentations").Presentation;
  run?: string;
  instance?: string | null;
  mark?: string | null;
  asked?: Extract<import("./core").IntegratedEventBody, { type: "questionAsked" }>;
  closing?: string;
  finishedAt?: number;
};
export type Destination = {
  presentation?: PresentedNotice;
  machine: string;
  token: string;
  request: string | null;
  name: string | null;
  title: string;
  project: string | null;
  harness?: string | null;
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
    state.system = noticeSystem() ?? state.system;
  }
  async function load(save?: Choices) {
    if (state.busy) return;
    const optingIn = save?.on && !state.data?.choices.on;
    if (save && state.data) state.data.choices = save;
    state.busy = true;
    state.error = false;
    try {
      state.data = await api.notifications!(save);
      if (optingIn && !state.system.enabled && state.data && !state.data.unsupported && !state.system.problem) window.ChordSystem?.allowNotices?.();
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

export const notice = $state<{ resolving?: boolean; message: string; retry?: () => void }>({ message: "" });
export function message(text = "", retry?: () => void) {
  notice.message = text;
  notice.retry = retry;
}

/** The page's id of the message whose notice has the id `id`, which writes
    the same 16 bytes in base64url. */
export function messageOf(id: string): string | null {
  if (!/^[\w-]{22}$/.test(id)) return null;
  const bytes = atob(id.replaceAll("-", "+").replaceAll("_", "/"));
  const hex = Array.from(bytes, (byte) => byte.charCodeAt(0).toString(16).padStart(2, "0")).join("");
  return hex.replace(/^(.{8})(.{4})(.{4})(.{4})/, "$1-$2-$3-$4-");
}

export function followNotices(source: Phone) {
  const api = accountPhone(source);
  let stopped = false;
  let active: string | undefined;
  async function open(id: string) {
    if (stopped || active === id) return;
    active = id;
    notice.resolving = true;
    message();
    const uuid = messageOf(id);
    const written = uuid === null ? null : writtenTo(uuid);
    const result = written ?? await api.destination!(id).catch(() => "unavailable" as const);
    if (stopped || active !== id) return;
    const show = () => {
      if (stopped || active !== id) return;
      active = undefined;
      notice.resolving = false;
      window.ChordSystem?.consumedNotice?.(id);
      if (result === "expired") message("This notification has expired. Open a session from the list.");
      else if (result === "unavailable")
        message(
          "Notification details unavailable. Check your connection and try again.",
          () => void open(id),
        );
      else if ("id" in result) push({ screen: "session", machine: result.machine, token: result.token, unsent: result.id });
      else push({ screen: "session", machine: result.machine, token: result.token, notice: result });
    };
    whenHome(show);
  }
  function check() {
    const id = window.ChordSystem?.pendingNotice?.();
    if (id) void open(id);
  }
  check();
  window.addEventListener("chord-notifications", check);
  return () => {
    stopped = true;
    notice.resolving = false;
    message();
    window.removeEventListener("chord-notifications", check);
  };
}
