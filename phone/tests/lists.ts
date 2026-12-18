import type { FollowedMachine, ListedSession, SessionsList } from "../src/phone";

/** The time the lists are drawn at: 23:10 on a December evening. */
export const NOW = new Date(2026, 11, 18, 23, 10).getTime();

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

export const STUDIO = "0101010101010101";
export const LAB = "0202020202020202";
export const NUC = "0303030303030303";

export function machine(device: string, name: string, over: Partial<FollowedMachine> = {}): FollowedMachine {
  return {
    device,
    name,
    platform: "macos",
    state: "online",
    lastSeen: Math.floor(NOW / 1000),
    follows: "held",
    ...over,
  };
}

export function session(token: string, title: string, over: Partial<ListedSession> = {}): ListedSession {
  return {
    token,
    machine: STUDIO,
    project: "/Users/me/work/chord",
    projectName: "chord",
    title,
    harness: "claude-code",
    started: NOW - DAY,
    lastTurn: NOW - 10 * MINUTE,
    running: false,
    live: true,
    unread: false,
    terminal: false,
    waits: null,
    waitsFor: null,
    held: true,
    ...over,
  };
}

/** The list the mockup draws: two machines online that told their
    sessions and one asleep, Needs you on top, a terminal session, and
    projects nothing happened in for weeks. */
export function mockupList(): SessionsList {
  const lab = { machine: LAB, project: "/home/me/demo", projectName: "demo" };
  const garden = { machine: NUC, project: "#p-garden", projectName: "garden", held: false, live: false };
  const old = (token: string, project: string) =>
    session(token, `Old work in ${project}`, {
      project: `/Users/me/work/${project}`,
      projectName: project,
      live: false,
      lastTurn: NOW - 30 * DAY,
    });
  return {
    inAccount: true,
    relay: { state: "connected" },
    machines: [
      machine(STUDIO, "studio"),
      machine(LAB, "lab", { platform: "linux" }),
      machine(NUC, "nuc", {
        platform: "linux",
        state: "asleep",
        follows: "synced",
        lastSeen: Math.floor((NOW - 30 * MINUTE) / 1000),
      }),
    ],
    sessions: [
      session("relay", "Bound the relay's frame queue", { lastTurn: NOW - 2 * MINUTE, waits: "permission", waitsFor: "Wants to run cargo test" }),
      session("flaky", "Fix the flaky reconnect test", { lastTurn: NOW - 6 * MINUTE, unread: true }),
      session("pairing", "Draft the phone pairing flow", { running: true, lastTurn: NOW - MINUTE }),
      session("review", "Review #668", { lastTurn: NOW - 14 * MINUTE }),
      session("notes", "Release notes for beta 25", { live: false, lastTurn: NOW - HOUR }),
      session("term", "claude", { terminal: true, live: false, lastTurn: NOW - 3 * HOUR }),
      session("suite", "Run the suite and fix what fails", { ...lab, running: true }),
      session("fixtures", "Port the fixtures to the fake core", { ...lab, lastTurn: NOW - 5 * DAY }),
      session("beds", "Tidy the seed beds", { ...garden, running: false, lastTurn: NOW - 2 * DAY }),
      old("o1", "atlas"),
      old("o2", "beacon"),
      old("o3", "cartography"),
    ],
  };
}
