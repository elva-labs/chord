// node scripts/record/b-side.mjs [--rough] [--page] [--frames 1.5,20 folder]
// Cuts the film from the takes in CHORD_TAKES into RECORDINGS, with its poster and a smaller copy for the page. FFMPEG names the program to use. --page packs the page alone, its music included, on a Mac.
import { chromium } from "@playwright/test";
import { readFileSync, writeFileSync, mkdtempSync, mkdirSync, readdirSync, rmSync } from "node:fs";
import { join, resolve } from "node:path";
import { tmpdir } from "node:os";
import { execFile, execFileSync } from "node:child_process";
import { promisify } from "node:util";
import { createHash } from "node:crypto";
const output = process.env.RECORDINGS, dir = process.env.CHORD_TAKES;
if (!output || !dir) throw Error("Set RECORDINGS to the output folder and CHORD_TAKES to the takes");
const rough = process.argv.includes("--rough"), picks = process.argv.indexOf("--frames");
const base = (file) => readFileSync(file).toString("base64");
/** Takes by name and the picture points they hold to a css one. */
const density = (key) => (/^(digits|list|card|viewer|question|chosen)$/.test(key) ? 5 : /^ask/.test(key) ? 6 : 4);
/** The page with its scripts and its faces inside it, to be sent as one file. */
if (process.argv.includes("--page")) {
  const part = (file, as = "utf8") => readFileSync(join("scripts/record/b-side", file), as);
  // The piece is played into a file for the page, in the system's own encoding.
  const work = mkdtempSync(join(tmpdir(), "b-side-page-")), played = join(work, "piece.wav"), packed = join(work, "piece.m4a");
  execFileSync(process.execPath, ["scripts/record/b-side/sound.mjs", played], { stdio: "inherit" });
  execFileSync("afconvert", ["-f", "m4af", "-d", "aac", "-b", "128000", "-q", "127", "-s", "2", played, packed]);
  const music = base(packed);
  rmSync(work, { recursive: true });
  const page = part("index.html").replace('"the piece"', () => `"${music}"`).replace(/<script src="(.*?)"><\/script>/g, (_, name) => `<script>\n${part(name)}</script>`).replace(/url\((.*?\.woff2)\)/g, (_, name) => `url(data:font/woff2;base64,${part(name, "base64")})`);
  writeFileSync(join(output, "b-side.html"), page.replace("<style>", () => `<!--\nThe typefaces are Archivo and IBM Plex Mono.\n${(part("archivo-LICENSE.txt") + "\n" + part("ibm-plex-mono-LICENSE.txt")).replaceAll("--", "- -")}\n-->\n<style>`));
  process.exit();
}
const workers = picks > 0 ? 1 : 3;
const browser = await chromium.launch();
async function open() {
  const stage = await browser.newPage();
  stage.on("pageerror", (error) => { throw error; });
  await stage.goto("file://" + resolve("scripts/record/b-side.html"));
  await stage.evaluate(async (fonts) => {
    for (const [name, data, weight] of fonts) document.fonts.add(await new FontFace(name, `url(data:font/woff2;base64,${data})`, { weight }).load());
  }, [["Archivo", "archivo-latin-600-normal", "600"], ["Archivo", "archivo-latin-800-normal", "800"], ["Plex", "ibm-plex-mono-latin-500-normal", "500"]].map(([name, file, weight]) => [name, base(`scripts/record/b-side/${file}.woff2`), weight]));
  for (const file of readdirSync(dir)) {
    const key = file.split(".")[0];
    if (file.endsWith(".json")) await stage.evaluate(([key, value]) => (boxes[key] = value), [key, JSON.parse(readFileSync(join(dir, file), "utf8"))]);
    if (file.endsWith(".png"))
      await stage.evaluate(async ([key, data, density]) => {
        const img = new Image(); img.src = "data:image/png;base64," + data; await img.decode(); img.density = density; shots[key] = img;
      }, [key, base(join(dir, file)), density(key)]);
  }
  return stage;
}
const frame = async (stage, n) => Buffer.from(await stage.evaluate((n) => { draw(n); return canvas.toDataURL("image/jpeg", 0.97).split(",")[1]; }, n), "base64");
try {
  if (picks > 0) {
    const stage = await open(), to = process.argv[picks + 2];
    mkdirSync(to, { recursive: true });
    for (const t of process.argv[picks + 1].split(",")) writeFileSync(join(to, String(Math.round(t * 100)).padStart(4, "0") + ".jpg"), await frame(stage, Math.round(t * 30)));
  } else {
    const frames = mkdtempSync(join(tmpdir(), "b-side-")), ff = (...args) => execFileSync(process.env.FFMPEG || "ffmpeg", ["-loglevel", "error", "-y", ...args], { stdio: "inherit" });
    const seen = new Set();
    await Promise.all(Array.from({ length: workers }, async (_, w) => {
      const stage = await open();
      for (let n = (w * 1800) / workers; n < ((w + 1) * 1800) / workers; n++) { const data = await frame(stage, n); seen.add(createHash("md5").update(data).digest("hex")); writeFileSync(join(frames, n + ".jpg"), data); }
      if (!w) writeFileSync(join(output, rough ? "rough-cuts.json" : "cuts.json"), JSON.stringify({ seconds: 60, cuts: await stage.evaluate(() => CUTS.map(([at, shot]) => ({ at, shot }))) }, null, 2) + "\n");
      await stage.close();
    }));
    const video = join(output, rough ? "rough-silent.mp4" : "chord-b-side-silent.mp4"), input = ["-framerate", "30", "-i", join(frames, "%d.jpg"), "-an"];
    if (rough) ff(...input, "-vf", "scale=1280:720:flags=lanczos:out_range=tv", "-c:v", "libx264", "-threads", "4", "-preset", "fast", "-crf", "20", "-pix_fmt", "yuv420p", "-color_range", "tv", "-movflags", "+faststart", video);
    else {
      // A turning record costs many bits, so both sizes are given theirs in two passes: one under 10 MB, one to go inside the page.
      const encode = async (file, rate, size) => {
        const log = join(frames, size + ""), how = [...input, "-vf", `scale=${size}:flags=lanczos+accurate_rnd+full_chroma_int:in_range=pc:in_color_matrix=bt601,format=gbrp,scale=out_range=tv:out_color_matrix=bt709:flags=accurate_rnd+full_chroma_int,format=yuv420p`, "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-color_range", "tv", "-c:v", "libx264", "-threads", "4", "-preset", "slower", "-b:v", rate, "-passlogfile", log];
        for (const end of [["-pass", "1", "-f", "null", "-"], ["-pass", "2", "-movflags", "+faststart", file]]) await promisify(execFile)(process.env.FFMPEG || "ffmpeg", ["-loglevel", "error", "-y", ...how, ...end]);
      };
      await Promise.all([encode(video, "1120k", "1920:1080"), encode(join(output, "page-silent.mp4"), "215k", "1280:720")]);
      const stage = await open();
      writeFileSync(join(output, "poster.png"), Buffer.from(await stage.evaluate(() => { draw(1799); return canvas.toDataURL("image/png").split(",")[1]; }), "base64"));
    }
    console.log(video, seen.size, "different frames");
    rmSync(frames, { recursive: true });
  }
} finally {
  await browser.close();
}
