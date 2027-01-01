// The three pieces as written, and how the history decides what is heard of them. Nothing here makes a sound.
import { readFileSync } from "node:fs";
const here = new URL(".", import.meta.url);
export const MINUTES = new Function(readFileSync(new URL("minutes.js", here), "utf8") + ";return MINUTES")();
const DECEMBER = 89, STEPS = 16, MORNING = 360, DAY = 1440;

/** A bar is once round the record. It begins at six in the morning, so the night is the rest at its end. Several days share a bar, fewer when they are busy. */
function bars(from, to, count) {
  const cost = MINUTES.slice(from, to).map((d) => 0.35 + Math.sqrt(d.length) / 7), all = cost.reduce((a, b) => a + b), edges = [from];
  let sum = 0;
  cost.forEach((v, i) => { sum += v; if (edges.length < count && sum >= (all * edges.length) / count - v / 2) edges.push(from + i + 1); });
  edges.push(to);
  return edges.slice(1).map((end, i) => {
    const start = edges[i], hours = Array(STEPS).fill(0);
    let n = 0;
    for (let d = start; d < end; d++) for (const m of MINUTES[d]) { hours[Math.floor(((m - MORNING + DAY) % DAY) / 90)]++; n++; }
    return { start, end, hours, full: Math.min(1, Math.sqrt(n / (end - start) / 200)) };
  });
}

/** Motif notes are [pitch, steps it may fall on]; the history picks the step. `voicing` is led by hand from bar to bar. */
const chord = (name, bass, voicing, tune, more = {}) => ({ name, bass, voicing, tune, ...more });
const on = (...steps) => (...tones) => tones.map((p, i) => [p, steps[i]]);

