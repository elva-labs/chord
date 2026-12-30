import { fakeLoginRequestCount, withLoginCore } from "../fakeLogins";
import { tick } from "svelte";
import { describeMadeUp } from "../madeUpHarness";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { attention } from "$lib/attention.svelte";
import { chordFor, describe as spell, resetKeys } from "$lib/keys.svelte";
import {
  ATTENTION_LABEL,
  askingChat,
  beginChat,
  closePalette,
  commandItems,
  goToItems,
  lastUsed,
  beginNew,
  defaultsFor,
  askedProfilesHeading,
  nextStep,
  openCommands,
  openGoTo,
  openPalette,
  palette,
  paletteItems,
  pickable,
  pickItem,
  resetPalette,
  setQuery,
  since,
  startingId,
  stepBack,
  stepItems,
  startsNow,
  stepsLeft,
  type PaletteItem,
} from "$lib/palette.svelte";
import { canPreview, effectiveView, files, matches, select as selectFile } from "$lib/files.svelte";
import { browser } from "$lib/browser.svelte";
import { layout } from "$lib/layout.svelte";
import { accounts, reset as resetAccounts } from "$lib/accounts.svelte";
import { capsOf, harnesses } from "$lib/harness.svelte";
import { byKey, create, exact, rememberStart, reset, select, sessions, started, toldAtStart } from "$lib/sessions.svelte";
import { activate, bringForward, onScreen, reset as resetWorkspace, startSession, workspace } from "$lib/workspace.svelte";
import { projects, resetProjects } from "$lib/projects.svelte";
import { conductor, resetConductor } from "$lib/conductor.svelte";
import "$lib/orchestrator.svelte";
import { resetFolder } from "$lib/orchestratorFolder.svelte";
import { adoptWorkflows, defaultWorkflow, reset as resetWorkflows } from "$lib/workflows.svelte";
import { resetSwitches, switches } from "$lib/switches.svelte";
import { pickProfile, profileToStart, readProfiles, resetProfiles } from "$lib/codexProfiles.svelte";
import { quickChats } from "$lib/quickChats.svelte";
import { paletteChanged, resetPluginPalette } from "$lib/pluginPalette.svelte";
import { flash } from "$lib/flash.svelte";
import { resetChats } from "$lib/chats.svelte";
import { machineView } from "$lib/machineView.svelte";
import { cameOnScreen, resetSeen } from "$lib/seen.svelte";
import { inEarlier, moveToEarlier, resetEarlier, takeFromEarlier } from "$lib/earlier.svelte";
import { resetSessionKinds, sessionKinds, setKind } from "$lib/sessionKind.svelte";
import { pickWay, resetPickedWays, wayPickedIn, wayToStart } from "$lib/pickedWays.svelte";
import { agents } from "$lib/agents.svelte";
import { reset as resetTeams, teams } from "$lib/teams.svelte";
import { choose as chooseLast, heardOffers, resetLastChosen } from "$lib/lastChosen.svelte";
import { heardCatalog, resetCatalogs } from "$lib/modelCatalog.svelte";
import {
  agentOfRow,
  agentPickedIn,
  agentStartsAt,
  agentWaits,
  forgetAgentRow,
  pickAgentIn,
  resetPickedAgents,
} from "$lib/sessionAgents.svelte";

/** The Codex profiles the core lists, for any account. */
const listed = vi.hoisted(() => ({ profiles: [] as unknown[], asked: [] as { agent: string; project: string; configDir?: string }[] }));
/** The plugin commands picked, and what the core says to the next pick. */
const picks = vi.hoisted(() => ({ made: [] as unknown[], refuse: null as string | null }));

vi.mock("$lib/core", () => ({
  core: () => withLoginCore({
    kill: async () => {},
    setBadge: async () => {},
    setWindowTitle: async () => {},
    harnessProfiles: async (agent: string, project: string, configDir?: string) => {
      listed.asked.push({ agent, project, configDir });
      return capsOf(agent).hasProfiles ? listed.profiles : [];
    },
    accountsHere: async () => [],
    pluginPalettePick: async (request: unknown) => {
      picks.made.push(request);
      if (picks.refuse !== null) throw picks.refuse;
    },
  }),
}));

const A = "/home/ada/dev/one";
const B = "/home/ada/dev/two";
const C = "/home/ada/dev/three";

const repo = (path: string) => ({
  path,
  name: path.split("/").pop()!,
  repository: path,
  isGit: true,
});

const sessionKeys = (items: PaletteItem[]) =>
  items.flatMap((item) => (item.kind === "session" ? [item.session.key] : []));
const projectPaths = (items: PaletteItem[]) =>
  items.flatMap((item) => (item.kind === "project" ? [item.path] : []));

beforeEach(() => {
  reset();
  resetWorkspace();
  resetSeen();
  resetEarlier();
  resetProjects();
  resetConductor();
  resetKeys();
  resetPalette();
  resetAccounts();
  resetProfiles();
  resetPickedWays();
  resetChats();
  listed.profiles = [];
  listed.asked = [];
  resetPluginPalette();
  picks.made = [];
  picks.refuse = null;
  // No workflows unless a test has some.
  resetWorkflows();
  resetSwitches();
  harnesses.availability = "ready";
  harnesses.installed = ["claude-code"];
  harnesses.integrable = [];
  attention.focused = true;
  workspace.open.push(repo(A), repo(B), repo(C));
});

describe("matching", () => {
  it("takes every word, in any order and any case", () => {
    expect(matches("Show or hide the terminal", "TERM hide")).toBe(true);
    expect(matches("Show or hide the terminal", "term shell")).toBe(false);
    expect(matches("anything", "   ")).toBe(true);
  });
});

describe("opening", () => {
  it("opens go to and commands with an empty field", () => {
    palette.query = "left over";
    openGoTo();
    expect(palette).toMatchObject({ open: true, mode: "goto", query: "" });
    palette.query = "left over";
    openCommands();
    expect(palette).toMatchObject({ open: true, mode: "commands", query: "" });
  });

  it("keeps openPalette working as the commands palette", () => {
    openPalette();
    expect(palette).toMatchObject({ open: true, mode: "commands" });
    closePalette();
    expect(palette.open).toBe(false);
  });

  it("switches to commands on a > typed first, keeping the rest", () => {
    openGoTo();
    setQuery("po");
    expect(palette).toMatchObject({ mode: "goto", query: "po" });
    setQuery(">");
    expect(palette).toMatchObject({ mode: "commands", query: "" });
    openGoTo();
    setQuery(">larger text");
    expect(palette).toMatchObject({ mode: "commands", query: "larger text" });
  });

  it("does not read a > later in the text, or in commands, as a switch", () => {
    openGoTo();
    setQuery("a>b");
    expect(palette).toMatchObject({ mode: "goto", query: "a>b" });
    openCommands();
    setQuery(">x");
    expect(palette).toMatchObject({ mode: "commands", query: ">x" });
  });
});

describe("go to", () => {
  it("lists the sessions, then the projects", () => {
    create(A);
    create(B);
    sessions.active = null;
    const items = goToItems("");
    expect(items.map((item) => item.kind)).toEqual([
      "session",
      "session",
      "project",
      "project",
      "project",
    ]);
  });

  it("orders the sessions not opened yet by their latest change, one that asks first", () => {
    attention.focused = false;
    const old = create(A);
    const waiting = create(B);
    const newest = create(C);
    old.changedAt = 3000;
    old.activeAt = old.changedAt;
    waiting.changedAt = 1000;
    waiting.activeAt = waiting.changedAt;
    newest.changedAt = 2000;
    newest.activeAt = newest.changedAt;
    sessions.active = null;
    expect(sessionKeys(goToItems(""))).toEqual([old.key, newest.key, waiting.key]);
    waiting.needs = "permission";
    expect(sessionKeys(goToItems(""))).toEqual([waiting.key, old.key, newest.key]);
    expect(goToItems("")[0]).toMatchObject({ group: "Not opened yet" });
  });

  it("lists the sessions as they were last on screen, whatever changed since, without the one that is", () => {
    const [one, two, three, fresh] = [create(A), create(B), create(C), create(A)];
    for (const session of [one, two, three]) cameOnScreen(session.token);
    select(three.key);
    one.changedAt = 9000;
    fresh.changedAt = 9999;
    const items = goToItems("");
    expect(sessionKeys(items)).toEqual([two.key, one.key, fresh.key]);
    expect(items.slice(0, 3).map((item) => item.group)).toEqual(["Last seen", "Last seen", "Not opened yet"]);
    // Going back turns the two about.
    select(two.key);
    cameOnScreen(two.token);
    expect(sessionKeys(goToItems(""))[0]).toBe(three.key);
  });

  it("passes over one put away until it is on screen again, but finds it by typing", () => {
    const [one, two, three] = [create(A), create(B), create(C)];
    for (const session of [one, two, three]) cameOnScreen(session.token);
    select(three.key);
    moveToEarlier(two);
    expect(sessionKeys(goToItems(""))).toEqual([one.key]);
    expect(sessionKeys(goToItems("two"))).toEqual([two.key]);
    cameOnScreen(two.token);
    cameOnScreen(three.token);
    expect(sessionKeys(goToItems(""))).toEqual([two.key, one.key]);
  });

  it("goes back to one put away on screen once it is taken out of Earlier there", () => {
    const [one, two] = [create(A), create(B)];
    for (const session of [one, two]) cameOnScreen(session.token);
    select(two.key);
    moveToEarlier(two);
    takeFromEarlier(two);
    select(one.key);
    cameOnScreen(one.token);
    expect(goToItems("")[0]).toMatchObject({ group: "Last seen", session: { key: two.key } });
  });

  it("lists one put away that is active again, however it came to be", () => {
    const [one, two, three] = [create(A), create(B), create(C)];
    for (const session of [one, two, three]) cameOnScreen(session.token);
    select(three.key);
    // Put away with an id and without one.
    two.id = "sid-two";
    const at = Date.now();
    for (const session of [one, two]) {
      session.activeAt = at;
      moveToEarlier(session, at);
    }
    expect(sessionKeys(goToItems(""))).toEqual([]);
    one.activeAt = at + 1;
    two.activeAt = at + 2;
    two.changedAt = one.changedAt + 1;
    const items = goToItems("");
    expect(sessionKeys(items)).toEqual([two.key, one.key]);
    expect(items[0]).toMatchObject({ group: "Not opened yet" });
  });

  it.each(["asks", "is unread", "started one that asks"])("lists one put away that the sessions list keeps out of Earlier, as it %s", (why) => {
    const [away, other, kid] = [create(A), create(B), create(C)];
    started(away.key, "pty-1", "sid-1");
    started(kid.key, "pty-2", "sid-2");
    for (const session of [away, other]) cameOnScreen(session.token);
    select(other.key);
    if (why === "asks") away.needs = "permission";
    else if (why === "is unread") away.unread = true;
    else {
      conductor.startedBy[kid.key] = away.token;
      kid.needs = "permission";
    }
    away.activeAt = Date.now();
    moveToEarlier(away, away.activeAt);
    const own = goToItems("").find((item) => item.kind === "session" && item.session.key === away.key);
    expect(own).toMatchObject({ group: "Not opened yet" });
    away.needs = null;
    away.unread = false;
    kid.needs = null;
    kid.status = "exited";
    expect(sessionKeys(goToItems(""))).not.toContain(away.key);
  });

  it.each(["goto", "commands"] as const)("opens one put away that is found by typing in the %s palette, as a click on its row does", (mode) => {
    // The commands find sessions too once there are other machines.
    vi.spyOn(machineView, "machines", "get").mockReturnValue([{ device: "mini", name: "Mac mini", rows: [] } as never]);
    const [one, two] = [create(A), create(B)];
    for (const session of [one, two]) {
      session.activeAt = Date.now();
      cameOnScreen(session.token);
    }
    select(two.key);
    moveToEarlier(two);
    palette.mode = mode;
    palette.query = "two";
    const found = paletteItems().find((item) => item.kind === "session")!;
    const picked = pickItem(found);
    if (picked.type === "close") picked.then?.();
    vi.restoreAllMocks();
    expect(inEarlier(two, two.activeAt!)).toBe(true);
    select(one.key);
    cameOnScreen(one.token);
    expect(goToItems("")[0]).toMatchObject({ group: "Last seen", session: { key: two.key } });
  });

  it("finds the one on screen by typing, after the others", () => {
    const [one, two] = [create(A), create(B)];
    one.title = "Fix the cache";
    two.title = "Fix the parser";
    cameOnScreen(one.token);
    cameOnScreen(two.token);
    select(two.key);
    expect(sessionKeys(goToItems("fix"))).toEqual([one.key, two.key]);
  });

  it("matches a session on its name or its project, every word", () => {
    const first = create(A);
    const second = create(B);
    first.changedAt = 1000;
    first.activeAt = first.changedAt;
    second.changedAt = 2000;
    second.activeAt = second.changedAt;
    first.title = "Fix the cache";
    second.title = "Fix the parser";
    sessions.active = null;
    const keys = (query: string) => sessionKeys(goToItems(query));
    expect(keys("fix")).toEqual([second.key, first.key]);
    expect(keys("cache")).toEqual([first.key]);
    expect(keys("two")).toEqual([second.key]);
    expect(keys("fix one")).toEqual([first.key]);
    expect(keys("cache two")).toEqual([]);
  });

  it("matches a session by the label of its project, with the path above it when two share a name", () => {
    workspace.open.push(repo("/work/main"), repo("/spike/main"));
    const work = create("/work/main");
    create("/spike/main");
    expect(sessionKeys(goToItems("work/main"))).toEqual([work.key]);
  });

  it("narrows the projects by their label, inactive ones included", () => {
    create(A);
    expect(projectPaths(goToItems("tw"))).toEqual([B]);
    expect(projectPaths(goToItems("ada"))).toEqual([]);
  });

  it("matches the Open project row against what is typed when nothing is open", () => {
    resetWorkspace();
    reset();
    expect(goToItems("").map((item) => item.label)).toEqual(["Open project"]);
    expect(goToItems("open").map((item) => item.label)).toEqual(["Open project"]);
    expect(goToItems("zzz")).toEqual([]);
  });

  it("gives a session its project and the time of its change", () => {
    const own = create(A);
    own.changedAt = Date.now() - 3 * 60_000;
    own.activeAt = own.changedAt;
    sessions.active = null;
    const item = goToItems("").find((candidate) => candidate.kind === "session");
    expect(item).toMatchObject({ project: "one", when: "3m", group: "Not opened yet" });
    expect(goToItems("one")[0]).toMatchObject({ group: "Sessions" });
  });

  it("gives a project its live sessions, else when it was last used", () => {
    create(A);
    const quiet = create(B);
    quiet.status = "dormant";
    quiet.changedAt = Date.now() - 2 * 86_400_000 - 60_000;
    quiet.activeAt = quiet.changedAt;
    const end = (path: string) =>
      goToItems("").find((item) => item.kind === "project" && item.path === path);
    expect(end(A)).toMatchObject({ end: "1 live", group: "Projects" });
    expect(end(B)).toMatchObject({ end: "2d" });
    expect(end(C)).toMatchObject({ end: "" });
  });

  it("lists the projects by when they were last used", () => {
    const one = create(A);
    const two = create(B);
    one.changedAt = 1000;
    one.activeAt = one.changedAt;
    two.changedAt = 5000;
    two.activeAt = two.changedAt;
    expect(projectPaths(goToItems(""))).toEqual([B, A, C]);
  });

  it("counts a past session as use of its project", () => {
    sessions.history[C] = [
      { id: "t", modified: 4000, size: 1, title: null, agent: "claude-code", account: null },
    ];
    expect(lastUsed(C)).toBe(4_000_000);
    expect(lastUsed(A)).toBeNull();
    expect(projectPaths(goToItems(""))[0]).toBe(C);
  });

  it("keeps ids unique", () => {
    create(A);
    create(B);
    const ids = goToItems("").map((item) => item.id);
    expect(new Set(ids).size).toBe(ids.length);
  });

  it("lists what the palette is showing", () => {
    create(A);
    sessions.active = null;
    openGoTo();
    expect(paletteItems().some((item) => item.kind === "session")).toBe(true);
    openCommands();
    expect(paletteItems().some((item) => item.kind === "session")).toBe(false);
  });
});

