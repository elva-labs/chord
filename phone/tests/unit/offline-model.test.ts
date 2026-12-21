import { afterEach, expect, test, vi } from "vitest";
import { Talk } from "../../src/talk.svelte";
import { modelName } from "$lib/thread";
import { clearOutboxes } from "../../src/outbox.svelte";
import { fakePhone } from "./fakePhone";
import { relayDone, relaySnapshot } from "../conversations";

afterEach(clearOutboxes);
test("the sealed copy retains the live model display name", async () => {
  const fake = fakePhone();
  const snapshot = relaySnapshot(false);
  snapshot.ready!.models = [{ value: "opus", name: "Opus 5.5", description: "", efforts: [] }];
  snapshot.settings.model = "claude-opus-5-5";
  fake.answerCall("integrated_history", relayDone);
  fake.answerCall("integrated_snapshot", () => snapshot);
  let saved: unknown;
  fake.phone.historyCache = vi.fn(async (_m, _s, history) => { if (history) saved = history; return null; });
  const live = new Talk(fake.phone, "m", "s");
  await live.open();
  expect(modelName(live.conversation, snapshot.settings.model)).toBe("Opus 5.5");
  await live.close();
  fake.phone.historyCache = vi.fn(async () => saved as never);
  fake.phone.conversationFollow = () => new Promise(() => {});
  const copy = new Talk(fake.phone, "m", "s");
  void copy.open();
  await vi.waitFor(() => expect(copy.phase).toBe("open"));
  expect(modelName(copy.conversation, snapshot.settings.model)).toBe("Opus 5.5");
  await copy.close();
});
