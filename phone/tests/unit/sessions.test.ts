import {
  awayOf,
  dotOf,
  drawn,
  followSessions,
  following,
  foldProjects,
  summaryOf,
  switchList,
  GREEN_FOR,
  lastSeenLine,
  loadView,
  needsWords,
  needsYou,
  putAway,
  relayLine,
  resetSessions,
  setGroup,
  setOrder,
  take,
  timeWords,
  view,
} from "../../src/sessions.svelte";
import type { SessionsList } from "../../src/phone";
import { LAB, machine, mockupList, NOW, NUC, session, STUDIO } from "../lists";
import { fakePhone } from "./fakePhone";

const MINUTE = 60_000;
const DAY = 86_400_000;

const shown = (over: Partial<Parameters<typeof drawn>[1]> = {}) => ({
  group: "needs" as const,
  order: "used" as const,
  machine: null,
  query: "",
  putAway: {},
  ...over,
});

const tokens = (sessions: { token: string }[]) => sessions.map((session) => session.token);

afterEach(() => {
  resetSessions();
  localStorage.clear();
});

describe("a row", () => {
  it("draws the desktop's dots", () => {
    expect(dotOf(session("a", "", { waits: "question", unread: true }), NOW)).toBe("permission");
    expect(dotOf(session("a", "", { unread: true }), NOW)).toBe("unread");
    expect(dotOf(session("a", "", { running: true }), NOW)).toBe("live working");
    expect(dotOf(session("a", ""), NOW)).toBe("live");
    expect(dotOf(session("a", "", { lastTurn: NOW - GREEN_FOR - MINUTE }), NOW)).toBe("stale");
    expect(dotOf(session("a", "", { live: false }), NOW)).toBe("");
    expect(dotOf(session("a", "", { held: false }), NOW)).toBe("away");
    expect(dotOf(session("a", "", { held: false, running: true }), NOW)).toBe("away working");
  });

  it("says how long ago, or now while a turn runs", () => {
    expect(timeWords(session("a", "", { running: true, lastTurn: NOW - DAY }), NOW)).toBe("now");
    expect(timeWords(session("a", "", { lastTurn: NOW - 20_000 }), NOW)).toBe("now");
    expect(timeWords(session("a", "", { lastTurn: NOW - 14 * MINUTE }), NOW)).toBe("14m");
    expect(timeWords(session("a", "", { lastTurn: NOW - 3 * 60 * MINUTE }), NOW)).toBe("3h");
    expect(timeWords(session("a", "", { lastTurn: NOW - 2 * DAY }), NOW)).toBe("2d");
    expect(timeWords(session("a", "", { lastTurn: null, started: NOW - 5 * MINUTE }), NOW)).toBe("5m");
    expect(timeWords(session("a", "", { lastTurn: null, started: null }), NOW)).toBe("");
  });

  it("marks an unfamiliar request like a question without naming the kind", () => {
    const pending = session("a", "", { waits: "unknown", unread: true });
    expect(dotOf(pending, NOW)).toBe("permission");
    expect(needsWords(pending)).toBe("Needs you");
  });

  it("shows why an idle session cannot start without making it a question", () => {
    const row = session("idle", "Checkout", { live: false, waitsFor: "A conversation could not be read." });
    expect(needsWords(row)).toBe(row.waitsFor);
    expect(dotOf(row, NOW)).toBe("");
  });

  it("says what a session that needs you waits on", () => {
    expect(needsWords(session("a", "", { waits: "permission" }))).toBe("Wants your permission");
    expect(needsWords(session("a", "", { waits: "question", unread: true }))).toBe("Has a question");
    expect(needsWords(session("a", "", { waits: "permission", waitsFor: "Wants to run ls" }))).toBe("Wants to run ls");
    expect(needsWords(session("a", "", { waits: "question", waitsFor: "Go on?", unread: true }))).toBe("Go on?");
    expect(needsWords(session("a", "", { unread: true }))).toBe("Finished");
    expect(needsWords(session("a", ""))).toBeNull();
    const failed = session("failed", "", { waits: null, waitsFor: "Agent missing" });
    expect(needsWords(failed)).toBe("Agent missing");
    expect(needsYou(failed)).toBe(false);
  });
});

