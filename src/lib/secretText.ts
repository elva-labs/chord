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

/** Whether a value is long enough to give: counted in characters as the
    core counts them, so an emoji is one, not the two UTF-16 units it
    takes. */
export function longEnough(value: string): boolean {
  return [...value].length >= SHORTEST_SECRET;
}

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

/** Where a placeholder stands in text, from its first letter to just
    after its last. */
export interface Span {
  start: number;
  end: number;
}

/** Where each `{{secret:NAME}}` placeholder stands in text, in order. */
export function placeholderSpans(text: string): Span[] {
  return placeholderPieces(text).reduce<{ at: number; spans: Span[] }>(
    (done, piece) => {
      if (piece.secret !== undefined) done.spans.push({ start: done.at, end: done.at + piece.text.length });
      done.at += piece.text.length;
      return done;
    },
    { at: 0, spans: [] },
  ).spans;
}

function inside(spans: readonly Span[], at: number): Span | undefined {
  return spans.find((span) => at > span.start && at < span.end);
}

/**
 * A field's selection with neither end inside a placeholder, which is one
 * thing however many letters it has. `was` is the selection before, and
 * `pointer` says the pointer moved it rather than a key.
 *
 * - A caret a key moved into a placeholder goes on to its far edge, so a
 *   step over it from either side takes one key; a caret the pointer put
 *   there goes to the nearer edge.
 * - A selection that cuts into a placeholder takes it whole. One whose
 *   moving end a key carried into it from outside takes it whole as
 *   well, and one a key shrinks back into it lets it go whole.
 */
export function keptWhole(text: string, was: Span, now: Span, pointer: boolean): Span {
  const spans = placeholderSpans(text);
  if (spans.length === 0) return now;
  if (now.start === now.end) {
    const span = inside(spans, now.start);
    if (span === undefined) return now;
    const from = was.start === was.end ? was.start : now.start;
    const to = pointer || (from > span.start && from < span.end) ? nearer(span, now.start) : stepped(span, from);
    return { start: to, end: to };
  }
  const startMoved = now.start !== was.start;
  const endMoved = now.end !== was.end;
  let { start, end } = now;
  const atStart = inside(spans, start);
  const atEnd = inside(spans, end);
  if (atStart !== undefined)
    start = !pointer && startMoved && !endMoved ? stepped(atStart, was.start) : atStart.start;
  if (atEnd !== undefined) end = !pointer && endMoved && !startMoved ? stepped(atEnd, was.end) : atEnd.end;
  return start <= end ? { start, end } : { start: end, end: start };
}

function nearer(span: Span, at: number): number {
  return at - span.start <= span.end - at ? span.start : span.end;
}

/** The edge a key's move from `from` into the span goes on to. */
function stepped(span: Span, from: number): number {
  return from <= span.start ? span.end : span.start;
}

/**
 * What a deletion left of a placeholder it cut into, given the text
 * before it and after: where the rest of each such placeholder stands in
 * the text after, for it to go too. Null when the deletion cut none, or
 * the two texts differ by more than one deleted run.
 */
export function cutLeft(before: string, after: string): Span | null {
  const gone = before.length - after.length;
  if (gone <= 0) return null;
  let from = 0;
  while (from < after.length && before[from] === after[from]) from += 1;
  if (before.slice(from + gone) !== after.slice(from)) return null;
  const to = from + gone;
  let start = from;
  let end = to;
  for (const span of placeholderSpans(before)) {
    if (span.start < to && span.end > from) {
      start = Math.min(start, span.start);
      end = Math.max(end, span.end);
    }
  }
  if (start === from && end === to) return null;
  return { start, end: end - gone };
}
