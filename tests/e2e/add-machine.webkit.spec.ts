import { expect, test, type Page } from "@playwright/test";
import { installFakeCore, PROJECT } from "./fake";

// Adding a computer, a server or a phone on Your machines, against the
// fake core's account: the rows and their steps, signing in, what stands in
// the way, and the questions asked in the rows. It runs in WebKit as well,
// the app's webview on macOS, since most of it is about who has the
// keyboard: keys go to whatever holds the focus, never to a field itself.

const SECONDS = () => Math.floor(Date.now() / 1000);
const HERE = { id: "here", label: "Studio MacBook", platform: "macos", version: "1.0.0-test", registered: 0, lastSeen: SECONDS(), current: true, addedBy: null };
const IMAC = { ...HERE, id: "imac", label: "Kitchen iMac", current: false };
const PIXEL = { ...IMAC, id: "pixel", label: "Pixel 9", platform: "android" };

type Win = Record<string, (value?: unknown) => void> & { __accountCalls: unknown[][] };

const tell = (page: Page, name: string, value?: unknown) =>
  page.evaluate(([name, value]) => void (window as unknown as Win)[name as string](value), [name, value] as const);
const calls = (page: Page) => page.evaluate(() => (window as unknown as Win).__accountCalls);
const id = (page: Page, testid: string) => page.getByTestId(testid);

const asking = (pairing: string, platform: string) => ({
  pairing, platform, version: "1.0.0", created: SECONDS(), expires: SECONDS() + 600,
});

interface State {
  account?: Record<string, unknown> | null;
  machines?: unknown[];
  relay?: Record<string, unknown>;
}

const SIGNED_IN = { signedIn: true, login: "maja-lind", keys: "held", sync: { state: "running" } };

async function open(page: Page, { account = {}, machines = [HERE], relay = { state: "connected" } }: State = {}) {
  await installFakeCore(page, { open: [PROJECT] });
  await page.addInitScript((relay) => localStorage.setItem("fake.relay", JSON.stringify({ relay, machines: [] })), relay);
  await page.goto("/");
  await page.waitForFunction(() => "__openSettings" in window);
  await tell(page, "__setAccountMachines", machines);
  await tell(page, "__setAccountOverview", account === null ? {} : { ...SIGNED_IN, ...account });
  await tell(page, "__openSettings");
  await id(page, "settings-tab-machines").click();
  await expect(id(page, "settings-machines")).toBeVisible();
}

const requests = (page: Page, ...requests: unknown[]) =>
  tell(page, "__setAccountOverview", { ...SIGNED_IN, requests });

const phoneAsks = (page: Page) =>
  tell(page, "__phone", {
    status: "request", code: null, qr: null, name: "Pixel 9", platform: "android", version: "1.0.0", asked: SECONDS(),
  });

/** The keyboard's place is put on an element, and keys go to it from there. */
async function press(page: Page, testid: string, key = "Enter") {
  await id(page, testid).focus();
  await page.keyboard.press(key);
}

/** Holds the core's answers to a call until `answer` lets the last one go,
    as a network does. `sent` counts what was asked. */
const hold = (page: Page, call: string) =>
  page.evaluate((call) => {
    const w = window as unknown as { __CHORD_CORE__: Record<string, (...a: unknown[]) => Promise<unknown>>; __sent: number; __answer: (ok: boolean) => void };
    const was = w.__CHORD_CORE__[call].bind(w.__CHORD_CORE__);
    w.__sent = 0;
    w.__CHORD_CORE__[call] = (...given) => {
      w.__sent++;
      return new Promise((resolve, reject) => {
        w.__answer = (ok) => (ok ? resolve(was(...given)) : reject(new Error("the server said no")));
      });
    };
  }, call);
const answer = (page: Page, ok: boolean) => tell(page, "__answer", ok);
const sent = (page: Page) => page.evaluate(() => (window as unknown as { __sent: number }).__sent);

/** The steps the row shows now, and no other's. */
async function onlyOpen(page: Page, kind: string | null) {
  for (const one of ["computer", "server", "phone"]) {
    await expect(id(page, `add-${one}`)).toHaveAttribute("aria-expanded", String(one === kind));
    await expect(id(page, `add-${one}-steps`)).toHaveCount(one === kind ? 1 : 0);
  }
}