const a = on([2, 3], [4, 5], [6, 7], [8, 9, 10]), b = on([2, 3, 4], [8, 9, 10]), b3 = on([2, 3], [6, 7], [10, 11]);
const felt = {
  key: "felt", title: "Felt piano and mallets", bpm: 70, swing: 0, gap: 1,
  first: [
    chord("Dadd9", 50, [57, 62, 66], a(74, 76, 69, 78)), chord("A/C#", 49, [57, 61, 64], b(76, 73)),
    chord("Bm7", 47, [57, 62, 66], a(69, 71, 66, 74)), chord("F#m7/A", 45, [57, 61, 66], b(73, 69)),
    chord("G6/9", 43, [59, 62, 67], a(74, 76, 71, 79)), chord("Dadd9/F#", 42, [57, 62, 66], b3(78, 76, 74)),
    chord("Em7", 40, [55, 59, 62], a(71, 74, 67, 76)), chord("Asus4", 45, [57, 62, 64], b(74, 76)),
  ],
  then: [
    chord("G6/9", 43, [59, 62, 67], a(74, 76, 71, 79)), chord("Dadd9/F#", 42, [57, 62, 66], b3(78, 81, 76)),
    chord("Em7", 40, [55, 59, 64], a(71, 74, 67, 76)), chord("Bm7", 47, [57, 62, 66], a(74, 78, 69, 81)),
    chord("G6/9", 43, [59, 62, 67], a(74, 76, 71, 79)), chord("Asus4", 45, [57, 62, 64], b3(76, 74, 69)),
  ],
  end: chord("Dadd9", 38, [50, 57, 62, 66, 69], [[76, [0]], [78, [0]]]),
};
const c = on([2, 3], [5, 6], [8, 9], [11, 12]), d = on([3, 4], [7, 8]);
const warm = {
  key: "warm", title: "Electric piano and bass", bpm: 72, swing: 0.16, gap: 1,
  first: [
    chord("Em9", 40, [55, 59, 62, 66], c(71, 74, 76, 71)), chord("A9", 45, [55, 59, 61, 64], d(73, 69)),
    chord("Dmaj9", 50, [54, 57, 61, 64], c(69, 73, 76, 69)), chord("Bm11", 47, [54, 57, 62, 64], d(74, 71)),
    chord("Gmaj9", 43, [54, 57, 59, 62], c(71, 74, 78, 69)), chord("F#m7", 42, [52, 57, 61, 64], d(76, 73)),
    chord("Em9", 40, [55, 59, 62, 66], c(71, 74, 76, 71)), chord("A9sus", 45, [55, 59, 62, 64], d(74, 76)),
  ],
  then: [
    chord("Gmaj9", 43, [54, 57, 59, 62], c(71, 74, 76, 71)), chord("F#m7", 42, [52, 57, 61, 64], d(76, 73)),
    chord("Bm11", 47, [54, 57, 62, 64], c(71, 74, 78, 76)), chord("Em9", 40, [55, 59, 62, 66], c(71, 74, 76, 71)),
    chord("Gmaj9", 43, [54, 57, 59, 62], c(74, 78, 81, 78)), chord("A9sus", 45, [55, 59, 62, 64], d(76, 71)),
  ],
  end: chord("D6/9", 38, [50, 54, 57, 59, 64], [[69, [0]], [74, [0]]]),
};
const e = on([0, 1], [2, 3], [5, 6], [8, 9], [11, 12]), f = on([3, 4], [8, 9, 10]);
const bright = {
  key: "bright", title: "Plucked strings and kalimba", bpm: 96, swing: 0, gap: 2,
  first: [
    chord("Dadd9", 50, [57, 62, 64, 66], e(76, 78, 81, 78, 74)), chord("Dadd9/F#", 42, [57, 62, 64, 66], f(69, 74)),
    chord("G6/9", 43, [59, 62, 64, 67], e(74, 76, 79, 76, 71)), chord("Aadd9", 45, [57, 59, 61, 64], f(71, 76)),
    chord("Bm7", 47, [57, 59, 62, 66], e(74, 78, 81, 78, 71)), chord("Aadd9/C#", 49, [57, 59, 61, 64], f(81, 76)),
    chord("G6/9", 43, [57, 59, 62, 67], e(74, 76, 83, 79, 76)), chord("A7sus4", 45, [57, 62, 64, 67], f(74, 76)),
  ],
  then: [
    chord("G6/9", 43, [57, 59, 62, 67], e(74, 76, 79, 76, 71)), chord("Aadd9", 45, [57, 59, 61, 64], f(73, 76)),
    chord("Bm7", 47, [57, 59, 62, 66], e(74, 78, 81, 78, 74)), chord("Dadd9/F#", 42, [57, 62, 64, 66], f(81, 78)),
    chord("G6/9", 43, [59, 62, 64, 67], e(74, 76, 79, 76, 71)), chord("Aadd9/C#", 49, [57, 59, 61, 64], f(76, 81)),
    chord("Em7", 40, [55, 59, 62, 64], e(76, 79, 83, 79, 74)), chord("A7sus4", 45, [57, 62, 64, 67], on([2, 3], [6, 7], [10, 11])(76, 74, 69)),
  ],
  end: chord("Dadd9", 38, [50, 57, 62, 64, 66], [[74, [0]], [78, [0]], [81, [0]]]),
};
export const PIECES = { felt, warm, bright };

