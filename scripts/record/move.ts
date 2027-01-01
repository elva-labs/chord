import { listMachines } from "../../tests/e2e/machineFixtures";
import { scene } from "./capture";
import { open, name, send, say, prompt, harbor, title } from "./world";

scene("move-to-another-computer", async (f) => {
  const p = f.page,
    host = "chord://m-studio",
    there = host + harbor;
  const identity = { remote: "github.com/ada/harbor" };
  const now = new Date(2027, 0, 1, 9, 41).getTime();
  const machine = {
    device: "d-studio",
    machine: "m-studio",
    name: "Studio",
    platform: "macos",
    state: "online",
    choosable: true,
    chordVersion: "1.0.0",
    lastSeen: now / 1000,
  };
  await open(
    f,
    {},
    {
      open: [harbor],
      keepIntegrated: true,
      keepWorkspace: true,
      projectIdentities: { [harbor]: { identity }, [there]: { identity } },
    },
    () =>
      p.addInitScript((machine) => {
        localStorage.setItem(
          "fake.relay",
          JSON.stringify({ relay: { state: "connected" }, machines: [machine] }),
        );
        window.__heldRows = [];
      }, machine),
  );
  await p.evaluate(
    (now) =>
      window.__setAccountOverview({
        signedIn: true,
        login: "ada",
        keys: "held",
        sync: { state: "running" },
        lastSynced: now,
        machineName: "Laptop",
      }),
    now,
  );
  const row = {
    project: "p-harbor",
    harness: "claude-code",
    harnessAccount: null,
    started: now - 3600000,
    lastTurn: now,
    machineId: "m-studio",
    machine: "Studio",
    turn: "idle",
  };
  await listMachines(
    p,
    [{ ...row, token: "other", title: "Fix the flaky eviction test" }],
    identity,
    "harbor",
  );
  const reply = "I renamed the cache on Laptop. Three files are still uncommitted.";
  await send(f, title);
  await name(f);
  await say(f, reply);
  await f.agent('f.endTurn("int-1")');
  await p.evaluate(
    ({ title, there, now, row, reply, host, harbor }) => {
      const a = window.__integrated,
        token = a.calls.find((c) => c.method === "start").options.token;
      a.transcript(
        "conv-there",
        [
          { type: "message", message: "m1", state: "sent", error: null, text: title, images: [] },
          { type: "turnStarted", messages: ["m1"] },
          { type: "text", block: "a", parent: null, text: reply, done: true },
          {
            type: "turnEnded",
            outcome: "done",
            error: null,
            totalCostUsd: null,
            durationMs: 42000,
            usage: null,
          },
        ].map((event, n) => ({ at: now - 60000 + n * 14000, event })),
      );
      window.__takeIn = { [host]: { project: harbor } };
      window.__taking = {
        state: "working",
        late: false,
        progress: {
          token,
          step: "conversation",
          state: "loading",
          count: 3145728,
          total: 11534336,
          remote: null,
        },
      };
      window.__takenIn = {
        state: "ended",
        outcome: { outcome: "continued", checkout: harbor, worktree: false, branch: "main", kept: null },
      };
      window.__goesTo = {
        row: { ...row, title, token },
        held: {
          ...row,
          token,
          project: there,
          title,
          conversation: "conv-there",
          running: false,
          cwd: null,
          starter: null,
          run: null,
          model: null,
          mode: null,
          unread: false,
          terminal: false,
          waits: null,
          effort: null,
          profile: null,
          readsOnly: false,
        },
      };
    },
    { title, there, now, row, reply, host, harbor },
  );
  await f.id("hosting-later").click();
  await f.hold(9);
  await f.focus(300, 192, 1.6);
  await f.click(f.id("session-row").filter({ hasText: title }), "right");
  await f.click(f.id("session-menu-move-to"));
  await f.hold(9);
  await f.click(f.id("session-menu-move-to-d-studio"));
  await f.id("move-text").filter({ visible: true }).waitFor();
  await f.focus(496, 447, 1.58, 20);
  await f.hold(9);
  await p.evaluate(() => (window.__taking = null));
  await f.id("moved-here").filter({ visible: true }).waitFor();
  await f.hold(7);
  const id = await prompt(f, "Run tests");
  await f.agent(`window.check=f.startTool("${id}","Bash",{command:"cargo test"},{kind:"command"})`);
  await p.clock.runFor(8000);
  await f.hold(9);
  await p.clock.runFor(28000);
  await f.agent(`f.finishTool("${id}",window.check,"41 passed")`);
  await say(f, "All 41 tests passed on Studio with your local changes.", id);
  await f.agent(`f.endTurn("${id}")`);
});
