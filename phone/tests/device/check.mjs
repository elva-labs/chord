// The phone app on an emulator, as CI runs it: it starts closed and asks for
// a screen lock, unlocks with the phone's PIN, keeps a key across a restart,
// checks TLS against the system's trust store, locks when the screen goes
// off, before and after Android makes its activity again and while it is in
// the background, and leaves everything out of backups.
//
// It runs a debug build already installed, with no screen lock set, and
// takes the device from adb. With CHORD_SCREENSHOTS set to a folder it
// saves the lock screen there, light and dark.
//
//   node phone/tests/device/check.mjs

import { execFileSync } from "node:child_process";
import { mkdtempSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { createServer } from "node:https";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { APP, Page, covered, pid, shell, shielded, start, stop, until } from "./device.mjs";

const PIN = "1590";

/** Every domain an app's data can be backed up or transferred from. */
const DOMAINS = ["root", "file", "database", "sharedpref", "external", "device_root", "device_file", "device_database", "device_sharedpref"];

function step(what) {
  console.log(`- ${what}`);
}

function expect(what, actual, wanted) {
  const same = JSON.stringify(actual) === JSON.stringify(wanted);
  if (!same) throw new Error(`${what}: wanted ${JSON.stringify(wanted)}, got ${JSON.stringify(actual)}`);
}

/** The window with the focus, or null when none has it, as just after the
    phone wakes. */
function focus() {
  return shell("dumpsys window").match(/mCurrentFocus=(Window\{[^}]*\})/)?.[1] ?? null;
}

/** The keyguard's window, and the system's prompt for the phone's code. */
const KEYGUARD = /\bNotificationShade\b/;
const PROMPT = /\b(BiometricPrompt|ConfirmDeviceCredential)/;

/** Whether the window with the focus is one of `windows`. */
function inFront(windows) {
  return windows.test(focus() ?? "");
}

/** Types the PIN into one of `windows`, after `before` each time, until
    another window has the focus. A field for the PIN takes keys only a
    moment after it shows, and says nothing of when, so the PIN is typed
    again, over a cleared field, until it is taken. */
async function typePin(what, windows, before = () => {}) {
  await until(what, () => inFront(windows));
  await until(`${what} passed`, async () => {
    before();
    shell(`input keyevent ${"KEYCODE_DEL ".repeat(PIN.length + 2)}`);
    shell(`input text ${PIN}`);
    shell("input keyevent KEYCODE_ENTER");
    try {
      return await until(`${what} gone`, () => focus() !== null && !inFront(windows), 4000);
    } catch {
      return false;
    }
  }, 60_000);
}

/** Wakes the phone and enters the PIN on the keyguard. */
async function unlockPhone() {
  shell("input keyevent KEYCODE_WAKEUP");
  await typePin("the keyguard", KEYGUARD, () => shell("wm dismiss-keyguard"));
}

/** Enters the PIN in the prompt. */
async function enterPin() {
  await typePin("the prompt for the phone's code", PROMPT);
}

async function screen(page, wanted, within) {
  await until(`the ${wanted} screen`, async () => (await page.screen()) === wanted, within);
}

/** Requires the app open, with nothing kept over its page. */
async function open(page) {
  await screen(page, "welcome");
  await until("the shield lifted", () => !shielded());
  await until("the cover lifted", () => !covered());
}

async function openPage() {
  const page = await Page.open();
  // The page may still be loading when the port first answers.
  await until("the page's app", () => page.eval("Boolean(document.querySelector('main[data-testid]'))"));
  return page;
}

/** Sets the phone's font size, for which Android makes the app's activity
    and its page again in the same process, and answers the new page. */
async function changeFontSize(page, scale) {
  const before = pid();
  await page.eval("window.beforeFontSize = true");
  shell(`settings put system font_scale ${scale}`);
  page.close();
  const made = await until("the page made again", async () => {
    const next = await Page.open();
    if (await next.eval("!window.beforeFontSize && Boolean(document.querySelector('main[data-testid]'))")) return next;
    next.close();
    return null;
  });
  expect("the app's process after the font size changed", pid(), before);
  return made;
}

/** Turns the screen off and requires the app locked, then unlocks the phone
    and requires the app to ask by itself and the PIN to open it. */
async function lockAndUnlock(page) {
  shell("input keyevent KEYCODE_SLEEP");
  await screen(page, "locked");
  expect("the window is shielded", shielded(), true);
  expect("a command that answers with data", await page.invoke("probe_key"), { refused: "Chord is locked." });
  await unlockPhone();
  await enterPin();
  await open(page);
}

/** A TLS server on this machine with a certificate no one trusts, which the
    emulator reaches as 10.0.2.2. */
async function untrustedServer() {
  const dir = mkdtempSync(join(tmpdir(), "chord-tls-"));
  const key = join(dir, "key.pem");
  const cert = join(dir, "cert.pem");
  execFileSync("openssl", ["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", key, "-out", cert,
    "-days", "1", "-subj", "/CN=10.0.2.2", "-addext", "subjectAltName=IP:10.0.2.2"], { stdio: "ignore" });
  const server = createServer({ key: readFileSync(key), cert: readFileSync(cert) }, (_, response) => response.end("no"));
  await new Promise((resolve) => server.listen(0, "0.0.0.0", resolve));
  return server;
}

