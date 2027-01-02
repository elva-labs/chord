// The piece, as written for electric piano, bass, mallets and brushes, and how the history decides what is heard of it. Nothing here makes a sound.
const STEPS = 16, MORNING = 360;
/** Tune notes are [pitch, steps of the bar it may fall on]; the history picks the step. `voicing` is led by hand from bar to bar. */
const on = (...steps) => (...tones) => tones.map((p, i) => [p, steps[i]]);
const four = on([2, 3], [5, 6], [8, 9], [11, 12]), two = on([3, 4], [7, 8]);
const chord = (name, bass, voicing, tune) => ({ name, bass, voicing, tune });
const ASKS = [
  chord("Em9", 40, [55, 59, 62, 66], four(71, 74, 76, 71)), chord("A9", 45, [55, 59, 61, 64], two(73, 69)),
  chord("Dmaj9", 50, [54, 57, 61, 64], four(69, 73, 76, 69)), chord("Bm11", 47, [54, 57, 62, 64], two(74, 71)),
];
const GATHERS = [
  chord("Gmaj9", 43, [54, 57, 59, 62], four(71, 74, 78, 69)), chord("F#m7", 42, [52, 57, 61, 64], two(76, 73)),
  chord("Em9", 40, [55, 59, 62, 66], four(71, 74, 76, 71)), chord("A9sus", 45, [55, 59, 62, 64], two(74, 76)),
];
const LIFTS = [chord("Gmaj9", 43, [54, 57, 59, 62], four(71, 74, 76, 71)), chord("F#m7", 42, [52, 57, 61, 64], two(76, 73))];
const ANSWERS = [
  chord("Bm11", 47, [54, 57, 62, 64], four(71, 74, 78, 76)), chord("Em9", 40, [55, 59, 62, 66], four(71, 74, 76, 71)),
  chord("Gmaj9", 43, [54, 57, 59, 62], four(74, 78, 81, 78)), chord("A9sus", 45, [55, 59, 62, 64], two(76, 71)),
];
const LAST = chord("D6/9", 38, [50, 54, 57, 59, 64], [[69, [0]], [74, [0]]]);

/** Shares days out between bars, fewer to a bar when they are busy, and says how busy each bar is from 0 to 1. */
function shared(chords, from, to) {
  const cost = MINUTES.slice(from, to).map((d) => 0.35 + Math.sqrt(d.length) / 7), all = cost.reduce((a, b) => a + b), edges = [from];
  let sum = 0;
  cost.forEach((v, i) => { sum += v; if (edges.length < chords.length && sum >= (all * edges.length) / chords.length - v / 2) edges.push(from + i + 1); });
  edges.push(to);
  return chords.map((now, i) => { const days = MINUTES.slice(edges[i], edges[i + 1]); return { ...now, from: edges[i], to: edges[i + 1], full: Math.min(1, Math.sqrt(days.flat().length / days.length / 200)) }; });
}
/** The whole piece, for the page: every day of the history once, and the history alone decides how full a bar is. */
const WHOLE = { bar: 10 / 3, lead: 1.2, rest: 6.4, bars: [...shared([...ASKS, ...GATHERS], 0, DECEMBER), ...shared([...LIFTS, ...ANSWERS], DECEMBER, MINUTES.length).map((b) => ({ ...b, high: true }))] };
/**
 * The piece as the film plays it: three phrases, a bar that is bare, and the last phrase. A bar is 94 frames.
 * While the record is out of the picture a bar gets its fullness from the story; once it is there, its days are the ones under the needle.
 */
const FILM = { bar: 94 / 30, lead: 2.4, rest: 60 - 2.4 - (17 * 94) / 30, bars: [
  ...[...ASKS, ...ASKS].map((b, i) => ({ ...b, from: i * 8, to: i * 8 + 8, full: [0.13, 0.15, 0.27, 0.12, 0.26, 0.4, 0.42, 0.48][i] })),
  ...GATHERS.map((b, i) => ({ ...b, ...[{ from: 64, to: 72, full: 0.54 }, { from: 64, to: 72, full: 0.6 }, { from: 70.6, to: 79, full: 0.68 }, { from: 79, to: 89, full: 0.74 }][i] })),
  { gap: true, from: 89, to: 89 },
  ...ANSWERS.map((b, i) => ({ ...b, high: true, ...[{ from: 89, to: 120, full: 1 }, { from: 72, to: 92, full: 0.86 }, { from: 92, to: 106, full: 0.92 }, { from: 106, to: 120, full: 0.95 }][i] })),
] };

/** The bass an octave up, or where the chord has a note right beside that, its fifth. */
const over = ({ bass, voicing }) => (bass >= 45 ? bass : voicing.some((p) => Math.abs(p - bass - 12) === 1) ? bass + 7 : bass + 12);
/** The voices a pad holds in a bar. */
const held = (b) => [over(b), ...b.voicing.slice(0, 4)];

