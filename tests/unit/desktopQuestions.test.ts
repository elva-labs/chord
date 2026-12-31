import { afterEach, expect, it, vi } from "vitest";
import { claimLocal, desktopChoice, publish } from "$lib/desktopQuestions.svelte";
import { resetFlash } from "$lib/flash.svelte";
import { trustPlace } from "$lib/trust";
import type { ConductQuestion } from "$lib/core";
import type { Session } from "$lib/sessions.svelte";

const row = { agent: "claude-code", project: "/work", token: "caller" } as Session;
const folder = trustPlace("/work", { target: "/work", resolved: "/work", trusted: false, foreign: null });

afterEach(() => {
  delete (window as unknown as { __CHORD_CORE__?: unknown }).__CHORD_CORE__;
  resetFlash();
});

it("applies only the offered answer to the same showing on the owning computer", () => {
  let question!: ConductQuestion;
  const conductAsking = async (_id: string, _cwd: string, asking: boolean, q: ConductQuestion) => {
    if (asking) question = q;
    return true;
  };
  Object.assign(window, { __CHORD_CORE__: { conductAsking } });
  const finish = vi.fn();
  const withdraw = publish(folder, row, { folder }, finish);
  const event = { id: question.call, request: question.request, host: "", session: row.token, asking: false,
    conductor: "desktop", choice: "allow" as const };
  desktopChoice({ ...event, choice: "allowAlways" });
  desktopChoice({ ...event, request: "earlier" });
  desktopChoice({ ...event, session: "other" });
  desktopChoice({ ...event, host: "chord://other" });
  expect(finish).not.toHaveBeenCalled();
  desktopChoice(event);
  desktopChoice({ ...event, choice: "deny" });
  expect(finish.mock.calls).toEqual([[true]]);
  withdraw?.();
});

it("uses the host receipt when another desktop answered before the local click", async () => {
  const conductAsking = async (_id: string, _cwd: string, asking: boolean) => asking ? true : { phone: "deny" };
  Object.assign(window, { __CHORD_CORE__: { conductAsking } });
  const done = Promise.withResolvers<boolean>();
  const withdraw = publish(folder, row, { folder }, done.resolve);
  claimLocal(folder, true, () => done.resolve(true));
  expect(await done.promise).toBe(false);
  withdraw?.();
});
