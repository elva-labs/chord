import { describe, expect, it } from "vitest";
import {
  SECRET_NAME,
  cutLeft,
  hasPlaceholder,
  holdsWords,
  keptWhole,
  longEnough,
  maskedPieces,
  namesSaid,
  placeholderPieces,
  placeholderSpans,
  swappedWords,
} from "$lib/secretText";

describe("the placeholder parser", () => {
  it("splits text into runs and the secrets named in it", () => {
    expect(placeholderPieces("the password is {{secret:DB_PASSWORD}} for the replica")).toEqual([
      { text: "the password is " },
      { text: "{{secret:DB_PASSWORD}}", secret: "DB_PASSWORD" },
      { text: " for the replica" },
    ]);
  });

  it("finds placeholders at either end and side by side", () => {
    expect(placeholderPieces("{{secret:A}}{{secret:B_2}}")).toEqual([
      { text: "{{secret:A}}", secret: "A" },
      { text: "{{secret:B_2}}", secret: "B_2" },
    ]);
  });

  it("leaves what is not a secret's name as text", () => {
    expect(placeholderPieces("{{secret:lower}} {{secret:}} {secret:A} {{secret:1A}}")).toEqual([
      { text: "{{secret:lower}} {{secret:}} {secret:A} {{secret:1A}}" },
    ]);
    expect(placeholderPieces("")).toEqual([]);
  });

  it("says whether text holds a placeholder, however often it is asked", () => {
    expect(hasPlaceholder("x {{secret:A}}")).toBe(true);
    expect(hasPlaceholder("x {{secret:A}}")).toBe(true);
    expect(hasPlaceholder("x {{secret:a}}")).toBe(false);
  });
});

describe("the marks in a command's output", () => {
  it("draws only the names the call used", () => {
    expect(maskedPieces("postgres://app:[DB_PASSWORD]@db [INFO] ok", ["DB_PASSWORD"])).toEqual([
      { text: "postgres://app:" },
      { text: "[DB_PASSWORD]", secret: "DB_PASSWORD" },
      { text: "@db [INFO] ok" },
    ]);
  });

  it("leaves the output whole for a call with no secrets", () => {
    expect(maskedPieces("[DB_PASSWORD]", [])).toEqual([{ text: "[DB_PASSWORD]" }]);
  });
});

describe("the words", () => {
  it("names a secret as an environment variable is named", () => {
    expect(SECRET_NAME.test("DB_PASSWORD")).toBe(true);
    expect(SECRET_NAME.test("_X")).toBe(true);
    expect(SECRET_NAME.test("db")).toBe(false);
    expect(SECRET_NAME.test("A".repeat(65))).toBe(false);
  });

  it("says what a row holds", () => {
    expect(holdsWords(["DB_PASSWORD"])).toBe("Holds 1 secret: DB_PASSWORD");
    expect(holdsWords(["A", "B"])).toBe("Holds 2 secrets: A, B");
  });

  it("says what was swapped", () => {
    expect(swappedWords(["DB_PASSWORD"], "Claude")).toBe(
      "You pasted the value of DB_PASSWORD. It is swapped for its name, so Claude gets the name only.",
    );
    expect(swappedWords(["A", "B"], "Codex")).toBe(
      "You pasted the value of A and B. They are swapped for their names, so Codex gets the names only.",
    );
    expect(namesSaid(["A", "B", "C"])).toBe("A, B and C");
  });
});

describe("the shortest value", () => {
  it("counts characters as the core does, not UTF-16 units", () => {
    expect(longEnough("abc")).toBe(false);
    expect(longEnough("abcd")).toBe(true);
    expect("🔑🔑".length).toBe(4);
    expect(longEnough("🔑🔑")).toBe(false);
    expect(longEnough("🔑🔑🔑🔑")).toBe(true);
  });
});

describe("a placeholder in the composer as one thing", () => {
  // "a " is 0-2, the placeholder 2-24, " b" 24-26.
  const text = "a {{secret:DB_PASSWORD}} b";
  const at = (n: number) => ({ start: n, end: n });
  const from = (start: number, end: number) => ({ start, end });

  it("finds where each placeholder stands", () => {
    expect(placeholderSpans(text)).toEqual([{ start: 2, end: 24 }]);
    expect(placeholderSpans("{{secret:A}}{{secret:B}}")).toEqual([
      { start: 0, end: 12 },
      { start: 12, end: 24 },
    ]);
    expect(placeholderSpans("no secret here")).toEqual([]);
  });

  it("steps a caret a key moved over the placeholder in one go", () => {
    expect(keptWhole(text, at(2), at(3), false)).toEqual(at(24));
    expect(keptWhole(text, at(24), at(23), false)).toEqual(at(2));
    expect(keptWhole(text, at(0), at(12), false)).toEqual(at(24));
    expect(keptWhole(text, at(26), at(12), false)).toEqual(at(2));
    expect(keptWhole(text, at(1), at(2), false)).toEqual(at(2));
  });

  it("puts a caret the pointer placed inside at the nearer edge", () => {
    expect(keptWhole(text, at(0), at(5), true)).toEqual(at(2));
    expect(keptWhole(text, at(0), at(20), true)).toEqual(at(24));
  });

  it("takes the placeholder whole into a selection that cuts into it", () => {
    expect(keptWhole(text, at(0), from(0, 10), true)).toEqual(from(0, 24));
    expect(keptWhole(text, at(0), from(5, 12), true)).toEqual(from(2, 24));
    expect(keptWhole(text, at(2), from(2, 3), false)).toEqual(from(2, 24));
    expect(keptWhole(text, from(2, 24), from(2, 23), false)).toEqual(at(2));
    expect(keptWhole(text, at(24), from(23, 24), false)).toEqual(from(2, 24));
    expect(keptWhole(text, at(26), from(0, 26), false)).toEqual(from(0, 26));
  });

  it("finds what a deletion left of a placeholder it cut into", () => {
    expect(cutLeft(text, "a {{secret:DB_PASSWORD} b")).toEqual({ start: 2, end: 23 });
    expect(cutLeft(text, "a {secret:DB_PASSWORD}} b")).toEqual({ start: 2, end: 23 });
    expect(cutLeft(text, "a {{secret:DB_b")).toEqual({ start: 2, end: 14 });
    expect(cutLeft(text, "a  b")).toBeNull();
    expect(cutLeft(text, "a {{secret:DB_PASSWORD}}b")).toBeNull();
    expect(cutLeft(text, text)).toBeNull();
  });
});
