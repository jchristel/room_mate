// The view that leaves the plan where it was on screen when its box moves or changes size under it: a side panel
// opening, a tool bar appearing. Without it the plan refits to the new box, so what a person was looking at jumps and
// changes scale at the moment they ask about it.

import type { Rect } from "../renderer/types.js";

export interface Box {
  left: number;
  top: number;
  width: number;
  height: number;
}

/** Same scale, and every plan point under the same screen pixel. The renderer fits `view` into the box keeping its
 *  proportions and centred, so the scale is the smaller of the two ratios. */
export function stillView(view: Rect, from: Box, to: Box): Rect {
  const scale = Math.min(from.width / view.w, from.height / view.h);
  const cx = view.x + view.w / 2 + (to.left + to.width / 2 - (from.left + from.width / 2)) / scale;
  const cy = view.y + view.h / 2 + (to.top + to.height / 2 - (from.top + from.height / 2)) / scale;
  const w = to.width / scale;
  const h = to.height / scale;
  return { x: cx - w / 2, y: cy - h / 2, w, h };
}
