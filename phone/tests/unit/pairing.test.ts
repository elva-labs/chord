import {
  cancelPairing,
  confirmPairing,
  endedWords,
  enterCode,
  followPairing,
  leaveScan,
  pairing,
  resetPairing,
  resetPhone,
  retryPairing,
  scanCode,
  typedCode,
  whyTyped,
} from "../../src/pairing.svelte";
import type { PairingEnded, PairingView } from "../../src/phone";
import { current, followHistory, push, resetRoute, route } from "../../src/route.svelte";
import { fakePhone } from "./fakePhone";

let stop = () => {};

beforeEach(() => {
  history.replaceState({ depth: 0 }, "");
  resetRoute();
  resetPairing();
  pairing.view = { state: "unpaired", ended: null };
  stop = followHistory();
});

afterEach(() => stop());

const joined: PairingView = { state: "joined", digits: "482 117", desktop: "studio", phone: "Pixel 9", trouble: false };

describe("a typed code", () => {
  it("is read as the account reads it", () => {
    expect(typedCode("hx4f-9kq2")).toBe("HX4F9KQ2");
    expect(typedCode("IL0O ilo")).toBe("1100110");
    expect(typedCode("U*#é AB")).toBe("AB");
    expect(typedCode("HX4F9KQ2Z7")).toBe("HX4F9KQ2");
  });
});

it.each([true, false])("answers only a pending computer confirmation (%s)", async (added) => {
  const { phone } = fakePhone();
  await confirmPairing(phone, added);
  expect(phone.pairConfirm).not.toHaveBeenCalled();
  pairing.view = { state: "confirm", number: 7 };
  await confirmPairing(phone, added);
  expect(phone.pairConfirm).toHaveBeenCalledWith(7, added);
  expect(pairing.view.state).toBe(added ? "paired" : "unpaired");
});

describe("the words", () => {
  it("say why each pairing ended, and nothing when none did", () => {
    const ends: PairingEnded[] = [
      "removed",
      "cancelled",
      "expired",
      "refused",
      "device-limit",
      "too-old",
      "broken",
      "unfinished",
      "failed",
    ];
    for (const ended of ends) expect(endedWords(ended)).toMatch(/\.$/);
    expect(endedWords("key-changed")).toBe("Your account got a new key. Add this phone again.");
    expect(endedWords("removed")).toContain("add it again from a desktop");
    expect(endedWords(null)).toBeNull();
  });

  it("say why the typed code opened in place of the camera", () => {
    expect(whyTyped("refused")).toContain("not allowed to use the camera");
    expect(whyTyped("no-camera")).toContain("no camera");
    expect(whyTyped("no-services")).toContain("Google's services");
    expect(whyTyped("cancelled")).toBeNull();
  });
});

describe("following the pairing", () => {
  it("takes the answer, and a change heard meanwhile over it", async () => {
    const fake = fakePhone();
    fake.setPairing({ state: "finishing", trouble: false });
    const unfollow = followPairing(fake.phone);
    await vi.waitFor(() => expect(pairing.view).toEqual({ state: "finishing", trouble: false }));
    fake.setPairing({ state: "paired", login: "maja" });
    expect(pairing.view).toEqual({ state: "paired", login: "maja" });
    unfollow();
    expect(fake.pairingListeners()).toBe(0);
  });

  it("goes back to the root once joined", async () => {
    const fake = fakePhone();
    followPairing(fake.phone);
    await vi.waitFor(() => expect(fake.pairingListeners()).toBe(1));
    push({ screen: "code" });
    fake.setPairing(joined);
    await vi.waitFor(() => expect(route.stack).toHaveLength(1));
  });

  it("drops a view older than the one it holds", async () => {
    const fake = fakePhone();
    fake.setPairing({ ...joined, number: 1 } as PairingView);
    followPairing(fake.phone);
    await vi.waitFor(() => expect(pairing.view.number).toBe(1));
    fake.phone.pairCancel = vi.fn(async () => ({ state: "unpaired", ended: null, number: 7 }) as PairingView);
    await cancelPairing(fake.phone);
    fake.setPairing({ ...joined, number: 6 } as PairingView);
    expect(pairing.view).toEqual({ state: "unpaired", ended: null, number: 7 });
    fake.setPairing({ state: "paired", login: "maja", number: 8 } as PairingView);
    expect(pairing.view.state).toBe("paired");
  });

  it("keeps the person where they are when told the state it was in", async () => {
    const fake = fakePhone();
    fake.setPairing({ state: "paired", login: "maja" });
    const unfollow = followPairing(fake.phone);
    await vi.waitFor(() => expect(pairing.view.state).toBe("paired"));
    push({ screen: "session", machine: "studio", token: "t1" });
    // As each unlock asks again.
    unfollow();
    followPairing(fake.phone);
    await vi.waitFor(() => expect(fake.phone.pairing).toHaveBeenCalledTimes(2));
    fake.setPairing({ state: "paired", login: "maja" });
    expect(route.stack).toHaveLength(2);
    expect(current()).toEqual({ screen: "session", machine: "studio", token: "t1" });
  });
});

