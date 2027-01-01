// The two ideas, drawn quickly: a few thick strokes each, and both already moving.
const SKETCH = Array.from({ length: 24 }, (_, i) => 3 + Math.round(2.4 + 2.4 * Math.sin(i * 1.31) + 1.2 * Math.sin(i * 2.7 + 1)));
const sketches = new Map();
/** The sketched record's strokes, loose and few. They give nothing away of what the history looks like. */
function sketched(size, upto = SKETCH.length) {
  const px = Math.min(3000, Math.ceil(size * 2.02)), key = px + " " + upto;
  if (sketches.has(key)) return sketches.get(key);
  const canvas = document.createElement("canvas"); canvas.width = canvas.height = px;
  const c = canvas.getContext("2d"); c.setTransform(px / 2.02, 0, 0, px / 2.02, px / 2, px / 2);
  c.strokeStyle = PINK; c.lineCap = "round"; c.lineWidth = 0.027;
  SKETCH.slice(0, upto).forEach((n, i) => { for (let j = 0; j < n; j++) { const r = 0.34 + j * 0.068, a = needle(r) - i * (TAU / 24) + (grain(i * 9 + j) - 0.5) * 0.03, w = 0.085 + 0.02 * grain(i + j * 7); c.beginPath(); c.arc(0, 0, r + (grain(i * 3 + j) - 0.5) * 0.008, a - w, a + w); c.stroke(); } });
  sketches.set(key, canvas);
  return canvas;
}
function wave(c, w, h, t) {
  c.fillStyle = PLUM; c.fillRect(0, 0, w, h);
  const n = 21, gap = (w * 0.88) / n;
  c.strokeStyle = PINK; c.lineCap = "round"; c.lineWidth = gap * 0.42;
  for (let i = 0; i < n; i++) { const x = w * 0.06 + (i + 0.5) * gap, a = h * (0.05 + 0.2 * Math.abs(Math.sin(i * 0.55 + t * 1.1) * Math.sin(i * 0.21 + 0.8 + t * 0.35))); c.beginPath(); c.moveTo(x, h * 0.6 - a); c.lineTo(x, h * 0.6 + a); c.stroke(); }
  words(c, "A. Wave", w * 0.055, h * 0.19, h * 0.125, { weight: 800, tight: -0.035, colour: PINK });
}
/** `spin` is how far the sketched record has turned, in degrees. */
function sketch(c, w, h, spin, before = spin, more = {}) {
  c.fillStyle = PINK; c.fillRect(0, 0, w, h);
  const R = h * 0.385, x = w * 0.6, y = h * 0.6;
  record(c, x, y, R, { turn: spin, before, plate: sketched(R * c.getTransform().a), label: "plain", arm: false, days: SKETCH, ...more });
  words(c, "B. Record", w * 0.055, h * 0.19, h * 0.125, { weight: 800, tight: -0.035 });
}
function ideas(c, w, h, t) {
  const half = h / 2;
  c.save(); c.beginPath(); c.rect(0, 0, w, half); c.clip(); wave(c, w, half, t); c.restore();
  c.save(); c.translate(0, half); c.beginPath(); c.rect(0, 0, w, half); c.clip(); sketch(c, w, half, t * SPEED, (t - 1 / 30) * SPEED); c.restore();
}
