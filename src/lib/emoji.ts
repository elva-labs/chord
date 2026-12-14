import { wordStarts, type Marks } from "$lib/completion";
import { inCode } from "$lib/mention";

/**
 * Emojis typed by name in the message: when a colon being typed starts one,
 * which emojis what follows it leaves, what picking one writes, and when a
 * name typed in full is the emoji.
 *
 * A colon starts a name at the start of the message or after whitespace,
 * with at least two letters, digits, underscores, plus signs or dashes after
 * it, and never inside code written between backticks. A colon after a word,
 * as in `std::thread`, `12:30`, `key: value`, `http://` and
 * `{{secret:NAME}}`, never starts one, and neither does a smiley.
 */

/** An emoji and the names it goes by: GitHub's first, then Slack's. */
export interface Emoji {
  emoji: string;
  names: string[];
  keywords: string[];
}

/** The list as the data file keeps it: the emoji, its names, and its
    keywords, each a string of words. */
export type Entries = readonly (readonly [string, string, string])[];

/** The emojis people reach for most, which come first among matches as good
    as each other. */
const COMMON = new Set(
  [..."👍👎🙏👏🙌👋💪🤝👀🎉🚀🔥✨💯✅❌🐛💡📝🔒🚢🚧😄😂🤣😅😊😍😎🤔😢😭😬😱🤷🤯🙈"].concat("❤️", "⚠️"),
);

/** A country's or region's flag, which comes after the other matches as
    good as it: there are hundreds, many with the shortest names. */
const FLAG = /^\p{Regional_Indicator}/u;

function rankOf(emoji: string): number {
  return COMMON.has(emoji) ? 0 : FLAG.test(emoji) ? 2 : 1;
}

/** What a name is made of. */
const NAME = /^[\w+-]+$/;

/** The least the query is, in letters, before the menu opens. */
export const LEAST = 2;

/** The most the menu lists. */
export const LIMIT = 50;

/** A name being typed: where its colon is, what follows it up to the
    caret, and where the name ends. */
export interface EmojiWord {
  at: number;
  query: string;
  end: number;
}

/** The name the caret is in, or null when the caret is in no word that
    begins with a colon after whitespace or at the start, whose rest is a
    name of at least `least` characters, or is in code. */
export function emojiWord(draft: string, caret: number, least = LEAST): EmojiWord | null {
  let at = caret;
  while (at > 0 && /[\w+-]/.test(draft[at - 1])) at -= 1;
  if (draft[at - 1] !== ":" || caret - at < least) return null;
  const colon = at - 1;
  if (colon > 0 && !/\s/.test(draft[colon - 1])) return null;
  if (inCode(draft, colon)) return null;
  let end = caret;
  while (end < draft.length && /[\w+-]/.test(draft[end])) end += 1;
  return { at: colon, query: draft.slice(at, caret), end };
}

/** The name a colon just typed closes, when what comes before the caret is
    a whole `:name:` that starts as `emojiWord` says: where it starts and
    the name. */
export function closedName(draft: string, caret: number): { at: number; name: string } | null {
  if (draft[caret - 1] !== ":") return null;
  const word = emojiWord(draft, caret - 1, 1);
  if (word === null || word.end !== caret - 1 || !NAME.test(word.query)) return null;
  return { at: word.at, name: word.query.toLowerCase() };
}

/** The list made of its data file's entries. */
export function emojisOf(entries: Entries): Emoji[] {
  return entries.map(([emoji, names, keywords]) => ({
    emoji,
    names: names.split(" "),
    keywords: keywords === "" ? [] : keywords.split(" "),
  }));
}

/** The emoji a name is, by any of its names, or undefined. */
export function byName(list: readonly Emoji[], name: string): Emoji | undefined {
  return list.find((item) => item.names.includes(name));
}

/** An emoji a query leaves: the name it shows, and the letters of it that
    matched. */
export interface Found {
  item: Emoji;
  name: string;
  marks: Marks;
}

/**
 * The emojis a query leaves, best first, at most `limit`: those with a name
 * that is the query, then those with a name that begins with it, then a word
 * inside a name that does, then a keyword that does. Of two as good the
 * commonly used comes first and a flag last, then the shorter name, then
 * the order of the list. The name shown is the one that matched, else the
 * first. Case is ignored. A number matches only the name it is, so a port
 * or a time after a colon lists nothing.
 */
export function find(list: readonly Emoji[], query: string, limit = LIMIT): Found[] {
  const wanted = query.toLowerCase();
  if (wanted === "") return [];
  const number = /^\d+$/.test(wanted);
  const hits: { found: Found; tier: number; rank: number; at: number }[] = [];
  list.forEach((item, at) => {
    let best: { found: Found; tier: number } | null = null;
    const offer = (tier: number, name: string, marks: Marks) => {
      if (best === null || tier < best.tier || (tier === best.tier && name.length < best.found.name.length))
        best = { found: { item, name, marks }, tier };
    };
    for (const name of item.names) {
      if (name === wanted) offer(0, name, [[0, wanted.length]]);
      else if (number) continue;
      else if (name.startsWith(wanted)) offer(1, name, [[0, wanted.length]]);
      else {
        const start = wordStarts(name).find((from) => from > 0 && name.startsWith(wanted, from));
        if (start !== undefined) offer(2, name, [[start, start + wanted.length]]);
      }
    }
    if (best === null && !number && item.keywords.some((word) => word.startsWith(wanted)))
      offer(3, item.names[0], []);
    if (best !== null) hits.push({ ...(best as { found: Found; tier: number }), rank: rankOf(item.emoji), at });
  });
  hits.sort((a, b) => a.tier - b.tier || a.rank - b.rank || a.found.name.length - b.found.name.length || a.at - b.at);
  return hits.slice(0, limit).map((hit) => hit.found);
}
