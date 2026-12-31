import { withLoginCore } from "../fakeLogins";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { SecretRequest } from "$lib/core";

const gives: { id: string; cwd: string; value: string | null }[] = [];
const forgets: { cwd: string; session: string; name: string }[] = [];
let refuse: string | null = null;
let names: Record<string, string[]> = {};
/** How the fake core answers a check: with the text, by throwing what is
    given, or never. */
let swap: { throws?: unknown; never?: boolean } = {};
const lines: { name: string; agent: string }[] = [];

vi.mock("$lib/core", () => ({
  core: () => withLoginCore({
    secretGive: async (id: string, cwd: string, value: string | null) => {
      if (refuse !== null) throw new Error(refuse);
      gives.push({ id, cwd, value });
    },
    secretForget: async (cwd: string, session: string, name: string) => {
      forgets.push({ cwd, session, name });
    },
    secretNames: async () => names,
    secretSwap: async (cwd: string, session: string, text: string) => {
      if (swap.throws !== undefined) throw swap.throws;
      if (swap.never === true) await new Promise(() => {});
      return { text: `${cwd} ${session} ${text}`, names: [] };
    },
  }),
}));

const rows: Record<string, { key: string; token: string; project: string; agent: string }> = {
  "tok-1": { key: "k-1", token: "tok-1", project: "/home/ada/dev/demo", agent: "claude-code" },
  "tok-2": { key: "k-2", token: "tok-2", project: "chord://devbox/home/ada/dev/demo", agent: "codex" },
};

vi.mock("$lib/sessions.svelte", () => ({
  byToken: (token: string | null) => (token === null ? null : (rows[token] ?? null)),
}));
vi.mock("$lib/harness.svelte", () => ({
  harnessName: (id: string) => (id === "claude-code" ? "Claude" : "Codex"),
}));
vi.mock("$lib/integrated.svelte", () => ({
  linkOf: () => ({
    conversation: { forgotLine: (name: string, agent: string) => lines.push({ name, agent }) },
  }),
}));

const {
  answerSecret,
  askerName,
  asksFor,
  cancelled,
  changed,
  forgetSecret,
  heldBy,
  readSecretNames,
  swapSecrets,
  remoteOf,
  requested,
  resetSecrets,
  secretWaits,
  secrets,
} = await import("$lib/secrets.svelte");
const { relay, resetRelay } = await import("$lib/relay.svelte");

const ask = (over: Partial<SecretRequest> = {}): SecretRequest => ({
  id: "s-1",
  name: "DB_PASSWORD",
  why: "The staging database password, for the migration job",
  cwd: "/home/ada/dev/demo",
  session: "tok-1",
  ...over,
});

afterEach(() => {
  resetRelay();
  resetSecrets();
  gives.length = 0;
  forgets.length = 0;
  lines.length = 0;
  refuse = null;
  names = {};
  swap = {};
});

