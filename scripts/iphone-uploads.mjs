// Checks on an iPhone simulator that iOS sends a sealed message with an image
// while the app is ended, with a stand-in for the account service on this Mac.
//
//   node scripts/iphone-uploads.mjs <device> <Chord.app>
//
// The app is built for the stand-in's address, http://127.0.0.1:47321. It is
// never unlocked, and the sealed files are put in its folder: what is checked
// needs no key and no account. The signature and the envelope are made up,
// since only the account service and the computer read them.
import { execFileSync } from "node:child_process";
import { createHash, randomBytes } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { join } from "node:path";

const [device, app] = process.argv.slice(2);
const PORT = 47321;
const BUNDLE = "com.elvalabs.chord.dev";
// An app in no account deletes what it finds sealed, so the first one opens
// nothing. The one iOS starts is in the background, where it opens nothing.
const env = { ...process.env, SIMCTL_CHILD_CHORD_PROBE_CLOSED: "1" };
// A simulator that has just started on a slow virtual Mac can take minutes over
// anything, so the limits only end what hangs.
const simctl = (...args) =>
  execFileSync("xcrun", ["simctl", ...args], { encoding: "utf8", env, timeout: 300_000, killSignal: "SIGKILL" }).trim();
const base64 = (bytes) => bytes.toString("base64url");

const part = randomBytes(300_000);
const digest = createHash("sha256").update(part).digest();

/** The file and the mark of a message, as the app keeps them. */
function sealed(parts) {
  const id = randomBytes(16);
  const who = { account_id: base64(randomBytes(16)), from: base64(randomBytes(16)), to: base64(randomBytes(16)) };
  const written = Math.floor(Date.now() / 1000);
  const signature = { ed25519: base64(randomBytes(64)), ml_dsa_65: base64(randomBytes(3309)) };
  const images = parts ? { parts: [base64(digest)], part_sizes: [part.length] } : {};
  return {
    id: base64(id),
    name: id.toString("hex"),
    who,
    written,
    file: {
      deposit: { ...who, id: base64(id), written, sealed: base64(randomBytes(200)), ...images, signature },
      take_back: { ...who, written, signature },
      was: null, after: null, answer: false, clock: 0, images: parts ? [1] : [],
    },
  };
}

/** What the account holds, and each request as it came. */
const held = new Map();
const asked = [];
/** Whose requests are answered at once; those of the rest wait, and so does an
    image's part until the app is answered. */
let answering = ["iOS", "the app"];
const waiting = [];
/** The message the check is about, by its id. */
let about;

/** The JSON of a value with its keys in order. */
const ordered = (value) =>
  JSON.stringify(value, (_, one) =>
    one && typeof one === "object" && !Array.isArray(one)
      ? Object.fromEntries(Object.entries(one).sort(([a], [b]) => (a < b ? -1 : 1)))
      : one,
  );

const server = createServer((request, response) => {
  const chunks = [];
  request.on("data", (chunk) => chunks.push(chunk));
  request.on("end", () => {
    const body = Buffer.concat(chunks);
    // A message of an attempt given up is not looked at.
    const of = request.method === "PUT" ? request.url.split("/")[2] : JSON.parse(body.toString() || "{}").id;
    if (of !== about) return response.writeHead(404).end();
    // iOS names the languages of its user in each request, the app in none.
    const by = request.headers["accept-language"] ? "iOS" : "the app";
    asked.push({ by, method: request.method, url: request.url, body, headers: request.headers });
    console.log(`  ${by}: ${request.method} ${request.url}, ${body.length} bytes`);
    const answer = () => {
      const [status, said] = answered(request, body);
      response.writeHead(status, { "content-type": "application/json" });
      response.end(said ? JSON.stringify(said) : "");
    };
    if (answering.includes(request.method === "PUT" ? "the app" : by)) answer();
    else waiting.push(answer);
  });
});

function answered({ method, url }, body) {
  const put = url.match(/^\/parts\/([^/]+)\/1$/);
  if (method === "PUT" && put) {
    const right = createHash("sha256").update(body).digest().equals(digest);
    if (right) held.get(put[1]).there = true;
    return [right ? 200 : 400, null];
  }
  if (method !== "POST" || url !== "/v1/messages") return [404, null];
  const { id, from, to, written, parts = [] } = JSON.parse(body);
  const one = held.get(id) ?? { there: parts.length === 0 };
  held.set(id, one);
  one.state = one.there ? "waiting" : "arriving";
  const now = Math.floor(Date.now() / 1000);
  const upload = { url: `http://127.0.0.1:${PORT}/parts/${id}/1`, headers: {}, expires: now + 900 };
  return [200, {
    id, from, to, written, state: one.state, created: now, expires: now + 259200,
    ...(one.there ? {} : { uploads: [{ part: 1, upload }] }),
  }];
}

