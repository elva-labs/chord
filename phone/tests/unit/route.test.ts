import { back, covered, current, followHistory, home, push, replace, resetRoute, route, startAtRoot, startup, whenHome } from "../../src/route.svelte";

let stop: () => void = () => {};

beforeEach(() => {
  resetRoute();
  stop = followHistory();
});

afterEach(() => stop());

/** The history lands on the screen at `depth`, under `covers` covers. */
const popTo = (depth: number | undefined, covers = 0) =>
  window.dispatchEvent(new PopStateEvent("popstate", { state: depth === undefined ? null : { depth, covers } }));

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

  it("never pops the list, and goes back from an entry over the screen on top", () => {
    const went = vi.spyOn(history, "go").mockImplementation(() => {});
    popTo(undefined);
    expect(route.stack).toHaveLength(1);
    expect(went).not.toHaveBeenCalled();
    popTo(3);
    expect(route.stack).toHaveLength(1);
    expect(went).toHaveBeenCalledExactlyOnceWith(-3);
    went.mockRestore();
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

  describe("what covers a screen", () => {
    beforeEach(() => push({ screen: "session", machine: "m", token: "t" }));

    it("is put away by the system's back, which leaves the screen where it is", () => {
      const close = vi.fn();
      covered(close);
      popTo(1);
      expect(close).toHaveBeenCalledOnce();
      expect(current().screen).toBe("session");
      popTo(0);
      expect(current().screen).toBe("sessions");
    });

    it("leaves the history as it was when the page puts it away", () => {
      const went = vi.spyOn(history, "back").mockImplementation(() => {});
      const close = vi.fn();
      const uncover = covered(close);
      uncover();
      expect(went).toHaveBeenCalledOnce();
      popTo(1);
      expect(close).not.toHaveBeenCalled();
      expect(current().screen).toBe("session");
      uncover();
      expect(went).toHaveBeenCalledOnce();
      went.mockRestore();
    });

    it("waits for the entry of the last one to be left", () => {
      const went = vi.spyOn(history, "back").mockImplementation(() => {});
      const pushed = vi.spyOn(history, "pushState");
      covered(() => {})();
      const close = vi.fn();
      covered(close);
      expect(pushed).toHaveBeenCalledOnce();
      popTo(1);
      expect(pushed).toHaveBeenCalledTimes(2);
      expect(close).not.toHaveBeenCalled();
      popTo(1);
      expect(close).toHaveBeenCalledOnce();
      went.mockRestore();
      pushed.mockRestore();
    });

    it("puts away one at a time, the last first", () => {
      const list = vi.fn();
      const sheet = vi.fn();
      covered(list);
      covered(sheet);
      popTo(1, 1);
      expect(sheet).toHaveBeenCalledOnce();
      expect(list).not.toHaveBeenCalled();
      popTo(1);
      expect(list).toHaveBeenCalledOnce();
      expect(current().screen).toBe("session");
    });

    it("goes with its screen where a back was under way as it came", () => {
      const close = vi.fn();
      covered(close);
      popTo(0);
      expect(close).toHaveBeenCalledOnce();
      expect(current().screen).toBe("sessions");
    });

    it("leaves one entry at a time where two go at once, then goes back where asked", () => {
      const went = vi.spyOn(history, "back").mockImplementation(() => {});
      const list = covered(() => {});
      const sheet = covered(() => {});
      sheet();
      list();
      back();
      expect(went).toHaveBeenCalledTimes(1);
      popTo(1);
      expect(went).toHaveBeenCalledTimes(2);
      popTo(1);
      expect(went).toHaveBeenCalledTimes(3);
      popTo(0);
      expect(current().screen).toBe("sessions");
      went.mockRestore();
    });

    it("goes with its screen on the way home", () => {
      const back = vi.spyOn(history, "back").mockImplementation(() => {});
      const went = vi.spyOn(history, "go").mockImplementation(() => {});
      const close = vi.fn();
      const uncover = covered(close);
      home();
      uncover();
      expect(went).toHaveBeenCalledExactlyOnceWith(-2);
      expect(back).not.toHaveBeenCalled();
      popTo(0);
      expect(close).not.toHaveBeenCalled();
      went.mockRestore();
      back.mockRestore();
    });
  });

  it("puts a screen in place of the one on top, as the same entry of the history", () => {
    const replaced = vi.spyOn(history, "replaceState");
    push({ screen: "scan" });
    replace({ screen: "code" });
    expect(route.stack).toEqual([{ screen: "sessions" }, { screen: "code" }]);
    expect(replaced).toHaveBeenCalledWith({ depth: 1 }, "");
    replaced.mockRestore();
  });

  it("goes the rest of the way home where a back was under way", () => {
    const went = vi.spyOn(history, "go").mockImplementation(() => {});
    push({ screen: "settings" });
    push({ screen: "notifications" });
    home();
    // The back lands first, and the way home then goes past the start.
    popTo(1);
    expect(went.mock.calls).toEqual([[-2], [-1]]);
    popTo(0);
    expect(went).toHaveBeenCalledTimes(2);
    expect(current().screen).toBe("sessions");
    went.mockRestore();
  });

  it("goes home once, however often it is asked before the history moves", () => {
    const went = vi.spyOn(history, "go").mockImplementation(() => {});
    push({ screen: "code" });
    push({ screen: "session", machine: "m", token: "t" });
    home();
    home();
    expect(went).toHaveBeenCalledTimes(1);
    expect(went).toHaveBeenCalledWith(-2);
    expect(route.stack).toHaveLength(1);
    popTo(0);
    expect(route.stack).toHaveLength(1);
    went.mockRestore();
  });

  it("starts at the root over what a reload left, however the entries stand", () => {
    const went = vi.spyOn(history, "go").mockImplementation(() => {});
    const opened = vi.fn();
    history.replaceState({ depth: 1, covers: 2 }, "");
    const stop = startAtRoot();
    expect(went.mock.calls).toEqual([[-3]]);
    whenHome(opened);
    history.replaceState({ depth: 0, covers: 1 }, "");
    window.dispatchEvent(new PopStateEvent("popstate", { state: history.state }));
    expect(went.mock.calls).toEqual([[-3], [-1]]);
    expect(opened).not.toHaveBeenCalled();
    history.replaceState({ depth: 0 }, "");
    popTo(0);
    expect(startup.rewinding).toBe(false);
    expect(opened).toHaveBeenCalledOnce();
    stop();
    went.mockRestore();
  });

  it("goes on where the root is no longer in the history", () => {
    vi.useFakeTimers();
    const went = vi.spyOn(history, "go").mockImplementation(() => {});
    history.replaceState({ depth: 2 }, "");
    const stop = startAtRoot();
    vi.runAllTimers();
    expect(startup.rewinding).toBe(false);
    expect(history.state).toEqual({ depth: 0 });
    stop();
    went.mockRestore();
    vi.useRealTimers();
  });
});