describe("the asks", () => {
  it("keeps an ask once, and none with a name no variable could have", () => {
    requested(ask());
    requested(ask());
    requested(ask({ id: "s-2", name: "db password" }));
    expect(secrets.asks.map((each) => each.request.id)).toEqual(["s-1"]);
    expect(secretWaits("tok-1")).toBe(true);
    expect(secretWaits("tok-2")).toBe(false);
    expect(asksFor("tok-1")).toHaveLength(1);
    expect(askerName(secrets.asks[0])).toBe("Claude");
  });

  it("goes when the core cancels it", () => {
    requested(ask());
    cancelled("s-1");
    expect(secrets.asks).toEqual([]);
  });

  it("hands the value to the core once and keeps none of it", async () => {
    requested(ask());
    expect(await answerSecret(secrets.asks[0], "correct-horse-battery")).toBe(true);
    expect(gives).toEqual([{ id: "s-1", cwd: "/home/ada/dev/demo", value: "correct-horse-battery" }]);
    expect(secrets.asks).toEqual([]);
    expect(JSON.stringify(secrets)).not.toContain("correct-horse-battery");
  });

  it("declines with no value", async () => {
    requested(ask());
    await answerSecret(secrets.asks[0], null);
    expect(gives).toEqual([{ id: "s-1", cwd: "/home/ada/dev/demo", value: null }]);
  });

  it("keeps the core's refusal on the ask, never the value", async () => {
    requested(ask());
    refuse = "A secret needs at least four characters.";
    expect(await answerSecret(secrets.asks[0], "abc")).toBe(false);
    expect(secrets.asks[0].error).toBe("A secret needs at least four characters.");
    expect(secrets.asks[0].answering).toBe(false);
    expect(JSON.stringify(secrets)).not.toContain("abc\"");
  });

  it("removes a question answered on another desktop and reports a late answer", async () => {
    const { flash, resetFlash } = await import("$lib/flash.svelte");
    requested(ask());
    refuse = "This ask has ended.";
    expect(await answerSecret(secrets.asks[0], null)).toBe(false);
    expect(secrets.asks).toEqual([]);
    expect(flash.text).toBe(refuse);
    resetFlash();
  });

  it("says which machine a remote ask's value goes to", () => {
    relay.names.devbox = "devbox";
    expect(remoteOf("chord://devbox/home/ada/dev/demo")).toBe("devbox");
    expect(remoteOf("/home/ada/dev/demo")).toBeNull();
  });
});

describe("the names held", () => {
  it("keeps each session's names sorted, and drops a session with none", () => {
    changed({ session: "tok-1", names: ["B", "A", "A"] });
    expect(heldBy("tok-1")).toEqual(["A", "B"]);
    changed({ session: "tok-1", names: [] });
    expect(heldBy("tok-1")).toEqual([]);
    expect("tok-1" in secrets.held).toBe(false);
  });

  it("forgets one by the session's path and token, and puts a line in its thread", async () => {
    changed({ session: "tok-1", names: ["A", "DB_PASSWORD"] });
    await forgetSecret(rows["tok-1"] as never, "DB_PASSWORD");
    expect(forgets).toEqual([{ cwd: "/home/ada/dev/demo", session: "tok-1", name: "DB_PASSWORD" }]);
    expect(heldBy("tok-1")).toEqual(["A"]);
    expect(lines).toEqual([{ name: "DB_PASSWORD", agent: "Claude" }]);
  });

  it("reads a machine's names whole, dropping its sessions it does not name", async () => {
    changed({ session: "tok-1", names: ["A"] });
    changed({ session: "tok-2", names: ["B"] });
    names = {};
    await readSecretNames("chord://devbox/");
    expect(heldBy("tok-2")).toEqual([]);
    expect(heldBy("tok-1")).toEqual(["A"]);
    names = { "tok-2": ["C"] };
    await readSecretNames("chord://devbox/");
    expect(heldBy("tok-2")).toEqual(["C"]);
  });
});

describe("the check of text for held values", () => {
  const session = rows["tok-2"] as never;

  it("asks the core that runs the session, by its path and token", async () => {
    expect(await swapSecrets(session, "hello")).toEqual({
      text: "chord://devbox/home/ada/dev/demo tok-2 hello",
      names: [],
    });
  });

  it("tells a core without the check from one that failed", async () => {
    swap = { throws: "no such method: secret_swap" };
    expect(await swapSecrets(session, "hello")).toBe("unknown");
    swap = { throws: new Error("no such method: secret_swap") };
    expect(await swapSecrets(session, "hello")).toBe("unknown");
    swap = { throws: "not connected" };
    expect(await swapSecrets(session, "hello")).toBe("failed");
    swap = { throws: new Error("the session's machine is not reachable: no such method") };
    expect(await swapSecrets(session, "hello")).toBe("failed");
  });

  it("gives up on a core that does not answer in time", async () => {
    swap = { never: true };
    expect(await swapSecrets(session, "hello", 10)).toBe("failed");
  });
});