describe("past sessions in go to", () => {
  const history = (id: string, title: string, modified: number) => ({
    id,
    modified,
    size: 1,
    title,
    agent: "claude-code" as const,
    account: null,
  });

  beforeEach(() => {
    const own = create(A);
    own.changedAt = 3000;
    own.activeAt = own.changedAt;
    own.title = "Open invoice work";
    sessions.history[A] = [
      history("a-old", "Invoice export formats", 10),
      history("a-new", "Invoice reminders", 20),
    ];
    sessions.history[B] = [history("b-old", "Invoice import", 15)];
  });

  it("are listed after the open sessions, the latest first, by name and project", () => {
    const items = goToItems("invoice");
    expect(items.map((item) => `${item.kind}:${item.label}`)).toEqual([
      "session:Open invoice work",
      "past:Invoice reminders",
      "past:Invoice import",
      "past:Invoice export formats",
    ]);
    expect(items[1]).toMatchObject({ group: "Sessions", project: "one", path: A });
    expect(goToItems("two").map((item) => item.label)).toContain("Invoice import");
    expect(goToItems("nothing like it").filter((item) => item.kind === "past")).toEqual([]);
  });

  it("finds a finished child by name or id and shows its starter, without matching the project", () => {
    rememberStart(A, "a-new", "lead");
    sessions.tokens.parent = { token: "lead", project: A };
    sessions.names.parent = "Billing";
    const child = (query: string) => goToItems(query).find(item => item.id === "past:a-new");
    expect(child("")).toBeUndefined();
    expect(child("one")).toBeUndefined();
    expect(child("reminders")).toMatchObject({ project: "one · Started by Billing" });
    expect(child("a-new")).toBeDefined();
    const held = create(A, "a-new");
    conductor.startedBy[held.key] = "lead";
    held.title = "Invoice reminders";
    held.status = "exited";
    sessions.active = null;
    expect(goToItems("").some(item => item.id === "session:" + held.key)).toBe(false);
    expect(goToItems("reminders")).toMatchObject([{ kind: "session", project: "one · Started by Billing" }]);
  });

  it("are not listed while nothing is typed", () => {
    expect(goToItems("").filter((item) => item.kind === "past")).toEqual([]);
  });

  it("leave out one already open as a row", () => {
    const row = create(A, "a-new");
    row.title = "Reminders row";
    expect(goToItems("reminders").map((item) => item.kind)).toEqual(["session"]);
  });

  it("resume in their own project when picked", () => {
    const past = goToItems("import")[0];
    const outcome = pickItem(past);
    expect(outcome.type).toBe("close");
    if (outcome.type === "close") outcome.then();
    expect(sessions.all.find((session) => session.resumedFrom === "b-old")).toMatchObject({ project: B });
  });
});

describe("chats in go to", () => {
  const CHATS = "/home/ada/.chord/chats";
  const groups = (items: PaletteItem[]) => items.map((item) => `${item.kind}:${item.group}`);

  beforeEach(() => {
    resetChats(CHATS);
    const own = create(A);
    own.changedAt = 3000;
    own.activeAt = own.changedAt;
    const open = create(CHATS);
    open.changedAt = 2500;
    open.activeAt = open.changedAt;
    open.title = "Plan the export rework";
    sessions.history[CHATS] = [
      { id: "old", modified: 2, size: 1, title: "Invoice export formats", agent: "claude-code", account: null },
    ];
  });

  it("stand among the sessions last seen once one was on screen", () => {
    const chat = sessions.all.find((session) => session.project === CHATS)!;
    sessions.active = null;
    cameOnScreen(chat.token);
    expect(groups(goToItems("")).slice(0, 3)).toEqual(["session:Last seen", "session:Not opened yet", "past:Chats"]);
    expect(goToItems("")[0]).toMatchObject({ label: "Plan the export rework", project: "chat" });
    expect(groups(goToItems("export"))).toEqual(["session:Chats", "past:Chats"]);
  });

  it("stand in a group of their own between the sessions and the projects, past chats too", () => {
    sessions.active = null;
    expect(groups(goToItems(""))).toEqual([
      "session:Not opened yet",
      "session:Chats",
      "past:Chats",
      "project:Projects",
      "project:Projects",
      "project:Projects",
    ]);
    const [open, past] = goToItems("").filter((item) => item.group === "Chats");
    expect(open).toMatchObject({ label: "Plan the export rework", project: "chat" });
    expect(past).toMatchObject({ label: "Invoice export formats" });
    expect(projectPaths(goToItems(""))).not.toContain(CHATS);
  });

  it("match on their name, and all of them on the word chat", () => {
    expect(goToItems("export").map((item) => item.label)).toEqual([
      "Plan the export rework",
      "Invoice export formats",
    ]);
    expect(goToItems("chat").filter((item) => item.group !== "Chats")).toEqual([]);
    expect(goToItems("chat")).toHaveLength(2);
  });

  it("resume a past chat in front when picked, not as a project", () => {
    const past = goToItems("formats")[0];
    const outcome = pickItem(past);
    expect(outcome.type).toBe("close");
    if (outcome.type === "close") outcome.then();
    expect(sessions.all.find((session) => session.resumedFrom === "old")).toMatchObject({ project: CHATS });
    expect(workspace.active).toBe(CHATS);
    expect(workspace.open.map(({ path }) => path)).not.toContain(CHATS);
  });

  it("start a new chat on a chat held alone", () => {
    expect(pickItem(goToItems("formats")[0], true)).toEqual({ type: "stay" });
    expect(palette.mode).toBe("new");
    expect(palette.steps).toEqual([{ kind: "project", path: CHATS }]);
  });
});

describe("where go to starts", () => {
  it("starts on the session before the one on screen, which stands first", () => {
    const first = create(A);
    const second = create(B);
    cameOnScreen(first.token);
    cameOnScreen(second.token);
    select(second.key);
    openGoTo();
    expect(paletteItems()[0]).toMatchObject({ id: `session:${first.key}` });
    expect(startingId()).toBeNull();
  });

  it("starts on the first entry when the only session is the one on screen, and when typing", () => {
    create(A);
    openGoTo();
    expect(startingId()).toBeNull();
    create(B);
    setQuery("session");
    expect(startingId()).toBeNull();
  });

  it("offers to open a project when nothing is open, and nothing when a query matches nothing", () => {
    workspace.open.length = 0;
    expect(goToItems("").map((item) => item.id)).toEqual(["command:open"]);
    expect(pickable(goToItems("")[0])).toBe(true);
    expect(goToItems("x")).toEqual([]);
  });
});

