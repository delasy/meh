import { engraver } from "../../../web/site/src/face.js";
import { pen } from "../../../web/site/src/plates/pen.js";
export function face({ kind = "sun", r = 120, lids = 0, gaze = [0, 0.01], fine = 3.6, step = 4, ground = "var(--ground)", ink = "var(--ink)", isLit = kind === "moon", pad = kind === "sun" ? 1.55 : 1.03, ...more } = {}) {
  const c = pen(ground);
  const it = engraver(c, { kind, ground, ink, isLit, fine, step, ...more });
  it.measure(r);
  it.look(gaze, lids);
  const half = Math.ceil(r * pad);
  it.face(half, half);
  return { size: half * 2, inner: c.svg(), svg: `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${half * 2} ${half * 2}" aria-hidden="true">${c.svg()}</svg>` };
}
export { pen, engraver };