/** Writes out the notes of an arrangement: {inst, p, t, long, vel, pan}, times in seconds. A bar is once round the record and begins at six in the morning, so the night is the rest at its end. */
function written({ bar, lead, rest, bars }) {
  let seed = 41;
  const random = () => { seed = (seed * 48271) % 2147483647; return seed / 2147483647; }, loosely = (by) => (random() + random() - 1) * by;
  const step = bar / STEPS, notes = [], plan = bars.map((b, i) => ({ ...b, at: lead + i * bar, long: bar }));
  const note = (inst, p, start, end, vel, pan = 0) => notes.push({ inst, p, t: Math.max(0, start + loosely(inst === "kick" ? 0.003 : 0.007)), long: end - start, vel: Math.min(1, vel * 10 ** (loosely(1.6) / 20)), pan });
  plan.forEach((now, i) => {
    if (now.gap) return;
    const { at, full, high, from, to, voicing, bass } = now, stop = at + bar, last = i === plan.length - 1 || plan[i + 1].gap, T = (s) => at + s * step + (s % 2 ? 0.16 * step : 0);
    // How busy each ninety minutes are: on all the days of the bar, and three times over on the ones that lie under the needle just then.
    const hours = Array(STEPS).fill(0);
    for (let d = Math.floor(from); d < to; d++) for (const m of MINUTES[d]) { const s = Math.floor(((m - MORNING + DAY) % DAY) / 90), under = from + ((to - from) * (s + 0.5)) / STEPS; hours[s] += Math.abs(d + 0.5 - under) < 2 ? 3 : 1; }
    const busiest = (steps) => steps.reduce((x, s) => (hours[s] > hours[x] ? s : x));
    const some = (steps, n) => [...steps].sort((x, y) => hours[y] - hours[x] || x - y).slice(0, Math.max(0, Math.round(n))).sort((x, y) => x - y);
    const tune = now.tune.slice(0, full > 0.25 ? 4 : full > 0.11 ? 3 : 1).map(([p, steps]) => [p, busiest(steps)]);
    tune.forEach(([p, s], k) => {
      const top = k === tune.length - 1, loud = (0.4 + 0.5 * full) * (1 - 0.018 * Math.max(0, p - 74)) * (top ? 1.06 : k ? 0.88 : 0.96), until = top ? stop : Math.min(stop, T(tune[k + 1][1]) + step * 2);
      note("tune", p, T(s), until, loud, 0.06);
      if (high && (top || k === 0 || full === 1)) note("shine", p, T(s) + 0.01, until, loud * 0.6, -0.25);
    });
    if (full > 0.14) note("pad", 0, at, stop, full);
    const strum = (s, until, vel) => voicing.forEach((p, k) => note("keys", p, T(s) + k * 0.014, until, vel * (k === 3 ? 0.9 : 1), -0.1));
    if (full <= 0.4) { strum(0, stop, 0.3 + full * 0.5); if (full > 0.2) note("bass", bass, T(0), T(10), 0.5); return; }
    const again = busiest([6, 7]), third = busiest([10, 11]), p5 = voicing.find((p) => (p - bass + 48) % 12 === 7) ?? bass + 12, fifth = p5 - 12 >= 40 ? p5 - 12 : p5;
    strum(0, T(again) - 0.06, 0.46 + 0.16 * full); strum(again, full > 0.8 ? T(third) - 0.05 : stop, 0.36 + 0.16 * full);
    if (full > 0.8) strum(third, stop, 0.34 + 0.12 * full);
    note("bass", bass, T(0), T(5), 0.74); note("bass", bass, T(again), T(again + 2), 0.56); note("bass", fifth, T(third), T(last ? 15 : 13), 0.6);
    if (full > 0.7 && !last) note("bass", over(now), T(14), stop, 0.5);
    note("kick", 36, T(0), T(2), 0.8); if (full > 0.6) note("kick", 36, T(again === 6 ? 7 : 8), T(10), 0.5);
    for (const s of [4, 12]) note("brush", 1, T(s), T(s + 3), full > 0.5 ? 0.75 : 0.5);
    for (const s of some([2, 3, 6, 7, 8, 10, 11, 14], full * (high ? 7 : 5))) note("brush", 0, T(s), T(s + 1), 0.3 + 0.2 * full, 0.25);
    if (full > 0.9) some([1, 4, 7, 10, 13], full === 1 ? 5 : 3).forEach((s, k) => note("mallet", voicing[[1, 3, 2, 3, 1][k]] + 12, T(s), stop, 0.42, 0.4));
  });
  const land = lead + bars.length * bar, done = land + rest, tops = LAST.tune.map(([p]) => p), all = [...LAST.voicing, ...tops];
  plan.push({ ...LAST, at: land, long: rest, end: true, from: MINUTES.length, to: MINUTES.length, full: 1 });
  all.forEach((p, k) => note(k < 5 ? "keys" : "tune", p, land + k * 0.022, done, k < 5 ? 0.92 : 0.9, (k / all.length - 0.5) * 0.5));
  note("bass", LAST.bass, land, done, 0.85); note("pad", 0, land, done, 1); note("mallet", 76, land + 0.15, done, 0.5, 0.3); note("shine", 86, land + 0.17, done, 0.4, -0.3); note("kick", 36, land, land + 0.4, 0.7);
  return { notes: notes.sort((x, y) => x.t - y.t), plan, lead, bar, land, seconds: done, gap: plan.find((b) => b.gap) };
}
/** How far the record has turned at a time of an arrangement, in degrees: once for each bar, with six in the morning under the needle when one begins. */
const turned = ({ lead, bar }, t) => 90 + (360 * (t - lead)) / bar;
/** The day under the needle at a time of an arrangement, from its first bar to its last. */
function dayOf({ lead, bar, bars }, t) { const i = clamp(Math.floor((t - lead) / bar + 1e-9), 0, bars.length - 1), b = bars[i]; return mix(b.from, b.to, clamp((t - lead) / bar - i)); }