describe("what picking does in go to", () => {
  it("brings a session forward and gives it the keyboard once the palette is away", () => {
    const first = create(A);
    create(B);
    const item = goToItems("").find(
      (candidate) => candidate.kind === "session" && candidate.session.key === first.key,
    )!;
    const outcome = pickItem(item);
    expect(outcome.type).toBe("close");
    if (outcome.type === "close") outcome.then();
    expect(sessions.active).toBe(first.key);
    expect(workspace.active).toBe(A);
  });

  it("gives the keyboard to the sessions pane for a project with no session", async () => {
    const { layout } = await import("$lib/layout.svelte");
    create(A);
    workspace.active = A;
    const item = goToItems("").find((candidate) => candidate.kind === "project" && candidate.path === B)!;
    const outcome = pickItem(item);
    if (outcome.type === "close") outcome.then();
    await tick();
    expect(workspace.active).toBe(B);
    expect(sessions.active).toBeNull();
    expect(layout.focus).toBe("sessions");
  });

  it("leaves the sessions pane alone in a window too narrow for it", async () => {
    const { layout } = await import("$lib/layout.svelte");
    layout.sessionsChosen = false;
    layout.sessionsForced = true;
    layout.mode = "working";
    create(A);
    workspace.active = A;
    const item = goToItems("").find((candidate) => candidate.kind === "project" && candidate.path === B)!;
    const outcome = pickItem(item);
    if (outcome.type === "close") outcome.then();
    await tick();
    expect(layout.sessionsChosen).toBe(false);
    expect(layout.focus).toBe("agent");
    layout.sessionsForced = false;
    layout.sessionsChosen = true;
  });

  it("keeps the session on screen when its project is picked", () => {
    const first = create(A);
    create(A);
    select(first.key);
    workspace.active = A;
    const item = goToItems("").find((candidate) => candidate.kind === "project" && candidate.path === A)!;
    const outcome = pickItem(item);
    if (outcome.type === "close") outcome.then();
    expect(sessions.active).toBe(first.key);
  });

  it("brings a project forward with no session, its unread one still unread", () => {
    const waiting = create(B);
    waiting.unread = true;
    select(create(A).key);
    workspace.active = A;
    const item = goToItems("").find((candidate) => candidate.kind === "project" && candidate.path === B)!;
    const outcome = pickItem(item);
    expect(outcome.type).toBe("close");
    if (outcome.type === "close") outcome.then();
    expect(workspace.active).toBe(B);
    expect(sessions.active).toBeNull();
    expect(waiting.unread).toBe(true);
  });

  // A project whose only session hangs under a starter in another project
  // has none drawn under it: go to counts none live there, and picking it
  // shows it with no session, as the project on screen, rather than that
  // session, which would put the starter's project on screen instead.
  it("shows a project whose only session hangs elsewhere with none", () => {
    const starter = create(A);
    started(starter.key, "pty-1", "starter-1");
    const kid = create(C);
    started(kid.key, "pty-2", "kid-1");
    conductor.startedBy[kid.key] = starter.token;
    activate(A);
    sessions.active = starter.key;
    const row = (path: string) =>
      goToItems("").find((candidate) => candidate.kind === "project" && candidate.path === path)!;
    expect(row(A)).toMatchObject({ end: "2 live" });
    expect(row(C)).toMatchObject({ end: "now" });

    const outcome = pickItem(row(C));
    if (outcome.type === "close") outcome.then();
    expect(workspace.active).toBe(C);
    expect(sessions.active).toBeNull();
    expect(onScreen()).toBe(C);
    expect(Date.now() - projects.used[C]).toBeLessThan(1000);

    // Nor is a session of its own drawn under it opened.
    const own = create(C);
    started(own.key, "pty-3", "own-1");
    activate(A);
    const again = pickItem(row(C));
    if (again.type === "close") again.then();
    expect(sessions.active).toBeNull();
  });

  // The session on screen hangs under its starter's project from another
  // one: bringing the starter's project forward counts it as used and
  // leaves the session and the project in front as they are.
  it("keeps a started session on screen when its starter's project is brought forward", () => {
    const starter = create(A);
    started(starter.key, "pty-1", "starter-1");
    const kid = create(C);
    started(kid.key, "pty-2", "kid-1");
    conductor.startedBy[kid.key] = starter.token;
    activate(C);
    sessions.active = kid.key;
    expect(onScreen()).toBe(A);

    bringForward(A);
    expect(sessions.active).toBe(kid.key);
    expect(workspace.active).toBe(C);
    expect(onScreen()).toBe(A);
    expect(Date.now() - projects.used[A]).toBeLessThan(1000);
  });

  // A project picked is the user using it, as a session picked is.
  it("counts a project picked as used, the one in front too", () => {
    workspace.active = A;
    for (const path of [B, A]) {
      const item = goToItems("").find((candidate) => candidate.kind === "project" && candidate.path === path)!;
      const outcome = pickItem(item);
      if (outcome.type === "close") outcome.then();
      expect(Date.now() - projects.used[path]).toBeLessThan(1000);
    }
    expect(projects.used[C]).toBeUndefined();
  });
});

describe("commands", () => {
  it("is the jump first, then the commands without a chord, then the actions", () => {
    const items = commandItems("");
    expect(items[0]).toMatchObject({ kind: "attention", label: ATTENTION_LABEL });
    expect(items.slice(1, 6).map((item) => item.label)).toEqual([
      "New session",
      "Open project",
      "New project",
      "Check setup",
      "Show welcome",
    ]);
    expect(items.slice(6).every((item) => item.kind === "action")).toBe(true);
  });

  it("collapses every folder of the tree, open of itself or by hand, while a project's files are listed", () => {
    expect(commandItems("collapse").map((item) => item.label)).toEqual([]);
    workspace.active = B;
    files.scope = "changed";
    files.changed = [{ path: "src/lib/a.ts", status: "M" }];
    files.expanded.add("docs");
    files.lent.add("src");
    const item = commandItems("collapse all").find((candidate) => candidate.label === "Collapse all folders")!;
    const outcome = pickItem(item);
    expect(outcome.type).toBe("close");
    if (outcome.type === "close") outcome.then();
    expect([...files.expanded]).toEqual([]);
    expect([...files.lent]).toEqual([]);
    expect([...files.collapsed].sort()).toEqual(["src", "src/lib"]);
    files.changed = [];
    files.collapsed.clear();
  });

  it("offers a new session in the project on screen only while one is", () => {
    expect(commandItems("new session").map((item) => item.label)).toEqual(["New session"]);
    workspace.active = B;
    expect(commandItems("new session").map((item) => item.label)).toEqual([
      "New session",
      "New session in two",
    ]);
    workspace.open = [];
    workspace.active = null;
    expect(commandItems("new session")).toEqual([]);
  });

  it("does not offer a new session while no agent is ready", () => {
    harnesses.availability = "missing";
    const item = commandItems("new session")[0];
    expect(pickable(item)).toBe(false);
    expect(pickItem(item)).toEqual({ type: "stay" });
  });

  it("has every action that has a chord, but not the palette itself or the jump's own", () => {
    const actions = commandItems("").flatMap((item) => (item.kind === "action" ? [item.action] : []));
    expect(actions).not.toContain("palette");
    expect(actions).not.toContain("session.attention");
    expect(actions).toContain("goto");
    expect(actions).toContain("settings");
    expect(actions).toContain("zoom.in");
  });

  it("narrows by the words of the label", () => {
    expect(commandItems("text").map((item) => item.label)).toEqual([
      "Larger text",
      "Smaller text",
      "Text at its usual size",
    ]);
    expect(commandItems("another machine").map((item) => item.label)).toEqual([]);
  });

  it("shows each action's chord", () => {
    const item = commandItems("open settings").find((candidate) => candidate.kind === "action");
    expect(item?.kind === "action" && item.chord).toBe(spell(chordFor("settings")));
  });

  it("does not list sessions", () => {
    create(A);
    expect(commandItems("").some((item) => item.kind === "session")).toBe(false);
  });

  it("does not match the jump to a word it has none of, and keeps ids unique", () => {
    expect(commandItems("text").some((item) => item.kind === "attention")).toBe(false);
    const ids = commandItems("").map((item) => item.id);
    expect(new Set(ids).size).toBe(ids.length);
  });

  it("counts the sessions waiting on the user", () => {
    attention.focused = false;
    const first = create(A);
    started(first.key, "pty-1", "session-pty-1");
    exact("session-pty-1", "stop");
    create(B);
    expect(commandItems("")[0]).toMatchObject({ kind: "attention", waiting: 1 });
    select(first.key);
    expect(commandItems("")[0]).toMatchObject({ kind: "attention", waiting: 0 });
  });

  it("does nothing when the jump has nothing waiting", () => {
    expect(pickItem(commandItems("")[0])).toEqual({ type: "stay" });
  });

  it("hands an action to the page, and the jump too", () => {
    attention.focused = false;
    const first = create(A);
    started(first.key, "pty-1", "session-pty-1");
    exact("session-pty-1", "stop");
    create(B);
    expect(pickItem(commandItems("")[0])).toEqual({ type: "perform", action: { type: "attention" } });
    const zoom = commandItems("larger text")[0];
    expect(pickItem(zoom)).toEqual({ type: "perform", action: { type: "zoom", step: 1 } });
    expect(pickItem(commandItems("go to")[0])).toEqual({ type: "perform", action: { type: "goto" } });
  });
});

describe("plugins' commands", () => {
  const overview = (project = A, labels = ["Pull request overview"]) =>
    paletteChanged({
      source: "src-1",
      plugin: "github",
      project,
      commands: labels.map((label, at) => ({ id: `c${at}`, label })),
    });
  const plugged = (query: string) =>
    commandItems(query).flatMap((item) => (item.kind === "plugin" ? [item] : []));

  it("lists the project on screen's after the app's, with the plugin's name", () => {
    overview();
    overview(B, ["Something else"]);
    workspace.active = A;
    const items = commandItems("");
    expect(items.at(-1)).toMatchObject({ kind: "plugin", label: "Pull request overview", detail: "github" });
    expect(items.slice(0, -1).every((item) => item.kind !== "plugin")).toBe(true);
    workspace.active = B;
    expect(plugged("").map((item) => item.label)).toEqual(["Something else"]);
  });

  it("lists none while no project is on screen", () => {
    overview();
    workspace.active = null;
    expect(plugged("")).toEqual([]);
  });

  it("matches on the label and on the plugin's name", () => {
    overview();
    workspace.active = A;
    expect(plugged("pul").map((item) => item.label)).toEqual(["Pull request overview"]);
    expect(plugged("github").map((item) => item.label)).toEqual(["Pull request overview"]);
    expect(plugged("overview git").map((item) => item.label)).toEqual(["Pull request overview"]);
    expect(plugged("checks")).toEqual([]);
  });

  it("leaves out a label that reads as one of the app's commands", () => {
    overview(A, ["Open settings", "open project", "Show source", "New session in api", "New session", "Pull requests"]);
    workspace.active = A;
    expect(plugged("").map((item) => item.label)).toEqual(["Pull requests"]);
  });

  it("leaves out one offered only at other times, and one spaced apart", () => {
    overview(A, [
      "Turn word wrap on",
      "Go back to an earlier message",
      "Preview  file",
      "New  session",
      "New session\tin api",
      "Newsletter",
    ]);
    workspace.active = A;
    expect(plugged("").map((item) => item.label)).toEqual(["Newsletter"]);
  });

  it("goes when the plugin sends an empty list", () => {
    overview();
    workspace.active = A;
    paletteChanged({ source: "src-1", plugin: "github", project: A, commands: [] });
    expect(plugged("")).toEqual([]);
  });

  it("tells the plugin of a pick once the palette is away, with the session on screen", async () => {
    overview();
    const session = create(A);
    select(session.key);
    workspace.active = A;
    const outcome = pickItem(plugged("pul")[0]);
    expect(outcome.type).toBe("close");
    if (outcome.type === "close") await outcome.then();
    await tick();
    expect(picks.made).toEqual([
      { source: "src-1", plugin: "github", command: "c0", project: A, session: session.token },
    ]);
  });

  it("says in the status bar what the core refused", async () => {
    overview();
    workspace.active = A;
    picks.refuse = "the github plugin is not running";
    const outcome = pickItem(plugged("pul")[0]);
    if (outcome.type === "close") outcome.then();
    await tick();
    await tick();
    expect(picks.made).toHaveLength(1);
    expect(flash.text).toBe("Pull request overview: the github plugin is not running");
  });
});

