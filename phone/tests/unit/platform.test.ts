import { render, screen } from "@testing-library/svelte";
import Locked from "../../src/pages/Locked.svelte";
import NoScreenLock from "../../src/pages/NoScreenLock.svelte";
import Welcome from "../../src/pages/Welcome.svelte";
import { pairing, resetPairing } from "../../src/pairing.svelte";
import { followKeys, offers, searchTyping, platform, platformWords, stampPlatform } from "../../src/platform";

const root = document.documentElement;

function onIphone() {
  window.ChordSystem = { system: "iphone", insets: () => "{}", bars: () => {} };
}

afterEach(() => {
  delete window.ChordSystem;
  delete root.dataset.platform;
  document.querySelector('meta[name="viewport"]')?.remove();
  resetPairing();
});

describe("the platform", () => {
  it("is the iPhone only where the bridge says so", () => {
    expect(platform()).toBe("android");
    window.ChordSystem = { insets: () => "{}", bars: () => {} };
    expect(platform()).toBe("android");
    onIphone();
    expect(platform()).toBe("iphone");
  });

  it("is stamped on the page, which an iPhone holds at one size", () => {
    const viewport = document.createElement("meta");
    viewport.name = "viewport";
    viewport.content = "width=device-width";
    document.head.append(viewport);
    stampPlatform();
    expect(root.dataset.platform).toBe("android");
    expect(viewport.content).toBe("width=device-width");
    onIphone();
    stampPlatform();
    expect(root.dataset.platform).toBe("iphone");
    expect(viewport.content).toBe("width=device-width, maximum-scale=1, user-scalable=no");
  });
});

describe("the words", () => {
  it("are Android's on Android", () => {
    expect(platformWords()).toEqual({
      unlockWith: "Unlock with your fingerprint, face or the phone's PIN.",
      noLockTitle: "Set a screen lock first",
      noLockBody: "Chord keeps its keys only on a phone with a PIN, pattern or password. Set one, then come back.",
      openSettings: "Open settings",
      settingsFailed: "The settings did not open. Open them from the phone's home screen.",
      keysUnread: "The phone's keystore did not answer just now. Nothing was changed. Try again in a moment.",
      keyKept: "Its key is kept in the Android Keystore.",
      madeFor: "for Android",
      noticesIn: "Android",
      openNoticeSettings: "Open system settings",
      notificationDetails: "Show details while unlocked",
      pushContents: "Names are fetched and decrypted on this phone. The push itself carries only an id.",
    });
  });

  it("name nothing of Android's on an iPhone, nor what it cannot do", () => {
    onIphone();
    const said = Object.values(platformWords()).flat().join("\n");
    expect(said).not.toMatch(/android|keystore|fingerprint|\bPIN\b|pattern|screenshot/i);
  });

  it("stand on the lock's pages", () => {
    onIphone();
    const locked = render(Locked);
    expect(screen.getByText("Unlock with Face ID, Touch ID or your passcode.")).toBeInTheDocument();
    locked.unmount();
    render(NoScreenLock);
    expect(screen.getByRole("heading", { name: "Set a passcode first" })).toBeInTheDocument();
    expect(screen.getByTestId("open-lock-settings")).toHaveTextContent("Open Settings");
  });
});

describe("what is offered", () => {
  it("offers notifications on both phones and back over the view menu on iPhone", () => {
    expect(offers()).toEqual({ notifications: true, backClosesView: false });
    onIphone();
    expect(offers()).toEqual({ notifications: true, backClosesView: true });
  });

  it("leaves the search field's typing to Android, and holds an iPhone's keyboard back", () => {
    expect(searchTyping()).toEqual({});
    onIphone();
    expect(searchTyping()).toEqual({ autocapitalize: "off", autocorrect: "off", spellcheck: "false" });
  });

  it("gives an iPhone Android's two ways in", () => {
    onIphone();
    pairing.view = { state: "unpaired", ended: null };
    render(Welcome);
    expect(screen.getByTestId("scan")).toHaveClass("pri");
    expect(screen.getByTestId("type-code")).not.toHaveClass("pri");
    expect(screen.getByTestId("welcome-steps")).toHaveTextContent("Scan the code it shows, or type the short code under it.");
  });
});

describe("a connected keyboard", () => {
  it("is known by a key pressed outside a field, until the app is away", () => {
    const stop = followKeys();
    const field = document.createElement("textarea");
    document.body.append(field);
    const press = (on: Element) => on.dispatchEvent(new KeyboardEvent("keydown", { key: "a", bubbles: true }));
    press(field);
    expect(root.dataset.keys).toBeUndefined();
    press(document.body);
    expect(root.dataset.keys).toBe("");
    const seen = vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
    document.dispatchEvent(new Event("visibilitychange"));
    expect(root.dataset.keys).toBeUndefined();
    seen.mockRestore();
    stop();
    press(document.body);
    expect(root.dataset.keys).toBeUndefined();
    field.remove();
  });
});
