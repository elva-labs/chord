import { beforeEach, describe, expect, it, vi } from "vitest";
import { SIGNED_OUT, type AccountOverview } from "$lib/core";
import { adoptOverview, chordAccount, reset } from "$lib/chordAccount.svelte";
import {
  askEverywhere,
  cancelEverywhere,
  closeDelete,
  deleteAccount,
  exportData,
  fileManager,
  leaving,
  openDelete,
  progressWords,
  resetLeaving,
  showExport,
  signOutEverywhere,
  sizeWords,
  today,
  typedMatches,
} from "$lib/accountLeaving.svelte";

let seq = 0;
function told(overview: AccountOverview): AccountOverview {
  return { ...overview, seq: ++seq };
}

const SIGNED_IN: AccountOverview = {
  ...SIGNED_OUT,
  loaded: true,
  signedIn: true,
  login: "octo",
  keys: "held",
  sync: { state: "running" },
};

const fake = {
  calls: [] as unknown[][],
  overview: SIGNED_IN,
  everywhere: { outcome: "signedOut" } as unknown,
  deleted: { outcome: "deleted" } as unknown,
  exported: null as unknown,
  fails: null as string | null,
  progress: null as ((progress: unknown) => void) | null,
};

vi.mock("$lib/core", async (original) => ({
  ...(await original<typeof import("$lib/core")>()),
  core: () => ({
    accountOverview: async () => told(fake.overview),
    accountSignOutEverywhere: async () => {
      fake.calls.push(["everywhere"]);
      if (fake.fails !== null) throw new Error(fake.fails);
      return fake.everywhere;
    },
    accountDelete: async (login: string) => {
      fake.calls.push(["delete", login]);
      if (fake.fails !== null) throw new Error(fake.fails);
      return fake.deleted;
    },
    accountSignInCancel: async () => {
      fake.calls.push(["signInCancel"]);
    },
    accountExport: async (day: string) => {
      fake.calls.push(["export", day]);
      fake.progress?.({ stage: "settings", done: 1, total: 4 });
      if (fake.fails !== null) throw new Error(fake.fails);
      return fake.exported;
    },
    onAccountExportProgress: async (handler: (progress: unknown) => void) => {
      fake.progress = handler;
      return () => {
        fake.calls.push(["stopProgress"]);
        fake.progress = null;
      };
    },
    revealPath: async (path: string) => {
      fake.calls.push(["reveal", path]);
    },
  }),
}));

beforeEach(() => {
  reset();
  resetLeaving();
  fake.calls = [];
  fake.overview = SIGNED_IN;
  fake.everywhere = { outcome: "signedOut" };
  fake.deleted = { outcome: "deleted" };
  fake.fails = null;
  fake.exported = { path: "/home/me/Downloads/chord-export-2026-12-05.zip", name: "chord-export-2026-12-05.zip", bytes: 2048 };
  adoptOverview(told(SIGNED_IN));
});

describe("signing out everywhere", () => {
  it("closes the question once done and takes the overview that says so", async () => {
    fake.overview = { ...SIGNED_IN, signedOutEverywhere: "thisMachine" };
    askEverywhere();
    await signOutEverywhere();
    expect(leaving.everywhereAsked).toBe(false);
    expect(leaving.everywhereUnknown).toBe(false);
    expect(chordAccount.overview.signedOutEverywhere).toBe("thisMachine");
  });

  it("keeps the question open saying no answer came", async () => {
    fake.everywhere = { outcome: "unknown" };
    askEverywhere();
    await signOutEverywhere();
    expect(leaving.everywhereAsked).toBe(true);
    expect(leaving.everywhereUnknown).toBe(true);
    cancelEverywhere();
    expect(leaving.everywhereUnknown).toBe(false);
  });

  it("says a failure in the words of the sign-out", async () => {
    fake.fails = "network unreachable";
    askEverywhere();
    await signOutEverywhere();
    expect(leaving.everywhereError).toMatch(/Chord could not reach your account/);
    expect(leaving.everywhereBusy).toBe(false);
  });
});