describe("previewing the file in the viewer", () => {
  const open = (path: string, status: string | null = "M") => {
    files.scope = "all";
    files.everything = [{ path, status }];
    files.selected = path;
    files.view = "diff";
    files.renderedFor = null;
    layout.mode = "reviewing";
  };
  const labels = (query: string) => goToItems(query).map((item) => item.label);

  beforeEach(() => {
    files.media = null;
    files.pluginView = null;
  });

  it.each(["notes.md", "page.html", "flow.mmd", "logo.svg"])(
    "offers Preview file for %s, in go to once something is typed and in the commands",
    (path) => {
      open(path);
      expect(canPreview({ path, status: "M" })).toBe(true);
      expect(labels("preview")).toEqual(["Preview file"]);
      expect(labels("")).not.toContain("Preview file");
      expect(commandItems("preview").map((item) => item.label)).toEqual(["Preview file"]);
    },
  );

  it("is not offered for a file the app cannot render, a deleted one, or with no viewer", () => {
    open("main.rs");
    expect(labels("preview")).toEqual([]);
    expect(commandItems("preview")).toEqual([]);
    open("gone.md", "D");
    expect(labels("preview")).toEqual([]);
    open("page.html");
    layout.mode = "working";
    expect(labels("preview")).toEqual([]);
    layout.mode = "editing";
    expect(commandItems("preview")).toEqual([]);
  });

  it("previews the file, then shows its source again", () => {
    open("page.html");
    const preview = goToItems("preview")[0];
    const outcome = pickItem(preview);
    expect(outcome.type).toBe("close");
    if (outcome.type === "close") outcome.then();
    expect(effectiveView()).toBe("rendered");
    expect(labels("source")).toEqual(["Show source"]);
    expect(labels("preview")).toEqual([]);
    const back = pickItem(goToItems("source")[0]);
    if (back.type === "close") back.then();
    expect(effectiveView()).toBe("content");
  });

  it("shows source for another HTML file, and for the same file reopened", async () => {
    open("page.html");
    files.everything = [
      { path: "page.html", status: "M" },
      { path: "other.html", status: "M" },
    ];
    const outcome = pickItem(goToItems("preview")[0]);
    if (outcome.type === "close") outcome.then();
    expect(effectiveView()).toBe("rendered");
    await selectFile("other.html");
    expect(effectiveView()).toBe("diff");
    await selectFile("page.html");
    expect(effectiveView()).toBe("diff");
  });

  it("keeps the rendered view across a code file for Markdown", async () => {
    open("notes.md");
    files.everything = [
      { path: "notes.md", status: "M" },
      { path: "main.rs", status: "M" },
      { path: "more.md", status: "M" },
    ];
    const outcome = pickItem(goToItems("preview")[0]);
    if (outcome.type === "close") outcome.then();
    await selectFile("main.rs");
    await selectFile("more.md");
    expect(effectiveView()).toBe("rendered");
  });

  it.each([
    ["media", () => (files.media = { id: "m", owner: "a", project: "/p", files: ["/x.md"], caption: "", at: 1 })],
    ["a plugin page", () => (files.pluginView = { plugin: "p", id: "v", title: "V", html: "" } as never)],
    ["the browser", () => (browser.showing = true)],
  ])("is not offered while %s fills the viewer", (_name, fill) => {
    open("page.html");
    expect(labels("preview")).toEqual(["Preview file"]);
    fill();
    expect(labels("preview")).toEqual([]);
    expect(commandItems("preview")).toEqual([]);
    browser.showing = false;
  });

  it("stops being offered when the previewed file is deleted or changes kind", () => {
    open("page.html");
    files.renderedFor = "page.html";
    files.view = "rendered";
    expect(labels("source")).toEqual(["Show source"]);
    files.everything = [{ path: "page.html", status: "D" }];
    expect(labels("source")).toEqual([]);
    expect(labels("preview")).toEqual([]);
    open("main.rs");
    files.view = "rendered";
    expect(labels("source")).toEqual([]);
    expect(labels("preview")).toEqual([]);
  });

  it("ranks the command first when the text starts its name, and not otherwise", () => {
    open("page.html");
    expect(labels("preview")[0]).toBe("Preview file");
    // "e" matches projects as well, and starts no command name.
    const both = labels("e");
    expect(both).toContain("Preview file");
    expect(both[0]).not.toBe("Preview file");
  });
});

describe("time", () => {
  it("is spelled coarsely, from now to months", () => {
    const now = 10_000_000_000;
    expect(since(now - 5_000, now)).toBe("now");
    expect(since(now - 3 * 60_000, now)).toBe("3m");
    expect(since(now - 5 * 3_600_000, now)).toBe("5h");
    expect(since(now - 2 * 86_400_000, now)).toBe("2d");
    expect(since(now - 21 * 86_400_000, now)).toBe("3w");
    expect(since(now - 70 * 86_400_000, now)).toBe("2mo");
    expect(since(now + 5_000, now)).toBe("now");
  });
});

/** Picks the entry the field would pick on Enter, for a test walking the steps. */
function choose(label: string, alone = false) {
  const item = paletteItems().find((candidate) => candidate.label === label);
  if (item === undefined) throw new Error(`nothing called ${label}`);
  return pickItem(item, alone);
}

/** Enter on the defaults' line, and what it closes on run. */
function start() {
  const outcome = choose("New session");
  expect(outcome.type).toBe("close");
  if (outcome.type === "close") outcome.then();
}

/** Lets the reads of profiles under way be heard, and a start they held
    go on. */
const heard = () => new Promise((resolve) => setTimeout(resolve, 0));

describe("a new chat", () => {
  const CHATS = "/home/ada/.chord/chats";

  it("is offered once the chats folder is known, a project open or not, beside the window's own key", () => {
    expect(commandItems("new chat")).toEqual([]);
    resetChats(CHATS);
    const item = commandItems("new chat")[0];
    expect(item).toMatchObject({ kind: "command", label: "New chat", chord: "" });
    expect(commandItems("quick chats")[0]).toMatchObject({ kind: "action", chord: spell(chordFor("chat.new")) });
    workspace.open = [];
    workspace.active = null;
    expect(commandItems("new chat").map((each) => each.label)).toEqual(["New chat"]);
  });

  it("is not offered while no agent is ready", () => {
    resetChats(CHATS);
    harnesses.availability = "missing";
    const item = commandItems("new chat")[0];
    expect(pickable(item)).toBe(false);
    expect(pickItem(item)).toEqual({ type: "stay" });
  });

  it("offers its defaults on one line, with no project asked, and starts on Enter in the chats folder", () => {
    resetChats(CHATS);
    expect(beginChat()).toEqual({ type: "stay" });
    expect(askingChat()).toBe(true);
    expect(palette.ready).toBe(true);
    const items = stepItems("");
    // As is there while agents are on, dimmed for a chat in a terminal.
    expect(items.map((item) => item.kind)).toEqual(["ready", "as"]);
    expect(items[0].kind === "ready" && items[0].detail).toBe("no project");
    const outcome = pickItem(items[0]);
    expect(outcome.type).toBe("close");
    if (outcome.type === "close") outcome.then();
    expect(sessions.all[0]).toMatchObject({ project: CHATS, agent: "claude-code", workflow: null });
    expect(workspace.open.map(({ path }) => path)).not.toContain(CHATS);
  });

  it("follows no workflow, whatever the default", () => {
    resetChats(CHATS);
    adoptWorkflows({ list: [defaultWorkflow()], default: "Build and review", overrides: {} });
    expect(stepsLeft([{ kind: "project", path: CHATS }])).toEqual([]);
    beginChat();
    const outcome = pickItem(stepItems("")[0]);
    if (outcome.type === "close") outcome.then();
    expect(sessions.all[0]).toMatchObject({ project: CHATS, workflow: null });
  });

  it("hands New chat to the quick chats window", () => {
    resetChats(CHATS);
    openCommands();
    const outcome = choose("New chat");
    expect(outcome.type).toBe("close");
    if (outcome.type === "close") outcome.then();
    expect(quickChats.requestedNew).toBe(true);
    quickChats.requestedNew = false;
  });

  it("does nothing while the chats folder is not known", () => {
    expect(beginChat()).toEqual({ type: "stay" });
    expect(palette.open).toBe(false);
  });
});

const quick = () => ({
  ...defaultWorkflow(),
  name: "Quick fix",
  steps: [defaultWorkflow().steps[0]],
});

describe("how a new session runs, with agents and teams off", () => {
  beforeEach(() => {
    switches.agents = false;
  });

  it("resolves login choices when the step opens and never while drawing it", () => {
    accounts.list = { Work: { "claude-code": "~/.claude-work" } };
    beginNew(A);
    const asked = fakeLoginRequestCount();
    expect(asked).toBeGreaterThan(0);
    stepItems("");
    stepItems("");
    expect(fakeLoginRequestCount()).toBe(asked);
  });

  it("offers the defaults alone, with nothing to change, and starts on Enter with one agent and no workflow", () => {
    adoptWorkflows(undefined);
    expect(stepsLeft([{ kind: "project", path: A }])).toEqual([]);
    expect(beginNew(A)).toEqual({ type: "stay" });
    const items = stepItems("");
    expect(items.map((item) => item.label)).toEqual(["New session"]);
    expect(items[0].kind === "ready" && items[0].detail).toBe("Claude Code · in a terminal");
    start();
    expect(sessions.all[0]).toMatchObject({ project: A, agent: "claude-code", workflow: null, model: null });
  });

  it("asks nothing more in a project that follows no workflow, whatever another project chose", () => {
    adoptWorkflows({ list: [defaultWorkflow()], default: null, overrides: { "/elsewhere": "Build and review" } });
    expect(stepsLeft([{ kind: "project", path: A }])).toEqual([]);
    beginNew(A);
    expect(stepItems("").map((item) => item.label)).toEqual(["New session"]);
    start();
    expect(sessions.all[0]).toMatchObject({ project: A, agent: "claude-code", workflow: null });
    // Nor where the project chose none over the default.
    adoptWorkflows({ list: [defaultWorkflow()], default: "Build and review", overrides: { [A]: null } });
    expect(stepsLeft([{ kind: "project", path: A }])).toEqual([]);
  });

  it("offers the workflows above the agents where the project follows one, even with one agent installed", () => {
    adoptWorkflows({ list: [defaultWorkflow()], default: "Build and review", overrides: {} });
    expect(stepsLeft([{ kind: "project", path: A }])).toEqual(["agent"]);
    beginNew(A);
    const [line] = stepItems("");
    expect(line.kind === "ready" && line.detail).toBe("Build and review · in a terminal");
    choose("Change");
    const items = stepItems("");
    expect(items.map((item) => [item.group, item.label])).toEqual([
      ["Workflows", "Build and review"],
      ["No workflow", "Claude Code"],
    ]);
    const [flow] = items;
    expect(flow.kind === "choice" && flow.detail).toBe("Fable directs, Sonnet works, Opus reviews");
    expect(flow.kind === "choice" && flow.end).toBe("default");
    expect(startingId()).toBe("workflow:Build and review");
    // Picked, the one agent starts alone, though the project follows a
    // workflow.
    const outcome = choose("Claude Code");
    if (outcome.type === "close") outcome.then();
    expect(sessions.all[0]).toMatchObject({ project: A, agent: "claude-code", workflow: null, model: null });
  });

  it("says whether the project chose its workflow or follows the default", () => {
    adoptWorkflows({ list: [defaultWorkflow()], default: "Build and review", overrides: {} });
    beginNew(A);
    choose("Change");
    const ends = () => stepItems("").map((item) => (item.kind === "choice" ? item.end : null));
    expect(ends()).toEqual(["default", ""]);
    adoptWorkflows({ list: [defaultWorkflow()], default: null, overrides: { [A]: "Build and review" } });
    expect(ends()).toEqual(["project's workflow", ""]);
  });

  it("puts the project's workflow first, marked, with the cursor on it, and starts under it", () => {
    adoptWorkflows({ list: [quick(), defaultWorkflow()], default: null, overrides: { [A]: "Build and review" } });
    beginNew(A);
    choose("Change");
    const items = stepItems("");
    expect(items.map((item) => item.label)).toEqual(["Build and review", "Quick fix", "Claude Code"]);
    expect(items.map((item) => (item.kind === "choice" ? item.end : null))).toEqual([
      "project's workflow",
      "",
      "",
    ]);
    expect(startingId()).toBe("workflow:Build and review");
    const outcome = choose("Build and review");
    if (outcome.type === "close") outcome.then();
    expect(sessions.all[0]).toMatchObject({ project: A, agent: "claude-code", model: "fable" });
    expect(sessions.all[0].workflow?.name).toBe("Build and review");
  });

  it("marks the harness last picked in a project under a workflow", () => {
    harnesses.installed = ["claude-code", "codex"];
    sessions.preferred[A] = "codex";
    adoptWorkflows({ list: [defaultWorkflow()], default: "Build and review", overrides: {} });
    beginNew(A);
    choose("Change");
    expect(stepItems("").map((item) => (item.kind === "choice" ? item.end : null))).toEqual(["default", "", "last picked"]);
  });

  it("starts under another workflow picked, and alone on an agent picked", async () => {
    harnesses.installed = ["claude-code", "codex"];
    adoptWorkflows({ list: [defaultWorkflow(), quick()], default: "Build and review", overrides: {} });
    beginNew(A);
    choose("Change");
    let outcome = choose("Quick fix");
    if (outcome.type === "close") outcome.then();
    expect(sessions.all[0].workflow?.name).toBe("Quick fix");
    beginNew(A);
    choose("Change");
    expect(choose("Codex")).toEqual({ type: "stay" });
    await heard();
    expect(sessions.all[1]).toMatchObject({ agent: "codex", workflow: null });
    beginNew(A);
    choose("Change");
    outcome = choose("Claude Code");
    if (outcome.type === "close") outcome.then();
    expect(sessions.all[2]).toMatchObject({ agent: "claude-code", workflow: null, model: null });
  });
});