/** The capture time of the recent apps' picture of the app's task, and
    whether it is of the screen itself rather than drawn from the app's
    theme, or null while there is none. */
function snapshot() {
  const line = shell("dumpsys window")
    .split("\n")
    .find((each) => each.includes("TaskSnapshot{") && each.includes(`mTopActivityComponent=${APP}/`));
  if (!line) return null;
  return { time: line.match(/mCaptureTime=(\d+)/)[1], real: line.includes("mIsRealSnapshot=true") };
}

async function main() {
  shell(`pm clear ${APP}`);

  step("a phone with no screen lock is asked for one, and the app stays closed");
  start();
  let page = await openPage();
  await screen(page, "no-screen-lock");
  expect("the window is shielded", shielded(), true);
  expect("a command that answers with data", await page.invoke("stage"), { refused: "Chord is locked." });

  step("a screen lock set makes the app ask, and the phone's PIN opens it");
  shell(`locksettings set-pin ${PIN}`);
  shell("input keyevent KEYCODE_HOME");
  start();
  await enterPin();
  await open(page);
  expect("the stage once open", (await page.invoke("stage")).production, false);

  step("a key is kept in the keystore");
  expect("the key probe", await page.invoke("probe_key"), "made");

  step("TLS is checked against the system's trust store");
  expect("a public site", await page.invoke("probe_tls", { host: "github.com", port: 443 }), { Ok: null });
  const server = await untrustedServer();
  const refused = await page.invoke("probe_tls", { host: "10.0.2.2", port: server.address().port });
  server.close();
  if (!refused.Err) throw new Error(`a certificate no one trusts was accepted: ${JSON.stringify(refused)}`);

  step("the recent apps get no picture of the open screen");
  const before = snapshot()?.time;
  shell("input keyevent KEYCODE_HOME");
  let card;
  await until("the recent apps' card", () => {
    card = snapshot();
    return card !== null && card.time !== before;
  });
  expect("a picture of the screen in the recent apps", card.real, false);
  start();
  await open(page);

  step("the screen going off locks the app, and unlocking the phone asks again");
  await lockAndUnlock(page);

  step("an activity made again keeps the app open, and locks and asks as the first did");
  for (const scale of ["1.3", "1.0"]) {
    page = await changeFontSize(page, scale);
    await open(page);
    await lockAndUnlock(page);
  }

  step("a lock while the app is in the background makes it ask when it comes back");
  shell("am start -W -a android.settings.SETTINGS");
  shell("input keyevent KEYCODE_HOME");
  await until("the cover over the page", () => covered());
  shell("input keyevent KEYCODE_SLEEP");
  await unlockPhone();
  start();
  await enterPin();
  await open(page);

  step("a restart starts locked and keeps the key");
  page.close();
  stop();
  start();
  page = await openPage();
  await until("the prompt at a fresh start", () => inFront(PROMPT));
  if (process.env.CHORD_SCREENSHOTS) {
    shell("input keyevent KEYCODE_BACK");
    await screen(page, "locked");
    mkdirSync(process.env.CHORD_SCREENSHOTS, { recursive: true });
    for (const scheme of ["light", "dark"]) {
      const path = join(process.env.CHORD_SCREENSHOTS, `lock-${scheme}.png`);
      writeFileSync(path, await page.screenshot(scheme));
      console.log(`  saved ${path}`);
    }
    await page.eval(`document.querySelector('[data-testid="unlock"]').click()`);
  }
  await enterPin();
  await screen(page, "welcome");
  expect("the key probe after a restart", await page.invoke("probe_key"), "kept");

  step("backups and transfers leave everything out");
  const flags = shell(`dumpsys package ${APP} | grep -E '^ +(flags|pkgFlags)='`);
  if (flags.includes("ALLOW_BACKUP")) throw new Error(`the app allows backup: ${flags.trim()}`);
  shell("bmgr enable true");
  const backup = shell(`bmgr backupnow ${APP}`);
  if (!backup.includes(`${APP} with result: Backup is not allowed`)) {
    throw new Error(`the app's backup was not refused: ${backup.trim()}`);
  }
  // A transfer to another phone cannot be made here, so the rules that
  // keep the app out of one are read as the app is built with them.
  for (const [file, sections] of [
    ["data_extraction_rules.xml", ["cloud-backup", "device-transfer"]],
    ["backup_rules.xml", ["full-backup-content"]],
  ]) {
    const rules = readFileSync(new URL(`../../src-tauri/gen/android/app/src/main/res/xml/${file}`, import.meta.url), "utf8");
    for (const section of sections) {
      const body = rules.match(new RegExp(`<${section}>([\\s\\S]*?)</${section}>`))?.[1] ?? "";
      for (const domain of DOMAINS) {
        if (!body.includes(`<exclude domain="${domain}" path="." />`)) {
          throw new Error(`${file} lets ${domain} into ${section}`);
        }
      }
    }
  }

  page.close();
  console.log("the phone app passed on the device");
}

main().catch((error) => {
  console.error(error);
  process.exit(1);
});
