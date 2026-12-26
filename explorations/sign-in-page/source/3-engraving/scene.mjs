import { weigh } from "../../../../web/site/src/face.js";
import { pen, engraver } from "../engrave.mjs";

export const W = 720, H = 500;
const PX = 136, D = 4, EYE = 1.2, CX = 0.2, MID = 372, FLOOR = 356;
const HORIZON = FLOOR - EYE * PX;
export const at = ([x, y, z]) => { const s = (PX * D) / (D + z); return [MID + (x - CX) * s, HORIZON - (y - EYE) * s]; };

const DOOR = { left: -0.56, right: 0.56, tall: 2.08, deep: 0.1 };
const WIDE = DOOR.right - DOOR.left;
export const OPEN = 57;
const rad = (n) => (n * Math.PI) / 180;
export const leafAt = (turn) => (u, v) => [DOOR.left + u * WIDE * Math.cos(rad(turn)), v * DOOR.tall, DOOR.deep + u * WIDE * Math.sin(rad(turn))];
const SUN = [0.1, 3.6];
export const ray = ([x, z], to) => x + ((x - SUN[0]) / (z - SUN[1])) * (to - z);
export const NEAR = -2.2;
export const spill = (turn) => { const [x, , z] = leafAt(turn)(1, 0); return [ray([x, z], 0), ray([DOOR.right, 0], 0), ray([x, z], NEAR), ray([DOOR.right, 0], NEAR)]; };


const clamp = (n, a = 0, b = 1) => Math.min(b, Math.max(a, n));
const ramp = (a, b, n) => { const t = clamp((n - a) / (b - a)); return t * t * (3 - 2 * t); };
const noise = (n) => { const s = Math.sin(n * 127.1) * 43758.5453; return s - Math.floor(s); };

function simplify(points, off) {
  if (points.length < 3) return points;
  const [a, b] = [points[0], points.at(-1)];
  const isLoop = Math.hypot(b[0] - a[0], b[1] - a[1]) < 0.01;
  let [worst, where] = [off, -1];
  const long = Math.hypot(b[0] - a[0], b[1] - a[1]) || 1;
  for (let i = 1; i < points.length - 1; i++) {
    const p = points[i];
    const t = ((p[0] - a[0]) * (b[0] - a[0]) + (p[1] - a[1]) * (b[1] - a[1])) / long ** 2;
    const far = isLoop ? Math.hypot(p[0] - a[0], p[1] - a[1]) : Math.max(...[2, 3].map((k) => Math.abs(p[k] - a[k] - (b[k] - a[k]) * t)), Math.abs((p[0] - a[0]) * (b[1] - a[1]) - (p[1] - a[1]) * (b[0] - a[0])) / long);
    if (far > worst) [worst, where] = [far, i];
  }
  return where < 0 ? [a, b] : [...simplify(points.slice(0, where + 1), off).slice(0, -1), ...simplify(points.slice(where), off)];
}


function kit(ground, ink) {
  const c = pen(ground);
  const trace = (points) => { c.beginPath(); points.forEach(([x, y], i) => (i ? c.lineTo(x, y) : c.moveTo(x, y))); };
  const poly = (points, colour) => { trace(points); c.closePath(); c.fillStyle = colour; c.fill(); };
  const line = (points, width, colour = ink) => { trace(points); [c.strokeStyle, c.lineWidth] = [colour, width]; c.stroke(); };
  const swell = (points, colour = ink, thin = 0.2) => {
    let run = [];
    const end = () => {
      if (run.length > 1) { const it = simplify(run, 0.17); poly([...it.map(([x, y, a, b]) => [x - a, y - b]), ...it.reverse().map(([x, y, a, b]) => [x + a, y + b])], colour); }
      run = [];
    };
    for (const p of points) p && Math.hypot(p[2], p[3]) >= thin ? run.push(p) : end();
    end();
  };
  const rows = (on, { from, to, gap = 3.2, cuts, weight, step = 5, colour }) => {
    let v = from, i = 0;
    const way = Math.sign(to - from);
    const [first] = cuts(from);
    const probe = (first[0] + first[1]) / 2;
    while ((to - v) * way > 0) {
      const [p, q] = [at(on(probe, v)), at(on(probe, v + 0.001 * way))];
      const dv = ((typeof gap === "function" ? gap(p) : gap) * 0.001 * way) / Math.hypot(q[0] - p[0], q[1] - p[1]);
      const centre = v + dv / 2;
      if ((to - centre) * way > 0) for (const [a, b] of cuts(centre)) {
        const [pa, pb] = [at(on(a, centre)), at(on(b, centre))];
        const steps = Math.max(2, Math.ceil(Math.hypot(pb[0] - pa[0], pb[1] - pa[1]) / step));
        swell(Array.from({ length: steps + 1 }, (_, j) => {
          const u = a + ((b - a) * j) / steps;
          const here = at(on(u, centre));
          const w = clamp(weight(u, centre, here, i), 0, 0.96);
          const next = at(on(u, centre + dv));
          return [here[0], here[1], ((next[0] - here[0]) * w) / 2, ((next[1] - here[1]) * w) / 2];
        }), colour);
      }
      v += dv; i++;
    }
  };
  return { c, poly, line, swell, rows };
}