describe("how a new session runs, with agents and teams on", () => {
  it("offers no workflow, and starts alone though the project follows one", () => {
    adoptWorkflows({ list: [quick(), defaultWorkflow()], default: null, overrides: { [A]: "Build and review" } });
    beginNew(A);
    const [line] = stepItems("");
    expect(line.kind === "ready" && line.detail).toBe("Claude Code · in a terminal");
    // Typed on the line, a workflow's name finds nothing to change to.
    expect(stepItems("quick").filter((item) => item.kind === "choice")).toEqual([]);
    start();
    expect(sessions.all[0].workflow).toBeNull();
  });

  it("asks nothing more of a project that follows a workflow, there being one agent to start", () => {
    adoptWorkflows({ list: [quick(), defaultWorkflow()], default: "Build and review", overrides: {} });
    expect(stepsLeft([{ kind: "project", path: A }])).toEqual([]);
    beginNew(A);
    expect(stepItems("").map((item) => item.kind)).not.toContain("change");
    start();
    expect(sessions.all[0]).toMatchObject({ project: A, agent: "claude-code", workflow: null });
  });
});

describe("a new session", () => {
  const spawned = () => sessions.all.map((session) => ({ ...session }));

  it("starts from the command with the project to ask for first", () => {
    openCommands();
    expect(choose("New session")).toEqual({ type: "stay" });
    expect(palette).toMatchObject({ open: true, mode: "new", query: "", steps: [] });
    expect(nextStep(palette.steps)).toBe("project");
  });

  it("lists the project on screen first, then the rest by last use", () => {
    const one = create(A);
    const three = create(C);
    one.changedAt = 1000;
    one.activeAt = one.changedAt;
    three.changedAt = 9000;
    three.activeAt = three.changedAt;
    workspace.active = A;
    beginNew(null);
    expect(stepItems("").map((item) => item.label)).toEqual(["one", "three", "two"]);
    workspace.active = null;
    expect(stepItems("").map((item) => item.label)).toEqual(["three", "one", "two"]);
    expect(stepItems("tw").map((item) => item.label)).toEqual(["two"]);
  });

  // A session started by another hangs under its starter, in the
  // starter's project, which is then the project on screen: the question
  // and the command for the project on screen name it, not the project the
  // session runs in, and the cursor starts on it.
  it("takes the starter's project as the one on screen while a session it started is", () => {
    const starter = create(A);
    started(starter.key, "pty-1", "starter-1");
    const kid = create(C);
    started(kid.key, "pty-2", "kid-1");
    conductor.startedBy[kid.key] = starter.token;
    kid.changedAt = Date.now();
    kid.activeAt = kid.changedAt;
    activate(C);
    sessions.active = kid.key;
    expect(workspace.active).toBe(C);

    expect(commandItems("new session in").map((item) => item.label)).toEqual(["New session in one"]);
    openCommands();
    expect(choose("New session")).toEqual({ type: "stay" });
    expect(stepItems("")[0]).toMatchObject({ id: `project:${A}`, label: "one" });
    expect(startingId()).toBeNull();

    openCommands();
    expect(choose("New session in one")).toEqual({ type: "stay" });
    start();
    expect(sessions.all.at(-1)?.project).toBe(A);
  });

  // Nothing new starts in the orchestrator folder: on screen, it offers no
  // New session in it, and a new session from one of its rows asks which
  // project.
  it("offers nothing new in the orchestrator folder", () => {
    const folder = "/home/ada/.chord/orchestrator";
    resetFolder(folder);
    const old = create(folder, "old-1", "claude-code", null);
    started(old.key, "pty-1", "old-1");
    activate(folder);
    sessions.active = old.key;
    expect(onScreen()).toBe(folder);

    expect(commandItems("new session").map((item) => item.label)).toEqual(["New session"]);
    expect(beginNew(folder)).toEqual({ type: "stay" });
    expect(palette.steps).toEqual([]);
    expect(stepItems("").map((item) => item.label)).toEqual(["one", "two", "three"]);
    resetFolder();
  });

  it("starts in the project on Enter when there is nothing else to choose", () => {
    openCommands();
    choose("New session");
    expect(choose("two")).toEqual({ type: "stay" });
    expect(palette.ready).toBe(true);
    start();
    expect(spawned()).toHaveLength(1);
    expect(sessions.all[0]).toMatchObject({ project: B, agent: "claude-code", account: null });
    expect(workspace.active).toBe(B);
  });

  it("asks for the account when accounts are named, then starts under it", () => {
    accounts.list = { Work: { "claude-code": "~/.claude-work" } };
    accounts.overrides = { [B]: "Work" };
    openCommands();
    choose("New session");
    expect(choose("two")).toEqual({ type: "stay" });
    expect(palette.steps).toEqual([{ kind: "project", path: B }]);
    // The project's account is the default, and Change offers the others.
    const [line] = stepItems("");
    expect(line.kind === "ready" && line.detail).toBe("Work account · Claude Code · in a terminal · Work login");
    choose("Change");
    expect(nextStep(palette.steps)).toBe("account");
    expect(stepItems("").map((item) => item.label)).toEqual(["Default", "Work"]);
    // The cursor begins on the account the project runs under.
    expect(startingId()).toBe("account:Work");
    const outcome = choose("Default");
    if (outcome.type === "close") outcome.then();
    expect(sessions.all[0]).toMatchObject({ project: B, account: null });
  });

  it("asks for the agent only where more than one is installed", () => {
    expect(stepsLeft([{ kind: "project", path: A }])).toEqual([]);
    harnesses.installed = ["claude-code", "codex"];
    expect(stepsLeft([{ kind: "project", path: A }])).toEqual(["agent"]);
    expect(stepsLeft([])).toEqual(["project", "agent"]);
    accounts.list = { Work: { "claude-code": "~/.claude-work" } };
    expect(stepsLeft([])).toEqual(["project", "account", "agent"]);
  });

  it("takes each answer as a chip and starts on the last, with the project's agent offered first", () => {
    harnesses.installed = ["claude-code", "codex"];
    accounts.list = { Work: { "claude-code": "~/.claude-work" } };
    sessions.preferred[A] = "codex";
    beginNew(A);
    expect(palette.steps).toEqual([{ kind: "project", path: A }]);
    choose("Change");
    choose("Work");
    expect(palette.steps.map((step) => step.kind)).toEqual(["project", "account"]);
    expect(stepItems("").map((item) => item.label)).toEqual(["Claude Code", "Codex"]);
    expect(startingId()).toBe("agent:codex:terminal");
    const outcome = choose("Claude Code");
    expect(outcome.type).toBe("close");
    if (outcome.type === "close") outcome.then();
    expect(sessions.all[0]).toMatchObject({ project: A, agent: "claude-code", account: "Work" });
  });

  it("marks the agent last used on its entry", () => {
    harnesses.installed = ["claude-code", "codex"];
    sessions.preferred[A] = "codex";
    beginNew(A);
    choose("Change");
    const marks = stepItems("").map((item) => (item.kind === "choice" ? item.end : null));
    expect(marks).toEqual(["", "last picked"]);
  });

  it("clears the field at each step, and narrows only the question asked", () => {
    harnesses.installed = ["claude-code", "codex"];
    openCommands();
    choose("New session");
    setQuery("tw");
    expect(palette.query).toBe("tw");
    choose("two");
    expect(palette.query).toBe("");
    setQuery("codex");
    expect(stepItems(palette.query).map((item) => item.label)).toEqual(["Codex"]);
  });

  it("starts a project's next session under the account picked there last, unless the project names one", () => {
    accounts.list = { Work: { "claude-code": "~/.claude-work" } };
    beginNew(A);
    choose("Change");
    const outcome = choose("Work");
    if (outcome.type === "close") outcome.then();
    expect(sessions.all[0]).toMatchObject({ project: A, account: "Work" });
    // The next one starts there under Work, marked as the one picked last.
    beginNew(A);
    const [line] = stepItems("");
    expect(line.kind === "ready" && line.detail).toBe("Work account · Claude Code · in a terminal · Work login");
    choose("Change");
    expect(startingId()).toBe("account:Work");
    expect(stepItems("").map((item) => (item.kind === "choice" ? item.end : null))).toEqual(["", "last picked"]);
    // The pick is the project's own, not every project's.
    beginNew(B);
    const [other] = stepItems("");
    expect(other.kind === "ready" && other.detail).toBe("Default account · Claude Code · in a terminal · Default login");
    // A project's own word wins over the pick.
    accounts.overrides = { [A]: null };
    beginNew(A);
    const [own] = stepItems("");
    expect(own.kind === "ready" && own.detail).toBe("Default account · Claude Code · in a terminal · Default login");
  });

  it("names an account picked for another machine, and keeps it as the pick only once the start goes on", async () => {
    const R = "chord://box/home/ada/dev/four";
    workspace.open.push(repo(R));
    accounts.list = { Work: { "claude-code": "~/.claude-work" } };
    beginNew(R);
    choose("Change");
    const outcome = choose("Work");
    if (outcome.type === "close") outcome.then();
    const row = sessions.all.find((session) => session.project === R)!;
    expect(row).toMatchObject({ account: "Work", accountNamed: true });
    expect(accounts.picked).toEqual({});
    // The machine has no folder for Work, so the start is refused.
    expect(await toldAtStart(row.key)).toBeNull();
    expect(byKey(row.key)!.status).toBe("failed");
    expect(accounts.picked).toEqual({});
  });

  it("does not take the defaults' line as a pick", () => {
    accounts.list = { Work: { "claude-code": "~/.claude-work" } };
    accounts.everywhere = "Work";
    beginNew(A);
    choose("New session");
    expect(accounts.picked).toEqual({});
  });

  it("finds every choice the defaults stand for in what is typed on their line", async () => {
    harnesses.installed = ["claude-code", "codex"];
    accounts.list = { Work: { "claude-code": "~/.claude-work" } };
    accounts.overrides = { [A]: "Work" };
    beginNew(A);
    setQuery("cod");
    expect(palette.ready).toBe(true);
    // Codex begins with it, so it comes before Claude Code and takes the cursor.
    expect(stepItems(palette.query).map((item) => [item.label, item.group])).toEqual([
      ["Codex", "How it runs"],
      ["Claude Code", "How it runs"],
    ]);
    setQuery("o");
    expect(stepItems(palette.query).map((item) => [item.label, item.group])).toEqual([
      ["Claude Code", "How it runs"],
      ["Codex", "How it runs"],
      ["Work", "Under which account"],
    ]);
    // Enter starts the one found, with the other defaults as they were.
    setQuery("cod");
    expect(choose("Codex")).toEqual({ type: "stay" });
    await heard();
    expect(sessions.all[0]).toMatchObject({ project: A, agent: "codex", account: "Work" });
  });

  it("starts the default agent under an account found on the defaults' line, and keeps the pick", async () => {
    harnesses.installed = ["claude-code", "codex"];
    sessions.preferred[A] = "codex";
    accounts.list = { Work: { "claude-code": "~/.claude-work" } };
    beginNew(A);
    setQuery("wor");
    expect(choose("Work")).toEqual({ type: "stay" });
    await heard();
    expect(sessions.all[0]).toMatchObject({ project: A, agent: "codex", account: "Work" });
    expect(accounts.picked).toEqual({ [A]: "Work" });
  });

  it("takes no text on the defaults' line when there is nothing to choose", () => {
    beginNew(A);
    expect(stepsLeft(palette.steps)).toEqual([]);
    setQuery("hello");
    expect(palette.query).toBe("");
    expect(stepItems(palette.query).map((item) => item.kind)).toEqual(["ready", "as"]);
  });

  it("marks the account the project runs under as the project's", () => {
    accounts.list = { Work: { "claude-code": "~/.claude-work" } };
    beginNew(A);
    choose("Change");
    const marks = stepItems("").map((item) => (item.kind === "choice" ? item.end : null));
    expect(marks).toEqual(["this project's", ""]);
  });

  it("puts what was typed in the commands back when stepping out of the first question", () => {
    openCommands();
    setQuery("new sess");
    choose("New session");
    expect(palette.query).toBe("");
    stepBack();
    expect(palette).toMatchObject({ mode: "commands", query: "new sess", steps: [] });
    // Opened afresh, the commands start empty again.
    choose("New session");
    openCommands();
    expect(palette.query).toBe("");
    choose("New session");
    stepBack();
    expect(palette.query).toBe("");
  });

  it("steps back by one answer, to the defaults, and from the first question to the commands", () => {
    harnesses.installed = ["claude-code", "codex"];
    accounts.list = { Work: { "claude-code": "~/.claude-work" } };
    openCommands();
    choose("New session");
    choose("one");
    choose("Change");
    choose("Work");
    expect(palette.steps).toHaveLength(2);
    stepBack();
    expect(palette.steps).toEqual([{ kind: "project", path: A }]);
    expect(palette.ready).toBe(false);
    stepBack();
    expect(palette.ready).toBe(true);
    stepBack();
    expect(palette.steps).toEqual([]);
    expect(palette.mode).toBe("new");
    stepBack();
    expect(palette).toMatchObject({ mode: "commands", query: "", steps: [] });
  });

  it("starts in the project on screen from its own command", () => {
    workspace.active = C;
    openCommands();
    expect(choose("New session in three")).toEqual({ type: "stay" });
    start();
    expect(sessions.all[0]).toMatchObject({ project: C });
  });

  it("starts with Cmd+Enter from a session or a project in go to", () => {
    const own = create(B);
    sessions.active = null;
    harnesses.installed = ["claude-code", "codex"];
    openGoTo();
    const session = paletteItems().find((item) => item.kind === "session")!;
    expect(pickItem(session, true)).toEqual({ type: "stay" });
    expect(palette).toMatchObject({ mode: "new", steps: [{ kind: "project", path: B }] });
    expect(own.project).toBe(B);

    openGoTo();
    const project = paletteItems().find((item) => item.kind === "project" && item.path === C)!;
    expect(pickItem(project, true)).toEqual({ type: "stay" });
    expect(palette.steps).toEqual([{ kind: "project", path: C }]);
  });

  it("steps back out of a new session Cmd+Enter began to go to, with what was typed there", () => {
    harnesses.installed = ["claude-code", "codex"];
    openGoTo();
    setQuery("thr");
    const project = paletteItems().find((item) => item.kind === "project" && item.path === C)!;
    pickItem(project, true);
    expect(palette).toMatchObject({ mode: "new", ready: true, query: "" });
    choose("Change");
    stepBack();
    expect(palette.ready).toBe(true);
    stepBack();
    expect(palette).toMatchObject({ mode: "goto", query: "thr", steps: [], ready: false });
  });

  it("offers the defaults with Cmd+Enter when the project is all it needs", () => {
    openGoTo();
    const project = paletteItems().find((item) => item.kind === "project" && item.path === C)!;
    expect(pickItem(project, true)).toEqual({ type: "stay" });
    start();
    expect(sessions.all.map((session) => session.project)).toEqual([C]);
  });

  it("does not ask for the project when only one is open", () => {
    workspace.open.splice(0, workspace.open.length, repo(B));
    harnesses.installed = ["claude-code", "codex"];
    openCommands();
    expect(choose("New session")).toEqual({ type: "stay" });
    expect(palette.steps).toEqual([{ kind: "project", path: B }]);
    expect(stepsLeft(palette.steps)).toEqual(["agent"]);
    stepBack();
    expect(palette).toMatchObject({ mode: "commands", steps: [] });
  });

  it("starts nothing in a project that has closed meanwhile", () => {
    beginNew(A);
    const outcome = pickItem(stepItems("")[0]);
    expect(outcome.type).toBe("close");
    workspace.open.splice(0, workspace.open.length, repo(B), repo(C));
    if (outcome.type === "close") outcome.then();
    expect(sessions.all).toEqual([]);
  });

  it("offers nothing at a later step once the project has closed", () => {
    harnesses.installed = ["claude-code", "codex"];
    beginNew(A);
    expect(stepItems("")).not.toEqual([]);
    workspace.open.splice(0, workspace.open.length, repo(B), repo(C));
    expect(stepItems("")).toEqual([]);
  });

  it("brings the project forward when a session is started in it", () => {
    workspace.active = A;
    startSession(B);
    expect(workspace.active).toBe(B);
    expect(sessions.all[0]).toMatchObject({ project: B });
  });

  it("leaves the steps behind when a list is opened again", () => {
    beginNew(A);
    openGoTo();
    expect(palette).toMatchObject({ mode: "goto", steps: [] });
    beginNew(A);
    openCommands();
    expect(palette).toMatchObject({ mode: "commands", steps: [] });
  });
});