/** The notes that are heard: {inst, p, t, long, vel, pan}, times in seconds from the needle touching the record. */
export function play(piece) {
  let seed = 41;
  const random = () => { seed = (seed * 48271) % 2147483647; return seed / 2147483647; }, loose = (by) => (random() + random() - 1) * by;
  const beat = 60 / piece.bpm, bar = beat * 4, step = bar / STEPS, lead = 1.2, notes = [], plan = [];
  const parts = [bars(0, DECEMBER, piece.first.length), bars(DECEMBER, MINUTES.length, piece.then.length)];
  /** The busiest of some steps, and the `n` busiest of them in the order they are played. */
  const busiest = (hours, steps) => steps.reduce((x, s) => (hours[s] > hours[x] ? s : x));
  const some = (hours, steps, n) => [...steps].sort((x, y) => hours[y] - hours[x] || x - y).slice(0, Math.max(0, Math.round(n))).sort((x, y) => x - y);
  const when = (at, s) => at + s * step + (s % 2 ? piece.swing * step : 0);
  let at = lead;
  const note = (inst, p, start, end, vel, pan = 0) => notes.push({ inst, p, t: Math.max(0, start + loose(inst === "kick" ? 0.003 : 0.007)), long: end - start, vel: Math.min(1, vel * 10 ** (loose(1.6) / 20)), pan });
  [piece.first, piece.then].forEach((chords, part) => {
    chords.forEach((now, i) => {
      const { hours, full, start, end } = parts[part][i], stop = at + bar, second = part === 1, T = (s) => when(at, s), turn = i % 2, last = i === chords.length - 1;
      plan.push({ at, long: bar, from: start, to: end, full, part, name: now.name, bass: now.bass, voicing: now.voicing });
      // The tune. A quiet bar keeps only its beginning; the busiest hours pull each note to them.
      const heard = full > 0.4 ? now.tune.length : full > 0.25 ? 4 : full > 0.14 ? 3 : full > 0.11 ? 3 : 1;
      const tune = now.tune.slice(0, heard).map(([p, steps]) => [p, busiest(hours, steps)]);
      tune.forEach(([p, s], k) => {
        const top = k === tune.length - 1, loud = (0.4 + 0.5 * full) * (1 - 0.018 * Math.max(0, p - 74)) * (top ? 1.06 : k ? 0.88 : 0.96), until = top ? stop : Math.min(stop, T(tune[k + 1][1]) + step * 2);
        note("tune", p, T(s), until, loud, 0.06);
        if (second && full > 0.85 && piece.key !== "warm") note("shine", p + 12, T(s) + 0.012, until, loud * 0.5, -0.2);
        if (second && piece.key === "warm" && (top || k === 0)) note("shine", p, T(s) + 0.01, until, loud * 0.6, -0.25);
      });
      if (full > 0.14 || part) note("pad", 0, at, stop, full);
      LED[piece.key]({ now, hours, full, at, stop, T, step, turn, last, second, i, note, some, busiest, random });
      at = stop;
    });
    if (!part) { plan.push({ at, long: bar * piece.gap, gap: true, from: DECEMBER, to: DECEMBER }); at += bar * piece.gap; }
  });
  const land = at, done = land + 6.4, { end } = piece;
  plan.push({ at: land, long: done - land, end: true, from: MINUTES.length, to: MINUTES.length, name: end.name, bass: end.bass, voicing: end.voicing });
  [...end.voicing, ...end.tune.map(([p]) => p)].forEach((p, k, all) => note(k < end.voicing.length ? "keys" : "tune", p, land + k * 0.022, done, k < end.voicing.length ? 0.92 : 0.9, ((k / all.length) - 0.5) * 0.5));
  note("bass", end.bass, land, done, 0.85); note("pad", 0, land, done, 1); note("mallet", end.voicing.at(-1) + 12, land + 0.15, done, 0.5, 0.3); note("shine", end.tune.at(-1)[0] + 12, land + 0.17, done, 0.4, -0.3);
  if (piece.key !== "felt") note("kick", 36, land, land + 0.4, 0.7);
  return { notes: notes.sort((x, y) => x.t - y.t), plan, lead, bar, land, seconds: done, gap: plan.find((p) => p.gap) };
}

