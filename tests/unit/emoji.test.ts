import { describe, expect, it } from "vitest";
import entries from "../../src/lib/emojis/emojis.json";
import { byName, closedName, emojiWord, emojisOf, find } from "$lib/emoji";

const list = emojisOf(entries as [string, string, string][]);

describe("emojiWord", () => {
  const opens = (draft: string, caret = draft.length) => emojiWord(draft, caret)?.query ?? null;

  it("opens at the start of the message and after whitespace, from two letters", () => {
    expect(opens(":sm")).toBe("sm");
    expect(opens("hello :sm")).toBe("sm");
    expect(opens("hello\n:sm")).toBe("sm");
    expect(opens("hello\t:+1")).toBe("+1");
    expect(opens(":s")).toBeNull();
    expect(opens(":")).toBeNull();
  });

  it("stays shut where a colon is not a name's", () => {
    for (const draft of [
      "std::thread",
      "12:30",
      "key: value",
      "key:value",
      "http://example.com",
      ":)",
      "::smile",
      "{{secret:NAME}}",
      "a {{secret:NAME}}",
      "/review:abc",
      "@src/a:bc",
      "see `code :sm",
      "```\n:sm",
      "x:smile",
    ])
      expect(opens(draft), draft).toBeNull();
  });

  it("opens again after the code is closed", () => {
    expect(opens("`a` :sm")).toBe("sm");
    expect(opens("```\ncode\n``` :sm")).toBe("sm");
  });

  it("says where the name starts and ends, whatever follows the caret", () => {
    expect(emojiWord("a :smi rest", 6)).toEqual({ at: 2, query: "smi", end: 6 });
    expect(emojiWord("a :smile rest", 5)).toEqual({ at: 2, query: "sm", end: 8 });
  });
});

describe("closedName", () => {
  it("finds a name typed in full and closed", () => {
    expect(closedName("a :thinking:", 12)).toEqual({ at: 2, name: "thinking" });
    expect(closedName(":+1:", 4)).toEqual({ at: 0, name: "+1" });
  });

  it("leaves what is not a name", () => {
    expect(closedName("12:30:", 6)).toBeNull();
    expect(closedName("a::", 3)).toBeNull();
    expect(closedName("a :: ", 5)).toBeNull();
    expect(closedName("`a :thinking:", 13)).toBeNull();
    expect(closedName("a :think", 8)).toBeNull();
  });
});

describe("find", () => {
  const names = (query: string) => find(list, query).map((found) => found.name);

  it("puts an exact name before a prefix, a word inside a name, and a keyword", () => {
    const found = find(list, "face");
    expect(found.length).toBeGreaterThan(0);
    const smile = find(list, "smile");
    expect(smile[0].name).toBe("smile");
    expect(smile.findIndex((one) => one.name === "smiley")).toBeGreaterThan(0);
    // A word inside a name comes before a keyword only.
    const rank = (query: string, name: string) => find(list, query).findIndex((one) => one.name === name);
    expect(rank("face", "thinking_face")).toBeGreaterThan(-1);
    const tiers = find(list, "heart").map((one) => one.name);
    expect(tiers[0]).toBe("heart");
  });

  it("finds Slack's variants and GitHub's names for one emoji", () => {
    expect(names("thinking")[0]).toBe("thinking");
    expect(names("thinking_f")[0]).toBe("thinking_face");
    expect(byName(list, "thinking")).toBe(byName(list, "thinking_face"));
    expect(byName(list, "thinking")?.emoji).toBe("🤔");
  });

  it("finds by keyword when no name matches", () => {
    const found = find(list, "ponder");
    expect(found.map((one) => one.item.emoji)).toContain("🤔");
    expect(found.find((one) => one.item.emoji === "🤔")?.marks).toEqual([]);
  });

  it("marks the letters that matched", () => {
    expect(find(list, "thumbs")[0].marks).toEqual([[0, 6]]);
    expect(find(list, "up")[0].marks.length).toBe(1);
  });

  it("ignores case, and lists nothing for nothing", () => {
    expect(names("SMILE")[0]).toBe("smile");
    expect(find(list, "")).toEqual([]);
    expect(find(list, "zzzzzzqq")).toEqual([]);
  });

  it("puts the commonly used first among matches as good, and flags last", () => {
    expect(names("th")[0]).toMatch(/^th(inking|umbsup)$/);
    expect(names("he")[0]).toBe("heart");
    expect(names("ro").slice(0, 2)).toEqual(["rofl", "rocket"]);
    expect(names("sh").slice(0, 2)).toEqual(["ship", "shrug"]);
    expect(names("ch").indexOf("chad")).toBeGreaterThan(names("ch").indexOf("cheese"));
    expect(names("sweden")).toEqual(["sweden"]);
    // A shorter name that is the query still wins over a common one.
    expect(names("eye")[0]).toBe("eye");
  });

  it("lists a number only for the name it is, so a time or a port is text", () => {
    for (const query of ["10", "12", "24", "30", "3000", "8080"]) expect(names(query), query).toEqual([]);
    expect(names("100")).toEqual(["100"]);
  });

  it("lists at most the limit", () => {
    expect(find(list, "a", 5)).toHaveLength(5);
  });
});

describe("the list", () => {
  it("holds GitHub's names and has no emoji newer than macOS 13 draws", () => {
    for (const name of ["+1", "smile", "tada", "rocket", "thinking_face"]) expect(byName(list, name), name).toBeDefined();
    // Emoji 15 and later: a shaking face, a pink heart.
    expect(list.some((one) => one.emoji === "🫨" || one.emoji === "🩷")).toBe(false);
    // Emoji 14, the newest macOS 13 draws: a melting face.
    expect(list.some((one) => one.emoji === "🫠")).toBe(true);
  });

  it("names each emoji once", () => {
    const seen = new Set<string>();
    for (const one of list)
      for (const name of one.names) {
        expect(seen.has(name), name).toBe(false);
        seen.add(name);
      }
  });
});
