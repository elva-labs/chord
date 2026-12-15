import { expect, test, type Locator, type Page } from "@playwright/test";
import { PROJECT, installFakeCore, startNew } from "./fake";

// How a docked question lines up: its header over its words, and the names
// and the descriptions of every option in a column each, the same two from
// one question to the next.

const QUESTIONS = [
  {
    header: "Backend",
    question:
      "Where should the backend live once the page is a plugin? Today it is an API with its own functions, tables and detection in an account of its own, signed in through the company login.",
    multiple: false,
    options: [
      {
        label: "Keep the backend where it is",
        description:
          "Detection and the rules stay where they are. The plugin is the page and thin routes that call the API from server to server and pass the signed-in email along.",
      },
      { label: "Move it", description: "It runs in the portal's server." },
    ],
  },
  {
    header: "Idle",
    question: "Which accounts should be checked?",
    multiple: true,
    options: [
      { label: "All", description: "Every account with a subscription." },
      { label: "Only the accounts somebody has switched on by hand in the settings", description: null },
    ],
  },
];

async function ask(page: Page, width: number, questions: unknown[]): Promise<Locator> {
  await page.setViewportSize({ width, height: 1100 });
  await installFakeCore(page, {
    open: [PROJECT],
    agents: ["claude-code"],
    integrable: ["claude-code"],
    settings: { integrated: ["claude-code"] },
  });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await page.evaluate((asked) => {
    const fake = (
      window as unknown as {
        __integrated: { startTurn(handle: string): void; question(handle: string, asked: unknown): void };
      }
    ).__integrated;
    fake.startTurn("int-1");
    fake.question("int-1", asked);
  }, questions);
  const dock = page.getByTestId("question-dock");
  await expect(dock.getByTestId("question")).toHaveCount(questions.length);
  return dock;
}

interface Box {
  left: number;
  right: number;
  top: number;
  bottom: number;
}

/** Where the words of every element a selector finds are, rather than the
    boxes they stand in. */
function words(dock: Locator, selector: string): Promise<Box[]> {
  return dock.locator(selector).evaluateAll((found) =>
    found.map((element) => {
      const range = document.createRange();
      range.selectNodeContents(element);
      const { left, right, top, bottom } = range.getBoundingClientRect();
      return { left, right, top, bottom };
    }),
  );
}

/** The most two of a set of edges differ by. */
const spread = (edges: number[]): number => Math.max(...edges) - Math.min(...edges);

test("names and descriptions each keep a column across questions", async ({ page }) => {
  const dock = await ask(page, 1440, QUESTIONS);

  const names = await words(dock, ".option .label");
  const told = await words(dock, ".option .hint");
  expect(names).toHaveLength(4);
  expect(told).toHaveLength(3);
  expect(spread(names.map((name) => name.left))).toBeLessThan(1);
  expect(spread(told.map((hint) => hint.left))).toBeLessThan(1);
  // Beside the names that have one, never under or over them.
  for (const [at, hint] of told.entries()) {
    expect(hint.left).toBeGreaterThan(names[at].right);
    expect(hint.top).toBeLessThan(names[at].bottom);
  }
  // A name with no description runs on into the room one would take.
  expect(names[3].right).toBeGreaterThan(told[0].left);

  // The mark stands by the first line, however many the description takes.
  expect(told[0].bottom - told[0].top).toBeGreaterThan(2 * (names[0].bottom - names[0].top));
  const marks = await dock.locator(".option .box").evaluateAll((found) =>
    found.map((mark) => {
      const { top, bottom } = mark.getBoundingClientRect();
      return (top + bottom) / 2;
    }),
  );
  for (const [at, middle] of marks.entries()) {
    expect(Math.abs(middle - (names[at].top + names[at].bottom) / 2)).toBeLessThan(2);
  }
});

test("a header stands over its question, whose lines share one edge", async ({ page }) => {
  const dock = await ask(page, 1440, QUESTIONS);

  const lines = await dock.locator(".ask").evaluateAll((found) =>
    found.map((ask) => {
      const chip = ask.querySelector(".chip")!.getBoundingClientRect();
      const range = document.createRange();
      range.setStartAfter(ask.querySelector(".chip")!);
      range.setEndAfter(ask.lastChild!);
      const rows = [...range.getClientRects()].filter((row) => row.width > 1);
      return {
        chipLeft: chip.left,
        chipBottom: chip.bottom,
        top: Math.min(...rows.map((row) => row.top)),
        lefts: rows.map((row) => row.left),
      };
    }),
  );
  expect(lines[0].lefts.length).toBeGreaterThan(1);
  for (const line of lines) {
    expect(line.top).toBeGreaterThanOrEqual(line.chipBottom);
    expect(spread([line.chipLeft, ...line.lefts])).toBeLessThan(1);
  }
});

test("in a narrow pane a description goes under its name", async ({ page }) => {
  const dock = await ask(page, 800, QUESTIONS);

  const names = await words(dock, ".option .label");
  const told = await words(dock, ".option .hint");
  for (const [at, hint] of told.entries()) {
    expect(Math.abs(hint.left - names[at].left)).toBeLessThan(1);
    expect(hint.top).toBeGreaterThanOrEqual(names[at].bottom - 1);
  }
});

test("the number an option is picked with stands by its first line", async ({ page }) => {
  const dock = await ask(page, 1440, [QUESTIONS[0]]);

  const names = await words(dock, ".option .label");
  const keys = await dock.locator(".option .key").evaluateAll((found) =>
    found.map((key) => {
      const { top, bottom } = key.getBoundingClientRect();
      return (top + bottom) / 2;
    }),
  );
  expect(keys).toHaveLength(2);
  for (const [at, middle] of keys.entries()) {
    expect(Math.abs(middle - (names[at].top + names[at].bottom) / 2)).toBeLessThan(2);
  }
});
