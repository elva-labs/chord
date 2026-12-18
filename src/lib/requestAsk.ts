import type { IntegratedQuestion, PermissionChoice } from "$lib/core";

/**
 * What a card that asks for a permission or puts a question needs from
 * the window it is drawn in: who asks, and the ways to answer. The card
 * draws and decides nothing about where an answer goes.
 */

/** A session other than the one on screen that asks: its name, the step
    it was started for, and the folder it works in, by the name the user
    knows that by. */
export interface Asker {
  name: string;
  step: string | null;
  where: string;
}

/** Per question, the options picked or the user's own words, never both. */
export interface QuestionDraft {
  picked: string[][];
  own: string[];
}

/** The ways to answer the requests of one session, by request id. */
export interface RequestAnswers {
  /** Answers a permission with one of its choices, and words that go
      with a deny. */
  answer(request: string, choice: PermissionChoice, words?: string): void;
  /** Opens the page a server asked the user to open, which lets the
      server go on. */
  openPage(request: string, page: string): void;
  /** Answers a question: per question, the options picked or the user's
      own words; null declines to answer. */
  reply(request: string, answers: string[][] | null): void;
  /** The draft of a question as it was last kept, so a question comes
      back as the user left it. */
  draft(request: string): QuestionDraft;
  /** Keeps the draft of a question as it now stands. */
  keepDraft(request: string, questions: IntegratedQuestion[], draft: QuestionDraft): void;
  /** The words kept to go with a deny not sent yet, where the window
      keeps them: the card opens with them in its field. */
  denyWords?(request: string): string;
  /** Keeps those words as they now stand; null once the user went back
      to the choices. */
  keepDenyWords?(request: string, words: string | null): void;
}

/** How much of a command, path or name a card's line shows; the rest is a
    fold away. */
export const LONG = 160;

/** Text cut to what the line shows, by characters. */
export function cut(text: string): string {
  const chars = Array.from(text);
  return chars.length > LONG ? `${chars.slice(0, LONG).join("")}…` : text;
}

/** Whether text is longer than the line shows. */
export function long(text: string): boolean {
  return Array.from(text).length > LONG;
}

/** How many characters a cut leaves out, said on the line in the warning
    colour, so what is cut off can never pass unseen. */
export function leftOut(text: string): number {
  return Math.max(0, Array.from(text).length - LONG);
}
