import type { Page } from "@playwright/test";

const thread = (page: Page) => page.locator("[data-testid='thread']:visible");

/** The word at the start of the line at the top of the view. Every word of
    the conversations here is there once. */
export const topWord = (page: Page) =>
  thread(page).evaluate((node) => {
    const top = node.getBoundingClientRect().top;
    const range = document.createRange();
    const texts = document.createTreeWalker(node, NodeFilter.SHOW_TEXT);
    for (let text = texts.nextNode(); text !== null; text = texts.nextNode())
      for (const word of (text as Text).data.matchAll(/w\d+x\d+/g)) {
        range.setStart(text, word.index);
        range.setEnd(text, word.index + word[0].length);
        const box = range.getBoundingClientRect();
        if (box.height > 0 && box.bottom > top + 3) return { word: word[0], at: box.top - top };
      }
    throw new Error("no word in view");
  });

/** How far below the top of the view a word's line stands, or null where
    it is not drawn. */
export const wordAt = (page: Page, word: string) =>
  thread(page).evaluate((node, word) => {
    const texts = document.createTreeWalker(node, NodeFilter.SHOW_TEXT);
    for (let text = texts.nextNode(); text !== null; text = texts.nextNode()) {
      const at = (text as Text).data.search(new RegExp(`${word}\\b`));
      if (at < 0) continue;
      const range = document.createRange();
      range.setStart(text, at);
      range.setEnd(text, at + 1);
      return range.getBoundingClientRect().top - node.getBoundingClientRect().top;
    }
    return null;
  }, word);