async function until(what, true_, seconds = 180) {
  for (const end = Date.now() + seconds * 1000; Date.now() < end; ) {
    if (true_()) return console.log(`ok: ${what}`);
    await new Promise((done) => setTimeout(done, 200));
  }
  throw new Error(`Not in ${seconds} seconds: ${what}`);
}

/** iOS did not start the app again. */
class NotStarted extends Error {}

/** The process of the app, or nothing while it is ended. */
function running() {
  const jobs = simctl("spawn", device, "launchctl", "list");
  const job = jobs.split("\n").find((line) => line.includes(`UIKitApplication:${BUNDLE}[`));
  return Number(job?.split(/\s+/)[0]) || undefined;
}

function put(message, withPart) {
  const folder = join(simctl("get_app_container", device, BUNDLE, "data"), "Library/Application Support/Chord/mail");
  mkdirSync(folder, { recursive: true });
  const mark = { tried: false, handed: false, back: false, told_back: false, state: null };
  writeFileSync(join(folder, `${message.name}.mark`), JSON.stringify(mark));
  if (withPart) writeFileSync(join(folder, `${message.name}.1.part`), part);
  writeFileSync(join(folder, message.name), JSON.stringify(message.file));
}

const by = (who, method) => asked.filter((one) => one.by === who && one.method === method);

async function check() {
  asked.length = 0;
  waiting.length = 0;
  answering = ["iOS", "the app"];
  simctl("install", device, app);
  const message = sealed(true);
  about = message.id;
  put(message, true);

  console.log("A message with an image is sealed, and the app ends before the account answers.");
  answering = [];
  const first = Number(simctl("launch", device, BUNDLE).split(": ")[1]);
  await until("iOS was given the message, with the app locked", () => by("iOS", "POST").length > 0);
  simctl("launch", device, "com.apple.Preferences");
  // As the system does for memory. A process of a simulator is one of this Mac.
  process.kill(first, "SIGKILL");
  await until("the app is ended", () => running() === undefined);
  // What the new process asks waits, so that it is seen before the message is
  // there. iOS is answered, as it may ask again before it starts the app.
  answering = ["iOS"];
  waiting.splice(0).forEach((answer) => answer());
  let second;
  await until("iOS started the app again", () => (second = running()) !== undefined).catch((error) => {
    throw new NotStarted(error.message);
  });
  if (second === first) throw new Error("The app was never ended");
  if (held.get(message.id)?.state !== "arriving") throw new Error("The message was there before the app started again");
  answering = ["iOS", "the app"];
  waiting.splice(0).forEach((answer) => answer());
  await until("the image's part came to its address", () => asked.some((one) => one.method === "PUT"));
  await until("the account has the message whole", () => held.get(message.id)?.state === "waiting");

  for (const { headers, url, method, body } of asked) {
    if (method === "POST" && ordered(JSON.parse(body)) !== ordered(message.file.deposit)) {
      throw new Error("Another request came than the one that was sealed");
    }
    if (headers.authorization || headers.cookie) throw new Error(`${url} came with a credential`);
  }
  // The app and iOS may both put the part: each holds the request, and the
  // same bytes at the same address leave one part.
  for (const { url, body } of asked.filter((one) => one.method === "PUT")) {
    if (url !== `/parts/${message.id}/1`) throw new Error(`A part was put at another address: ${url}`);
    if (!body.equals(part)) throw new Error("Other bytes were put than the part that was sealed");
  }
  for (const who of ["iOS", "the app"]) {
    if (by(who, "PUT").length > 1) throw new Error(`The part was put more than once by ${who}`);
  }
}

await new Promise((done) => server.listen(PORT, "127.0.0.1", done));
try {
  // iOS can time out on an answer it was given and then tries again when it
  // likes, which may be hours. The check then starts over on a new install.
  for (let left = 2; ; left--) {
    try {
      await check();
      break;
    } catch (error) {
      if (!(error instanceof NotStarted) || left === 0) throw error;
      console.log(`${error.message}. Starting over.`);
      simctl("uninstall", device, BUNDLE);
    }
  }
  console.log("Sealed messages leave with the app ended.");
} catch (error) {
  console.error(error);
  const said = `process == "Chord" OR (process == "nsurlsessiond" AND eventMessage CONTAINS "${BUNDLE}")`;
  try {
    console.error(simctl("spawn", device, "log", "show", "--last", "3m", "--style", "compact", "--predicate", said).split("\n").slice(-60).join("\n"));
  } catch {}
  process.exitCode = 1;
}
server.closeAllConnections();
server.close();
