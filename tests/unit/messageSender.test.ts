import { expect, test } from "vitest";
import { messageSender, senderName } from "$lib/messageSender";

test("authors are determined by metadata and display names are bounded plain text", () => {
  expect(messageSender({})).toBeNull();
  expect(messageSender({ sender: { kind: "chord" } })).toMatchObject({ name: "Chord", workbench: true });
  expect(messageSender({ sender: { kind: "plugin", name: "Calendar" } })).toMatchObject({ name: "the Calendar plugin", plugin: true });
  expect(messageSender({ sender: { kind: "session", token: "token", name: "Builder" } })).toMatchObject({ name: "Builder" });
  expect(senderName("a\n\u202e\u200b\u200c\u200d\u2060\ufeffb")).toBe("ab");
  expect(senderName("x".repeat(101))).toHaveLength(100);
});
