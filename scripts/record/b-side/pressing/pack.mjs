// node scripts/record/b-side/pressing/pack.mjs <folder>
// Plays the three pieces, and packs them with the record as one page in the folder, each piece as a file of its own beside it. Needs a Mac for the sound format.
import { spawn, spawnSync } from "node:child_process";
import { mkdirSync, readFileSync, rmSync, statSync, writeFileSync, mkdtempSync } from "node:fs";
import { join, resolve } from "node:path";
import { tmpdir } from "node:os";
const to = resolve(process.argv[2] ?? ""), here = new URL(".", import.meta.url).pathname, names = ["felt", "warm", "bright"], work = mkdtempSync(join(tmpdir(), "pressing-"));
if (!process.argv[2]) throw Error("Name the folder to put the sketches in");
mkdirSync(to, { recursive: true });
await Promise.all(names.map((n) => new Promise((done, fail) => spawn(process.execPath, [join(here, "sound.mjs"), n, work], { stdio: "inherit" }).on("exit", (code) => (code ? fail(Error(n)) : done())))));
const pieces = {};
for (const n of names) {
  const s = JSON.parse(readFileSync(join(work, n + ".json"), "utf8")), file = join(to, { felt: "1", warm: "2", bright: "3" }[n] + "-" + s.title.toLowerCase().replaceAll(" ", "-") + ".m4a");
  const run = spawnSync("afconvert", ["-f", "m4af", "-d", "aac", "-b", "160000", "-q", "127", "-s", "2", join(work, n + ".wav"), file]);
  if (run.status) throw Error(String(run.stderr));
  const near = (x) => Math.round(x * 1e4) / 1e4;
  pieces[n] = { title: s.title, lead: s.lead, bar: s.bar, land: s.land, seconds: s.seconds, plan: s.plan.map(({ at, long, from, to, gap, end }) => ({ at: near(at), long: near(long), from, to, gap, end })), tune: s.notes.filter((x) => x.inst === "tune").map((x) => [near(x.t), near(x.vel)]), data: readFileSync(file).toString("base64") };
}
const page = readFileSync(join(here, "page.html"), "utf8")
  .replace(/url\((\S+?\.woff2)\)/g, (_, f) => `url(data:font/woff2;base64,${readFileSync(join(here, "..", f)).toString("base64")})`)
  .replace(/<script src="([^"]+)"><\/script>/g, (_, f) => `<script>${readFileSync(join(here, f), "utf8")}</script>`)
  .replace("/* the pieces */", () => `const PIECES = ${JSON.stringify(pieces)};`);
writeFileSync(join(to, "index.html"), page);
rmSync(work, { recursive: true });
console.log("index.html", (statSync(join(to, "index.html")).size / 1e6).toFixed(2), "MB");
