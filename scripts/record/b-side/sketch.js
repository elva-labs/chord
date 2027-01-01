// The two ideas, drawn quickly: a few thick strokes each, and both already moving. They give nothing away of what the history looks like.
const BARS = 21;
/** How far each bar of the wave reaches to either side, as a share of the most it can. */
const reaches = (t) => Array.from({ length: BARS }, (_, i) => 0.2 + 0.8 * Math.abs(Math.sin(i * 0.55 + t * 1.1) * Math.sin(i * 0.21 + 0.8 + t * 0.35)));
/** The sketched record: six loose rings by hand, each in two or three strokes that do not quite meet. */
const STROKES = Array.from({ length: 6 }, (_, k) => {
  const r = 0.88 - k * 0.108, n = 2 + (k % 2), found = [];
  for (let j = 0; j < n; j++) {
    const from = k * 1.9 + (j * TAU) / n, long = (TAU / n) * (0.58 + 0.3 * grain(k * 7 + j)), steps = 6, half = long / steps / 2;
    // A point `i` steps along the stroke; `out` lifts it to where the bend between its neighbours is steered from.
    const at = (i, out = 1) => { const a = from + (long * i) / steps, q = (r + 0.011 * Math.sin(i * 1.3 + k * 2.1 + j)) * out; return (q * Math.cos(a)).toFixed(3) + " " + (q * Math.sin(a)).toFixed(3); };
    let d = "M" + at(0);
    for (let i = 0; i < steps; i++) d += `Q${at(i + 0.5, 1 / Math.cos(half))} ${at(i + 1)}`;
    found.push({ d, wide: 0.036 + 0.022 * grain(k * 3 + j * 5) });
  }
  return found;
}).flat();
const TURNS = 115;
/** The sketched record's strokes as the ink of a record. */
function loose(c, wave = () => 0) {
  c.strokeStyle = PINK; c.lineCap = c.lineJoin = "round";
  for (const s of STROKES) { s.path ??= new Path2D(s.d); const r = Math.hypot(...s.d.slice(1).split("Q")[0].split(" ").map(Number)), w = 1 + (0.05 * wave(r)) / r; c.save(); c.scale(w, w); c.lineWidth = s.wide; c.stroke(s.path); c.restore(); }
}
function wave(c, w, h, t) {
  c.fillStyle = PLUM; c.fillRect(0, 0, w, h);
  const gap = (w * 0.88) / BARS;
  c.strokeStyle = PINK; c.lineCap = "round"; c.lineWidth = gap * 0.42;
  reaches(t).forEach((a, i) => { const x = w * 0.06 + (i + 0.5) * gap; c.beginPath(); c.moveTo(x, h * (0.6 - 0.25 * a)); c.lineTo(x, h * (0.6 + 0.25 * a)); c.stroke(); });
  words(c, "A. Wave", w * 0.055, h * 0.19, h * 0.125, { weight: 800, tight: -0.035, colour: PINK });
}
/** `spin` is how far the sketched record has turned, in degrees. */
function sketch(c, w, h, spin, before = spin) {
  c.fillStyle = PINK; c.fillRect(0, 0, w, h);
  record(c, w * 0.6, h * 0.6, h * 0.385, { ink: loose, turn: spin, before, label: "plain", arm: false });
  words(c, "B. Record", w * 0.055, h * 0.19, h * 0.125, { weight: 800, tight: -0.035 });
}
/** Both, one over the other, as a phone shows the page below. */
function ideas(c, w, h, t, spin, before) {
  const half = h / 2;
  c.save(); c.beginPath(); c.rect(0, 0, w, half); c.clip(); wave(c, w, half, t); c.restore();
  c.save(); c.translate(0, half); c.beginPath(); c.rect(0, 0, w, half); c.clip(); sketch(c, w, half, spin, before); c.restore();
}
/** The same two as a page of their own, whole without its script and moving with it. They stand side by side where there is room. `face` is the heading's typeface as base64. */
function ideasPage(face) {
  const gap = 343.2 / BARS, line = (a, i) => `<path d="M${((i + 0.5) * gap).toFixed(1)} ${(50.75 - 50.75 * a).toFixed(1)}V${(50.75 + 50.75 * a).toFixed(1)}"/>`;
  return `<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width"><title>Two ideas</title><style>
@font-face{font-family:A;src:url(data:font/woff2;base64,${face});font-weight:800}
body{margin:0;min-height:100vh;display:grid;align-content:center;background:linear-gradient(${PLUM} 50%,${PINK} 50%);font:800 25.4px/1 A,sans-serif;letter-spacing:-.035em}
section{position:relative;height:52.05vw;background:${PINK};color:${PLUM}}section+section{z-index:1}section:first-of-type{background:${PLUM};color:${PINK}}
h2{font:inherit;font-size:6.5vw;margin:0;position:absolute;left:5.5%;top:8.5%}svg{position:absolute;fill:none;stroke:${PINK};stroke-linecap:round;stroke-linejoin:round;overflow:visible}
#a{left:6%;width:88%;top:35%;height:50%;stroke-width:${(gap * 0.42).toFixed(1)}}#b{left:40%;width:40%;top:21.5%;height:77%}
@media(min-width:600px){body{grid-template-columns:1fr 1fr;align-content:start;background:${PINK}}section{height:50vw}h2{font-size:4.6vw}#a{top:30%}#b{left:12%;width:76%;top:22%;height:74%}}
</style><section><h2>A. Wave</h2><svg id="a" viewBox="0 0 343.2 101.5">${reaches(0).map(line).join("")}</svg></section>
<section><h2>B. Record</h2><svg id="b" viewBox="-1 -1 2 2"><circle r="1" fill="${VINYL}" stroke="none"/><g>${STROKES.map((s) => `<path stroke-width="${s.wide.toFixed(3)}" d="${s.d.replace(/\b0\./g, ".")}"/>`).join("")}<circle r=".222" fill="${PINK}" stroke="none"/><path stroke="${VINYL}" stroke-width=".012" d="M.07 0H.17"/></g><circle r=".018" fill="${VINYL}" stroke="none"/></svg></section>
<script>const BARS=${BARS},reaches=${reaches},bars=document.querySelectorAll("#a path"),disc=document.querySelector("#b g");(function go(now){const t=now/1000;reaches(t).forEach((a,i)=>bars[i].setAttribute("d","M"+(i+.5)*${gap.toFixed(3)}+" "+50.75*(1-a)+"V"+50.75*(1+a)));disc.setAttribute("transform","rotate("+t*${TURNS}%360+")");requestAnimationFrame(go)})(0)</script></html>`;
}