describe("a Codex session's profile", () => {
  const fast = { name: "fast", model: "gpt-6.1-terra", effort: "low", provider: null };
  const local = {
    name: "local",
    model: "gpt-oss-20b",
    effort: null,
    provider: "ollama",
    leftOut: ["approval_policy", "mcp_servers"],
  };
  const ends = () => stepItems("").map((item) => (item.kind === "choice" ? [item.label, item.detail, item.end] : null));

  it("prefetches only installed profile harnesses when Claude Code is the project default", async () => {
    workspace.open = [repo(A), repo(B)];
    harnesses.installed = ["claude-code", "codex"];
    listed.profiles = [fast];
    beginNew(null);
    expect(listed.asked).toEqual([]);
    choose("one");
    await tick();
    await vi.waitFor(() => expect(listed.asked).toEqual([{ agent: "codex", project: A, configDir: undefined }]));
    expect(defaultsFor(A)).toContainEqual({ kind: "agent", agent: "claude-code", way: "terminal" });
  });

  it("is asked where the account has profiles, and the one picked is started under and offered next", async () => {
    harnesses.installed = ["codex"];
    listed.profiles = [fast, local];
    await readProfiles(A, null);
    beginNew(A);
    expect(stepsLeft(palette.steps)).toEqual(["profile"]);
    expect(stepItems("")[0]).toMatchObject({ kind: "ready", detail: "Codex · in a terminal" });

    choose("Change");
    expect(nextStep(palette.steps)).toBe("profile");
    expect(startingId()).toBe("profile:");
    expect(ends()).toEqual([
      ["No profile", "config.toml", ""],
      ["fast", "fast.config.toml", "gpt-6.1-terra · low"],
      ["local", "local.config.toml · 2 settings left out", "gpt-oss-20b · ollama"],
    ]);
    const outcome = choose("fast");
    if (outcome.type === "close") outcome.then();
    expect(sessions.all[0]).toMatchObject({ project: A, agent: "codex", profile: "fast", model: null });

    beginNew(A);
    expect(stepItems("")[0]).toMatchObject({ kind: "ready", detail: "Codex · in a terminal · fast" });
    choose("Change");
    expect(startingId()).toBe("profile:fast");
    expect(ends()[1]).toEqual(["fast", "fast.config.toml", "gpt-6.1-terra · low · last used here"]);
    expect(ends()[0]).toEqual(["No profile", "config.toml", ""]);
  });

  it("is not asked of Claude Code, of a workflow, or under an account with none", async () => {
    harnesses.installed = ["claude-code", "codex"];
    accounts.list = { Work: { "claude-code": "~/.claude-work", codex: "~/.codex-work" } };
    listed.profiles = [fast];
    await readProfiles(A, null);
    const project = { kind: "project", path: A } as const;
    const personal = { kind: "account", account: null } as const;
    expect(nextStep([project, personal, { kind: "agent", agent: "codex", way: "terminal" }])).toBe("profile");
    expect(nextStep([project, personal, { kind: "agent", agent: "claude-code", way: "terminal" }])).toBeNull();
    expect(nextStep([project, personal, { kind: "workflow", workflow: "Build and review" }])).toBeNull();
    expect(nextStep([project, { kind: "account", account: "Work" }, { kind: "agent", agent: "codex", way: "terminal" }])).toBeNull();
  });

  it("names a profile's models, defaults and files from the harness that has profiles, not codex alone", async () => {
    const custom = describeMadeUp(
      "profiled",
      { hasProfiles: true, listsModels: true },
      { profiles: { noun: "Profiled set", file: "sets/{name}.toml", base: "main.toml" } },
    );
    harnesses.installed = [custom];
    listed.profiles = [fast];
    heardCatalog(custom, null, null, [
      { value: "gpt-6.1-terra", name: "Terra" },
      { value: "custom-big", name: "Custom Big" },
    ]);
    heardOffers(custom, null, ["custom-big"], "custom-big");
    chooseLast(custom, "effort", "high");
    try {
      await readProfiles(A, null, custom);
      beginNew(A);
      choose("Change");
      expect(nextStep(palette.steps)).toBe("profile");
      expect(ends()).toEqual([
        ["No profile", "main.toml", "Custom Big · high"],
        ["fast", "sets/fast.toml", "Terra · low"],
      ]);
      expect(askedProfilesHeading()).toBe("With which Profiled set");
      expect(paletteItems().every((item) => item.group === "With which Profiled set")).toBe(true);
    } finally {
      resetCatalogs();
      resetLastChosen();
    }
  });

  it("starts from the defaults' line under the one picked last, while the account still has it", async () => {
    harnesses.installed = ["codex"];
    listed.profiles = [fast];
    await readProfiles(A, null);
    pickProfile(A, "fast");
    beginNew(A);
    start();
    expect(sessions.all[0]).toMatchObject({ agent: "codex", profile: "fast" });
    await heard();

    listed.profiles = [];
    await readProfiles(A, null);
    expect(profileToStart(A, null)).toBeNull();
    beginNew(A);
    start();
    expect(sessions.all[1]).toMatchObject({ agent: "codex", profile: null });
  });

  it("waits for the account's list before starting from the defaults' line", async () => {
    harnesses.installed = ["codex"];
    listed.profiles = [fast];
    pickProfile(A, "fast");
    beginNew(A);
    expect(stepItems("")[0]).toMatchObject({ kind: "ready", detail: "Codex · in a terminal" });
    expect(choose("New session")).toEqual({ type: "stay" });
    expect(sessions.all).toEqual([]);
    await heard();
    expect(palette.open).toBe(false);
    expect(sessions.all[0]).toMatchObject({ project: A, agent: "codex", profile: "fast" });
  });

  it("starts nothing held once the palette has moved on", async () => {
    harnesses.installed = ["codex"];
    listed.profiles = [fast];
    beginNew(A);
    expect(choose("New session")).toEqual({ type: "stay" });
    closePalette();
    await heard();
    expect(sessions.all).toEqual([]);
    resetProfiles();
    beginNew(B);
    expect(choose("New session")).toEqual({ type: "stay" });
    beginNew(C);
    await heard();
    expect(sessions.all).toEqual([]);
    expect(palette).toMatchObject({ open: true, mode: "new" });
  });

  it("asks under a second account once its list is heard", async () => {
    harnesses.installed = ["claude-code", "codex"];
    accounts.list = { Work: { "claude-code": "~/.claude-work", codex: "~/.codex-work" } };
    listed.profiles = [];
    beginNew(A);
    await heard();
    listed.profiles = [fast];
    choose("Change");
    expect(nextStep(palette.steps)).toBe("account");
    choose("Work");
    expect(nextStep(palette.steps)).toBe("agent");
    expect(choose("Codex")).toEqual({ type: "stay" });
    await heard();
    expect(sessions.all).toEqual([]);
    expect(nextStep(palette.steps)).toBe("profile");
    const outcome = choose("fast");
    if (outcome.type === "close") outcome.then();
    expect(sessions.all[0]).toMatchObject({ agent: "codex", account: "Work", profile: "fast" });
  });

  it("starts under the account found on the defaults' line with that account's profile, not the default's", async () => {
    harnesses.installed = ["codex"];
    accounts.list = { Work: { "claude-code": "~/.claude-work", codex: "~/.codex-work" } };
    listed.profiles = [fast];
    pickProfile(A, "fast");
    beginNew(A);
    await heard();
    expect(stepItems("")[0]).toMatchObject({ kind: "ready", detail: "Default account · Codex · in a terminal · fast · Default login" });
    listed.profiles = [local];
    setQuery("wor");
    expect(choose("Work")).toEqual({ type: "stay" });
    await heard();
    expect(sessions.all[0]).toMatchObject({ agent: "codex", account: "Work", profile: null });
  });

  it("starts the other way under the one picked last, once the account's list is heard", async () => {
    harnesses.installed = ["codex"];
    harnesses.integrable = ["codex"];
    listed.profiles = [fast];
    pickProfile(A, "fast");
    workspace.active = A;
    openCommands();
    const outcome = choose("New session in Chord in one");
    expect(outcome.type).toBe("close");
    if (outcome.type === "close") await outcome.then();
    expect(sessions.all[0]).toMatchObject({ project: A, agent: "codex", kind: "integrated", profile: "fast" });
  });

  it("starts Claude Code the other way under no profile", async () => {
    harnesses.installed = ["claude-code"];
    harnesses.integrable = ["claude-code"];
    listed.profiles = [fast];
    pickProfile(A, "fast");
    workspace.active = A;
    openCommands();
    const outcome = choose("New session in Chord in one");
    expect(outcome.type).toBe("close");
    if (outcome.type === "close") await outcome.then();
    expect(sessions.all[0]).toMatchObject({ project: A, agent: "claude-code", kind: "integrated", profile: null });
  });

  it("says one setting left out of a profile in the singular", async () => {
    harnesses.installed = ["codex"];
    listed.profiles = [{ ...fast, leftOut: ["skills"] }];
    await readProfiles(A, null);
    beginNew(A);
    choose("Change");
    expect(ends()[1]).toEqual(["fast", "fast.config.toml · 1 setting left out", "gpt-6.1-terra · low"]);
  });

  it("keeps no profile picked as the project's pick, and takes a name only from the list", async () => {
    harnesses.installed = ["codex"];
    listed.profiles = [fast, { name: "../outside", model: null, effort: null, provider: null }, { name: 5 }];
    await readProfiles(A, null);
    pickProfile(A, "fast");
    beginNew(A);
    choose("Change");
    expect(stepItems("").map((item) => item.label)).toEqual(["No profile", "fast"]);
    const outcome = choose("No profile");
    if (outcome.type === "close") outcome.then();
    expect(sessions.all[0]).toMatchObject({ agent: "codex", profile: null });
    expect(profileToStart(A, null)).toBeNull();
    beginNew(A);
    choose("Change");
    expect(startingId()).toBe("profile:");
    expect(ends()[0]).toEqual(["No profile", "config.toml", "last used here"]);
  });
});

