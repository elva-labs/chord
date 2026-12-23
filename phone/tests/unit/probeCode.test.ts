import source from "../../src-tauri/src/probe_code.js?raw";

/** Runs the probe a debug build has, over an app that answers as told. */
function probe(answers: Record<string, () => unknown>) {
  const invoke = vi.fn(async (command: string, _args?: unknown) => answers[command]());
  Object.defineProperty(window, "__TAURI_INTERNALS__", { configurable: true, value: { invoke } });
  const enter = new Function(`return (${source})`)() as (code: string) => Promise<void>;
  return { invoke, done: enter("HX4F9KQ2") };
}

const said = () => document.querySelector("#probe-code")?.textContent;

afterEach(() => {
  Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
  document.querySelector("#probe-code")?.remove();
});

describe("the probe of a pairing code", () => {
  it("enters the code once the pairing has started, and shows why it was refused", async () => {
    const states = ["starting", "no-service"];
    const { invoke, done } = probe({
      pairing: () => ({ state: states.shift() }),
      pair_code: () => Promise.reject({ message: "This build of Chord talks to no account." }),
    });
    await done;
    expect(invoke.mock.calls).toEqual([["pairing"], ["pairing"], ["pair_code", { code: "HX4F9KQ2" }]]);
    expect(said()).toBe("Refused: This build of Chord talks to no account.");
  });

  it("shows a code that was taken", async () => {
    await probe({ pairing: () => ({ state: "unpaired" }), pair_code: () => ({ state: "joined" }) }).done;
    expect(said()).toBe("Taken: joined");
  });

  it("shows one answer when it runs again", async () => {
    const answers = { pairing: () => ({ state: "unpaired" }), pair_code: () => ({ state: "joined" }) };
    await probe(answers).done;
    await probe(answers).done;
    expect(document.querySelectorAll("#probe-code")).toHaveLength(1);
  });
});
