// node scripts/record/b-side/sound.mjs <file>
// Plays the whole piece into a WAV file, as the page plays it, and says what can be measured of it.
import { writeFileSync } from "node:fs";
import { WHOLE, written } from "./score.mjs";
import { RATE, play, dust, level, wav, measure } from "./band.mjs";
const score = written(WHOLE), length = Math.round(score.seconds * RATE), { music, stems } = play(score, length);
const eased = level(music, -17, -2.5);
measure(score, music, stems, eased);
const needle = dust(length, 0.35, score.land + 1.6);
for (const k of [0, 1]) for (let i = 0; i < length; i++) music[k][i] += needle[k][i];
writeFileSync(process.argv[2], wav(music));
