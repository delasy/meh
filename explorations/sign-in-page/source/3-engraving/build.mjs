import { writeFileSync, readFileSync, existsSync } from "node:fs";
import { room, leaf, sun, W, H, at, leafAt, spill, OPEN, NEAR } from "./scene.mjs";
const font = (name) => readFileSync(new URL(`${name}.b64`, import.meta.url), "utf8").trim();
const face = readFileSync(new URL("../../../../brand/face.svg", import.meta.url), "utf8").match(/ d="([^"]+)"/)[1];

const solve = (from, to) => {
  const rows = [];
  from.forEach(([x, y], i) => { const [X, Y] = to[i]; rows.push([x, y, 1, 0, 0, 0, -X * x, -X * y, X], [0, 0, 0, x, y, 1, -Y * x, -Y * y, Y]); });
  for (let i = 0; i < 8; i++) {
    const best = rows.slice(i).reduce((a, r, j) => (Math.abs(r[i]) > Math.abs(rows[a][i]) ? i + j : a), i);
    [rows[i], rows[best]] = [rows[best], rows[i]];
    rows[i] = rows[i].map((n) => n / rows[i][i]);
    rows.forEach((r, j) => { if (j !== i) rows[j] = r.map((n, k) => n - r[i] * rows[i][k]); });
  }
  return rows.map((r) => r[8]);
};
const corners = (turn) => [[0, 0], [1, 0], [1, 1], [0, 1]].map(([u, v]) => at(leafAt(turn)(u, v)));
const n = (x, d = 4) => String(Number(x.toFixed(d))).replace(/^(-?)0\./, "$1.");
const ease = (t) => 1 - (1 - t) ** 3;
const AT = [0, 0.15, 0.3, 0.45, 0.6, 0.8, 1];
const START = 4;
const swing = AT.map((t) => {
  const turn = START + (OPEN - START) * ease(t);
  if (t === 1) return `to{transform:none}`;
  const [a, b, c, d, e, f, g, h] = solve(corners(OPEN), corners(turn));
  return `${n(t * 100)}%{transform:matrix3d(${n(a)},${n(d)},0,calc(${n(g, 7)}/var(--s)),${n(b)},${n(e)},0,calc(${n(h, 7)}/var(--s)),0,0,1,0,calc(${n(c, 2)}*var(--s)),calc(${n(f, 2)}*var(--s)),0,1)}`;
}).join("");
const near = NEAR;
const spread = AT.map((t) => {
  if (t === 1) return `to{transform:none}`;
  const turn = START + (OPEN - START) * ease(t);
  const [full, now] = [spill(OPEN), spill(turn)];
  const X = (x, z) => at([x, 0, z]);
  const [r0, r1] = [X(full[1], 0), X(full[3], near)];
  const k = (r1[0] - X(now[2], near)[0]) / (r1[0] - X(full[2], near)[0]);
  const slope = (r1[0] - r0[0]) / (r1[1] - r0[1]);
  return `${n(t * 100)}%{transform:matrix(${n(k)},0,${n((1 - k) * slope)},1,${n((1 - k) * (r0[0] - slope * r0[1]), 2)},0)}`;
}).join("");

const [day, night, door, face_] = [room(false), room(true), leaf(), sun()];
const both = (part) => `<g class="day">${day[part]}</g><g class="night">${night[part]}</g>`;
const svg = (kind, inner) => `<svg${kind} viewBox="0 0 ${W} ${H}">${inner}</svg>`;
const art = `${svg("", `${both("back")}${face_}${both("front")}<g class="spill">${both("wedge")}</g>${both("boards")}`)}
${svg(` class="leaf"`, door)}`;
const css = readFileSync(new URL("page.css", import.meta.url), "utf8").replace("/*swing*/", swing).replace("/*spread*/", spread).replace("BESLEY", font("besley")).replace("GEIST", font("geist"));
const page = `<!doctype html>
<html lang="en">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<meta name="color-scheme" content="light dark">
<meta name="theme-color" content="#f0b341" media="(prefers-color-scheme:light)">
<meta name="theme-color" content="#161719" media="(prefers-color-scheme:dark)">
<title>meh: you can close this tab</title>
<link rel="icon" href="data:image/svg+xml,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><style>path{fill:#1b1c1e}@media(prefers-color-scheme:dark){path{fill:#eceae6}}</style><path fill-rule="evenodd" d="${face}"/></svg>`).replace(/%20/g, " ").replace(/%3D/g, "=").replace(/%3A/g, ":").replace(/%2F/g, "/").replace(/%22/g, "'")}">
<style>
${css.trim()}
</style>
<body>
<main>
<div class="plate" aria-hidden="true">
${art}
</div>
<div class="words">
<h1>That’s all meh&nbsp;needed.</h1>
<p>Go back to it, and close this tab on your way&nbsp;out.</p>
</div>
</main>
</html>
`;
writeFileSync(process.argv[2], page);
console.log(JSON.stringify([day, night].map((p) => Object.entries(p).map(([k, v]) => `${k} ${v.length}`).join(", "))), "leaf", door.length, "sun", face_.length, "bytes", page.length);
