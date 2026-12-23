import { expect, type Page } from "@playwright/test";
import { PROJECT, installFakeCore, startNew } from "./fake";

const team = {
  name: "Ship with checks",
  build: "Developer",
  members: [{ agent: "Developer", models: [{ harness: "claude-code", model: "sonnet-5-5" }] }, { agent: "Security reviewer" }, { agent: "Reviewer" }],
  gates: [
    { who: "Security reviewer", when: "plan" },
    { who: "Reviewer", when: "change" },
  ],
};

export type Call = { method: string; options?: Record<string, unknown> };

const tokens = (page: Page) =>
  page.evaluate(() =>
    (window as unknown as { __integrated: { calls: Call[] } }).__integrated.calls
      .filter((call) => call.method === "start")
      .map((call) => call.options?.token as string),
  );

interface Gate {
  who: string;
  when: "plan" | "change";
  standing?: string;
  atLimit?: boolean;
  asks?: number;
}

/** Tells the window the run stands so. */
async function tell(
  page: Page,
  lead: string,
  state: {
    plan?: boolean;
    changed?: boolean;
    merged?: boolean;
    gates: Gate[];
    members?: { token: string; agent: string }[];
    handedOver?: { line: string; at: number } | null;
  },
) {
  await page.evaluate(
    ([lead, state, team]) => {
      const w = window as unknown as {
        __runs?: Record<string, unknown>;
        __runChanged: (changed: { lead: string }) => void;
      };
      (w.__runs ??= {})[lead] = {
        run: { lead, team, folder: "/projects/demo", base: "abc", at: 1_790_000_000 },
        plan: state.plan ? { version: 1, text: "## Plan\n\nRotate the refresh tokens.", paths: [], hash: "h", at: 1 } : null,
        places: [
          {
            folder: "/projects/demo",
            base: "abc",
            start: "abc",
            head: "def",
            tree: { ok: "tree" },
            change: { ok: "change" },
            changed: { ok: state.changed ? ["src/tokens.ts"] : [] },
            merged: state.merged ?? false,
          },
        ],
        gone: [],
        paths: [],
        gates: state.gates.map((gate, index) => ({
          gate: { id: index + 1, who: gate.who, when: gate.when, touches: null, rounds: 3, added: false },
          standing: gate.standing ?? "waiting",
          asks: gate.asks ?? 0,
          atLimit: gate.atLimit ?? false,
          reason: `${gate.who} has not reviewed the ${gate.when}`,
          verdict: null,
          waiver: null,
          kept: null,
          folders: [],
        })),
        members: state.members ?? [],
        handedOver: state.handedOver ?? null,
        line: "",
        buildingHeld: null,
        handingOverHeld: null,
        uncommittedHeld: null,
        waitsForTheUser: false,
      };
      w.__runChanged({ lead });
    },
    [lead, state, team] as const,
  );
}

async function lead(page: Page, settings: Record<string, unknown> = {}) {
  await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"], teams: [team], ...settings } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await page.locator("[data-testid='more-chip']:visible").click();
  await page.getByTestId("more-option").filter({ hasText: "Agent" }).click();
  await page.getByTestId("agent-option").filter({ hasText: "Ship with checks" }).click();
  await page.getByTestId("composer-input").fill("Add refresh tokens to API sessions");
  await page.keyboard.press("Enter");
  await expect.poll(async () => (await tokens(page)).length).toBeGreaterThan(0);
  return (await tokens(page)).at(-1)!;
}

export { team, tokens, lead, tell };