/** The bass an octave up, or where the chord has a note right beside that, its fifth. */
const over = ({ bass, voicing }) => (bass >= 45 ? bass : voicing.some((p) => Math.abs(p - bass - 12) === 1) ? bass + 7 : bass + 12);
/** What goes with the tune in each piece. */
const LED = {
  felt({ now, hours, full, stop, T, note, some, turn, second, last }) {
    const [x, y, z] = now.voicing;
    if (full > 0.4) note("bass", now.bass, T(0), stop, 0.5 + 0.3 * full);
    else note("keys", now.bass, T(0), stop, 0.42);
    // The left hand breaks the chord; the busiest quavers are the ones it plays.
    const hand = [[2, x], [4, y], [6, z], [8, y], [10, x], [12, z], [14, y]];
    for (const s of some(hours, [2, 4, 6, 8, 10, 12], full > 0.4 ? 1.4 + full * 2 : full * 10)) note("keys", hand.find(([q]) => q === s)[1], T(s), stop, 0.34 + 0.18 * full, -0.18);
    if (full > 0.5) {
      const ring = turn ? [z, y, x, y, z, x] : [x, y, z, y, x, z], picked = some(hours, [3, 5, 7, 9, 11, 13], (second ? 4.5 : 3.2) * full);
      picked.forEach((s, k) => note("mallet", ring[k % 6] + (second && k % 3 === 2 ? 12 : 0), T(s), stop, 0.4 + 0.25 * full, 0.34 - 0.2 * (k % 2)));
      if (second && !last) note("mallet", x + 12, T(14), stop, 0.36, -0.3);
    }
  },
  warm({ now, hours, full, stop, T, note, some, busiest, second, last }) {
    const strum = (s, until, vel) => now.voicing.forEach((p, k) => note("keys", p, T(s) + k * 0.014, until, vel * (k === 3 ? 0.9 : 1), -0.1));
    if (full > 0.4) {
      const again = busiest(hours, [6, 7]), third = busiest(hours, [10, 11]);
      strum(0, T(again) - 0.06, 0.46 + 0.16 * full); strum(again, full > 0.8 ? T(third) - 0.05 : stop, 0.36 + 0.16 * full);
      if (full > 0.8) strum(third, stop, 0.34 + 0.12 * full);
      const fifth = [now.voicing.find((p) => (p - now.bass + 48) % 12 === 7) ?? now.bass + 12].map((p) => (p - 12 >= 40 ? p - 12 : p))[0];
      note("bass", now.bass, T(0), T(5), 0.74); note("bass", now.bass, T(again), T(again + 2), 0.56); note("bass", fifth, T(third), T(last ? 15 : 13), 0.6);
      if (full > 0.7 && !last) note("bass", over(now), T(14), stop, 0.5);
      note("kick", 36, T(0), T(2), 0.8); if (full > 0.6) note("kick", 36, T(again === 6 ? 7 : 8), T(10), 0.5);
      for (const s of [4, 12]) note("brush", 1, T(s), T(s + 3), 0.75);
      for (const s of some(hours, [2, 3, 6, 7, 8, 10, 11, 14], full * (second ? 7 : 5))) note("brush", 0, T(s), T(s + 1), 0.3 + 0.2 * full, 0.25);
      if (full > 0.9) { const [, y, z, w] = now.voicing; some(hours, [1, 4, 7, 10, 13], 3).forEach((s, k) => note("mallet", [y, w, z][k] + 12, T(s), stop, 0.42, 0.4)); }
    } else {
      strum(0, stop, 0.3 + full * 0.5);
      if (full > 0.14) note("bass", now.bass, T(0), T(10), 0.5);
    }
  },
  bright({ now, hours, full, at, stop, T, note, some, turn, second, last }) {
    const [w, x, y, z] = now.voicing;
    // Two players who never strike together: one has the threes, the other fills between them.
    const one = some(hours, [0, 3, 6, 8, 11, 14], full > 0.4 ? 3 + full * 3 : 1 + full * 7), two = some(hours, [1, 2, 4, 5, 7, 9, 10, 12, 13], full > 0.4 ? full * (second ? 6.5 : 4.5) : full * 4);
    const up = turn ? [z, x, y, w, y, x] : [w, y, x, z, x, y], down = turn ? [y, w, z, x] : [x, z, w, y];
    one.forEach((s, k) => note("kalimba", up[k % 6], T(s), stop, 0.44 + 0.2 * full, -0.42));
    two.forEach((s, k) => note("mallet", down[k % 4] + (second && k % 4 === 1 ? 12 : 0), T(s), stop, 0.34 + 0.2 * full, 0.44));
    if (full > 0.4) {
      note("bass", now.bass, T(0), T(6), 0.72); note("bass", now.bass, T(6), T(10), 0.5); if (full > 0.6) note("bass", over(now), T(11), last ? T(15) : stop, 0.52);
      note("kick", 36, T(0), T(2), 0.62); if (full > 0.7) note("kick", 36, T(10), T(12), 0.42);
      for (const s of some(hours, [2, 4, 6, 8, 10, 12, 14], full * 7)) note("brush", 0, T(s), T(s + 1), s % 8 === 4 ? 0.6 : 0.35, 0.2);
    } else if (full > 0.14) note("bass", now.bass, T(0), stop, 0.44);
    if (second) now.voicing.slice(1).forEach((p, k) => note("keys", p, T(0) + k * 0.03, stop, 0.4 + 0.1 * full, -0.15));
  },
};
/** The voices a pad holds in a bar. */
export const held = (p) => [over(p), ...p.voicing.slice(0, 4)];