test.describe("the rows", () => {
  test("are there with nothing in the list, one open at a time, by mouse", async ({ page }) => {
    await open(page);
    await expect(id(page, "add-device")).toHaveCount(0);
    await onlyOpen(page, null);
    await id(page, "add-computer").click();
    await onlyOpen(page, "computer");
    await expect(id(page, "add-releases")).toHaveAttribute("href", "https://github.com/elva-labs/chord/releases");
    await expect(id(page, "add-computer-steps")).toContainText("Chord asks on each computer whether your others may use it.");
    await id(page, "add-server").click();
    await onlyOpen(page, "server");
    await expect(id(page, "add-server-command")).toContainText("&& ~/.chord/bin/chord-remote sign-in");
    await expect(id(page, "add-homebrew")).toHaveAttribute("href", /docs\/remote\.md#setting-up-a-server$/);
    await id(page, "add-phone").click();
    await onlyOpen(page, "phone");
    await expect(id(page, "phone-app-qr")).toBeVisible();
    // A development build has no file of its own version on a release.
    await expect(id(page, "phone-app-caption")).toHaveText("Opens the releases");
    expect(await page.evaluate(() => (window as unknown as { __qrCodes: string[] }).__qrCodes.at(-1))).toBe(
      "https://github.com/elva-labs/chord/releases",
    );
    await id(page, "add-phone").click();
    await onlyOpen(page, null);
  });

  test("open and close from the keyboard, which stays on the row", async ({ page }) => {
    await open(page);
    await press(page, "add-server");
    await onlyOpen(page, "server");
    await page.keyboard.press("Space");
    await onlyOpen(page, null);
    await expect(id(page, "add-server")).toBeFocused();
    await press(page, "add-phone", "Space");
    await press(page, "phone-start");
    await expect(id(page, "phone-short")).toHaveText("HX4F 9KQ2");
    await expect(id(page, "phone-app")).toHaveCount(0);
    await expect(id(page, "phone-hide")).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(id(page, "phone-app-qr")).toBeVisible();
    expect(await calls(page)).toEqual([["phoneStart"], ["phoneCancel", "pair-1"]]);
  });

  test("stand under one row once something is in the list", async ({ page }) => {
    await open(page, { machines: [HERE, IMAC] });
    await expect(id(page, "machine-row")).toHaveCount(1);
    await expect(id(page, "add-computer")).toHaveCount(0);
    await press(page, "add-device");
    await onlyOpen(page, null);
    await expect(id(page, "add-device")).toHaveAttribute("aria-expanded", "true");
    await page.keyboard.press("Enter");
    await expect(id(page, "add-computer")).toHaveCount(0);
  });

  test("being read stay when a first machine comes to the list", async ({ page }) => {
    await open(page);
    await id(page, "add-server").click();
    await tell(page, "__setRelay", {
      relay: { state: "connected" },
      machines: [{ device: "lab", machine: "m-lab", name: "lab", platform: "linux", state: "online", choosable: true, chordVersion: "1.0.0-test", lastSeen: SECONDS() }],
    });
    await expect(id(page, "machine-row")).toHaveCount(1);
    await onlyOpen(page, "server");
  });

  test("leave a computer only while opening machines is off", async ({ page }) => {
    await open(page, { relay: { state: "off" } });
    await expect(id(page, "relay-head")).toContainText("not on for your account yet");
    await expect(id(page, "add-server")).toBeDisabled();
    await expect(id(page, "add-phone")).toBeDisabled();
    await expect(id(page, "add-computer-line")).toHaveText(
      "Keeps your settings on both. Its sessions cannot be opened from here yet.",
    );
    await id(page, "add-computer").click();
    await expect(id(page, "add-computer-steps")).not.toContainText("whether your others may use it");
    await requests(page, asking("p1", "linux"));
    await expect(id(page, "add-computer-asks").getByTestId("request-row-code")).toBeVisible();
  });

  test("fit a narrow window with everything open", async ({ page }) => {
    await page.setViewportSize({ width: 800, height: 600 });
    await open(page, { machines: [HERE, IMAC] });
    await id(page, "add-device").click();
    const fits = () => id(page, "settings-scroll").evaluate((el) => el.scrollWidth <= el.clientWidth);
    for (const kind of ["computer", "server", "phone"]) {
      await id(page, `add-${kind}`).click();
      await expect(id(page, `add-${kind}-steps`)).toBeInViewport();
      expect(await fits(), kind).toBe(true);
    }
    await requests(page, asking("p1", "macos"), asking("p2", "linux"));
    await expect(id(page, "request-row-code")).toHaveCount(2);
    expect(await fits(), "two questions").toBe(true);
  });
});

test.describe("before anything can be added", () => {
  test("signed out, it says why to sign in, and signs in here", async ({ page }) => {
    await open(page, { account: null });
    await expect(id(page, "relay-head")).toContainText(
      "Sign in to use your sessions from your phone and other computers, and to keep your settings on each.",
    );
    await expect(id(page, "add-computer")).toHaveCount(0);
    await page.evaluate(() => Object.assign(window, { __signInWaits: true }));
    await press(page, "machines-sign-in");
    await expect(id(page, "relay-head")).toContainText("Finish signing in with GitHub in your browser.");
    // A held or second Enter does not cancel what the first began.
    await expect(id(page, "machines-sign-in-cancel")).toBeFocused();
    await page.keyboard.press("Enter");
    expect(await calls(page)).toEqual([["signIn"]]);
    await tell(page, "__finishSignIn", "signedIn");
    await expect(id(page, "add-first-row")).toContainText("Setting up this machine");
    await tell(page, "__setAccountOverview", SIGNED_IN);
    await expect(id(page, "add-computer")).toBeEnabled();
  });

  test("a sign-in cancelled goes back, and one that failed says why", async ({ page }) => {
    await open(page, { account: null });
    await page.evaluate(() => Object.assign(window, { __signInWaits: true }));
    await id(page, "machines-sign-in").click();
    await id(page, "machines-sign-in-cancel").click();
    await expect(id(page, "machines-sign-in")).toBeVisible();
    await expect(id(page, "machines-sign-in-error")).toHaveCount(0);
    await id(page, "machines-sign-in").click();
    await expect(id(page, "machines-sign-in-cancel")).toBeVisible();
    await tell(page, "__finishSignIn", { fails: "the browser did not answer" });
    await expect(id(page, "machines-sign-in-error")).toContainText("The browser did not answer.");
    await id(page, "machines-sign-in").click();
    await expect(id(page, "machines-sign-in-error")).toHaveCount(0);
  });

  test("an account key not saved comes first", async ({ page }) => {
    await open(page);
    await tell(page, "__setAccountOverview", { ...SIGNED_IN, keyUnshown: true });
    await expect(id(page, "add-first-row")).toContainText("Save your account key first");
    await expect(id(page, "add-computer")).toHaveCount(0);
    await press(page, "add-first");
    await expect(id(page, "account-set-up")).toBeVisible();
  });

  test("a machine not set up is set up first", async ({ page }) => {
    await open(page);
    await tell(page, "__setAccountOverview", { ...SIGNED_IN, keys: "notHere" });
    await expect(id(page, "add-first-row")).toContainText("Set up this machine first");
    await expect(id(page, "add-first")).toBeVisible();
  });
});

test.describe("a machine that asks", () => {
  test("asks in the row being followed, is let in, and is in the list", async ({ page }) => {
    await open(page);
    await id(page, "add-server").click();
    await requests(page, asking("p1", "linux"));
    const row = id(page, "add-server-asks");
    await expect(row).toContainText("A machine wants to join your account");
    await expect(row).toContainText("Linux · Chord 1.0.0 · Asked just now");
    await expect(row).toContainText("Do this only if you are signing in there now.");
    await expect(id(page, "add-server-steps")).toHaveCount(0);
    await expect(id(page, "request-row-approve")).toBeDisabled();
    await id(page, "request-row-code").click();
    await page.keyboard.type("482913");
    await expect(id(page, "request-row-code")).toHaveValue("482 913");
    await page.keyboard.press("Enter");
    await expect(row.getByTestId("answer-row")).toHaveAttribute("data-state", "waiting");
    // The keyboard goes to the row it was in, and a second Enter does nothing.
    await expect(id(page, "add-server")).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(row).toBeVisible();
    expect(await calls(page)).toEqual([["requestApprove", "p1", "482913"]]);

    await tell(page, "__setAccountMachines", [HERE, IMAC]);
    await tell(page, "__setAccountOverview", {
      ...SIGNED_IN,
      answers: [{ pairing: "p1", state: "joined", label: "Kitchen iMac", suggestNewKey: false }],
    });
    await expect(id(page, "answer-row")).toContainText("Kitchen iMac has joined your account");
    await expect(id(page, "machine-row")).toHaveCount(1);
    await expect(id(page, "add-server")).toHaveCount(0);
    await expect(id(page, "add-device")).toBeFocused();
    await press(page, "answer-row-button");
    await expect(id(page, "answer-row")).toHaveCount(0);
    await expect(id(page, "add-device")).toBeFocused();
  });

  test("turned away leaves the steps, and how it ended until it is closed", async ({ page }) => {
    await open(page);
    await requests(page, asking("p1", "macos"));
    await expect(id(page, "add-computer")).toHaveAttribute("aria-expanded", "true");
    await press(page, "request-row-not-me", "Space");
    await expect(id(page, "answer-row")).toHaveAttribute("data-state", "notMe");
    await onlyOpen(page, "computer");
    await expect(id(page, "add-computer")).toBeFocused();
    await id(page, "answer-row-button").first().click();
    await expect(id(page, "answer-row")).toHaveCount(0);
    expect(await calls(page)).toEqual([["requestNotMe", "p1"], ["answerDismiss", "p1"]]);
  });

  test("does not take the keyboard from a name being typed", async ({ page }) => {
    await open(page);
    await id(page, "machine-rename").click();
    const field = id(page, "machine-name-field");
    await expect(field).toBeFocused();
    await page.keyboard.type("Home ");
    await requests(page, asking("p1", "macos"));
    await expect(id(page, "request-row-code")).toBeVisible();
    await expect(field).toBeFocused();
    await page.keyboard.type("Mac");
    await expect(field).toHaveValue("Home Mac");
    await expect(id(page, "request-row-code")).toHaveValue("");
  });

  test("does not move the page under a name being typed", async ({ page }) => {
    await page.setViewportSize({ width: 1000, height: 380 });
    await open(page);
    await id(page, "machine-rename").click();
    const scroll = id(page, "settings-scroll");
    await scroll.evaluate((el) => (el.scrollTop = 0));
    await requests(page, asking("p1", "linux"));
    await expect(id(page, "request-row-code")).toBeVisible();
    expect(await scroll.evaluate((el) => el.scrollTop)).toBe(0);
    await page.keyboard.press("Escape");
    await expect(id(page, "request-row-code")).toBeInViewport();
  });

  test("two at once each have their own row and code", async ({ page }) => {
    await open(page);
    await id(page, "add-computer").click();
    await requests(page, asking("p1", "windows"));
    const first = id(page, "add-computer-asks").getByTestId("request-row-code").first();
    await first.click();
    await page.keyboard.type("111");
    await page.keyboard.press("Enter");
    // The second comes while the first's code is being typed.
    await requests(page, asking("p1", "windows"), asking("p2", "macos"));
    await expect(id(page, "request-row-code")).toHaveCount(2);
    await expect(first).toBeFocused();
    await page.keyboard.type("222");
    await expect(first).toHaveValue("111 222");
    await page.keyboard.press("Enter");
    await page.keyboard.press("Enter");
    await expect(id(page, "answer-row")).toHaveAttribute("data-state", "waiting");
    await expect(id(page, "request-row-code")).toHaveCount(1);
    await expect(id(page, "request-row-code")).toHaveValue("");
    expect(await calls(page)).toEqual([["requestApprove", "p1", "111222"]]);
  });

  test("keeps its question and the code typed while another row is opened", async ({ page }) => {
    await open(page);
    await requests(page, asking("p1", "linux"));
    await id(page, "request-row-code").fill("4829");
    await id(page, "add-phone").click();
    await expect(id(page, "add-phone-steps")).toBeVisible();
    await expect(id(page, "add-server-asks").getByTestId("request-row-code")).toHaveValue("482 9");
  });

  test("closed by hand, the row says that one asks", async ({ page }) => {
    await open(page);
    await requests(page, asking("p1", "macos"));
    await press(page, "add-computer");
    await expect(id(page, "add-computer-asks")).toHaveCount(0);
    await expect(id(page, "add-computer-line")).toHaveText("A machine asks to join");
    await page.keyboard.press("Enter");
    await expect(id(page, "request-row-code")).toBeVisible();
  });

  test("is said at Your machines while another part is open, and a click goes to it", async ({ page }) => {
    await open(page, { machines: [HERE, IMAC] });
    await id(page, "settings-tab-appearance").click();
    await requests(page, asking("p1", "macos"));
    await expect(id(page, "settings-tab-joining")).toHaveText("A machine asks to join");
    await expect(id(page, "settings-heading")).toHaveText("Appearance");
    await id(page, "settings-tab-joining").click();
    await expect(id(page, "request-row-code")).toBeInViewport();
    await expect(id(page, "request-row-code")).not.toBeFocused();
  });
});

test.describe("a phone that asks", () => {
  test("has an empty field in the row, and a press meant for the code adds nothing", async ({ page }) => {
    await open(page);
    await id(page, "add-phone").click();
    await press(page, "phone-start");
    await expect(id(page, "phone-hide")).toBeFocused();
    await phoneAsks(page);
    const row = id(page, "add-phone-asks");
    await expect(row).toContainText("A phone wants to join your account");
    await expect(row).toContainText("Pixel 9 · Android · sent its key just now");
    await expect(id(page, "phone-digits")).toHaveValue("");
    await expect(id(page, "add-phone")).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(row).toBeVisible();
    await id(page, "phone-digits").fill("482913");
    await expect(id(page, "phone-add")).toBeEnabled();
    await press(page, "phone-add");
    await expect(row.getByTestId("phone-said")).toContainText("Adding Pixel 9");
    await tell(page, "__setAccountMachines", [HERE, PIXEL]);
    await tell(page, "__phone", { status: "added", device: "pixel" });
    await expect(id(page, "machine-row")).toContainText("Pixel 9");
    await expect(id(page, "host-open-ask")).toBeVisible();
    await expect(id(page, "add-phone")).toHaveCount(0);
    expect(await calls(page)).toEqual([["phoneStart"], ["phoneAdd", "pair-1", "482913"]]);
  });

  test("turned away goes back to the steps", async ({ page }) => {
    await open(page);
    await id(page, "add-phone").click();
    await id(page, "phone-start").click();
    await phoneAsks(page);
    await id(page, "phone-not-me").click();
    await expect(id(page, "phone-said")).toContainText("The phone was turned away");
    await expect(id(page, "add-phone-steps")).toBeVisible();
    await id(page, "phone-said-button").click();
    await expect(id(page, "phone-said")).toHaveCount(0);
  });

  test("a code that ran out makes way for a new one, and goes with the row", async ({ page }) => {
    await open(page);
    await id(page, "add-phone").click();
    await press(page, "phone-start");
    await expect(id(page, "phone-code")).toBeVisible();
    await tell(page, "__phone", { status: "expired", code: null, qr: null });
    await expect(id(page, "phone-step-code")).toContainText("The code ran out before a phone used it.");
    await expect(id(page, "phone-app-qr")).toBeVisible();
    await expect(id(page, "phone-start")).toBeFocused();
    await expect(id(page, "phone-start")).toHaveText("New code");
    await id(page, "add-phone").click();
    await id(page, "add-phone").click();
    await expect(id(page, "phone-start")).toHaveText("Show code");
    await press(page, "phone-start");
    await expect(id(page, "phone-code")).toBeVisible();
  });

  test("is not put away with the code that ran out before it", async ({ page }) => {
    await open(page);
    await id(page, "add-phone").click();
    await id(page, "phone-start").click();
    await tell(page, "__phone", { status: "expired", code: null, qr: null });
    await expect(id(page, "phone-start")).toHaveText("New code");
    await phoneAsks(page);
    await expect(id(page, "phone-add")).toBeDisabled();
    expect(await calls(page)).toEqual([["phoneStart"]]);
  });

  test("and a computer at once are both asked about", async ({ page }) => {
    await open(page);
    await id(page, "add-phone").click();
    await id(page, "phone-start").click();
    await phoneAsks(page);
    await expect(id(page, "phone-digits")).toBeVisible();
    await page.evaluate((request) => {
      const w = window as unknown as Record<string, (value: unknown) => void>;
      w.__setAccountOverview({
        signedIn: true, login: "maja-lind", keys: "held", sync: { state: "running" }, requests: [request],
        phone: { status: "request", pairing: "pair-1", code: null, qr: null, expires: 0, name: "Pixel 9", platform: "android", version: "1.0.0", asked: request.created, device: null, suggestNewKey: false, error: null },
      });
    }, asking("p1", "macos"));
    await expect(id(page, "add-computer-asks")).toBeVisible();
    await expect(id(page, "phone-digits")).toBeVisible();
  });
});

test.describe("while an answer is on its way", () => {
  const BUTTONS = [
    { name: "Approve", call: "accountRequestApprove", button: "request-row-approve", error: "The answer did not go through.", row: "add-computer" },
    { name: "Not me", call: "accountRequestNotMe", button: "request-row-not-me", error: "The answer did not go through.", row: "add-computer" },
    { name: "a phone's Add", call: "accountPhoneAdd", button: "phone-add", error: "The phone was not added.", row: "add-phone" },
    { name: "a phone's Not me", call: "accountPhoneNotMe", button: "phone-not-me", error: "It did not go through.", row: "add-phone" },
  ];
  for (const { name, call, button, error, row } of BUTTONS) {
    test(`${name} keeps the keyboard, also when it fails, and then gives it to the row`, async ({ page }) => {
      await open(page);
      await hold(page, call);
      if (button.startsWith("phone")) await phoneAsks(page);
      else {
        await requests(page, asking("p1", "macos"));
        await id(page, "request-row-code").fill("482913");
      }
      if (button === "phone-add") await id(page, "phone-digits").fill("482913");
      await expect(id(page, button)).toBeEnabled();
      await press(page, button);
      await expect(id(page, button)).toHaveAttribute("aria-disabled", "true");
      await expect(id(page, button)).toBeFocused();
      await page.keyboard.press("Enter");
      await id(page, button).dispatchEvent("click");
      expect(await sent(page)).toBe(1);
      await answer(page, false);
      await expect(id(page, `${row}-asks`)).toContainText(error);
      await expect(id(page, button)).toHaveAttribute("aria-disabled", "false");
      await expect(id(page, button)).toBeFocused();
      await page.keyboard.press("Enter");
      await expect(id(page, button)).toHaveAttribute("aria-disabled", "true");
      expect(await sent(page)).toBe(2);
      await answer(page, true);
      await expect(id(page, button)).toHaveCount(0);
      await expect(id(page, row)).toBeFocused();
      await page.keyboard.press("Escape");
      await expect(id(page, "settings-title")).toHaveCount(0);
    });
  }

  test("more Enters in the code field send nothing", async ({ page }) => {
    await open(page);
    await hold(page, "accountRequestApprove");
    await requests(page, asking("p1", "macos"));
    await id(page, "request-row-code").fill("482913");
    for (let i = 0; i < 3; i++) await press(page, "request-row-code");
    expect(await sent(page)).toBe(1);
  });

  test("a phone's password keeps the keyboard", async ({ page }) => {
    await open(page);
    await tell(page, "__setAccountKey", { password: "hunter2" });
    await phoneAsks(page);
    await id(page, "phone-digits").fill("482913");
    await expect(id(page, "phone-add")).toBeEnabled();
    await press(page, "phone-add");
    const field = id(page, "key-ask-password");
    await expect(field).toBeFocused();
    await hold(page, "accountPhoneAdd");
    await page.keyboard.type("hunter2");
    await page.keyboard.press("Enter");
    await expect(id(page, "key-ask")).toHaveAttribute("data-busy", "true");
    await expect(field).toBeFocused();
    await page.keyboard.press("Enter");
    // Escape does not close what is being checked, nor the settings.
    await page.keyboard.press("Escape");
    await expect(field).toBeVisible();
    expect(await sent(page)).toBe(1);
    await answer(page, true);
    await expect(id(page, "phone-said")).toContainText("Adding Pixel 9");
    await expect(id(page, "add-phone")).toBeFocused();
  });
});

test.describe("a press that was not meant", () => {
  test("a held Enter sends the code once", async ({ page }) => {
    await open(page);
    await hold(page, "accountRequestApprove");
    await requests(page, asking("p1", "macos"));
    await id(page, "request-row-code").fill("482913");
    await id(page, "request-row-code").focus();
    await page.keyboard.down("Enter");
    await answer(page, false);
    await expect(id(page, "add-computer-asks").getByRole("alert")).toBeVisible();
    for (let i = 0; i < 5; i++) await page.keyboard.down("Enter");
    await page.keyboard.up("Enter");
    expect(await sent(page)).toBe(1);
  });

  test("a held Enter presses a button once", async ({ page }) => {
    await open(page);
    await hold(page, "accountRequestNotMe");
    await requests(page, asking("p1", "macos"));
    await id(page, "request-row-not-me").focus();
    await page.keyboard.down("Enter");
    await answer(page, false);
    await expect(id(page, "add-computer-asks").getByRole("alert")).toBeVisible();
    for (let i = 0; i < 5; i++) await page.keyboard.down("Enter");
    await page.keyboard.up("Enter");
    expect(await sent(page)).toBe(1);
  });

  test("the second click of two does not undo or repeat the first", async ({ page }) => {
    await open(page, { account: null });
    await page.evaluate(() => Object.assign(window, { __signInWaits: true }));
    await id(page, "machines-sign-in").dblclick();
    await expect(id(page, "machines-sign-in-cancel")).toBeVisible();
    expect(await calls(page)).toEqual([["signIn"]]);
    await tell(page, "__finishSignIn", "signedIn");
    await tell(page, "__setAccountOverview", SIGNED_IN);
    await id(page, "add-phone").click();
    await id(page, "phone-start").dblclick();
    await expect(id(page, "phone-hide")).toBeVisible();
    expect(await calls(page)).toEqual([["signIn"], ["phoneStart"]]);
  });

  test("a question that goes takes nothing from the field being typed in", async ({ page }) => {
    await open(page);
    await requests(page, asking("p1", "macos"));
    await id(page, "request-row-code").click();
    await id(page, "machine-rename").click();
    await expect(id(page, "machine-name-field")).toBeFocused();
    await requests(page);
    await expect(id(page, "request-row-code")).toHaveCount(0);
    await expect(id(page, "machine-name-field")).toBeFocused();
  });
});

test.describe("a question", () => {
  test("holds the rows open, and the row that opens them says so", async ({ page }) => {
    await open(page, { machines: [HERE, IMAC] });
    await requests(page, asking("p1", "macos"));
    const add = id(page, "add-device");
    await expect(add).toHaveAttribute("aria-disabled", "true");
    await expect(add).toHaveCSS("cursor", "default");
    const colour = () => add.locator(".s-name").evaluate((el) => getComputedStyle(el).color);
    const held = await colour();
    await press(page, "add-device");
    await expect(id(page, "request-row-code")).toBeVisible();
    await requests(page);
    await expect(add).toHaveAttribute("aria-disabled", "false");
    await expect(add).toHaveAttribute("aria-expanded", "false");
    expect(await colour()).not.toBe(held);
    await add.click();
    await expect(id(page, "add-computer")).toBeVisible();
  });

  test("that goes while its code is typed says how it ended", async ({ page }) => {
    await open(page);
    await requests(page, asking("p1", "macos"), { ...asking("p2", "macos"), expires: SECONDS() - 1 });
    await id(page, "request-row-code").nth(0).fill("48");
    await id(page, "request-row-code").nth(1).fill("48");
    await requests(page);
    await expect(id(page, "answer-row")).toHaveCount(2);
    await expect(id(page, "answer-row").nth(0)).toContainText("The machine no longer asks");
    await expect(id(page, "answer-row").nth(1)).toContainText("The request ran out");
    await id(page, "answer-row-button").nth(0).click();
    await expect(id(page, "answer-row")).toHaveCount(1);
    await expect(id(page, "answer-row")).toContainText("The request ran out");
    expect(await calls(page)).toEqual([]);
  });

  test("has a line between its name and its code or digits", async ({ page }) => {
    await open(page);
    await requests(page, asking("p1", "macos"));
    const line = (testid: string) =>
      id(page, testid).evaluate((el) => getComputedStyle(el.closest(".s-inset")!).borderTopWidth);
    expect(await line("request-row-code")).toBe("1px");
    await phoneAsks(page);
    expect(await line("phone-digits")).toBe("1px");
  });
});