describe("a machine away", () => {
  const seen = Math.floor((NOW - 30 * MINUTE) / 1000);

  it("says it is asleep or offline with when it was last seen, and can be put away", () => {
    const asleep = awayOf(machine(NUC, "nuc", { state: "asleep", lastSeen: seen }), NOW);
    expect(asleep?.text).toMatch(/^nuc is asleep\./);
    expect(asleep?.seen).toMatch(/^Last seen \d/);
    expect(asleep).toMatchObject({ tryNow: true, closable: true });
    expect(awayOf(machine(NUC, "nuc", { state: "offline", lastSeen: seen }), NOW)?.text).toMatch(/^nuc is offline\./);
  });

  it("says how to open a machine closed to others, and what to update on one too old", () => {
    const closed = awayOf(machine(NUC, "nuc", { state: "closed" }), NOW);
    expect(closed?.text).toContain("Use this machine from my others");
    expect(closed).toMatchObject({ seen: null, closable: false });
    expect(awayOf(machine(NUC, "nuc", { follows: "update" }), NOW)?.text).toMatch(/^Chord on nuc is too old/);
    expect(awayOf(machine(NUC, "nuc", { state: "app_update" }), NOW)?.text).toMatch(/^This app is too old/);
  });

  it("names a machine whose name does not open as another machine", () => {
    expect(awayOf(machine(NUC, "", { name: null, state: "asleep" }), NOW)?.text).toMatch(/^Another machine is asleep/);
  });

  it("says nothing of a machine online", () => {
    expect(awayOf(machine(STUDIO, "studio"), NOW)).toBeNull();
  });

  it("says when it was last seen: a time today, else how long ago", () => {
    expect(lastSeenLine(0, NOW)).toBeNull();
    expect(lastSeenLine(Math.floor((NOW - DAY) / 1000), NOW)).toBe("Last seen yesterday");
    expect(lastSeenLine(Math.floor((NOW - 4 * DAY) / 1000), NOW)).toBe("Last seen 4 days ago");
  });
});