describe("deleting the account", () => {
  it("compares the login as GitHub does, and never against an empty login", () => {
    expect(typedMatches(" Octo ", "octo")).toBe(true);
    expect(typedMatches("oct", "octo")).toBe(false);
    expect(typedMatches("", "")).toBe(false);
  });

  it("asks nothing until the login is typed", async () => {
    openDelete();
    leaving.typed = "someone";
    await deleteAccount();
    expect(fake.calls).toEqual([]);
  });

  it("closes the dialog once deleted and says so on the page", async () => {
    fake.overview = SIGNED_OUT;
    openDelete();
    leaving.typed = "octo";
    await deleteAccount();
    expect(fake.calls).toEqual([["delete", "octo"]]);
    expect(leaving.deleteOpen).toBe(false);
    expect(leaving.deleted).toBe(true);
    expect(chordAccount.overview.signedIn).toBe(false);
  });

  it.each([
    [{ outcome: "cancelled" }, "Not deleted. The sign-in with GitHub was cancelled."],
    [{ outcome: "otherLogin", login: "other" }, "Not deleted. You signed in as other, not octo."],
    [{ outcome: "otherLogin", login: null }, "Not deleted. You signed in to another Chord account in the browser."],
  ])("keeps the dialog open saying why nothing was deleted: %o", async (answer, words) => {
    fake.deleted = answer;
    openDelete();
    leaving.typed = "octo";
    await deleteAccount();
    expect(leaving.deleteOpen).toBe(true);
    expect(leaving.deleteError).toBe(words);
    expect(leaving.deleteStage).toBe("type");
  });

  it("says no answer came and can be asked again", async () => {
    fake.deleted = { outcome: "unknown" };
    openDelete();
    leaving.typed = "octo";
    await deleteAccount();
    expect(leaving.deleteUnknown).toBe(true);
    fake.deleted = { outcome: "deleted" };
    await deleteAccount();
    expect(leaving.deleteOpen).toBe(false);
  });

  it("ends the sign-in it waits on when closed", async () => {
    openDelete();
    leaving.deleteStage = "signIn";
    closeDelete();
    await Promise.resolve();
    expect(fake.calls).toEqual([["signInCancel"]]);
    expect(leaving.deleteOpen).toBe(false);
  });
});

describe("exporting", () => {
  it("follows the progress and keeps where the file went", async () => {
    const seen: string[] = [];
    const run = exportData();
    seen.push(leaving.export.state);
    await run;
    expect(leaving.export).toEqual({ state: "done", exported: fake.exported });
    expect(fake.calls).toContainEqual(["export", today()]);
    expect(fake.calls).toContainEqual(["stopProgress"]);
    expect(seen).toEqual(["running"]);
    showExport();
    expect(fake.calls).toContainEqual(["reveal", "/home/me/Downloads/chord-export-2026-12-05.zip"]);
  });

  it("goes back to idle when cancelled, and says a failure", async () => {
    fake.exported = null;
    await exportData();
    expect(leaving.export).toEqual({ state: "idle" });
    fake.fails = "disk full";
    await exportData();
    expect(leaving.export).toEqual({ state: "failed", text: "The export did not finish. Disk full." });
  });
});

describe("the words", () => {
  it("names the day, the sizes and the stages", () => {
    expect(today(new Date(2026, 0, 3))).toBe("2026-01-03");
    expect(sizeWords(900)).toBe("900 bytes");
    expect(sizeWords(12_400)).toBe("12 KB");
    expect(sizeWords(950_000_000)).toBe("950.0 MB");
    expect(sizeWords(1_200_000_000)).toBe("1.2 GB");
    expect(progressWords(null)).toBe("Reading your account");
    expect(progressWords({ stage: "transcripts", done: 212, total: 640 })).toBe(
      "Fetching transcripts, 212 of 640 sessions",
    );
    expect(progressWords({ stage: "history", done: 1, total: null })).toBe("Fetching earlier versions, 1 version");
    expect(progressWords({ stage: "writing", done: 0, total: null })).toBe("Writing the file");
  });

  it("names the file manager by the system", () => {
    expect(fileManager("MacIntel")).toBe("Finder");
    expect(fileManager("Win32")).toBe("Explorer");
    expect(fileManager("Linux x86_64")).toBe("Files");
  });
});