describe("scanning", () => {
  it("goes on to Check the digits once the scanned code is joined", async () => {
    const fake = fakePhone();
    fake.scanEnds({ ended: "joined", view: joined });
    await scanCode(fake.phone);
    expect(pairing.view).toEqual(joined);
    await vi.waitFor(() => expect(route.stack).toHaveLength(1));
    expect(pairing.scanning).toBe(false);
  });

  it("opens the typed code in place of the camera, saying why", async () => {
    for (const ended of ["refused", "no-camera", "no-services"] as const) {
      resetRoute();
      const fake = fakePhone();
      fake.scanEnds({ ended });
      await scanCode(fake.phone);
      expect(current()).toEqual({ screen: "code" });
      expect(route.stack).toHaveLength(2);
      expect(pairing.why).toBe(whyTyped(ended));
    }
  });

  it("goes back to Welcome when cancelled, and puts the camera away as Scan is left", async () => {
    const fake = fakePhone();
    const scanned = scanCode(fake.phone);
    expect(current()).toEqual({ screen: "scan" });
    expect(pairing.scanning).toBe(true);
    leaveScan(fake.phone);
    await scanned;
    expect(fake.phone.pairScanCancel).toHaveBeenCalledTimes(1);
    await vi.waitFor(() => expect(route.stack).toHaveLength(1));
    expect(pairing.said).toBeNull();
  });

  it("asks the app to put the camera away each time Scan is left while it scans", async () => {
    const fake = fakePhone();
    // The first cancel is lost, as before the camera is up.
    fake.phone.pairScanCancel = vi.fn(async () => {});
    const scanned = scanCode(fake.phone);
    leaveScan(fake.phone);
    leaveScan(fake.phone);
    expect(fake.phone.pairScanCancel).toHaveBeenCalledTimes(2);
    fake.endScan({ ended: "cancelled" });
    await scanned;
    leaveScan(fake.phone);
    expect(fake.phone.pairScanCancel).toHaveBeenCalledTimes(2);
  });

  it("says why a scanned code did not go through, back on Welcome", async () => {
    const fake = fakePhone();
    fake.scanEnds(new Error("That code is not known or has run out."));
    await scanCode(fake.phone);
    expect(pairing.said).toBe("That code is not known or has run out.");
    await vi.waitFor(() => expect(route.stack).toHaveLength(1));
  });

  it("opens the camera once at a time", async () => {
    const fake = fakePhone();
    void scanCode(fake.phone);
    void scanCode(fake.phone);
    expect(fake.phone.pairScan).toHaveBeenCalledTimes(1);
    leaveScan(fake.phone);
  });
});

describe("a typed code sent", () => {
  it("is joined, and the page goes on to Check the digits", async () => {
    const fake = fakePhone();
    push({ screen: "code" });
    await enterCode(fake.phone, "HX4F9KQ2");
    expect(fake.phone.pairCode).toHaveBeenCalledWith("HX4F9KQ2");
    expect(pairing.view.state).toBe("joined");
    await vi.waitFor(() => expect(route.stack).toHaveLength(1));
  });

  it("says why it did not go through, and stays", async () => {
    const fake = fakePhone();
    fake.answerCode(new Error("That code is not known or has run out."));
    push({ screen: "code" });
    await enterCode(fake.phone, "HX4F9KQ2");
    expect(pairing.said).toBe("That code is not known or has run out.");
    expect(pairing.entering).toBe(false);
    expect(current()).toEqual({ screen: "code" });
  });
});

describe("cancelling", () => {
  it("goes back to Welcome with nothing said", async () => {
    const fake = fakePhone();
    pairing.view = joined;
    await cancelPairing(fake.phone);
    expect(pairing.view).toEqual({ state: "unpaired", ended: null });
  });

  it("too late, after the desktop's Add, changes nothing", async () => {
    const fake = fakePhone();
    pairing.view = { state: "finishing", trouble: false };
    fake.phone.pairCancel = async () => {
      throw { message: "No pairing is waiting." };
    };
    await cancelPairing(fake.phone);
    expect(pairing.view).toEqual({ state: "finishing", trouble: false });
  });
});


it("does not report completed pairing effects as failures when their answer is held by a lock", async () => {
  const fake = fakePhone();
  for (const method of ["pairReset", "pairRetry", "pairCode", "pairCancel", "pairScan"] as const)
    vi.mocked(fake.phone[method]).mockRejectedValue({ completed: true });
  await resetPhone(fake.phone);
  await retryPairing(fake.phone);
  await enterCode(fake.phone, "HX4F9KQ2");
  await cancelPairing(fake.phone);
  await scanCode(fake.phone);
  expect(pairing.said).toBeNull();
});