describe("the agent a new session works as", () => {
  const SHIP = { name: "Ship", members: ["Developer", "Reviewer"], gates: [] } as unknown as (typeof teams.inUse)[number];
  const labels = () => stepItems("").map((item) => item.label);
  const row = (id: string) => stepItems("").find((item) => item.id === id);

  beforeEach(() => {
    switches.agents = true;
    harnesses.integrable = ["claude-code", "codex"];
    sessionKinds.integrated = ["claude-code", "codex"];
    resetPickedAgents();
    resetTeams();
    agents.installed = { [A]: [] };
    teams.byProject = { [A]: [SHIP] };
  });

  afterEach(() => {
    for (const session of sessions.all) forgetAgentRow(session.key);
    resetSessionKinds();
    resetTeams();
    agents.installed = {};
  });

  it("puts As under the line, naming no agent, and starts as none on Enter", () => {
    beginNew(A);
    expect(stepItems("")).toMatchObject([
      { kind: "ready", detail: "Claude Code · in Chord" },
      { kind: "change" },
      { kind: "as", label: "As", detail: "No agent", end: "", off: false },
    ]);
    start();
    expect(sessions.all[0]).toMatchObject({ project: A, kind: "integrated" });
    expect(agentOfRow(sessions.all[0].key, null)).toBeNull();
  });

  it("opens one step of no agent, the agents and the teams, and starts on the one picked", () => {
    beginNew(A);
    expect(choose("As")).toEqual({ type: "stay" });
    expect(palette.as).toBe(true);
    expect(startingId()).toBe("as:");
    const items = stepItems("");
    expect(items[0]).toMatchObject({ id: "as:", label: "No agent", group: "Agents" });
    expect(items.find((item) => item.label === "Reviewer")).toMatchObject({
      group: "Agents",
      detail: "Checks a change for bugs, design and fit.",
      icon: "agent",
      lock: true,
    });
    expect(items.find((item) => item.label === "Developer")).toMatchObject({ lock: false });
    expect(items.at(-1)).toMatchObject({
      label: "Ship",
      group: "Teams",
      detail: "Lead builds",
      icon: "team",
    });
    const outcome = choose("Reviewer");
    expect(outcome.type).toBe("close");
    if (outcome.type === "close") outcome.then();
    const key = sessions.all[0].key;
    expect(agentOfRow(key, null)).toEqual({ key: "chord:Reviewer", title: "Reviewer", readsOnly: true });
    expect(agentWaits(key)).toBe(true);
    expect(agentStartsAt(key)).toBe("high");
    expect(sessions.all[0].model).toBe("opus");
    expect(agentPickedIn(A)).toBe("chord:Reviewer");
  });

  it("starts the next new session in the project as the agent last picked, named on the line", () => {
    pickAgentIn(A, "chord:Reviewer");
    accounts.list = { Work: { "claude-code": "~/.claude-work" } };
    accounts.overrides = { [A]: "Work" };
    beginNew(A);
    expect(stepItems("")).toMatchObject([
      { kind: "ready", detail: "Work account · Claude Code · in Chord · Reviewer · Work login" },
      { kind: "change" },
      { kind: "as", detail: "Reviewer", end: "last picked" },
    ]);
    choose("As");
    expect(startingId()).toBe("as:agent:chord:Reviewer");
    expect(row("as:agent:chord:Reviewer")).toMatchObject({ end: "last picked", lock: true });
    expect(beginNew(B).type).toBe("stay");
    expect(stepItems("").find((item) => item.kind === "as")).toMatchObject({ detail: "No agent" });
  });

  it("goes back to the line from the step on an empty field", () => {
    beginNew(A);
    choose("As");
    stepBack();
    expect(palette).toMatchObject({ mode: "new", ready: true, as: false });
    expect(stepItems("").map((item) => item.kind)).toEqual(["ready", "change", "as"]);
  });

  it("forgets the agent on No agent, and leaves it as it was for a team", () => {
    pickAgentIn(A, "chord:Reviewer");
    beginNew(A);
    choose("As");
    let outcome = choose("Ship");
    if (outcome.type === "close") outcome.then();
    expect(sessions.all[0].team).toBe("Ship");
    expect(agentOfRow(sessions.all[0].key, null)).toBeNull();
    expect(agentPickedIn(A)).toBe("chord:Reviewer");
    beginNew(A);
    choose("As");
    outcome = choose("No agent");
    if (outcome.type === "close") outcome.then();
    expect(agentPickedIn(A)).toBeNull();
  });

  it("finds agents and teams typed on the line, beside the harnesses, and starts on one at once", () => {
    harnesses.installed = ["claude-code", "codex"];
    beginNew(A);
    setQuery("re");
    const found = stepItems("re");
    expect(found.find((item) => item.label === "Reviewer")?.group).toBe("As which agent");
    expect(stepItems("ship")).toMatchObject([{ label: "Ship", group: "Leading which team" }]);
    expect(stepItems("no agent")).toMatchObject([{ id: "as:", label: "No agent" }]);
    const item = found.find((candidate) => candidate.label === "Researcher")!;
    const outcome = pickItem(item);
    expect(outcome.type).toBe("close");
    if (outcome.type === "close") outcome.then();
    expect(agentOfRow(sessions.all[0].key, null)?.title).toBe("Researcher");
    expect(agentPickedIn(A)).toBe("chord:Researcher");
  });

  it("asks no agent through Change, and starts in Chord as the one the line names", () => {
    pickAgentIn(A, "chord:Reviewer");
    harnesses.installed = ["claude-code", "codex"];
    beginNew(A);
    choose("Change");
    const outcome = pickItem(row("agent:claude-code:integrated")!);
    expect(outcome.type).toBe("close");
    if (outcome.type === "close") outcome.then();
    expect(sessions.all[0]).toMatchObject({ agent: "claude-code", kind: "integrated" });
    expect(agentOfRow(sessions.all[0].key, null)?.title).toBe("Reviewer");
    expect(agentPickedIn(A)).toBe("chord:Reviewer");
  });

  it("ignores the workflow a project follows, leaving As live and the line on the agent last picked", () => {
    adoptWorkflows({ list: [defaultWorkflow()], default: "Build and review", overrides: {} });
    pickAgentIn(A, "chord:Reviewer");
    beginNew(A);
    expect(stepItems("")).toMatchObject([
      { kind: "ready", detail: "Claude Code · in Chord · Reviewer" },
      { kind: "change" },
      { kind: "as", detail: "Reviewer", off: false },
    ]);
    expect(stepItems("")[2]).not.toMatchObject({ end: "under a workflow" });
    expect(pickable(row("as")!)).toBe(true);
    start();
    expect(sessions.all[0]).toMatchObject({ agent: "claude-code", workflow: null });
    expect(agentOfRow(sessions.all[0].key, null)?.title).toBe("Reviewer");
    expect(agentPickedIn(A)).toBe("chord:Reviewer");
  });

  it("ignores a project's own workflow too, and starts the line alone", () => {
    adoptWorkflows({ list: [quick(), defaultWorkflow()], default: null, overrides: { [A]: "Build and review" } });
    expect(defaultsFor(A).map((step) => step.kind)).not.toContain("workflow");
    beginNew(A);
    expect(row("as")).toMatchObject({ off: false });
    start();
    expect(sessions.all[0]).toMatchObject({ project: A, workflow: null });
  });

  it("is as before with agents off, keeping the agent last picked", () => {
    switches.agents = false;
    pickAgentIn(A, "chord:Reviewer");
    beginNew(A);
    expect(stepItems("").map((item) => item.kind)).toEqual(["ready", "change"]);
    expect(stepItems("reviewer")).toEqual([]);
    start();
    expect(agentOfRow(sessions.all[0].key, null)).toBeNull();
    expect(agentPickedIn(A)).toBe("chord:Reviewer");
  });
});

