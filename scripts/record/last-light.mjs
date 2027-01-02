// node scripts/record/last-light.mjs [--rough] [--page] [--frames 1.5,20 folder]
// Cuts the film from the takes in CHORD_TAKES into RECORDINGS. FFMPEG names the program to use.
import { chromium } from "@playwright/test";
import { readFileSync, writeFileSync, mkdtempSync, mkdirSync, readdirSync, rmSync } from "node:fs";
import { join, resolve } from "node:path";
import { tmpdir } from "node:os";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
const output = process.env.RECORDINGS, dir = process.env.CHORD_TAKES;
if (!output || !dir) throw Error("Set RECORDINGS to the output folder and CHORD_TAKES to the takes");
const rough = process.argv.includes("--rough"), picks = process.argv.indexOf("--frames");
const base = (file) => readFileSync(file).toString("base64");
/** Takes by name and the picture points they hold to a css one. */
const density = (key) => (/^(digits|list|card|viewer|question|chosen|ideas)$/.test(key) ? 5 : /^ask/.test(key) ? 6 : /^full/.test(key) ? 1 : /^(early|open|right|day)/.test(key) ? 3 : 4);
/** The page with its script and its face inside it, to be sent as one file. */
if (process.argv.includes("--page")) {
  const part = (file) => readFileSync(join("scripts/record/last-light", file), "utf8");
  const swap = (text, from, to) => { if (text.split(from).length !== 2) throw Error("Not once in the page: " + from); return text.replace(from, () => to); };
  const face = `data:font/woff2;base64,${base("scripts/record/last-light/figtree.woff2")}`;
  writeFileSync(join(output, "last-light.html"), swap(swap(swap(part("index.html"), '<script src="light.js"></script>', `<script>\n${part("light.js")}</script>`), "url(figtree.woff2)", `url(${face})`), "<style>", `<!--\nThe typeface is Figtree.\n${part("figtree-LICENSE.txt").replaceAll("--", "- -")}\n-->\n<style>`));
  process.exit();
}
const workers = picks > 0 ? 1 : 3;
const browser = await chromium.launch();
async function open() {
  const stage = await browser.newPage();
  stage.on("pageerror", (error) => { throw error; });
  await stage.goto("file://" + resolve("scripts/record/last-light.html"));
  await stage.evaluate(async (fonts) => {
    for (const [name, data, weight] of fonts) document.fonts.add(await new FontFace(name, `url(data:font/woff2;base64,${data})`, { weight }).load());
  }, [["Figtree", base("scripts/record/last-light/figtree.woff2"), "300 900"], ...[500, 700].map((w) => ["Mono", base(`node_modules/@fontsource/jetbrains-mono/files/jetbrains-mono-latin-${w}-normal.woff2`), String(w)])]);
  for (const file of readdirSync(dir)) {
    const key = file.split(".")[0];
    if (file.endsWith(".json")) await stage.evaluate(([key, value]) => (boxes[key] = value), [key, JSON.parse(readFileSync(join(dir, file), "utf8"))]);
    if (file.endsWith(".png"))
      await stage.evaluate(async ([key, data, density]) => {
        const img = new Image(); img.src = "data:image/png;base64," + data; await img.decode(); img.density = density; shots[key] = img;
      }, [key, base(join(dir, file)), density(key)]);
  }
  await stage.evaluate(() => ready());
  return stage;
}
const frame = async (stage, n) => Buffer.from(await stage.evaluate((n) => { draw(n); return canvas.toDataURL("image/jpeg", 0.97).split(",")[1]; }, n), "base64");
try {
  if (picks > 0) {
    const stage = await open(), to = process.argv[picks + 2];
    mkdirSync(to, { recursive: true });
    for (const t of process.argv[picks + 1].split(",")) writeFileSync(join(to, String(Math.round(t * 100)).padStart(4, "0") + ".jpg"), await frame(stage, Math.round(t * 30)));
  } else {
    const frames = mkdtempSync(join(tmpdir(), "last-light-")), ff = (...args) => execFileSync(process.env.FFMPEG || "ffmpeg", ["-loglevel", "error", "-y", ...args], { stdio: "inherit" });
    const seen = new Set();
    await Promise.all(Array.from({ length: workers }, async (_, w) => {
      const stage = await open();
      for (let n = (w * 1800) / workers; n < ((w + 1) * 1800) / workers; n++) { const data = await frame(stage, n); seen.add(createHash("md5").update(data).digest("hex")); writeFileSync(join(frames, n + ".jpg"), data); }
      if (!w) writeFileSync(join(output, rough ? "rough-cuts.json" : "cuts.json"), JSON.stringify({ seconds: 60, cuts: await stage.evaluate(() => CUTS.map(([at, shot]) => ({ at, shot }))) }, null, 2) + "\n");
      if (!w && !rough) writeFileSync(join(output, "poster.png"), Buffer.from(await stage.evaluate(() => { poster(); return canvas.toDataURL("image/png").split(",")[1]; }), "base64"));
      await stage.close();
    }));
    const video = join(output, rough ? "rough.mp4" : "chord-last-light.mp4");
    ff("-framerate", "30", "-i", join(frames, "%d.jpg"), "-an", ...(rough ? ["-vf", "scale=1280:720:flags=lanczos:out_range=tv"] : ["-vf", "scale=in_range=pc:in_color_matrix=bt601:flags=accurate_rnd+full_chroma_int,format=gbrp,scale=out_range=tv:out_color_matrix=bt709:flags=accurate_rnd+full_chroma_int,format=yuv420p", "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709"]), "-c:v", "libx264", "-threads", "4", "-preset", rough ? "fast" : "slow", "-crf", rough ? "20" : "15", "-pix_fmt", "yuv420p", "-color_range", "tv", "-movflags", "+faststart", video);
    console.log(video, seen.size, "different frames");
    rmSync(frames, { recursive: true });
  }
} finally {
  await browser.close();
}
