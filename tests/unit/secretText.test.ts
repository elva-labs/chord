import { describe, expect, it } from "vitest";
import {
  SECRET_NAME,
  hasPlaceholder,
  holdsWords,
  maskedPieces,
  namesSaid,
  placeholderPieces,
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
