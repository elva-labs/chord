import { afterEach, expect, it, vi } from "vitest";
import { reporter, type View } from "$lib/presence.svelte";

const view: View = {
  project: "chord://lab/project", token: "lead", finished: false,
  request: { token: "child", id: "second" },
};

function desktop() {
  const api = {
    notificationPresent: vi.fn(async (): Promise<boolean | null> => true),
    sessionsHeldOpen: vi.fn(async () => ({
      turn: 123,
      requests: [["child", "first"], ["child", "second"], ["other", "third"]],
    })),
    sessionsHeldSeen: vi.fn(async () => {}),
  };
  Object.assign(window, { __CHORD_CORE__: api });
  return { ...api, ...reporter() };
}

afterEach(() => { delete window.__CHORD_CORE__; });

it("reports only the visible dock card and the host turn once shown", async () => {
  const d = desktop();
  await d.update(view);
  expect(d.sessionsHeldSeen).toHaveBeenCalledWith(view.project, "lead", null, ["second"]);
  await d.update({ ...view, finished: true, request: { token: "other", id: null } });
  expect(d.sessionsHeldSeen).toHaveBeenLastCalledWith(view.project, "lead", 123, ["third"]);
  d.notificationPresent.mockResolvedValue(false);
  await d.update(view);
  await d.update(null);
  expect(d.sessionsHeldSeen).toHaveBeenCalledTimes(2);
  expect(d.sessionsHeldOpen).toHaveBeenLastCalledWith(view.project, "lead", false);
  expect(d.sessionsHeldOpen).toHaveBeenCalledTimes(4);
});

it("closes a pending open on blur without reading its late snapshot", async () => {
  const d = desktop();
  d.sessionsHeldOpen.mockImplementationOnce(async () => {
    await d.update(null);
    return { turn: 42, requests: [] };
  });
  await d.update({ ...view, finished: true });
  expect(d.sessionsHeldOpen).toHaveBeenLastCalledWith(view.project, "lead", false);
  expect(d.sessionsHeldSeen).not.toHaveBeenCalled();
});

it("a lock while opening and a host without reports both leave the wait unseen", async () => {
  const d = desktop();
  d.notificationPresent.mockResolvedValueOnce(true).mockResolvedValueOnce(false);
  await d.update(view);
  expect(d.sessionsHeldOpen).toHaveBeenLastCalledWith(view.project, "lead", true);
  d.sessionsHeldOpen.mockRejectedValueOnce(new Error("older host"));
  await d.update(view);
  expect(d.sessionsHeldSeen).not.toHaveBeenCalled();
});

it("a remote view reports open without notification receipts when notifications are disabled", async () => {
  const d = desktop();
  d.notificationPresent.mockResolvedValue(null);
  await d.update(view);
  d.input();
  expect(d.notificationPresent).toHaveBeenCalledExactlyOnceWith(view.project);
  expect(d.sessionsHeldOpen).toHaveBeenCalledExactlyOnceWith(view.project, view.token, true);
  expect(d.sessionsHeldSeen).not.toHaveBeenCalled();
  d.notificationPresent.mockResolvedValue(true);
  await d.update(view);
  expect(d.sessionsHeldOpen).toHaveBeenCalledWith(view.project, view.token, true);
  d.notificationPresent.mockResolvedValue(null);
  await d.update(view);
  expect(d.sessionsHeldOpen).toHaveBeenLastCalledWith(view.project, view.token, true);
  await d.update(null);
  expect(d.sessionsHeldOpen).toHaveBeenLastCalledWith(view.project, view.token, false);
});

it("rechecks input that arrives during an idle query without overlapping opens", async () => {
  const d = desktop();
  d.notificationPresent.mockImplementationOnce(async () => {
    d.input();
    d.input();
    return false;
  });
  await d.update(view);
  expect(d.sessionsHeldOpen).toHaveBeenCalledTimes(2);
  expect(d.sessionsHeldSeen).toHaveBeenCalledTimes(1);
});
