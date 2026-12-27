// A fresh API 30 emulator, without an issuer, Firebase or a screen lock.
// The inbox answers come from chord-link's fake service on the runner.
import assert from "node:assert/strict";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { APP, Page, adb, leaveTrace, shell, shielded, start, until } from "./device.mjs";

const inbox = JSON.parse(readFileSync(process.argv[2], "utf8"));
const encoded = Buffer.from(JSON.stringify(inbox)).toString("base64");

function instrument(name) {
  const output = shell(`am instrument -w -e class com.elvalabs.chord.${name} -e inbox ${encoded} ${APP}.test/androidx.test.runner.AndroidJUnitRunner`);
  console.log(output);
  assert.match(output, /^OK \([1-9]\d* tests?\)/m);
}

// Android's shade and Settings both expose their controls to accessibility.
function control(attribute) {
  return until(attribute, () => {
    const xml = shell("uiautomator dump /data/local/tmp/chord.xml && cat /data/local/tmp/chord.xml");
    const node = xml.split("<node ").find(n => n.includes(attribute));
    return node?.match(/bounds="\[(\d+),(\d+)\]\[(\d+),(\d+)\]"/);
  });
}

async function tap(attribute) {
  const [, x, y, right, bottom] = (await control(attribute)).map(Number);
  shell(`input tap ${Math.floor((x + right) / 2)} ${Math.floor((y + bottom) / 2)}`);
}

const started = Date.now();
let page;
function focus() {
  return shell("dumpsys window").split("\n").find(line => line.includes("mCurrentFocus="))?.trim();
}

async function screen(wanted) {
  let last;
  await until(`the ${wanted} screen`, async () => {
    const shown = await page.screen();
    if (shown !== last) console.log(`+${Date.now() - started}ms screen: ${shown}`);
    last = shown;
    if (shown !== wanted) throw new Error(`the page shows ${shown}`);
    return true;
  });
}

async function main() {
  assert.equal(shell("getprop ro.build.version.sdk").trim(), "30");
  instrument("NotificationWorkerTest");
  instrument("NotificationTapTest");
  await until("the worker process gone", () => !shell(`pidof ${APP} || true`).trim());
  shell("cmd statusbar expand-notifications");
  await tap('text="A session needs you"');
  page = await Page.open();
  const tapped = await until("the cold tap", () => page.eval("window.ChordSystem.pendingNotice()"));
  assert.equal(tapped, inbox.wakes[3].id);
  await screen("no-screen-lock");
  assert.ok(shielded());
  assert.deepEqual(await page.invoke("stage"), { refused: "Chord is locked." });

  const state = () => page.eval("JSON.parse(window.ChordSystem.noticeState())");
  assert.equal((await state()).enabled, true);
  const inFront = () => focus()?.includes(APP);
  async function block(kind) {
    await page.eval(`window.ChordSystem.noticeSettings(${JSON.stringify(kind)})`);
    await tap('resource-id="com.android.settings:id/switch_widget"');
    shell("input keyevent BACK");
    await until("Chord back in front", inFront);
    return until("the Android block", async () => {
      const current = await state();
      return (kind ? current.blocked.includes(kind) : !current.enabled) && current;
    });
  }
  const channel = await block("permission");
  assert.deepEqual(channel.blocked, ["permission"]);
  const app = await block("");
  // There is no paired account. The id must survive App lock until a
  // signed-in page can resolve it. The browser check supplies that page.
  shell("locksettings set-pin 1590");
  shell("am start -W -a android.settings.SETTINGS");
  await until("Android Settings in front", () => !inFront());
  start();
  await control('resource-id="com.android.systemui:id/lockPassword"');
  await screen("locked");
  assert.equal(await page.eval("window.ChordSystem.pendingNotice()"), tapped);
  shell("input text 1590");
  shell("input keyevent KEYCODE_ENTER");
  await screen("welcome");
  assert.equal(await page.eval("window.ChordSystem.pendingNotice()"), tapped);
  writeFileSync(process.argv[3], JSON.stringify({ tapped, target: inbox.tap, channel, app }));
}

try {
  await main();
} catch (error) {
  console.error(error);
  for (const [label, read] of [
    ["Focused window", focus],
    ["WebView", () => shell("dumpsys webviewupdate").split("\n").find(line => line.includes("Current WebView"))],
    ["Console", () => adb("logcat", "-d", "-v", "threadtime", "-s", "Tauri/Console", "chromium", "AndroidRuntime", "ActivityManager:E")],
  ]) {
    try {
      console.error(label, read());
    } catch (failure) {
      console.error(label, failure.message);
    }
  }
  if (process.env.CHORD_SCREENSHOTS) {
    await leaveTrace(join(process.env.CHORD_SCREENSHOTS, "android-11"), page, focus);
  }
  process.exitCode = 1;
} finally {
  page?.close();
}
