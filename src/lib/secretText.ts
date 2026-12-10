/**
 * How the window writes of secrets: never a value, only the names an
 * agent gave them. A secret's name is an environment variable's name. In
 * a message it stands as `{{secret:NAME}}`, which the core puts in place
 * of a value the session holds; in what a command printed it stands as
 * `[NAME]`, where the core hid the value. Both are drawn as a pill with a
 * lock. Pure, so the wording and the parsing are tested apart from the
 * drawing.
 */

/** What a secret's name may be: an environment variable's name. */
export const SECRET_NAME = /^[A-Z_][A-Z0-9_]{0,63}$/;

/** The fewest characters a value may have: one shorter would be hidden in
    so many places in a command's output that the output would not read. */
export const SHORTEST_SECRET = 4;

/** A run of text, or a secret drawn by its name. */
export type SecretPiece = { text: string; secret?: undefined } | { text: string; secret: string };

const PLACEHOLDER = /\{\{secret:([A-Z_][A-Z0-9_]{0,63})\}\}/g;

/** Text as runs of plain text and the `{{secret:NAME}}` placeholders in
    it, each by its name. Text with none is one run; empty text is none. */
export function placeholderPieces(text: string): SecretPiece[] {
  return piecesBy(text, PLACEHOLDER, () => true);
}

/** Whether text holds a `{{secret:NAME}}` placeholder. */
export function hasPlaceholder(text: string): boolean {
  PLACEHOLDER.lastIndex = 0;
  return PLACEHOLDER.test(text);
}

/** What a command printed as runs of plain text and the `[NAME]` marks
    the core left where it hid a value, for the names given only: any
    other text in brackets is the command's own. */
export function maskedPieces(text: string, names: readonly string[]): SecretPiece[] {
  if (names.length === 0) return text === "" ? [] : [{ text }];
  return piecesBy(text, /\[([A-Z_][A-Z0-9_]{0,63})\]/g, (name) => names.includes(name));
}

function piecesBy(text: string, pattern: RegExp, takes: (name: string) => boolean): SecretPiece[] {
  const out: SecretPiece[] = [];
  let from = 0;
  pattern.lastIndex = 0;
  for (let found = pattern.exec(text); found !== null; found = pattern.exec(text)) {
    if (!takes(found[1])) continue;
    if (found.index > from) out.push({ text: text.slice(from, found.index) });
    out.push({ text: found[0], secret: found[1] });
    from = found.index + found[0].length;
  }
  if (from < text.length) out.push({ text: text.slice(from) });
  return out;
}

/** Names as a list in words: A, B and C. */
export function namesSaid(names: readonly string[]): string {
  if (names.length <= 1) return names[0] ?? "";
  return `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
}

/** What a row's lock says of the secrets its session holds. */
export function holdsWords(names: readonly string[]): string {
  return `Holds ${names.length} ${names.length === 1 ? "secret" : "secrets"}: ${names.join(", ")}`;
}

/** What the composer says once a pasted value was swapped for its name. */
export function swappedWords(names: readonly string[], agent: string): string {
  const one = names.length === 1;
  return `You pasted the value of ${namesSaid(names)}. ${one ? "It is" : "They are"} swapped for ${one ? "its name" : "their names"}, so ${agent} gets the name${one ? "" : "s"} only.`;
}