const wall = (x, y) => [x, y, 0], floor = (x, z) => [x, 0, z];
const quad = (on, [u0, u1, v0, v1]) => [on(u0, v0), on(u1, v0), on(u1, v1), on(u0, v1)].map(at);
const C = 0.135;
const [L, R, T] = [DOOR.left - C, DOOR.right + C, DOOR.tall + C];
const [vx, vy, rx, ry] = [360, 216, 346, 214];
const vignette = ([x, y], i, soft = 0.5) => {
  const far = (Math.abs((x - vx) / rx) ** 3 + Math.abs((y - vy) / ry) ** 3) ** (1 / 3);
  return 1 - ramp(soft, 0.99, far + 0.13 * (noise(i + (x > vx ? 40 : 0)) - 0.5));
};
const jamb = at([DOOR.right, 0, 0])[0];
const glow = ([x, y]) => Math.exp(-(((x - jamb - 24) / 96) ** 2) - (((y - 260) / 180) ** 2));

export function room(isLit) {
  const [GROUND, INK] = ["var(--ground)", "var(--ink)"];
  const [back, front, wedge, boards] = [0, 0, 0, 0].map(() => kit(GROUND, INK));
  const wallWeight = (u, v, p, i) => (isLit ? 0.17 + 0.2 * glow(p) : 0.8 - 0.26 * glow(p)) * vignette(p, i, isLit ? 0.35 : 0.5);
  const skirt = 0.2;
  back.rows(wall, { from: 2.62, to: skirt, cuts: (v) => (v > T ? [[-2.6, 2.9]] : [[-2.6, L], [R, 2.9]]), weight: wallWeight });
  for (const cut of [[-2.6, L], [R, 2.9]]) back.rows(wall, {
    from: skirt, to: 0, gap: 3, cuts: () => [cut],
    weight: (u, v, p, i) => (isLit ? (v > 0.17 ? 0.6 : v > 0.14 ? 0 : 0.26) : v > 0.17 ? 0.35 : v > 0.14 ? 0.95 : 0.66) * vignette(p, i + 7, 0.4),
  });
  const down = (y, x, i) => 1 - ramp(368, 482, y + 14 * (noise(i * 3) - 0.5) + Math.abs(x - vx) * 0.1);
  const across = ([x, y], i) => vignette([x, Math.min(y, 230)], i + 11, 0.4) * down(y, x, i);
  const deeper = (p) => 2.7 + (p[1] - FLOOR) * 0.016;
  back.rows(floor, { from: 0, to: NEAR, gap: deeper, cuts: () => [[-2.8, 3.1]], weight: (u, v, p, i) => (isLit ? 0.14 + 0.2 * glow([p[0], 250]) : 0.84 - 0.12 * glow([p[0], 250])) * across(p, i) });

  const [a0, b0, a1, b1] = spill(OPEN);
  const pool = (x, z) => { const n = z / NEAR; return floor(a0 + (a1 - a0) * n + x * (b0 - a0 + (b1 - a1 - b0 + a0) * n), z); };
  wedge.poly([pool(0, 0), pool(1, 0), pool(1, NEAR), pool(0, NEAR)].map(at), GROUND);
  if (isLit) wedge.rows(pool, { from: 0, to: NEAR, gap: deeper, cuts: () => [[0, 1]], weight: (t, z, p) => { const w = 0.96 * (1 - ramp(366, 496, p[1])); return w < 0.1 ? 0 : w; } });
  for (let x = -1.95; x < 2.6; x += 0.3) {
    const path = (weight) => Array.from({ length: 41 }, (_, i) => { const z = (NEAR * i) / 40; const p = at(floor(x, z)); return [p[0], p[1], weight(z) * down(p[1], p[0], 1), 0]; });
    const isLitThere = (z) => { const n = z / NEAR; return x > a0 + (a1 - a0) * n && x < b0 + (b1 - b0) * n; };
    back.swell(path(() => 0.62), GROUND);
    boards.swell(path((z) => (isLitThere(z) ? 0.55 : 0)), isLit ? GROUND : INK, 0.14);
  }

  back.poly(quad(wall, [DOOR.left, DOOR.right, 0, DOOR.tall]), "var(--light)");

  front.rows((y, z) => [DOOR.right, y, z], { from: 0, to: DOOR.deep, gap: 1.7, cuts: () => [[0, DOOR.tall]], weight: () => (isLit ? 0 : 0.4) });
  front.poly([wall(L, 0), wall(L, T), wall(R, T), wall(R, 0), wall(DOOR.right, 0), wall(DOOR.right, DOOR.tall), wall(DOOR.left, DOOR.tall), wall(DOOR.left, 0)].map(at), GROUND);
  const steps = isLit
    ? { left: [0.8, 0.12, 0.42, 0.36, 0.08, 0.5], top: [0.86, 0.12, 0.5, 0.42, 0.08, 0.6], right: [0.5, 0.08, 0.36, 0.42, 0.12, 0.92] }
    : { left: [0.08, 0.86, 0.32, 0.4, 0.86, 0.5], top: [0.05, 0.86, 0.26, 0.34, 0.86, 0.6], right: [0.2, 0.9, 0.44, 0.38, 0.86, 0.05] };
  for (const [side, on, end] of [
    ["left", (y, n) => wall(L + n * C, y), (n) => [0, T - n * C]],
    ["right", (y, n) => wall(R - n * C, y), (n) => [0, T - n * C]],
    ["top", (x, n) => wall(x, T - n * C), (n) => [L + n * C, R - n * C]],
  ]) front.rows(on, { from: 0, to: 1, gap: 3.06, cuts: (n) => [end(n)], weight: (u, n) => steps[side][Math.min(5, Math.floor(n * 6))] });
  const outline = (points, width) => front.line(points.map(at), width);
  outline([wall(L, 0), wall(L, T), wall(R, T), wall(R, 0)], 1.4);
  outline([wall(DOOR.left, 0), wall(DOOR.left, DOOR.tall), wall(DOOR.right, DOOR.tall), wall(DOOR.right, 0)], 1.2);
  outline([wall(L, T), wall(DOOR.left, DOOR.tall)], 0.9);
  outline([wall(R, T), wall(DOOR.right, DOOR.tall)], 0.9);
  return { back: back.c.svg(), front: front.c.svg(), wedge: wedge.c.svg(), boards: boards.c.svg() };
}

