import { listMachines } from "../../tests/e2e/machineFixtures";
import type { Film } from "./capture";
import { open, name, send, say } from "./world";

export async function transfer(
  f: Film,
  folder: string,
  title: string,
  reply: string,
  other: string,
  platform: string,
) {
  const p = f.page,
    host = "chord://m-studio",
    there = host + folder;
  const identity = { remote: "example.invalid/demo/" + folder.split("/").pop() };
  const now = new Date(2027, 0, 1, 9, 41).getTime();
  const machine = {
    device: "d-studio",
    machine: "m-studio",
    name: "Studio",
    platform,
    state: "online",
    choosable: true,
    chordVersion: "1.0.0",
    lastSeen: now / 1000,
  };
  await open(
    f,
    {},
    {
      open: [folder],
      keepIntegrated: true,
      keepWorkspace: true,
      projectIdentities: { [folder]: { identity }, [there]: { identity } },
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
        login: "demo",
        keys: "held",
        sync: { state: "running" },
        lastSynced: now,
        machineName: "Laptop",
      }),
    now,
  );
  const row = {
    project: "p-" + folder.split("/").pop(),
    harness: "claude-code",
    harnessAccount: null,
    started: now - 3600000,
    lastTurn: now,
    machineId: "m-studio",
    machine: "Studio",
    turn: "idle",
  };
  await listMachines(p, [{ ...row, token: "other", title: other }], identity, folder.split("/").pop()!);

  await send(f, title);
  await name(f, "int-1", title);
  await say(f, reply);
  await f.agent('f.endTurn("int-1")');
  await p.evaluate(
    ({ title, there, now, row, reply, host, folder }) => {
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
      window.__takeIn = { [host]: { project: folder } };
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
        outcome: { outcome: "continued", checkout: folder, worktree: false, branch: "main", kept: null },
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
    { title, there, now, row, reply, host, folder },
  );
  await f.id("hosting-later").click();
}