describe("the relay's line", () => {
  const at = (state: string) => relayLine({ ...mockupList(), relay: { state } as SessionsList["relay"] });

  it("is there only while the relay is not connected", () => {
    expect(at("connected")).toBeNull();
    expect(at("signed_out")?.text).toMatch(/^Reaching/);
    expect(at("connecting")).toEqual({ text: expect.stringMatching(/^Reaching/), tryNow: false });
    expect(at("waiting")).toEqual({ text: expect.stringMatching(/^Can't reach/), tryNow: true });
    expect(at("upgrade")?.tryNow).toBe(false);
    expect(at("blocked")?.text).toMatch(/is off for now/);
  });
});

describe("the list as drawn", () => {
  it("pins a read question at rest until the host settles it", () => {
    const list = mockupList();
    const row = session("region", "Choose a region", { running: false, unread: false, waits: "question", waitsFor: "East or west?" });
    list.sessions = [row];
    expect(tokens(drawn(list, shown(), NOW).needs)).toEqual(["region"]);
    expect(needsWords(row)).toBe("East or west?");
    row.waits = null;
    expect(drawn(list, shown(), NOW).needs).toEqual([]);
  });

  it("pins what needs you on top and groups the rest by project, most recent first", () => {
    const list = drawn(mockupList(), shown(), NOW);
    expect(tokens(list.needs)).toEqual(["relay", "flaky"]);
    expect(list.projects.map((group) => group.name)).toEqual(["chord", "demo", "garden"]);
    expect(tokens(list.projects[0].sessions)).toEqual(["pairing", "review", "notes", "term"]);
    expect(list.inactive.map((group) => group.name).sort()).toEqual(["atlas", "beacon", "cartography"]);
    expect(list.relay).toBeNull();
  });

  it("draws a machine asleep dimmed, with its card under its project", () => {
    const garden = drawn(mockupList(), shown(), NOW).projects.find((group) => group.name === "garden");
    expect(garden).toMatchObject({ dim: true, away: { device: NUC, closable: true } });
    const chord = drawn(mockupList(), shown(), NOW).projects[0];
    expect(chord).toMatchObject({ dim: false, away: null });
  });

  it("keeps asking rows in their project when grouped by project only", () => {
    const list = drawn(mockupList(), shown({ group: "project" }), NOW);
    expect(list.needs).toEqual([]);
    expect(tokens(list.projects[0].sessions)).toEqual(["pairing", "relay", "flaky", "review", "notes", "term"]);
  });

  it("orders the projects by name", () => {
    const list = drawn(mockupList(), shown({ order: "name" }), NOW);
    expect(list.projects.map((group) => group.name)).toEqual(["chord", "demo", "garden"].sort());
    expect(list.inactive.map((group) => group.name)).toEqual(["atlas", "beacon", "cartography"]);
  });

  it("shows one machine's sessions for its chip", () => {
    const list = drawn(mockupList(), shown({ machine: LAB }), NOW);
    expect(list.needs).toEqual([]);
    expect(list.projects.map((group) => group.name)).toEqual(["demo"]);
  });

  it("narrows to the sessions and projects whose names hold the search", () => {
    expect(tokens(drawn(mockupList(), shown({ query: "FLAKY" }), NOW).needs)).toEqual(["flaky"]);
    const demo = drawn(mockupList(), shown({ query: "demo" }), NOW);
    expect(demo.projects.flatMap((group) => tokens(group.sessions))).toEqual(["suite", "fixtures"]);
  });

  it("leaves out a card put away while the machine was last seen as it is", () => {
    const list = mockupList();
    const nuc = list.machines.find((candidate) => candidate.device === NUC)!;
    const away = drawn(list, shown({ putAway: { [NUC]: nuc.lastSeen } }), NOW);
    expect(away.projects.find((group) => group.name === "garden")?.away).toBeNull();
    const seenSince = drawn(list, shown({ putAway: { [NUC]: nuc.lastSeen - 60 } }), NOW);
    expect(seenSince.projects.find((group) => group.name === "garden")?.away).not.toBeNull();
  });

  it("puts the card of a machine away with no projects under its name", () => {
    const list = mockupList();
    list.machines.push(machine("0404040404040404", "attic", { state: "closed", follows: "away" }));
    const attic = drawn(list, shown(), NOW).projects.find((group) => group.name === "attic");
    expect(attic).toMatchObject({ sessions: [], dim: true, away: { closable: false } });
    expect(drawn(list, shown({ query: "x" }), NOW).projects.some((group) => group.name === "attic")).toBe(false);
  });

  it("says once at the top that the relay is not reached, in place of every machine's card", () => {
    const list = { ...mockupList(), relay: { state: "waiting" } as SessionsList["relay"] };
    const drawnList = drawn(list, shown(), NOW);
    expect(drawnList.relay?.tryNow).toBe(true);
    expect([...drawnList.projects, ...drawnList.inactive].every((group) => group.away === null)).toBe(true);
  });

  it("keeps a project with a turn running out of Inactive however old its rows", () => {
    const list: SessionsList = {
      inAccount: true,
      relay: { state: "connected" },
      machines: [machine(STUDIO, "studio")],
      sessions: [session("a", "Long run", { running: true, started: NOW - 40 * DAY, lastTurn: NOW - 40 * DAY })],
    };
    expect(drawn(list, shown(), NOW).inactive).toEqual([]);
  });
});

describe("the view", () => {
  it("keeps the grouping and ordering across starts", () => {
    setGroup("project");
    setOrder("name");
    resetSessions();
    loadView();
    expect(view).toMatchObject({ group: "project", order: "name" });
  });

  it("passes over what it does not know", () => {
    localStorage.setItem("chord-phone-sessions-view", JSON.stringify({ group: "machine", order: 3 }));
    localStorage.setItem("chord-phone-put-away", "[1]");
    loadView();
    expect(view).toMatchObject({ group: "needs", order: "used", putAway: {} });
    localStorage.setItem("chord-phone-put-away", "{not json");
    loadView();
    expect(view.putAway).toEqual({});
  });

  it("keeps a card put away until its machine is seen online", () => {
    take(mockupList());
    const nuc = following.list!.machines.find((candidate) => candidate.device === NUC)!;
    putAway(awayOf(nuc, NOW)!);
    expect(view.putAway).toEqual({ [NUC]: nuc.lastSeen });
    view.putAway = {};
    loadView();
    expect(view.putAway).toEqual({ [NUC]: nuc.lastSeen });

    const back = mockupList();
    back.machines = back.machines.map((candidate) =>
      candidate.device === NUC ? { ...candidate, state: "online", follows: "held" } : candidate,
    );
    take(back);
    expect(view.putAway).toEqual({});
    loadView();
    expect(view.putAway).toEqual({});
  });

  it("puts away no card that only says the machine is asleep or offline", () => {
    take(mockupList());
    putAway(awayOf(machine(NUC, "nuc", { state: "closed" }), NOW)!);
    expect(view.putAway).toEqual({});
  });

  it("shows all machines again when the one chosen leaves the account", () => {
    view.machine = LAB;
    take(mockupList());
    expect(view.machine).toBe(LAB);
    const without = mockupList();
    without.machines = without.machines.filter((candidate) => candidate.device !== LAB);
    take(without);
    expect(view.machine).toBeNull();
  });
});

describe("followSessions", () => {
  it("takes the list as it stands and each one after, until stopped", async () => {
    const fake = fakePhone();
    fake.setSessions(mockupList());
    const stop = await followSessions(fake.phone);
    expect(following.list?.sessions).toHaveLength(mockupList().sessions.length);

    const fewer = { ...mockupList(), sessions: [session("only", "Only one")] };
    fake.setSessions(fewer);
    expect(tokens(following.list!.sessions)).toEqual(["only"]);

    stop();
    fake.setSessions(mockupList());
    expect(tokens(following.list!.sessions)).toEqual(["only"]);
  });

  it("keeps a list the event brought while the app was asked", async () => {
    const fake = fakePhone();
    fake.setSessions(mockupList());
    vi.mocked(fake.phone.sessions).mockImplementationOnce(async () => {
      const snapshot = mockupList();
      fake.setSessions({ ...mockupList(), sessions: [session("newer", "Newer")] });
      return snapshot;
    });
    await followSessions(fake.phone);
    expect(tokens(following.list!.sessions)).toEqual(["newer"]);
  });

  it("waits for the event when the app cannot say yet", async () => {
    const fake = fakePhone();
    vi.mocked(fake.phone.sessions).mockRejectedValueOnce(new Error("not yet"));
    await followSessions(fake.phone);
    expect(following.list).toBeNull();
    fake.setSessions(mockupList());
    expect(following.list).not.toBeNull();
  });
});

it("looks for an unheard machine before showing it offline", () => {
  expect(awayOf(machine(STUDIO, "Studio", { follows: "connecting" }), NOW)).toMatchObject({ text: "Studio is online but isn’t answering.", quiet: true, tryNow: true });
  expect(awayOf(machine(STUDIO, "Studio", { state: "looking" }), NOW)?.text).toContain("Looking for");
  expect(awayOf(machine(STUDIO, "Studio", { state: "offline" }), NOW)?.text).toContain("is offline");
});

describe("sub-session trees", () => {
  it("keeps a terminal with unknown activity open outside Done", async () => {
    const { startedWords, currentChild, sessionForest } = await import("../../src/sessions.svelte");
    const child = session("kid", "Review", { starter: "parent", terminal: true, live: true, running: null });
    expect(startedWords([child])).toBe("1 open");
    expect(currentChild(sessionForest([child])[0])).toBe(true);
  });
  it("counts an open child at rest as done", async () => {
    const { startedWords } = await import("../../src/sessions.svelte");
    expect(startedWords([session("kid", "Review", { live: true, running: false })])).toBe("1 done");
  });
  it("folds descendants, retaining every cycle member and orphan", async () => {
    const { sessionForest, startedWords } = await import("../../src/sessions.svelte");
    const rows = [session("a", "Starter"), session("b", "Child", { starter: "a", running: true }), session("c", "Grandchild", { starter: "b" }), session("x", "Cycle", { starter: "y" }), session("y", "Cycle", { starter: "x" }), session("z", "Orphan", { starter: "missing" })];
    const roots = sessionForest(rows);
    expect(tokens(roots.map(n => n.session))).toEqual(["a", "x", "y", "z"]);
    expect(roots[0].children[0].children[0].session.token).toBe("c");
    expect(startedWords([rows[1], { ...rows[2], unread: true }, { ...rows[0], live: false }])).toBe("1 running, 1 needs you, 1 done");
  });
  it("search and machine filters expose children whose starter is filtered out", () => {
    const list = mockupList();
    list.sessions = [session("a", "Starter"), session("b", "Needle", { starter: "a", machine: LAB })];
    const search = drawn(list, shown({ query: "Needle" }), NOW);
    expect(search.projects.flatMap(g => g.trees).map(n => n.session.token)).toEqual(["b"]);
    const machineOnly = drawn(list, shown({ machine: LAB }), NOW);
    expect(machineOnly.projects.flatMap(g => g.trees).map(n => n.session.token)).toEqual(["b"]);
    const both = drawn(list, shown(), NOW);
    expect(both.projects.flatMap(g => g.trees)[0].children[0].session.token).toBe("b");
  });
});

it("pins an asking child once while retaining its starter's count", async () => {
  const { startedWords } = await import("../../src/sessions.svelte");
  const list = mockupList();
  list.sessions = [session("a", "Starter"), session("b", "Question", { starter: "a", waits: "question" }), session("c", "Grandchild", { starter: "b" })];
  const needs = drawn(list, shown(), NOW);
  expect(needs.needsTrees.map(n => n.session.token)).toEqual(["b"]);
  expect(needs.needsTrees[0].children[0].session.token).toBe("c");
  expect(needs.projects.flatMap(g => g.trees)[0].children).toEqual([]);
  expect(startedWords(list.sessions.filter(s => s.starter === "a"))).toBe("1 needs you");
  const projects = drawn(list, shown({ group: "project" }), NOW);
  expect(projects.needsTrees).toEqual([]);
  expect(projects.projects.flatMap(g => g.trees)[0].children[0].session.token).toBe("b");
});


it("search finds a folded child of a listed starter, never a finished orphan", () => {
  const list = mockupList();
  list.sessions = [session("old-child", "Old needle", { starter: "missing", lastTurn: NOW - 30 * DAY, running: false, live: false })];
  expect(drawn(list, shown({ query: "needle" }), NOW).projects).toEqual([]);
  list.sessions.push(session("missing", "Starter"));
  const result = drawn(list, shown({ query: "needle" }), NOW);
  expect(result.inactive).toEqual([]);
  expect(result.projects[0].trees[0].session.token).toBe("old-child");
});

it("keeps live, waiting and unread children of missing starters, and ambiguous main rows", () => {
  const list = mockupList();
  const old = { live: false, lastTurn: NOW - 30 * DAY, starter: "missing" };
  list.sessions = [
    session("done", "Done", old),
    session("running", "Running", { ...old, running: true }),
    session("idle", "Idle", { ...old, live: true }),
    session("ask", "Asks", { ...old, waits: "question" }),
    session("unread", "Unread", { ...old, unread: true }),
    session("main", "Main", { ...old, starter: null }),
  ];
  const group = drawn(list, shown({ group: "project" }), NOW).projects[0];
  expect(group.trees.map(n => n.session.token).sort()).toEqual(["ask", "idle", "running", "unread"]);
  expect(group.earlier.map(n => n.session.token)).toEqual(["main"]);
});

it("reserves quiet places for unread rows and starters with work, even beyond fourteen days", () => {
  const list = mockupList();
  list.sessions = ["a", "b", "c"].map(id => session(id, id, { live: false }));
  expect(drawn(list, shown(), NOW).projects[0].earlier).toEqual([]);
  list.sessions.push(session("d", "Old", { live: false, lastTurn: NOW - 15 * DAY, unread: true }));
  expect(drawn(list, shown(), NOW).projects[0].trees.map(n => n.session.token)).toEqual(["a"]);
  list.sessions.push(session("kid", "Busy", { starter: "c", running: true }));
  const result = drawn(list, shown(), NOW);
  expect(result.projects[0].trees.map(n => n.session.token)).toEqual(["c"]);
  expect(result.projects[0].earlier.map(n => n.session.token)).toEqual(["a", "b"]);
});

it("hides finished outside starts but keeps an unread one and an unknown main session", () => {
  const list = mockupList();
  list.sessions = [
    session("done", "Outside", { starter: "", live: false }),
    session("unread", "Outside", { starter: "", live: false, unread: true }),
    session("main", "Unknown", { starter: undefined, live: false }),
  ];
  const group = drawn(list, shown({ group: "project" }), NOW).projects[0];
  expect(group.trees.map(node => node.session.token).sort()).toEqual(["main", "unread"]);
});

it("summarises children where drawn, skipping pinned rows and Done", () => {
  const list = mockupList();
  list.sessions = [
    session("starter", "Plan", { lastTurn: NOW - 5 * DAY }),
    session("done", "Read", { starter: "starter", live: false }),
    session("child", "Build", { starter: "starter", project: "/other", running: true }),
    session("ask", "Confirm", { starter: "child", waits: "permission", unread: true }),
    session("new", "Review", { starter: "child", unread: true }),
  ];
  const summary = () => summaryOf(drawn(list, view, NOW).projects[0], NOW);
  expect(summary()).toMatchObject({ dot: "working", waiting: 0 });
  setGroup("project");
  expect(summary()).toMatchObject({ dot: "asking", waiting: 2, asking: 1, unread: 1 });
  list.sessions.splice(2);
  expect(summary()).toMatchObject({ dot: "stale", waiting: 0 });
});

it("remembers folds by computer and project and isolates the demo and search", async () => {
  const { enter, leave } = await import("../../src/demo/demo.svelte");
  const list = mockupList();
  list.machines = [machine(STUDIO, "Studio"), machine(LAB, "Lab")];
  list.sessions = [session("a", "One"), session("b", "Two", { machine: LAB })];
  const projects = () => drawn(list, view, NOW).projects;
  const folds = () => projects().map(g => g.folded);
  foldProjects([projects()[0]], true);
  resetSessions();
  loadView();
  expect(folds()).toEqual([true, false]);
  view.query = "chord";
  expect(folds()).toEqual([false, false]);
  foldProjects(projects(), true);
  view.query = "";
  expect(folds()).toEqual([true, false]);
  enter(false);
  try {
    switchList(true);
    expect(folds()).toEqual([false, false]);
    foldProjects(projects(), true);
  } finally {
    leave();
    switchList(false);
  }
  loadView();
  expect(folds()).toEqual([true, false]);
  expect(localStorage.getItem("chord-phone-project-folds")).not.toContain(list.sessions[0].project);
});

it("keeps the away card with the first open project", () => {
  const list = mockupList();
  list.machines = [machine(STUDIO, "Studio", { state: "asleep", follows: "away" })];
  list.sessions = [session("a", "One"), session("b", "Two", { project: "/b" })];
  const projects = () => drawn(list, view, NOW).projects;
  const cards = () => projects().map(g => Boolean(g.away));
  expect(cards()).toEqual([true, false]);
  foldProjects([projects()[0]], true);
  expect(cards()).toEqual([false, true]);
  foldProjects(projects(), true);
  expect(cards()).toEqual([false, false]);
});

it("keeps inactive projects in place as the away card moves", () => {
  const list = mockupList();
  list.machines = [machine(STUDIO, "Studio", { state: "asleep", follows: "away" })];
  list.sessions = [1, 10, 20].map(age => session(String(age), "Row", {
    project: "/" + age, held: false, live: false, lastTurn: NOW - age * DAY, started: NOW - age * DAY,
  }));
  const shown = () => drawn(list, view, NOW);
  foldProjects(shown().projects, true);
  expect(shown().inactive).toHaveLength(2);
  expect(shown().projects[0].away).toBeNull();
  list.sessions.shift();
  const first = shown().projects[0];
  expect(first.away).toBeTruthy();
  foldProjects([first], true);
  expect(shown().projects.map(g => g.key)).toEqual([first.key]);
  expect(shown().inactive).toHaveLength(1);
});

it("bounds stored folds and forgets only departed computers", () => {
  const list = mockupList();
  list.machines = [machine(STUDIO, "Studio", { state: "asleep" })];
  list.sessions = Array.from({length: 520}, (_, i) => session(String(i), "Row", { project: "/" + i }));
  foldProjects(drawn(list, view, NOW).projects, true);
  take(list);
  expect(Object.keys(view.folded)).toHaveLength(512);
  take({...list, machines: [], sessions: []});
  loadView();
  expect(view.folded).toEqual({});
});

it("has no colour for a project at rest with every session in Earlier", () => {
  const list = mockupList();
  list.sessions = [session("moved", "Moved", { earlier: true }), session("old", "Old", { live: false, lastTurn: NOW - 15 * DAY })];
  const dot = () => summaryOf(drawn(list, shown({ group: "project" }), NOW).projects[0], NOW).dot;
  expect(dot()).toBeNull();
  list.sessions[0].running = true;
  expect(dot()).toBe("working");
  list.sessions[0].running = false;
  list.sessions.push(session("kept", "Kept"));
  expect(dot()).toBe("recent");
});

it("reports an away project without live activity", () => {
  const list = mockupList();
  list.machines = [machine(STUDIO, "Studio", { state: "offline", follows: "away" })];
  list.sessions = [session("one", "Build", { held: false, running: true })];
  expect(summaryOf(drawn(list, view, NOW).projects[0], NOW)).toMatchObject({dot:"away", working:0});
});

it("puts what its computer moved into Earlier there, live or not, unless it or one it started needs you", () => {
  const list: SessionsList = {
    ...mockupList(),
    machines: [machine(STUDIO, "studio")],
    sessions: [
      session("kept", "Kept"),
      session("moved", "Moved", { earlier: true }),
      session("ended", "Ended", { earlier: true, live: false }),
      session("asks", "Asks", { earlier: true, waits: "question" }),
      session("starter", "Starter", { earlier: true, live: false }),
      session("child", "Child", { starter: "starter", waits: "question" }),
      session("busy", "Busy", { earlier: true }),
      session("worker", "Worker", { starter: "busy" }),
    ],
  };
  const roots = (rows: { session: { token: string } }[]) => rows.map((row) => row.session.token).sort();
  const [group] = drawn(list, shown({ group: "project" }), NOW).projects;
  expect(roots(group.trees)).toEqual(["asks", "kept", "starter"]);
  expect(roots(group.earlier)).toEqual(["busy", "ended", "moved"]);
  const [found] = drawn(list, shown({ group: "project", query: "moved" }), NOW).projects;
  expect(roots(found.trees)).toEqual(["moved"]);
});

it("puts a project under Inactive where its computer has it, and by its own rule where that does not say", () => {
  const at = (name: string, over: Parameters<typeof session>[2]) =>
    session(name, name, { project: `/work/${name}`, projectName: name, ...over });
  const old = { live: false, lastTurn: NOW - 30 * DAY };
  const list: SessionsList = {
    ...mockupList(),
    machines: [machine(STUDIO, "studio")],
    sessions: [
      at("filed", { inactive: true }),
      at("filed-asks", { inactive: true, waits: "question" }),
      at("never", { ...old, inactive: false }),
      at("silent-old", old),
      at("silent-new", {}),
      at("last-heard-active", { ...old, inactive: false, held: false }),
      at("last-heard-filed", { live: false, inactive: true, held: false }),
    ],
  };
  const names = (groups: { name: string }[]) => groups.map((group) => group.name).sort();
  const split = drawn(list, shown({ group: "project" }), NOW);
  expect(names(split.projects)).toEqual(["filed-asks", "never", "silent-new"]);
  expect(names(split.inactive)).toEqual(["filed", "last-heard-active", "last-heard-filed", "silent-old"]);
  expect(drawn(list, shown({ group: "project", query: "filed" }), NOW).inactive).toEqual([]);
});