const [LIGHT, DARK] = ["var(--light)", "var(--dark)"];

export function leaf() {
  const it = kit(LIGHT, DARK);
  const on = leafAt(OPEN);
  const face = quad(on, [0, 1, 0, 1]);
  it.poly(face, LIGHT);
  const up = (v, u) => on(u, v);
  const xs = [[0.13, 0.455], [0.545, 0.87]], ys = [[0.095, 0.4], [0.49, 0.8], [0.86, 0.95]];
  const dim = (u, v) => 0.1 * (1 - u) - 0.1 * v;
  it.rows(up, { from: 0, to: 1, gap: 2.7, cuts: (u) => {
    if (!xs.some(([a, b]) => u > a && u < b)) return [[0, 1]];
    const edges = [0, ...ys.flat(), 1];
    return Array.from({ length: edges.length / 2 }, (_, i) => [edges[i * 2], edges[i * 2 + 1]]);
  }, weight: (v, u) => 0.68 + dim(u, v) });
  const [bu, bv] = [0.055, 0.022];
  for (const [u0, u1] of xs) for (const [v0, v1] of ys) {
    const [i0, i1, j0, j1] = [u0 + bu, u1 - bu, v0 + bv, v1 - bv];
    it.rows(on, { from: v1, to: v0, gap: 2.7, cuts: (v) => { const k = Math.max(0, (j0 - v) / bv, (v - j1) / bv) * bu; return [[i0 - k, i1 + k]]; }, weight: (u, v) => (v > j1 ? 0.95 : v < j0 ? 0.08 : 0.5 + dim(u, v)) });
    for (const [from, to, w] of [[u0, i0, 0.9], [i1, u1, 0.06]]) it.rows(up, { from, to, gap: 1.9, cuts: (u) => { const k = Math.max((i0 - u) / bu, (u - i1) / bu) * bv; return [[j0 - k, j1 + k]]; }, weight: () => w });
    for (const [box, width] of [[[u0, u1, v0, v1], 0.8], [[i0, i1, j0, j1], 0.6]]) { const ring = quad(on, box); it.line([...ring, ring[0]], width); }
  }
  it.line([...face, face[0]], 1.2);
  const disc = (u, v, r) => Array.from({ length: 17 }, (_, i) => at(on(u + Math.cos((i / 8) * Math.PI) * r, v + (Math.sin((i / 8) * Math.PI) * r * WIDE) / DOOR.tall)));
  it.poly(disc(0.915, 0.465, 0.055), LIGHT);
  it.line(disc(0.915, 0.465, 0.055), 0.9);
  const [kx, ky] = at(on(0.915, 0.465));
  const knob = engraver(it.c, { kind: "moon", ground: LIGHT, ink: DARK, isLit: false, fine: 1.7, step: 2, surface: (u, v) => 0.9 * Math.sqrt(Math.max(0.0004, 1 - u * u - v * v)) });
  knob.measure(4.4);
  knob.face(kx + 0.6, ky);
  return it.c.svg();
}

