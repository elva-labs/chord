import { back, current, followHistory, push, resetRoute, route } from "../../src/route.svelte";

let stop: () => void = () => {};

beforeEach(() => {
  resetRoute();
  stop = followHistory();
});

afterEach(() => stop());

const popTo = (depth: number | undefined) =>
  window.dispatchEvent(new PopStateEvent("popstate", { state: depth === undefined ? null : { depth } }));

describe("the back stack", () => {
  it("has the sessions list at its root", () => {
    expect(current()).toEqual({ screen: "sessions" });
  });

  it("pushes a session over the list as an entry of the history", () => {
    const pushed = vi.spyOn(history, "pushState");
    push({ screen: "session", machine: "m", token: "t" });
    expect(current()).toEqual({ screen: "session", machine: "m", token: "t" });
    expect(pushed).toHaveBeenCalledWith({ depth: 1 }, "");
    pushed.mockRestore();
  });

  it("pops to the depth the history went back to", () => {
    push({ screen: "session", machine: "m", token: "t" });
    popTo(0);
    expect(route.stack).toHaveLength(1);
    expect(current().screen).toBe("sessions");
  });

  it("never pops the list, nor pushes on a forward it does not know", () => {
    popTo(undefined);
    expect(route.stack).toHaveLength(1);
    popTo(3);
    expect(route.stack).toHaveLength(1);
  });

  it("goes back through the history, and not past the list", () => {
    const went = vi.spyOn(history, "back").mockImplementation(() => {});
    back();
    expect(went).not.toHaveBeenCalled();
    push({ screen: "session", machine: "m", token: "t" });
    back();
    expect(went).toHaveBeenCalledOnce();
    went.mockRestore();
  });

  it("stops following the history when asked", () => {
    push({ screen: "session", machine: "m", token: "t" });
    stop();
    popTo(0);
    expect(route.stack).toHaveLength(2);
  });
});
