import { afterEach, expect, test, vi } from "vitest";
import { Talk } from "../../src/talk.svelte";
import { clearOutboxes, outboxOf } from "../../src/outbox.svelte";
import { fakePhone } from "./fakePhone";

afterEach(() => { clearOutboxes(); vi.restoreAllMocks(); });

test("a waiting message keeps its written time across rebuilding and restart", async () => {
  const clock = vi.spyOn(Date, "now").mockReturnValue(1000);
  const fake = fakePhone();
  fake.phone.conversationFollow = () => new Promise(() => {});
  const talk = new Talk(fake.phone, "m", "s");
  void talk.send("Wait for the computer");
  const first = talk.conversation.messages[outboxOf("m", "s").unsent[0].id].at;
  const saved = outboxOf("m", "s").saved();
  await talk.close();
  clearOutboxes();
  clock.mockReturnValue(2000);
  outboxOf("m", "s").restore(fake.phone, saved);
  const reopened = new Talk(fake.phone, "m", "s");
  expect(reopened.conversation.messages[saved.unsent[0].id].at).toBe(first);
  await reopened.close();
});
