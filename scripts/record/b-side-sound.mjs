// node scripts/record/b-side-sound.mjs [--rough]
// Gives the film in RECORDINGS its sound, and packs it as a page. The piece is played as the film's own timeline wants it, and the small sounds of the story take their notes from the chord of the moment.
// CHORD_TAKES holds the takes, FFMPEG names the program to use, on a Mac. EVENTS names a file for the times and SOUND one for the sound alone.
import { chromium } from "@playwright/test";
import { readFileSync, writeFileSync, mkdtempSync, rmSync } from "node:fs";
import { join, resolve } from "node:path";
import { tmpdir } from "node:os";
import { spawnSync } from "node:child_process";
import { FILM, written } from "./b-side/score.mjs";
import { RATE, play, dust, level, wav, measure, struck, put, bus, noise, filter, tone, breath, rise, spread, random, room } from "./b-side/band.mjs";
const output = process.env.RECORDINGS, rough = process.argv.includes("--rough");
if (!output) throw Error("Set RECORDINGS to the folder with the film");
const SECONDS = 60, LENGTH = RATE * SECONDS - 1024, LOUD = -17, PEAK = -2.6;
const film = join(output, rough ? "rough-silent.mp4" : "chord-b-side-silent.mp4"), work = mkdtempSync(join(tmpdir(), "b-side-sound-"));
function ff(...args) {
  const run = spawnSync(process.env.FFMPEG || "ffmpeg", ["-hide_banner", "-nostats", "-y", ...args], { maxBuffer: 1 << 28 });
  if (run.status) throw Error(String(run.error ?? run.stderr));
  return run;
}

/** The small sounds of hands and of the app, over the music and under it in level. */
function hands(cues) {
  const dry = bus(LENGTH), sent = bus(LENGTH);
  const add = (x, at, gain, pan = 0, send = 0.3) => { put(dry, x, at, gain, pan); put(sent, x, at, gain * send, pan * 0.6); };
  /** A short note: a soft mallet, damped by hand. */
  const tap = (p, at, gain, pan = 0, ring = 0.16) => add(Float64Array.from(struck("marimba", p, 0.5).subarray(0, ring * 6 * RATE), (v, i) => v * Math.exp(-i / RATE / ring) * (1 - rise((i / RATE - ring * 5) / ring))), at, gain, pan);
  const bell = (p, at, gain, pan = 0) => add(struck("vibes", p, 0.4), at, gain, pan, 0.6);
  for (const { kind, at, space, i } of cues) {
    if (kind === "key") { const x = new Float64Array(0.09 * RATE), body = (space ? 290 : 410) * 2 ** spread(0.22); tone(x, body, 0.45, 0.01, 0); breath(x, (space ? 1300 : 2000) * 2 ** spread(0.3), 0.8, 0.005); for (let j = 0; j < x.length; j++) x[j] *= rise(j / 60) * (1 - rise((j / RATE - 0.06) / 0.03)); add(x, at, 0.06 * 10 ** (spread(3) / 20), spread(0.16), 0.05); }
    if (kind === "enter") tap(at < 20 ? 57 : 52, at, 0.06);
    if (kind === "tick") tap([69, 71, 74, 76, 78, 81][i], at, 0.055, -0.25 + i * 0.08, 0.07);
    if (kind === "yes") { bell(74, at, 0.05, -0.1); bell(78, at + 0.1, 0.05, 0.15); }
    if (kind === "lid") { tap(47, at, 0.125, 0, 0.1); tap(54, at + 0.012, 0.055, 0, 0.08); }
    if (kind === "lid opens") tap(54, at, 0.13, 0, 0.09);
    if (kind === "asks") { bell(78, at, 0.07, 0.15); bell(83, at + 0.13, 0.055, 0.25); }
    if (kind === "tap") tap(at < 18 ? 71 : at < 20 ? 69 : at < 24 ? 74 : at < 28 ? 71 : 73, at, 0.12, 0.05, 0.1);
    if (kind === "pane") { const x = filter(Float64Array.from(noise(0.34), (v, j) => v * rise(j / RATE / 0.12) * (1 - rise((j / RATE - 0.12) / 0.2))), "band", 900, 0.9); add(x, at, 0.03); }
    if (kind === "whole") { bell(74, at, 0.05, -0.2); bell(78, at + 0.05, 0.05, 0.2); }
  }
  // While the answer is sealed it is heard as grains of the chord it is sent over, and they come to rest as it opens.
  const from = cues.find((c) => c.kind === "sealed").at, to = cues.find((c) => c.kind === "whole").at;
  for (let t = from; t < to - 0.1; t += 0.05 + random() * 0.07) tap([78, 81, 83, 86][Math.floor(random() * 4)], t, 0.03 * (0.5 + random() * 0.5) * rise((t - from) / 0.4) * (1 - 0.6 * rise((t - to + 0.9) / 0.8)), spread(0.85), 0.03);
  const wet = room(sent, 1.5, 0.5);
  return dry.map((side, k) => side.map((v, i) => v + wet[k][i]));
}
/** How loud a file is over its length, and its highest true peak. */
function loudness(file) {
  const said = String(ff("-i", file, "-map", "0:a", "-af", "ebur128=peak=true", "-f", "null", "-").stderr).split("Summary:").at(-1);
  return { lufs: +said.match(/I:\s+(\S+) LUFS/)[1], peak: +said.match(/Peak:\s+(\S+) dBFS/)[1] };
}

