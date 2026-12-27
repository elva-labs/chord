// Drives the phone app on an Android device or emulator: the system through
// adb, and the page through the WebView's debugging port, which a debug
// build opens. Nothing here talks to a service of Chord's.

import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

const sdk = process.env.ANDROID_HOME ?? process.env.ANDROID_SDK_ROOT;
export const ADB = process.env.ADB ?? (sdk ? `${sdk}/platform-tools/adb` : "adb");

export const APP = process.env.CHORD_PHONE_ID ?? "com.elvalabs.chord.dev";
export const ACTIVITY = `${APP}/com.elvalabs.chord.MainActivity`;

/** Runs adb with `args` and answers what it printed. */
export function adb(...args) {
  return execFileSync(ADB, args, { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] });
}

export function shell(command) {
  return adb("shell", command);
}

/** Waits until `check` answers something truthy, trying for `within`
    milliseconds, and answers that. */
export async function until(what, check, within = 30_000) {
  const end = Date.now() + within;
  let last;
  for (;;) {
    try {
      const answer = await check();
      if (answer) return answer;
      last = answer;
    } catch (error) {
      last = error;
    }
    if (Date.now() > end) throw new Error(`timed out waiting for ${what}: ${last?.message ?? JSON.stringify(last)}`);
    await sleep(250);
  }
}

export function pid() {
  return shell(`pidof ${APP}`).trim().split(/\s+/)[0];
}

export function start() {
  shell(`am start -W -n ${ACTIVITY}`);
}

export function stop() {
  shell(`am force-stop ${APP}`);
}

/** Whether the app's window carries FLAG_SECURE, which keeps it out of the
    recent apps and screenshots. */
export function shielded() {
  const windows = shell("dumpsys window windows");
  const ours = windows.split(/\n(?=\s*Window #)/).find((block) => block.includes(`${ACTIVITY}}`));
  if (!ours) throw new Error("the app's window is not on screen");
  return /\bfl=[^\n]*\bSECURE\b/.test(ours);
}

/** Whether the app's cover, which hides the page until the lock has caught
    up with the phone, is up. */
export function covered() {
  const shown = shell(`dumpsys activity ${ACTIVITY}`).match(/com\.elvalabs\.chord\.Cover\{\w+ ([VIG])/)?.[1];
  if (!shown) throw new Error("the app's views hold no cover");
  return shown === "V";
}

/** A page of the app's WebView, over the debugging port. */
export class Page {
  #socket;
  #next = 1;
  #waiting = new Map();

  static async open(port = Number(process.env.CHORD_DEVTOOLS_PORT ?? 9333)) {
    const id = await until("the app's process", () => pid());
    const socketName = await until("the WebView's debugging socket", () => {
      const names = shell("cat /proc/net/unix");
      return names.match(new RegExp(`@(webview_devtools_remote_${id})\\b`))?.[1];
    });
    adb("forward", `tcp:${port}`, `localabstract:${socketName}`);
    const target = await until("the page", async () => {
      const pages = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
      return pages.find((page) => page.type === "page" && page.webSocketDebuggerUrl);
    });
    const page = new Page();
    await page.#connect(target.webSocketDebuggerUrl);
    return page;
  }

  async #connect(url) {
    this.#socket = new WebSocket(url);
    await new Promise((resolve, reject) => {
      this.#socket.onopen = resolve;
      this.#socket.onerror = reject;
    });
    this.#socket.onmessage = (event) => {
      const message = JSON.parse(event.data);
      const waiting = this.#waiting.get(message.id);
      if (!waiting) return;
      this.#waiting.delete(message.id);
      if (message.error) waiting.reject(new Error(message.error.message));
      else waiting.resolve(message.result);
    };
    // A page that goes away, as when its activity is made again, answers
    // nothing more.
    this.#socket.onclose = () => {
      for (const { reject } of this.#waiting.values()) reject(new Error("the page went away"));
      this.#waiting.clear();
    };
  }

  send(method, params = {}) {
    if (this.#socket.readyState !== WebSocket.OPEN) return Promise.reject(new Error("the page went away"));
    const id = this.#next++;
    this.#socket.send(JSON.stringify({ id, method, params }));
    return new Promise((resolve, reject) => this.#waiting.set(id, { resolve, reject }));
  }

  /** Evaluates `expression` in the page, awaiting a promise, and answers
      its value. */
  async eval(expression) {
    const result = await this.send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
    if (result.exceptionDetails) {
      const thrown = result.exceptionDetails.exception;
      throw new Error(thrown?.value?.message ?? thrown?.description ?? result.exceptionDetails.text);
    }
    return result.result.value;
  }

  /** Calls one of the app's commands, answering what it answered or
      `{ refused }` with the failure's words. */
  invoke(command, args = {}) {
    return this.eval(`window.__TAURI_INTERNALS__.invoke(${JSON.stringify(command)}, ${JSON.stringify(args)})
      .catch((failure) => ({ refused: failure?.message ?? String(failure) }))`);
  }

  /** The screen the page shows: the test id of its page. */
  screen() {
    return this.eval(`document.querySelector("main[data-testid]")?.dataset.testid ?? null`);
  }

  async screenshot(scheme) {
    if (scheme) await this.eval(`document.documentElement.setAttribute("data-theme", ${JSON.stringify(scheme)})`);
    const { data } = await this.send("Page.captureScreenshot", { format: "png" });
    return Buffer.from(data, "base64");
  }

  close() {
    this.#socket?.close();
  }
}

/** Leaves in `folder` what the device and the page showed when the check
    failed, and what the app, its WebView and the system's prompt logged.
    Each part is left out when it cannot be had. */
export async function leaveTrace(folder, page, focus) {
  mkdirSync(folder, { recursive: true });
  const keep = (name, take) => {
    try {
      writeFileSync(join(folder, name), take());
      console.log(`  left ${join(folder, name)}`);
    } catch (error) {
      console.log(`  no ${name}: ${error.message}`);
    }
  };
  keep("focus.txt", () => `${focus()}\n`);
  keep("device.png", () => execFileSync(ADB, ["exec-out", "screencap", "-p"], { maxBuffer: 64 << 20 }));
  try {
    // A page that has stopped answering must not hold the trace up.
    const within = (promise) => Promise.race([promise, sleep(5000, undefined, { ref: false }).then(() => Promise.reject(new Error("the page did not answer")))]);
    writeFileSync(join(folder, "page.txt"), `${await within(page.eval("document.body.innerText"))}\n`);
    writeFileSync(join(folder, "page.png"), await within(page.screenshot()));
    console.log(`  left the page in ${folder}`);
  } catch (error) {
    console.log(`  no page: ${error?.message}`);
  }
  // The app's process holds the app's own lines, its WebView's and Rust's.
  keep("app.log", () => adb("logcat", "-d", "-v", "threadtime", `--pid=${pid()}`));
  keep("system.log", () => adb("logcat", "-d", "-v", "threadtime", "-s",
    "BiometricService", "BiometricPrompt", "AuthController", "AuthService", "ActivityTaskManager", "WindowManager",
    "InputDispatcher", "AndroidRuntime",
    "Tauri/Console", "chromium", "RustStdoutStderr"));
}