const WAY_WORDS = { terminal: "a terminal", integrated: "Chord" };

describe("the way a new session runs", () => {
  const SHIP = { name: "Ship", members: ["Developer", "Reviewer"], gates: [] } as unknown as (typeof teams.inUse)[number];
  const row = (id: string) => paletteItems().find((item) => item.id === id);
  const line = () => {
    beginNew(A);
    const ready = row("ready");
    return ready?.kind === "ready" ? ready.detail : null;
  };
  const rows = () =>
    paletteItems().map((item) => (item.kind === "choice" ? [item.label, item.detail, item.end] : [item.label]));
  const take = (item: PaletteItem | undefined) => {
    const outcome = pickItem(item!);
    expect(outcome.type).toBe("close");
    if (outcome.type === "close") outcome.then();
    return sessions.all.at(-1)!;
  };
  /** What Enter takes: the row the cursor starts on. */
  const entered = () => row(startingId() ?? paletteItems()[0].id);
  const TERMINAL = "agent:claude-code:terminal";
  const CHORD = "agent:claude-code:integrated";

  beforeEach(() => {
    harnesses.integrable = ["claude-code", "codex"];
    resetPickedAgents();
    resetTeams();
    agents.installed = { [A]: [] };
    teams.byProject = { [A]: [SHIP] };
  });

  afterEach(() => {
    for (const session of sessions.all) forgetAgentRow(session.key);
    resetSessionKinds();
    resetTeams();
    agents.installed = {};
  });

  it("is on the line, and Change opens on it, with the two next to each other", () => {
    expect(line()).toBe("Claude Code · in a terminal");
    choose("Change");
    expect(rows()).toEqual([
      ["Claude Code", "in a terminal, its own interface", "your setting"],
      ["Claude Code", expect.stringMatching(/^in Chord, with agents(, | and )teams/), ""],
    ]);
    expect(startingId()).toBe(TERMINAL);
    setKind("claude-code", "integrated");
    expect(line()).toBe("Claude Code · in Chord");
    choose("Change");
    expect(paletteItems().map((item) => item.id)).toEqual([TERMINAL, CHORD]);
    expect(rows().map((each) => each[2])).toEqual(["", "your setting"]);
    expect(startingId()).toBe(CHORD);
    expect(take(entered())).toMatchObject({ kind: "integrated", ownWay: false });
  });

  it("is kept for the project once picked, and Change opens on it from then on", () => {
    line();
    choose("Change");
    expect(take(row(CHORD))).toMatchObject({ kind: "integrated", workflow: null });
    expect(line()).toBe("Claude Code · in Chord");
    choose("Change");
    expect(rows().map((each) => each[2])).toEqual(["", "last picked"]);
    expect(startingId()).toBe(CHORD);
    beginNew(B);
    expect(row("ready")).toMatchObject({ detail: "Claude Code · in a terminal" });
    beginNew(A);
    expect(take(row("ready")).kind).toBe("integrated");
  });

  it("is under the cursor after the account, and after stepping back", () => {
    accounts.list = { Work: { "claude-code": "~/.claude-work" } };
    setKind("claude-code", "integrated");
    expect(line()).toBe("Default account · Claude Code · in Chord · Default login");
    choose("Change");
    expect(startsNow(row("account:Work")!)).toBe(false);
    choose("Work");
    expect(startingId()).toBe(CHORD);
    expect(startsNow(row(CHORD)!)).toBe(true);
    stepBack();
    expect(nextStep(palette.steps)).toBe("account");
    choose("Default");
    expect(startingId()).toBe(CHORD);
    stepBack();
    stepBack();
    expect(palette.ready).toBe(true);
    choose("Change");
    choose("Default");
    expect(startingId()).toBe(CHORD);
  });

  it("is the harness's own among several, one of which runs only in a terminal", () => {
    harnesses.installed = ["claude-code", "codex", "antigravity"];
    sessions.preferred[A] = "codex";
    pickWay(A, "codex", "integrated");
    expect(line()).toBe("Codex · in Chord");
    choose("Change");
    expect(paletteItems().map((item) => item.id)).toEqual([
      TERMINAL,
      CHORD,
      "agent:codex:terminal",
      "agent:codex:integrated",
      "agent:antigravity:terminal",
    ]);
    expect(rows().map((each) => each[2])).toEqual(["", "", "", "last picked", ""]);
    expect(startingId()).toBe("agent:codex:integrated");
  });

  it("is found by its words, and typing the harness's name keeps the way it runs", () => {
    setKind("claude-code", "integrated");
    line();
    setQuery("term");
    expect(paletteItems().map((item) => item.id)).toEqual([TERMINAL]);
    setQuery("chord");
    expect(paletteItems().map((item) => item.id)).toEqual([CHORD]);
    setQuery("claude");
    expect(paletteItems().slice(0, 2)).toMatchObject([
      { id: TERMINAL, group: "How it runs" },
      { id: CHORD, group: "How it runs" },
    ]);
    expect(startingId()).toBe(CHORD);
    setQuery("");
    choose("Change");
    setQuery("claude");
    expect(startingId()).toBe(CHORD);
  });

  it("keeps another harness's own way when its name is typed", () => {
    harnesses.installed = ["claude-code", "codex"];
    setKind("codex", "integrated");
    line();
    setQuery("codex");
    expect(startingId()).toBe("agent:codex:integrated");
  });

  describe("with the second harness in use", () => {
    const CODEX = { terminal: "agent:codex:terminal", integrated: "agent:codex:integrated" };

    for (const way of ["terminal", "integrated"] as const)
      for (const where of ["on the line", "under Change"])
        it(`stays on it as a way or its name is typed ${where}, ${WAY_WORDS[way]} in use`, async () => {
          harnesses.installed = ["claude-code", "codex"];
          setKind("claude-code", way);
          setKind("codex", way);
          sessions.preferred[A] = "codex";
          line();
          if (where === "under Change") choose("Change");
          const typed = (query: string) => {
            setQuery(query);
            return startingId();
          };
          expect(typed("term")).toBe(CODEX.terminal);
          expect(typed("chord")).toBe(CODEX.integrated);
          expect(typed("cod")).toBe(CODEX[way]);
          expect(typed("in")).toBe(CODEX[way]);
          // Another's name that the text begins takes the cursor.
          expect(typed("cla")).toBe(way === "terminal" ? TERMINAL : CHORD);
          setQuery("term");
          pickItem(entered()!);
          await heard();
          expect(sessions.all.at(-1)).toMatchObject({ agent: "codex", kind: "terminal" });
          expect(line()).toBe("Codex · in a terminal");
        });

    it("gives way under Change to a harness whose name the text begins", () => {
      harnesses.installed = ["claude-code", "codex"];
      line();
      choose("Change");
      setQuery("cod");
      expect(startingId()).toBe(CODEX.terminal);
      setQuery("ode");
      expect(startingId()).toBe(TERMINAL);
    });
  });

  it("goes back to the setting's once the setting is switched, and back again", () => {
    line();
    choose("Change");
    take(row(CHORD));
    setKind("claude-code", "integrated");
    setKind("claude-code", "terminal");
    expect(wayPickedIn(A, "claude-code")).toBeNull();
    expect(line()).toBe("Claude Code · in a terminal");
  });

  it("forgets the agent when a terminal is picked, and when the setting becomes one", () => {
    setKind("claude-code", "integrated");
    pickAgentIn(A, "chord:Reviewer");
    line();
    choose("Change");
    expect(take(row(TERMINAL))).toMatchObject({ kind: "terminal", ownWay: true });
    expect(agentPickedIn(A)).toBeNull();
    line();
    choose("Change");
    take(row(CHORD));
    expect(line()).toBe("Claude Code · in Chord");
    pickAgentIn(A, "chord:Reviewer");
    setKind("claude-code", "terminal");
    expect(agentPickedIn(A)).toBeNull();
  });

  it("is in Chord this once for an agent or a team picked from a terminal's line", () => {
    line();
    expect(row("as")).toMatchObject({ detail: "No agent", end: "", off: false });
    choose("As");
    expect(startingId()).toBe("as:");
    expect(row("as:")).not.toMatchObject({ once: true });
    expect(row("as:team:Ship")).toMatchObject({ once: true });
    const reviewer = take(row("as:agent:chord:Reviewer"));
    expect(reviewer).toMatchObject({ kind: "integrated", ownWay: true });
    expect(agentOfRow(reviewer.key, null)?.title).toBe("Reviewer");
    expect(agentPickedIn(A)).toBeNull();
    expect(line()).toBe("Claude Code · in a terminal");
    setQuery("team");
    expect(stepItems("team")).toMatchObject([{ id: "as:team:Ship", group: "Leading which team", once: true }]);
    expect(take(entered())).toMatchObject({ kind: "integrated", team: "Ship" });
    line();
    choose("As");
    expect(stepItems("team")).toMatchObject([{ id: "as:team:Ship", group: "Teams" }]);
    expect(line()).toBe("Claude Code · in a terminal");
    choose("As");
    expect(take(row("as:")).kind).toBe("terminal");
  });

  it("leaves no way and no agent to choose on a harness that runs only in a terminal", () => {
    harnesses.integrable = [];
    line();
    expect(row("change")).toBeUndefined();
    expect(row("as")).toMatchObject({ off: true, end: "Claude Code runs only in a terminal" });
    expect(pickable(row("as")!)).toBe(false);
    expect(wayToStart(A, "claude-code")).toBe("terminal");
  });

  it("offers the command for the other way than the line's, for one session alone", () => {
    activate(A);
    pickWay(A, "claude-code", "integrated");
    const command = commandItems("").find((item) => item.id === "command:newOther");
    expect(command?.label).toBe("New session in a terminal in one");
  });
});

describe("a harness the window knows by its description alone", () => {
  it("is asked a profile only where the harness says it has profiles", async () => {
    const plain = describeMadeUp("plain");
    const profiled = describeMadeUp("profiled", { hasProfiles: true });
    harnesses.installed = ["claude-code", "codex", plain, profiled];
    listed.profiles = [{ name: "fast", model: "gpt-6.1-terra", effort: "low", provider: null }];
    await readProfiles(A, null, profiled);
    const project = { kind: "project", path: A } as const;
    const personal = { kind: "account", account: null } as const;
    expect(nextStep([project, personal, { kind: "agent", agent: plain, way: "terminal" }])).toBeNull();
    expect(nextStep([project, personal, { kind: "agent", agent: profiled, way: "terminal" }])).toBe("profile");
  });
});
