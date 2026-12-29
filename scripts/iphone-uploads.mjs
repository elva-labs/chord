// Checks on an iPhone simulator that iOS sends a sealed message with an image
// while the app is ended, with a stand-in for the account service on this Mac.
//
//   node scripts/iphone-uploads.mjs <device> <Chord.app>
//
// The app is built for the stand-in's address, http://127.0.0.1:47321. It is
// never unlocked, and the sealed files are put in its folder: what is checked
// needs no key and no account. The signature and the envelope are made up,
// since only the account service and the computer read them.
import { execFile } from "node:child_process";
import { createHash, randomBytes } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { join } from "node:path";
import { promisify } from "node:util";

const [device, app] = process.argv.slice(2);
const PORT = 47321;
const BUNDLE = "com.elvalabs.chord.dev";
// An app in no account deletes what it finds sealed, so the first one opens
// nothing. The one iOS starts is in the background, where it opens nothing.
const env = { ...process.env, SIMCTL_CHILD_CHORD_PROBE_CLOSED: "1" };
// A simulator that has just started on a slow virtual Mac can take minutes over
// anything, so the limits only end what hangs.
const run = promisify(execFile);
/** Never blocks: the stand-in answers iOS on this thread meanwhile. */
const simctl = async (...args) =>
  (await run("xcrun", ["simctl", ...args], { env, timeout: 300_000, killSignal: "SIGKILL", maxBuffer: 64 * 1024 * 1024 }))
    .stdout.trim();
const base64 = (bytes) => bytes.toString("base64url");

const part = randomBytes(300_000);
const digest = createHash("sha256").update(part).digest();

/** The file and the mark of a message, as the app keeps them. */
function sealed() {
  const id = randomBytes(16);
  const who = { account_id: base64(randomBytes(16)), from: base64(randomBytes(16)), to: base64(randomBytes(16)) };
  const written = Math.floor(Date.now() / 1000);
  const signature = { ed25519: base64(randomBytes(64)), ml_dsa_65: base64(randomBytes(3309)) };
  const images = { parts: [base64(digest)], part_sizes: [part.length] };
  return {
    id: base64(id),
    name: id.toString("hex"),
    file: {
      deposit: { ...who, id: base64(id), written, sealed: base64(randomBytes(200)), ...images, signature },
      take_back: { ...who, written, signature },
      was: null, after: null, answer: false, clock: 0, images: [1],
    },
  };
}

/** What the account holds, and each request as it came. */
const message = sealed();
let state;
const asked = [];
/** Whose requests are answered at once; those of the rest wait, and so does an
    image's part until the app is answered. */
let answering = [];
const waiting = [];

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
    // iOS names the languages of its user in each request, the app in none.
    const by = request.headers["accept-language"] ? "iOS" : "the app";
    asked.push({ at: Date.now(), by, method: request.method, url: request.url, body, headers: request.headers });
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
  if (method === "PUT" && url === `/parts/${message.id}/1` && state) {
    if (!createHash("sha256").update(body).digest().equals(digest)) return [400, null];
    // The account checks storage independently of the phone. Run that check
    // as soon as the only part is stored, even if no further POST comes.
    state = "waiting";
    return [200, null];
  }
  if (method !== "POST" || url !== "/v1/messages") return [404, null];
  const { id, from, to, written } = JSON.parse(body);
  if (id !== message.id) return [404, null];
  state ??= "arriving";
  const now = Math.floor(Date.now() / 1000);
  const upload = { url: `http://127.0.0.1:${PORT}/parts/${id}/1`, headers: {}, expires: now + 900 };
  return [201, {
    id, from, to, written, state, created: now, expires: now + 259200,
    ...(state === "waiting" ? {} : { uploads: [{ part: 1, upload }] }),
  }];
}

/** Waits this long from now, or from the time `since` gives when that is
    later. */
async function until(what, true_, seconds = 180, since = () => 0) {
  const from = Date.now();
  while (Date.now() < Math.max(from, since()) + seconds * 1000) {
    if (await true_()) return console.log(`ok: ${what}`);
    await new Promise((done) => setTimeout(done, 200));
  }
  throw new Error(`Not in ${seconds} seconds: ${what}`);
}

/** The process of the app, or nothing while it is ended. */
async function running() {
  const jobs = await simctl("spawn", device, "launchctl", "list");
  const job = jobs.split("\n").find((line) => line.includes(`UIKitApplication:${BUNDLE}[`));
  return Number(job?.split(/\s+/)[0]) || undefined;
}

async function put(message) {
  const folder = join(await simctl("get_app_container", device, BUNDLE, "data"), "Library/Application Support/Chord/mail");
  mkdirSync(folder, { recursive: true });
  const mark = { tried: false, handed: false, back: false, told_back: false, state: null };
  writeFileSync(join(folder, `${message.name}.mark`), JSON.stringify(mark));
  writeFileSync(join(folder, `${message.name}.1.part`), part);
  writeFileSync(join(folder, message.name), JSON.stringify(message.file));
}

const by = (who, method) => asked.filter((one) => one.by === who && one.method === method);

async function check() {
  await simctl("install", device, app);
  await put(message);

  console.log("A message with an image is sealed, and the app ends before the account answers.");
  const first = Number((await simctl("launch", device, BUNDLE)).split(": ")[1]);
  await until("iOS was given the message, with the app locked", () => by("iOS", "POST").length > 0);
  await simctl("launch", device, "com.apple.Preferences");
  // As the system does for memory. A process of a simulator is one of this Mac.
  process.kill(first, "SIGKILL");
  await until("the app is ended", async () => (await running()) !== first);
  // What the new process asks waits, so that it is seen before the message is
  // there. iOS is answered, as it may ask again before it starts the app.
  answering = ["iOS"];
  waiting.splice(0).forEach((answer) => answer());
  let second;
  // iOS can take two minutes to ask again, and starts the app only after that.
  await until(
    "iOS started the app again",
    async () => {
      second = await running();
      return second !== undefined && second !== first;
    },
    180,
    () => by("iOS", "POST").at(-1).at,
  );
  if (state !== "arriving") throw new Error("The message was there before the app started again");
  answering = ["iOS", "the app"];
  waiting.splice(0).forEach((answer) => answer());
  await until("the image's part came to its address", () => asked.some((one) => one.method === "PUT"));

  for (const { headers, url, method, body } of asked) {
    if (method === "POST" && (url !== "/v1/messages" || ordered(JSON.parse(body)) !== ordered(message.file.deposit))) {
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
  if (state !== "waiting") throw new Error("The account does not have the message whole");
  for (const who of ["iOS", "the app"]) {
    if (by(who, "PUT").length > 1) throw new Error(`The part was put more than once by ${who}`);
  }
}

await new Promise((done) => server.listen(PORT, "127.0.0.1", done));
try {
  await check();
  console.log("Sealed messages leave with the app ended.");
} catch (error) {
  console.error(error);
  const said = `process == "Chord" OR (process IN {"nsurlsessiond", "runningboardd", "SpringBoard", "dasd"} AND eventMessage CONTAINS "${BUNDLE}")`;
  try {
    console.error((await simctl("spawn", device, "log", "show", "--last", "5m", "--style", "compact", "--predicate", said)).split("\n").slice(-120).join("\n"));
  } catch {}
  process.exitCode = 1;
}
server.closeAllConnections();
server.close();
