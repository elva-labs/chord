import { directView, localPermission } from "../../src/direct.svelte";

afterEach(() => { delete window.ChordSystem; });

test("a busy conversation stays ineligible for a prompt until reopened", () => {
  const sent = vi.fn();
  window.ChordSystem = { directView: sent, insets: () => "{}", bars: () => {} };
  const show = directView();
  show("host", false, false);
  expect(sent).not.toHaveBeenCalled();
  show("host", true, false);
  show("host", true, true);
  show("host", true, false);
  show("", false, false);
  directView()("host", true, false);
  expect(sent.mock.calls).toEqual([["+host"], ["-host"], [""], ["+host"]]);
});

test("only a current Android refusal exposes the Settings row", () => {
  const permission = localPermission();
  const stop = permission.follow();
  expect(permission.state.denied).toBe(false);
  let denied = true;
  window.ChordSystem = { directDenied: () => denied, insets: () => "{}", bars: () => {} };
  window.dispatchEvent(new Event("chord-local"));
  expect(permission.state.denied).toBe(true);
  denied = false;
  window.dispatchEvent(new Event("chord-local"));
  expect(permission.state.denied).toBe(false);
  stop();
});
