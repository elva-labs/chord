// node scripts/record/b-side/pressing/sound.mjs <felt|warm|bright> <folder>
// Plays one of the written pieces into a WAV file, and says what can be measured of it.
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { PIECES, play, held } from "./written.mjs";
const [name, folder] = process.argv.slice(2), piece = PIECES[name], score = play(piece);
const RATE = 48000, TAU = 2 * Math.PI, LENGTH = Math.round(score.seconds * RATE), LOUD = -17, PEAK = -2.5;
const clamp = (x, a = 0, b = 1) => Math.min(b, Math.max(a, x)), rise = (x) => (1 - Math.cos(Math.PI * clamp(x))) / 2, HZ = (p) => 440 * 2 ** ((p - 69) / 12), dB = (x) => 20 * Math.log10(Math.max(1e-9, x));
let seed = 20261231;
const random = () => { seed = (seed + 0x6d2b79f5) | 0; let t = Math.imul(seed ^ (seed >>> 15), 1 | seed); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
const spread = (by) => (random() * 2 - 1) * by, bus = () => [new Float64Array(LENGTH), new Float64Array(LENGTH)];
function filter(x, kind, hz, q = 0.707) {
  const w = (TAU * hz) / RATE, a = Math.sin(w) / (2 * q), cos = Math.cos(w), n = 1 + a;
  const [b0, b1, b2] = { low: [(1 - cos) / 2, 1 - cos, (1 - cos) / 2], high: [(1 + cos) / 2, -1 - cos, (1 + cos) / 2], band: [a, 0, -a] }[kind];
  let x1 = 0, x2 = 0, y1 = 0, y2 = 0;
  for (let i = 0; i < x.length; i++) { const v = (b0 * x[i] + b1 * x1 + b2 * x2 + 2 * cos * y1 - (1 - a) * y2) / n; x2 = x1; x1 = x[i]; y2 = y1; x[i] = y1 = v; }
  return x;
}
const noise = (seconds) => Float64Array.from({ length: Math.round(seconds * RATE) }, () => spread(1));
/** Adds a ringing tone that dies away, `fall` seconds to a third of itself. */
function tone(x, hz, level, fall, phase = random() * TAU) {
  if (hz > 9000 || level < 1e-5) return;
  const w = (TAU * hz) / RATE, k = Math.exp(-1 / (fall * RATE)), c = 2 * Math.cos(w) * k, d = k * k;
  let a = level * Math.sin(phase - w) / k, b = level * Math.sin(phase - 2 * w) / d;
  for (let i = 0; i < x.length; i++) { const v = c * a - d * b; x[i] += v; b = a; a = v; }
}
/** A short breath of noise at the start of a note: a hammer, a thumb, a fingertip. */
function breath(x, hz, level, short, q = 0.8) { const n = filter(noise(Math.min(short * 7, 0.3)), "band", hz, q); for (let i = 0; i < n.length && i < x.length; i++) x[i] += n[i] * level * Math.exp(-i / RATE / short); }

/** The instruments. Each gives one note at a strength from 0 to 1: a stronger one is brighter as well as louder. */
const MADE = {
  felt(x, p, v) {
    const f = HZ(p), soft = 1.02 - 0.5 * v;
    for (let k = 1; k <= 10; k++) for (const [apart, part] of [[-0.5, 0.5], [0.45, 0.5]]) {
      const level = part * Math.exp(-(k - 1) * 0.72 * soft) * (k === 2 ? 1.15 : 1), fall = (1.5 * (261 / f) ** 0.45) / (1 + 0.34 * (k - 1)), hz = f * k * Math.sqrt(1 + 0.0003 * k * k) * 2 ** (apart / 1200), turn = random() * TAU;
      tone(x, hz, level * 0.7, fall, turn); tone(x, hz, level * 0.3, fall * 0.22, turn);
    }
    breath(x, 330, 0.5 * v, 0.014); return 0.007;
  },
  electric(x, p, v) {
    const f = HZ(p), w = (TAU * f) / RATE, strength = 0.5 + 1.15 * v * v, fall = 1.5 * (261 / f) ** 0.4;
    for (let i = 0; i < x.length; i++) { const t = i / RATE, bend = strength * (0.35 + 0.65 * Math.exp(-t / 0.45)) * Math.exp(-t / 2.4); x[i] += Math.sin(w * i + bend * Math.sin(w * i) + 0.1 * bend * Math.sin(2 * w * i)) * (0.7 * Math.exp(-t / fall) + 0.3 * Math.exp(-t / 0.25)); }
    tone(x, f * 7.02, 0.07 * v, 0.09); tone(x, f * 2.003, 0.1, 0.7); breath(x, 700, 0.12 * v, 0.006); return 0.004;
  },
  vibes(x, p, v) {
    const f = HZ(p); tone(x, f, 1, 1.4 * (440 / f) ** 0.4); tone(x, f * 3.99, 0.16 * v, 0.3); tone(x, f * 9.6, 0.05 * v, 0.06); breath(x, 900, 0.16 * v, 0.006);
    for (let i = 0; i < x.length; i++) x[i] *= 1 - 0.13 * (1 - Math.cos((TAU * 4.6 * i) / RATE)); return 0.005;
  },
  marimba(x, p, v) { const f = HZ(p); tone(x, f, 1, 0.42 * (330 / f) ** 0.6); tone(x, f * 2, 0.06, 0.2); tone(x, f * 3.93, 0.2 * v, 0.09); tone(x, f * 9.3, 0.05 * v, 0.03); breath(x, 520, 0.4 * v, 0.008); return 0.004; },
  kalimba(x, p, v) { const f = HZ(p); tone(x, f, 0.95, 0.75 * (330 / f) ** 0.4); tone(x, f * 1.0015, 0.15, 1.1); tone(x, f * 2.01, 0.14, 0.3); tone(x, f * 5.4, 0.1 * v, 0.06); breath(x, 780, 0.5 * v, 0.007); return 0.003; },
  string(x, p, v) { const f = HZ(p); for (let k = 1; k <= 14; k++) tone(x, f * k * Math.sqrt(1 + 0.00012 * k * k), (Math.sin(Math.PI * k * 0.29) / k ** (1.75 - 0.5 * v)) * 1.25, (1.25 * (330 / f) ** 0.4) / (1 + 0.3 * (k - 1)), 0); breath(x, 1500, 0.16 * v, 0.004); return 0.003; },
  bass(x, p, v) {
    const f = HZ(p); for (let k = 1; k <= 9; k++) tone(x, f * k, Math.sin(Math.PI * k * 0.21) / k ** 1.05 * 1.35, 1.15 / (1 + 0.42 * (k - 1)), 0);
    breath(x, 420, 0.35 * v, 0.012); for (let i = 0; i < x.length; i++) x[i] = Math.tanh(1.7 * x[i]) / 1.3; return 0.006;
  },
  kick(x) { let w = 0; for (let i = 0; i < x.length; i++) { const t = i / RATE; w += (TAU * (56 + 62 * Math.exp(-t / 0.022))) / RATE; x[i] = Math.tanh(1.5 * Math.sin(w) * Math.exp(-t / 0.12)); } breath(x, 240, 0.3, 0.012); return 0.003; },
  brush(x, p, v) {
    // A tap, or with `p` at one a sweep that ends in one.
    const n = filter(filter(noise(x.length / RATE), "low", 5200, 0.6), "high", 1100, 0.6);
    for (let i = 0; i < x.length; i++) { const t = i / RATE; x[i] = n[i] * (p ? 0.9 * Math.exp(-t / 0.055) + 0.35 * rise(t / 0.05) * Math.exp(-t / 0.16) : 0.8 * Math.exp(-t / 0.03)); }
    return p ? 0.006 : 0.004;
  },
};
/** Each part of a piece: its instrument, how loud it is to be on its own, and how much of the room it gets. */
const PARTS = {
  felt: { tune: ["felt", -19.5, 0.3], keys: ["felt", -25, 0.28], mallet: ["marimba", -27, 0.34], shine: ["vibes", -31, 0.5], bass: ["felt", -25, 0.12], pad: [null, -28.5, 0.3] },
  warm: { tune: ["vibes", -20, 0.3], keys: ["electric", -23.5, 0.2], mallet: ["marimba", -31, 0.35], shine: ["felt", -27, 0.35], bass: ["bass", -23.5, 0.03], kick: ["kick", -29, 0.03], brush: ["brush", -32.5, 0.14], pad: [null, -30, 0.3] },
  bright: { tune: ["string", -19.5, 0.28], keys: ["felt", -29, 0.3], kalimba: ["kalimba", -25, 0.24], mallet: ["marimba", -26.5, 0.28], shine: ["vibes", -31, 0.5], bass: ["bass", -25, 0.04], kick: ["kick", -32, 0.03], brush: ["brush", -35, 0.16], pad: [null, -30, 0.3] },
}[name];

const stems = Object.fromEntries(Object.keys(PARTS).map((k) => [k, bus()])), made = new Map();
for (const { inst, p, t, long, vel, pan } of score.notes) {
  if (inst === "pad") continue;
  const [kind] = PARTS[inst], v = Math.round(vel * 12) / 12, key = [kind, p, v, kind === "brush" ? t : ""].join();
  if (!made.has(key)) { const x = new Float64Array(Math.round({ kick: 0.5, brush: 0.6 }[kind] * RATE || 7 * RATE)), on = MADE[kind](x, p, v); for (let i = 0; i < on * RATE; i++) x[i] *= rise(i / RATE / on); for (let i = x.length - 2400; i < x.length; i++) x[i] *= (x.length - i) / 2400; made.set(key, x); }
  // A damper comes down when the note is over.
  const x = made.get(key), start = Math.round(t * RATE), off = inst === "kick" || inst === "brush" ? 1e9 : long * RATE, damp = (inst === "bass" ? 0.05 : 0.11) * RATE, angle = ((pan + 1) * Math.PI) / 4, sides = [Math.cos(angle), Math.sin(angle)];
  for (let i = 0; i < x.length && start + i < LENGTH; i++) { if (i > off + damp * 7) break; const y = x[i] * vel ** 1.3 * (i > off ? Math.exp(-(i - off) / damp) * (1 - clamp((i - off) / damp / 7)) : 1); stems[inst][0][start + i] += y * sides[0]; stems[inst][1][start + i] += y * sides[1]; }
}

// The pad: a voice that two chords share is held over from one to the next, and how full the days are opens its filter.
{
  const runs = [], open = score.plan.map((b) => [b.at, b.end ? 1 : b.full ?? 0]);
  for (const b of score.plan) if (b.name) for (const p of new Set(held(b))) { const last = runs.findLast((r) => r.p === p); if (last && Math.abs(last.to - b.at) < 0.01) last.to = b.at + b.long; else runs.push({ p, from: b.at, to: b.at + b.long }); }
  const level = new Float64Array(LENGTH); let v = 0;
  for (let i = 0, j = -1; i < LENGTH; i++) { const t = i / RATE; while (j + 1 < open.length && open[j + 1][0] <= t) j++; const want = j < 0 ? 0 : open[j][1]; v += (want - v) / (0.5 * RATE); level[i] = v; }
  for (const { p, from, to } of runs) {
    const f = HZ(p), start = Math.round(from * RATE), end = Math.min(LENGTH, Math.round((to + 0.5) * RATE)), side = spread(0.7), x = [new Float64Array(end - start), new Float64Array(end - start)];
    for (const [apart, pan] of [[-4, -0.6], [0, side * 0.3], [4.5, 0.6]]) for (let k = 1; k <= 10 && f * k < 5000; k++) {
      const w = (TAU * f * k * 2 ** (apart / 1200)) / RATE, turn = random() * TAU, sides = [Math.cos(((pan + 1) * Math.PI) / 4), Math.sin(((pan + 1) * Math.PI) / 4)];
      let cut = 0;
      for (let i = 0; i < end - start; i++) { const at = start + i; if (i % 64 === 0) { const fc = 260 * 2 ** (2.3 * level[at]); cut = level[at] ** 1.1 / k ** 1.15 / (1 + ((f * k) / fc) ** 2); } const y = Math.sin(w * i + turn) * cut; x[0][i] += y * sides[0]; x[1][i] += y * sides[1]; }
    }
    for (const k of [0, 1]) for (let i = 0; i < end - start; i++) stems.pad[k][start + i] += x[k][i] * rise(i / RATE / 0.55) * (1 - rise((i / RATE - (to - from) + 0.02) / 0.4));
  }
}

/** A sound as loudness hears it: the mean square of every 0.1 s, both sides together. */
function weighed(sides) {
  const size = RATE / 10, out = new Float64Array(Math.floor(LENGTH / size));
  for (const side of sides) {
    let x = side;
    for (const [b0, b1, b2, a1, a2] of [[1.53512485958697, -2.69169618940638, 1.19839281085285, -1.69065929318241, 0.73248077421585], [1, -2, 1, -1.99004745483398, 0.99007225036621]]) {
      const y = new Float64Array(LENGTH); let x1 = 0, x2 = 0, y1 = 0, y2 = 0;
      for (let i = 0; i < LENGTH; i++) { const v = b0 * x[i] + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2; x2 = x1; x1 = x[i]; y2 = y1; y[i] = y1 = v; }
      x = y;
    }
    for (let j = 0; j < out.length; j++) { let s = 0; for (let i = j * size; i < (j + 1) * size; i++) s += x[i] * x[i]; out[j] += s / size; }
  }
  return out;
}
/** Integrated loudness with the two gates of BS.1770. */
function lufs(parts) {
  const blocks = []; for (let j = 0; j + 4 <= parts.length; j++) blocks.push((parts[j] + parts[j + 1] + parts[j + 2] + parts[j + 3]) / 4);
  const say = (x) => -0.691 + 10 * Math.log10(Math.max(1e-12, x)), mean = (x) => x.reduce((a, b) => a + b, 0) / Math.max(1, x.length);
  const first = blocks.filter((b) => say(b) > -70); return say(mean(first.filter((b) => say(b) > say(mean(first)) - 10)));
}
function room([left, right], seconds, dark) {
  const sizes = [1427, 1777, 1973, 2099, 2543, 2833, 3217, 3511], n = 8, lines = sizes.map((s) => new Float64Array(s)), keep = sizes.map((s) => 10 ** ((-3 * s) / RATE / seconds)), low = new Float64Array(n), wet = bus(), got = new Float64Array(n), late = Math.round(0.022 * RATE);
  for (let i = 0; i < LENGTH; i++) {
    let sum = 0;
    for (let k = 0; k < n; k++) { low[k] += (1 - dark) * (lines[k][i % sizes[k]] - low[k]); got[k] = low[k] * keep[k]; sum += got[k]; }
    for (let k = 0; k < n; k++) { lines[k][i % sizes[k]] = got[k] - (2 / n) * sum + (i >= late ? (k % 2 ? right : left)[i - late] * (k & 2 ? -1 : 1) : 0); wet[k % 2][i] += got[k] * (k & 4 ? -0.5 : 0.5); }
  }
  for (const side of wet) filter(side, "high", 170);
  return wet;
}

const sent = bus(), music = bus(), gapAt = score.gap.at, gapEnd = gapAt + score.gap.long;
for (const [part, [, want, send]] of Object.entries(PARTS)) {
  const gain = 10 ** ((want - lufs(weighed(stems[part]))) / 20);
  for (const k of [0, 1]) for (let i = 0; i < LENGTH; i++) { const v = (stems[part][k][i] *= gain); music[k][i] += v; sent[k][i] += v * send; }
}
const wet = room(sent, { felt: 2.6, warm: 1.5, bright: 2 }[name], { felt: 0.42, warm: 0.5, bright: 0.36 }[name]);
// On the bare band everything is let go at once, the room soon after.
const let_go = (t, slow) => (t < gapAt || t > gapEnd - 0.01 ? 1 : 1 - rise((t - gapAt) / slow));
const ending = (t) => 1 - rise((t - score.seconds + 2.6) / 2.55);
for (const k of [0, 1]) { for (let i = 0; i < LENGTH; i++) { const t = i / RATE; for (const s of Object.values(stems)) s[k][i] *= let_go(t, 0.3) * ending(t); music[k][i] = (music[k][i] * let_go(t, 0.3) + wet[k][i] * let_go(t, 0.9)) * ending(t); } filter(music[k], "high", 32); }

/** Takes down the few highest peaks: the level is down before one comes, and slowly back after it. */
function ease([left, right], top) {
  const ahead = Math.round(0.004 * RATE), need = new Float64Array(LENGTH + ahead).fill(1), least = new Float64Array(LENGTH + ahead).fill(1), back = 1 - Math.exp(-1 / (0.2 * RATE));
  for (let i = 0; i < LENGTH; i++) need[i] = Math.min(1, top / Math.max(1e-9, Math.abs(left[i]), Math.abs(right[i])));
  let level = 1, sum = ahead, deep = 1;
  for (let i = 0; i < LENGTH; i++) { let low = 1; for (let j = i; j < i + ahead; j++) if (need[j] < low) low = need[j]; level = Math.min(low, level + (1 - level) * back); least[i] = level; sum += level - (i >= ahead ? least[i - ahead] : 1); left[i] *= sum / ahead; right[i] *= sum / ahead; deep = Math.min(deep, sum / ahead); }
  return deep;
}
let trim = 1, eased = 1;
for (let round = 0; round < 4; round++) { const g = 10 ** ((LOUD - lufs(weighed(music))) / 20); trim *= g; for (const side of music) for (let i = 0; i < LENGTH; i++) side[i] *= g; eased = Math.min(eased, ease(music, 10 ** (PEAK / 20) * 0.97)); }

// The needle: a little dust from the moment it is down until the arm is raised.
const needle = bus(), from = 0.35, to = score.land + 0.4;
for (const k of [0, 1]) { const x = filter(filter(noise(score.seconds + 0.01), "low", 3600, 0.6), "high", 320, 0.6); for (let i = 0; i < LENGTH; i++) { const t = i / RATE; needle[k][i] = x[i] * 0.0042 * rise((t - from) / 0.25) * (1 - rise((t - to) / 2)); } }
for (let t = from; t < to; t += 0.03 + random() ** 2 * 0.3) { const x = filter(noise(0.012), "band", 2300 * 2 ** spread(0.8), 1.2), g = 0.09 * random() ** 3, pan = random(), at = Math.round(t * RATE); for (let i = 0; i < x.length; i++) { const y = x[i] * g * rise(i / 20) * Math.exp(-i / 60); needle[0][at + i] += y * (1 - pan); needle[1][at + i] += y * pan; } }
{ const x = new Float64Array(0.2 * RATE); tone(x, 72, 0.5, 0.03, 0); breath(x, 500, 0.7, 0.01); for (let i = 0; i < x.length; i++) for (const k of [0, 1]) needle[k][Math.round(from * RATE) + i] += x[i] * 0.05; }
const mix = bus(); for (const k of [0, 1]) for (let i = 0; i < LENGTH; i++) mix[k][i] = music[k][i] + needle[k][i];

const data = Buffer.alloc(44 + LENGTH * 4); data.write("RIFF", 0); data.writeUInt32LE(data.length - 8, 4); data.write("WAVEfmt ", 8); data.writeUInt32LE(16, 16); data.writeUInt16LE(1, 20); data.writeUInt16LE(2, 22); data.writeUInt32LE(RATE, 24); data.writeUInt32LE(RATE * 4, 28); data.writeUInt16LE(4, 32); data.writeUInt16LE(16, 34); data.write("data", 36); data.writeUInt32LE(LENGTH * 4, 40);
let clipped = 0;
for (let i = 0; i < LENGTH; i++) for (const k of [0, 1]) { const v = mix[k][i] * 32767 + random() - random(); if (Math.abs(v) > 32767) clipped++; data.writeInt16LE(Math.round(clamp(v, -32768, 32767)), 44 + i * 4 + k * 2); }
writeFileSync(join(folder, name + ".wav"), data);
writeFileSync(join(folder, name + ".json"), JSON.stringify({ ...score, title: piece.title }));

// What can be measured.
let peak = 0; for (const s of mix) for (let i = 3; i < LENGTH - 4; i++) { peak = Math.max(peak, Math.abs(s[i])); for (const h of [0.25, 0.5, 0.75]) { let v = 0; for (let j = -3; j <= 4; j++) { const d = h - j; v += s[i + j] * (Math.sin(Math.PI * d) / (Math.PI * d)) * Math.cos((Math.PI * d) / 9); } peak = Math.max(peak, Math.abs(v)); } }
const short = weighed(mix), at = (t, n = 10) => { let s = 0; const j = Math.round(t * 10); for (let i = j; i < j + n; i++) s += short[Math.min(i, short.length - 1)]; return (-0.691 + 10 * Math.log10(s / n + 1e-12)).toFixed(1); };
console.log(`${name}: ${score.seconds.toFixed(1)} s, ${lufs(short).toFixed(1)} LUFS, true peak ${dB(peak).toFixed(1)} dB, clipped ${clipped}, deepest easing ${dB(eased).toFixed(1)} dB, ${score.notes.length} notes`);
console.log("  loudness by bar", score.plan.map((b) => at(b.at, Math.round(b.long * 10))).join(" "));
const powers = Object.entries(stems).map(([k, s]) => [k, weighed(s).reduce((a, b) => a + b, 0)]), all = powers.reduce((a, [, v]) => a + v, 0);
console.log("  share", powers.map(([k, v]) => `${k} ${((100 * v) / all).toFixed(0)}%`).join(", "));
/** Everything but the tune, as loud as the tune in the octaves it is heard in. */
const others = bus(); for (const [k, s] of Object.entries(stems)) if (k !== "tune" && k !== "shine") for (const j of [0, 1]) for (let i = 0; i < LENGTH; i++) others[j][i] += s[j][i];
const near = (sides) => weighed(sides.map((s) => filter(filter(Float64Array.from(s), "high", 380), "low", 2600))), tuneNear = near(stems.tune), otherNear = near(others);
const lead = score.notes.filter((n) => n.inst === "tune").map((n) => { const j = Math.round(n.t * 10), s = (x) => x[j] + x[j + 1] + x[j + 2]; return [10 * Math.log10(s(tuneNear) / (s(otherNear) + 1e-12)), n]; }).sort((a, b) => a[0] - b[0]);
console.log(`  the tune over the rest, 380 to 2600 Hz, in its first 0.3 s: least ${lead[0][0].toFixed(1)}, middle ${lead[lead.length >> 1][0].toFixed(1)} dB; under 1 dB ${lead.filter(([v]) => v < 1).map(([v, n]) => `${n.p} at ${n.t.toFixed(1)} s ${v.toFixed(1)}`).join(", ") || "none"}`);
{ const low = stems.bass, s = low.map((x) => filter(filter(Float64Array.from(x), "high", 190), "high", 190)); console.log(`  bass ${lufs(weighed(low)).toFixed(1)} LUFS, through a small speaker ${lufs(weighed(s)).toFixed(1)}; all of it there ${lufs(weighed(mix.map((x) => filter(filter(Float64Array.from(x), "high", 190), "high", 190)))).toFixed(1)}`); }
{ // Third octaves, and a click as a jump in what is above 7 kHz that nothing written accounts for.
  const bands = []; for (let hz = 50; hz < 12000; hz *= 2 ** (1 / 3)) { const s = filter(Float64Array.from(music[0]), "band", hz, 4.3); let e = 0; for (const v of s) e += v * v; bands.push([Math.round(hz), 10 * Math.log10(e / LENGTH + 1e-12)]); }
  console.log("  third octaves", bands.map(([h, v]) => `${h}:${v.toFixed(0)}`).join(" "));
  const high = filter(filter(Float64Array.from(music[0]), "high", 9000), "high", 9000), size = 96, e = []; for (let i = 0; i + size < LENGTH; i += size) { let s = 0; for (let j = 0; j < size; j++) s += high[i + j] ** 2; e.push(Math.sqrt(s / size)); }
  const odd = []; e.forEach((v, i) => { const t = (i * size) / RATE; if (v > 2e-4 && v > 8 * Math.max(e[i - 3] ?? 0, 1e-6) && !score.notes.some((n) => t > n.t - 0.004 && t < n.t + 0.02)) odd.push([t.toFixed(3), dB(v).toFixed(0)].join("@")); });
  console.log("  clicks apart from notes", odd.length ? odd.join(" ") : "none");
}
// Semitones sounding together, a seventh turned over not counted.
const clash = new Map(), pitched = score.notes.filter((n) => !["kick", "brush", "pad"].includes(n.inst));
for (const b of score.plan) if (b.name) for (const p of held(b)) pitched.push({ inst: "pad", p, t: b.at, long: b.long });
for (const x of pitched) for (const y of pitched) if (x !== y && y.p > x.p && [1, 13].includes(y.p - x.p) && Math.min(x.t + x.long, y.t + y.long) - Math.max(x.t, y.t) > 0.05) { const k = `${x.p}-${y.p} ${x.inst}/${y.inst}`; clash.set(k, [...(clash.get(k) ?? []), Math.max(x.t, y.t).toFixed(1)]); }
console.log("  semitones together", clash.size ? [...clash].map(([k, v]) => `${k} at ${v}`).join("; ") : "none");