/** The sound as a picture: its wave and its tones over the cuts. */
async function chart(stage, file, cuts, events) {
  const pcm = ff("-loglevel", "error", "-i", file, "-map", "0:a", "-ac", "1", "-ar", String(RATE), "-f", "f32le", "-").stdout;
  writeFileSync(join(work, "chart.html"), "<canvas width=2400 height=1300></canvas>");
  await stage.goto("file://" + join(work, "chart.html"));
  await stage.evaluate(({ data, cuts, events }) => {
    const pcm = new Float32Array(Uint8Array.from(atob(data), (v) => v.charCodeAt(0)).buffer), c = document.querySelector("canvas").getContext("2d");
    const L = 70, W = 2310, TOP = 90, WAVE = 330, LOW = 470, TONES = 760, X = (t) => L + (t / 60) * W, N = 4096;
    c.fillStyle = "#0c0d12"; c.fillRect(0, 0, 2400, 1300);
    const peak = pcm.reduce((a, v) => Math.max(a, Math.abs(v)), 0);
    c.fillStyle = "#fff6e6";
    for (let x = 0; x < W; x++) { let a = 0, b = 0; for (let i = Math.floor((x / W) * pcm.length); i < ((x + 1) / W) * pcm.length; i++) { a = Math.min(a, pcm[i]); b = Math.max(b, pcm[i]); } c.fillRect(L + x, TOP + WAVE / 2 - (b / peak) * WAVE / 2, 1, Math.max(1, ((b - a) / peak) * WAVE / 2)); }
    const picture = c.createImageData(W, TONES), re = new Float64Array(N), im = new Float64Array(N);
    for (let x = 0; x < W; x++) {
      const from = Math.round(((x + 0.5) / W) * pcm.length) - N / 2;
      for (let i = 0, j = 0; i < N; i++) { re[j] = (pcm[from + i] || 0) * (0.5 - 0.5 * Math.cos((2 * Math.PI * i) / N)); im[i] = 0; let bit = N >> 1; while (j & bit) { j ^= bit; bit >>= 1; } j |= bit; }
      for (let size = 2; size <= N; size *= 2) for (let k = 0; k < size / 2; k++) {
        const wr = Math.cos((2 * Math.PI * k) / size), wi = -Math.sin((2 * Math.PI * k) / size);
        for (let a = k, b = k + size / 2; b < N; a += size, b += size) { const r = re[b] * wr - im[b] * wi, i = re[b] * wi + im[b] * wr; re[b] = re[a] - r; im[b] = im[a] - i; re[a] += r; im[a] += i; }
      }
      for (let y = 0; y < TONES; y++) {
        const k = Math.min(N / 2 - 1, (50 * 320 ** (1 - y / TONES) * N) / 48000), i = Math.floor(k), m = (j) => Math.hypot(re[j], im[j]) / (N / 4);
        const v = Math.min(1, Math.max(0, (20 * Math.log10(m(i) + (m(i + 1) - m(i)) * (k - i) + 1e-9) + 100) / 75)), p = (y * W + x) * 4;
        picture.data.set([255 * Math.min(1, v * 1.7), 255 * v ** 1.6, 255 * (0.07 + 0.5 * v * (1 - v) + 0.75 * v ** 4), 255], p);
      }
    }
    c.putImageData(picture, L, LOW);
    c.font = "18px system-ui"; c.textAlign = "right"; c.fillStyle = "#a6a9b6";
    for (const hz of [50, 150, 440, 1000, 4000, 16000]) c.fillText(hz < 1000 ? hz : hz / 1000 + "k", L - 8, LOW + 6 + TONES * (1 - Math.log(hz / 50) / Math.log(320)));
    c.textAlign = "left";
    cuts.forEach(({ at, name }, i) => { c.fillStyle = "#6aa7ff"; c.fillRect(X(at), 40 + (i % 2) * 24, 1.5, LOW + TONES - 40); c.fillText(name, X(at) + 5, 54 + (i % 2) * 24); });
    for (const { kind, at } of events) { c.fillStyle = kind === "note" ? "#f28db6" : "#8a8c94"; c.fillRect(X(at), TOP + WAVE + 8, 2, kind === "note" ? 34 : 18); }
    c.fillStyle = "#a6a9b6"; for (let t = 0; t <= 60; t += 5) c.fillText(t + " s", X(t) - (t === 60 ? 34 : 0), 1265);
    c.fillText("Blue: cuts. Pink: notes. Grey: keys, taps and the lid. Tones from 50 Hz to 16 kHz.", L, 1290);
  }, { data: pcm.toString("base64"), cuts, events });
  await stage.locator("canvas").screenshot({ path: join(output, "sound.png") });
}