function trimmed(c, from) {
  let subs = [], shift = [0, 0], hidden = 0;
  const shifts = [];
  const all = () => subs.flatMap(({ points }) => points);
  const isHidden = () => all().every(([x]) => x < from);
  const replay = (off) => {
    c.beginPath();
    for (const { points, closed } of subs) {
      const held = points.map(([x, y]) => [Math.max(from, x), y]).filter(([x, y], i, them) => !i || x !== them[i - 1][0] || y !== them[i - 1][1]);
      const far = held.reduce((best, p, i) => (Math.hypot(p[0] - held[0][0], p[1] - held[0][1]) > Math.hypot(held[best][0] - held[0][0], held[best][1] - held[0][1]) ? i : best), 0);
      const three = (them) => them.map(([x, y]) => [x, y, 0, 0]);
      const it = closed && far ? [...simplify(three(held.slice(0, far + 1)), off).slice(0, -1), ...simplify(three(held.slice(far)), off)] : simplify(three(held), off);
      it.forEach(([x, y], i) => (i ? c.lineTo(x, y) : c.moveTo(x, y)));
      if (closed) c.closePath();
    }
  };
  const push = (x, y) => subs.at(-1).points.push([x + shift[0], y + shift[1]]);
  return {
    beginPath: () => (subs = []),
    moveTo: (x, y) => { subs.push({ points: [], closed: false }); push(x, y); },
    lineTo: push,
    closePath: () => (subs.at(-1).closed = true),
    arc(x, y, r) { subs.push({ points: [], closed: true }); const n = Math.max(12, Math.ceil(r * 2)); for (let i = 0; i < n; i++) push(x + Math.cos((i / n) * 2 * Math.PI) * r, y + Math.sin((i / n) * 2 * Math.PI) * r); },
    set fillStyle(it) { c.fillStyle = it; },
    set strokeStyle(it) { c.strokeStyle = it; },
    set lineWidth(it) { c.lineWidth = it; },
    fill() { if (!hidden && !isHidden()) { replay(0.09); c.fill(); } },
    stroke() { if (!hidden && !isHidden()) { replay(0.09); c.stroke(); } },
    save() { shifts.push([shift, hidden]); c.save(); },
    translate(x, y) { shift = [shift[0] + x, shift[1] + y]; },
    clip() { if (hidden || isHidden()) hidden = 1; else { replay(0.05); c.clip(); } },
    restore() { [shift, hidden] = shifts.pop(); c.restore(); },
  };
}

export function sun({ x = 361, y = 158, r = 40, lids = 0.22, gaze = [0.02, 0.02], fine = 2.2 } = {}) {
  const c = pen(LIGHT);
  const edge = at(leafAt(OPEN)(1, 0.7))[0] - 3;
  const it = engraver(trimmed(c, edge), { kind: "sun", ground: LIGHT, ink: DARK, isLit: false, fine, step: 2, light: [-0.12, -0.42, 0.9] });
  it.measure(r);
  it.look(gaze, lids);
  it.measure(r);
  it.face(x, y);
  return c.svg();
}
