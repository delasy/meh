import { engraver } from "FACE";

const AWAY = { gaze: [0.075, 0.012], lids: 0.05 };
const AT_YOU = { gaze: [0, 0.004], lids: 0.42 };
const DONE = { gaze: [0, 0.03], lids: LIDS };
const TURNS = [350, 620];
const DROPS = [1700, 2500];

const canvas = document.querySelector("canvas");
const box = document.querySelector(".face");
const night = matchMedia("(prefers-color-scheme: dark)");
const still = matchMedia("(prefers-reduced-motion: reduce)");
const c = canvas.getContext("2d");
let engraved, center;

const ease = (from, to, at) => {
  const t = Math.min(1, Math.max(0, (at - from) / (to - from)));
  return t * t * (3 - 2 * t);
};
const between = (a, b, t) => a + (b - a) * t;
const blend = (a, b, t) => ({ gaze: a.gaze.map((it, i) => between(it, b.gaze[i], t)), lids: between(a.lids, b.lids, t) });
const pose = (at) => (at < DROPS[0] ? blend(AWAY, AT_YOU, ease(...TURNS, at)) : blend(AT_YOU, DONE, ease(...DROPS, at)));

function measure() {
  const { left, top, width } = box.getBoundingClientRect();
  const scale = devicePixelRatio;
  [canvas.width, canvas.height] = [innerWidth * scale, innerHeight * scale];
  c.scale(scale, scale);
  const { backgroundColor: ground, color: ink } = getComputedStyle(document.body);
  engraved = engraver(c, { kind: night.matches ? "moon" : "sun", ground, ink });
  center = [left + width / 2, top + width / 2];
  engraved.measure(width / 2);
}

function draw({ gaze, lids }) {
  c.clearRect(0, 0, innerWidth, innerHeight);
  engraved.look(gaze, lids);
  engraved.face(...center);
}

let now = still.matches ? DONE : AWAY;
const redraw = () => {
  measure();
  draw(now);
};
redraw();
addEventListener("resize", redraw);
night.addEventListener("change", redraw);

if (!still.matches) {
  let began;
  const frame = (time) => {
    began ??= time;
    draw((now = pose(time - began)));
    if (time - began < DROPS[1]) requestAnimationFrame(frame);
  };
  requestAnimationFrame(frame);
}