/** How loud each shot is, from the finished file. */
function grown(file, cuts) {
  return cuts.map(({ at, shot }, i) => { const to = cuts[i + 1]?.at ?? SECONDS, said = String(ff("-ss", String(at), "-t", String(to - at), "-i", file, "-map", "0:a", "-af", "volumedetect", "-f", "null", "-").stderr); return { shot, mean: +said.match(/mean_volume: (\S+)/)[1] }; });
}
const browser = await chromium.launch();
try {
  const stage = await browser.newPage();
  stage.on("pageerror", (error) => { throw error; });
  await stage.goto("file://" + resolve("scripts/record/b-side.html"));
  const { cues, cuts, lands } = await stage.evaluate(() => cues()), score = written(FILM), { music, stems } = play(score, LENGTH), small = hands(cues), sound = join(work, "sound.wav"), done = join(output, rough ? "rough.mp4" : "chord-b-side.mp4");
  if (Math.abs(lands - score.land) > 0.001) throw Error("The picture and the music end apart");
  level(music, LOUD, PEAK);
  const alone = music.map((side) => side.slice()), over = lessOf(music, small), needle = dust(LENGTH, cues.find((c) => c.kind === "drop").at, lands + 0.3);
  for (const k of [0, 1]) for (let i = 0; i < LENGTH; i++) music[k][i] += small[k][i] + needle[k][i] * 1.8;
  const eased = level(music, LOUD, PEAK);
  for (const side of music) for (let i = 0; i < LENGTH; i++) side[i] *= rise(i / RATE / 0.05) * (1 - rise((i / RATE - 59.2) / 0.7));
  writeFileSync(sound, wav(music));
  if (process.env.SOUND) writeFileSync(process.env.SOUND, wav(music));
  // The system's own encoder: ffmpeg's leaves small ticks in long quiet notes.
  ff("-i", film, "-i", sound, "-map", "0:v", "-map", "1:a", "-c:v", "copy", "-c:a", "aac_at", "-b:a", rough ? "128k" : "192k", "-movflags", "+faststart", done);
  if (!rough) {
    // The film as one page to send, with the last frame on it until it is played.
    const less = join(work, "page.mp4"), still = join(work, "poster.jpg"), data = (file) => readFileSync(file).toString("base64");
    ff("-i", join(output, "page-silent.mp4"), "-i", sound, "-map", "0:v", "-map", "1:a", "-c:v", "copy", "-c:a", "aac_at", "-b:a", "64k", "-movflags", "+faststart", less);
    ff("-i", join(output, "poster.png"), "-vf", "scale=800:-1:flags=lanczos", "-q:v", "7", still);
    writeFileSync(join(output, "film.html"), `<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width"><title>Chord, the B side</title><style>html{height:100%}body{margin:0;min-height:100%;display:grid;place-items:center;background:#2b1830}video{width:100%;max-height:100vh;display:block}</style><video controls playsinline poster="data:image/jpeg;base64,${data(still)}" src="data:video/mp4;base64,${data(less)}"></video></html>`);
  }
  const events = [...score.notes.filter((n) => n.inst !== "pad").map((n) => ({ kind: "note", what: n.inst + " " + n.p, at: n.t })), ...cues.map((c) => ({ kind: c.kind, what: c.kind, at: c.at }))];
  await chart(stage, done, cuts.map(({ at, shot }) => ({ at, name: shot })), events);
  if (process.env.EVENTS) writeFileSync(process.env.EVENTS, JSON.stringify(events, null, 1));
  console.log("The music alone:"); measure(score, alone, stems, eased);
  console.log(done, loudness(done), "the small sounds at their loudest over the music of that moment", over);
  for (const { shot, mean } of grown(done, cuts)) console.log(shot.padEnd(14), mean);
} finally {
  await browser.close();
  rmSync(work, { recursive: true });
}
/** The loudest tenth of a second of the small sounds after the music has begun, against the music then, in dB. */
function lessOf(music, small) {
  const size = RATE / 10, power = (x, j) => { let s = 0; for (let i = j * size; i < (j + 1) * size; i++) s += x[0][i] ** 2 + x[1][i] ** 2; return s; };
  return Array.from({ length: 360 }, (_, j) => j + 26).map((j) => [10 * Math.log10(power(small, j) / (power(music, j) + 1e-9) + 1e-9), j / 10]).sort((a, b) => b[0] - a[0]).slice(0, 4).map(([v, t]) => `${v.toFixed(1)} dB at ${t} s`).join(", ");
}
