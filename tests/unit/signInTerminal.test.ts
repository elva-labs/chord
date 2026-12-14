import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const row = { key: "row-1", agent: "claude-code", account: null as string | null, project: "chord://devbox/home/ada/demo" };
const conversation = { notLoggedIn: true };
const startAgain = vi.fn();
let dir: string | undefined;

vi.mock("$lib/sessions.svelte", () => ({ byKey: (key: string) => (key === row.key ? row : null), activeSession: () => null, shownName: () => "" }));
vi.mock("$lib/integrated.svelte", () => ({ linkOf: () => ({ conversation }), startAgain }));
vi.mock("$lib/accounts.svelte", () => ({ dirFor: () => dir }));
vi.mock("$lib/harness.svelte", () => ({
  harnessProfile: () => ({ signIn: "claude auth login", configVar: "CLAUDE_CONFIG_DIR" }),
}));
vi.mock("$lib/layout.svelte", () => ({
  focusPane: vi.fn(),
  hideTerminal: vi.fn(),
  terminalVisible: () => true,
  toggleTerminal: vi.fn(),
}));

const { openSignInTerminal, signInCommandOf } = await import("$lib/signInTerminal.svelte");
const { close, ended, failed, started, terminals, reset } = await import("$lib/terminals.svelte");

beforeEach(() => {
  dir = undefined;
  row.project = "chord://devbox/home/ada/demo";
  conversation.notLoggedIn = true;
  startAgain.mockClear();
});
afterEach(() => reset());

describe("the terminal a session signs in from", () => {
  it("runs the sign-in for the session's account, in the session's project", () => {
    dir = "~/.claude-work";
    openSignInTerminal(row.key);
    expect(terminals.all).toHaveLength(1);
    expect(terminals.all[0]).toMatchObject({
      project: row.project,
      session: row.key,
      typed: "CLAUDE_CONFIG_DIR=~/.claude-work claude auth login",
    });
  });

  it("gives a directory to the shell whole, whatever it holds", () => {
    dir = "~/my login; it's";
    expect(signInCommandOf(row)).toBe(`CLAUDE_CONFIG_DIR=~/'my login; it'\\''s' claude auth login`);
    dir = "/srv/claude work";
    expect(signInCommandOf(row)).toBe("CLAUDE_CONFIG_DIR='/srv/claude work' claude auth login");
  });

  it("starts the session again once closed, and opens one terminal however often it is asked", async () => {
    openSignInTerminal(row.key);
    openSignInTerminal(row.key);
    expect(terminals.all).toHaveLength(1);
    expect(startAgain).not.toHaveBeenCalled();
    close(terminals.all[0].key);
    await Promise.resolve();
    expect(startAgain).toHaveBeenCalledExactlyOnceWith(row.key);
    openSignInTerminal(row.key);
    expect(terminals.all).toHaveLength(1);
  });

  it("starts the session again once its shell ends badly, and opens a new one in its place", async () => {
    openSignInTerminal(row.key);
    const first = terminals.all[0].key;
    started(first, "pty-1");
    ended({ id: "pty-1", code: 130, clean: false });
    await Promise.resolve();
    expect(startAgain).toHaveBeenCalledExactlyOnceWith(row.key);
    expect(terminals.all.map((shell) => shell.status)).toEqual(["crashed"]);

    openSignInTerminal(row.key);
    expect(terminals.all).toHaveLength(1);
    expect(terminals.all[0].key).not.toBe(first);
    expect(terminals.all[0]).toMatchObject({ status: "starting", typed: "claude auth login" });
    await Promise.resolve();
    expect(startAgain).toHaveBeenCalledOnce();
  });

  it("opens a new shell where the last one never came up", async () => {
    openSignInTerminal(row.key);
    const first = terminals.all[0].key;
    failed(first, "no shell");
    openSignInTerminal(row.key);
    await Promise.resolve();
    expect(terminals.all).toHaveLength(1);
    expect(terminals.all[0].key).not.toBe(first);
    // Nothing ran in the first, so the session waits for the second.
    expect(startAgain).not.toHaveBeenCalled();
    close(terminals.all[0].key);
    await Promise.resolve();
    expect(startAgain).toHaveBeenCalledOnce();
  });

  it("leaves a session that got past the sign-in meanwhile as it is", async () => {
    openSignInTerminal(row.key);
    conversation.notLoggedIn = false;
    close(terminals.all[0].key);
    await Promise.resolve();
    expect(startAgain).not.toHaveBeenCalled();
  });
});
