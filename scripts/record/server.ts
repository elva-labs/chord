import { scene } from "./capture";
import { open, name, request, say, harbor } from "./world";

scene("your-server-in-chord", async (f) => {
  const p = f.page;
  const identity = { remote: "github.com/ada/harbor" };
  await open(
    f,
    {},
    {
      open: [harbor],
      keepIntegrated: true,
      keepWorkspace: true,
      projectIdentities: { [harbor]: { identity }, ["chord://Studio" + harbor]: { identity } },
    },
    () =>
      p.addInitScript(() => {
        localStorage.setItem("fake.relay", JSON.stringify({ relay: { state: "connected" }, machines: [] }));
      }),
  );
  const now = await p.evaluate(() => Math.floor(Date.now() / 1000));
  const here = {
    id: "here",
    label: "Laptop",
    platform: "macos",
    version: "1.0.0",
    registered: now,
    lastSeen: now,
    current: true,
    addedBy: null,
  };
  const account = {
    signedIn: true,
    login: "ada",
    keys: "held",
    sync: { state: "running" },
    machineName: "Laptop",
  };
  await p.evaluate(
    ({ here, account }) => {
      window.__setAccountMachines([here]);
      window.__setAccountOverview(account);
    },
    { here, account },
  );
  await f.id("composer-input").fill("Run the eviction tests");
  const command = "chord-remote sign-in";
  await request(f, "terminal", { command });
  await p.waitForFunction(() => window.__written?.length);
  await p.locator("[data-moving]").waitFor({ state: "detached" });
  const echo = (words: string) =>
    p.evaluate((words) => window.__outputs[window.__written[0][0]](new TextEncoder().encode(words)), words);
  await echo("\r\x1b[2Kada@Studio:~$ " + command);
  await f.focus(347, 455, 1.46, 1);
  await f.hold(3);
  f.key = "↵";
  await p.keyboard.press("Enter");
  // Skip the browser sign-in and account confirmation. This is the pairing prompt.
  await echo(
    "\r\nTo let this machine into the account, type this code in Chord on a computer\r\nthat is signed in to it:\r\n    482913\r\nThe code works for ten minutes. Waiting for it to be typed...\r\n",
  );
  await f.hold(6);
  f.key = "";
  await f.hold(12);
  await p.evaluate(() => window.__openSettings());
  await f.id("settings-tab-machines").click();
  await f.id("add-server").click();
  await p.evaluate(
    ({ account, now }) =>
      window.__setAccountOverview({
        ...account,
        requests: [{ pairing: "p1", platform: "linux", version: "1.0.0", created: now, expires: now + 600 }],
      }),
    { account, now },
  );
  const code = f.id("request-row-code");
  await code.waitFor();
  await f.focus(623, 339, 1.49);
  await f.click(code);
  await f.type("482913");
  await f.hold(2);
  await f.click(f.id("request-row-approve"));
  await f.id("answer-row").waitFor();
  await f.hold(2);
  const machine = {
    name: "Studio",
    state: "online",
    machine: "Studio",
    device: "Studio",
    projects: [{ path: harbor, name: "harbor", identity, inactive: false }],
    platform: "linux",
    lastSeen: now,
    rows: [],
    choosable: true,
    chordVersion: "1.0.0",
  };
  await p.evaluate(
    ({ account, here, machine }) => {
      window.__setAccountMachines([
        here,
        { ...here, id: "Studio", label: "Studio", platform: "linux", current: false },
      ]);
      window.__setAccountOverview({
        ...account,
        answers: [{ pairing: "p1", state: "joined", label: "Studio", suggestNewKey: false }],
      });
      window.__heldProjects = { "chord://Studio": machine.projects };
      window.__setRelay({ relay: { state: "connected" }, machines: [machine] });
      window.__setMachineLists([machine]);
    },
    { account, here, machine },
  );
  await f.id("machine-row").waitFor();
  await f.hold(12);
  await p.keyboard.press("Escape");
  await p.keyboard.press("ControlOrMeta+j");
  await f.focus(499, 194, 1.48);
  await f.click(f.id("start-machine"));
  await f.click(f.id("start-on-Studio"));
  await f.id("start-machine").filter({ hasText: "Studio" }).waitFor();
  await f.hold(5);
  const field = f.id("composer-input").filter({ visible: true });
  await field.focus();
  await f.hold(2);
  await field.press("Enter");
  await f.id("elsewhere-machine").filter({ hasText: "Studio" }).waitFor();
  const id = await p.evaluate(() => window.__integrated.calls.findLast((c) => c.method === "send").id);
  await f.agent('f.startTurn("' + id + '")');
  await p.clock.runFor(25000);
  await name(f, id, "Fix the flaky eviction test");
  await say(f, "I’ll run the eviction tests on Studio.", id);
  await f.id("machine-chip").filter({ hasText: "All" }).click();
  await f.id("session-row").filter({ hasText: "Studio" }).waitFor();
  await f.focus(232, 150, 1.86);
  await f.hold(4);
});
