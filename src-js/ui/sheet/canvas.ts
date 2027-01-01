// Sheets as ONE drawing, with no DOM: the sheets stand side by side in a single coordinate system ("the canvas", paper
// mm, y down), each at its own offset. A pointer is converted once, and which sheet a box is on is geometry, not a
// question put to separate drawing elements (the separate-elements version lost a drag at the first sheet's edge in
// Safari). The viewer's set composer and the tasks page's sheet previews both draw it (`SheetsCanvas`) and differ only
// in what a move means.
//
// A box is selected by its **key**, the sheet it is on and its id, because a schedule may be on several sheets. The sheet
// outlines are not boxes and are never selected or moved.

import { alignRects, snapTo, type AlignMode, type Rect } from "./align.js";
import type { Insets } from "./area.js";

/** The space between two sheets on the canvas, paper mm. */
export const GAP_MM = 60;
/** Room above the sheets for their names, paper mm. */
export const LABEL_MM = 14;
/** The canvas margin round the sheets, paper mm. */
const EDGE_MM = 5;

/** A sheet's paper. `inset` is the usable area, as offsets from its edges, which a box is pulled into when it is dropped
 *  (omitted: none, a box may hang off). */
export interface SheetGeom {
  width: number;
  height: number;
  inset?: Insets;
}

/** A box where it is on its own sheet: its top left corner, paper mm, y down. */
export interface LocalBox {
  sheet: number;
  id: string;
  x: number;
  y: number;
  w: number;
  h: number;
}

/** A box where it ends up: `sheet` is where it was, `to` where it is now (the same unless it changed sheet). */
export interface Move {
  sheet: number;
  id: string;
  to: number;
  x: number;
  y: number;
}

export const keyOf = (sheet: number, id: string) => `${sheet}\u0000${id}`;

export function parseKey(key: string): { sheet: number; id: string } {
  const at = key.indexOf("\u0000");
  return { sheet: Number(key.slice(0, at)), id: key.slice(at + 1) };
}

/** Where each sheet starts on the canvas, left to right. */
export function originsOf(sheets: readonly SheetGeom[]): number[] {
  const out: number[] = [];
  let x = 0;
  for (const s of sheets) {
    out.push(x);
    x += s.width + GAP_MM;
  }
  return out;
}

/** The canvas's `viewBox`: every sheet, a margin, and a line above for each sheet's name. */
export function canvasView(sheets: readonly SheetGeom[]): { x: number; y: number; w: number; h: number } {
  const last = originsOf(sheets).at(-1);
  const width = last === undefined ? 0 : last + sheets[sheets.length - 1]!.width;
  const height = Math.max(0, ...sheets.map((s) => s.height));
  return { x: -EDGE_MM, y: -LABEL_MM - EDGE_MM, w: width + 2 * EDGE_MM, h: height + LABEL_MM + 2 * EDGE_MM };
}

/** The sheet a canvas point is on the paper of, or null (between the sheets, or off the top or bottom). */
export function sheetAt(sheets: readonly SheetGeom[], x: number, y: number): number | null {
  const origins = originsOf(sheets);
  for (let i = 0; i < sheets.length; i++) {
    const [o, s] = [origins[i]!, sheets[i]!];
    if (x >= o && x <= o + s.width && y >= 0 && y <= s.height) return i;
  }
  return null;
}

/** The sheet whose paper a canvas point is nearest to (on it, or the closest by distance to its rectangle). */
export function nearestSheet(sheets: readonly SheetGeom[], x: number, y: number): number | null {
  const origins = originsOf(sheets);
  let best: number | null = null;
  let bestD = Infinity;
  sheets.forEach((s, i) => {
    const o = origins[i]!;
    const d = Math.hypot(Math.max(o - x, 0, x - (o + s.width)), Math.max(0 - y, 0, y - s.height));
    if (d < bestD) [best, bestD] = [i, d];
  });
  return best;
}

/** A box on the canvas. */
export interface CanvasBox extends Rect {
  sheet: number;
  boxId: string;
  key: string;
}

export function canvasBoxes(sheets: readonly SheetGeom[], boxes: readonly LocalBox[]): CanvasBox[] {
  const origins = originsOf(sheets);
  return boxes.map((b) => {
    const key = keyOf(b.sheet, b.id);
    return { id: key, key, sheet: b.sheet, boxId: b.id, x: (origins[b.sheet] ?? 0) + b.x, y: b.y, w: b.w, h: b.h };
  });
}

/** The keys of the boxes a canvas rectangle touches. */
export function keysIn(boxes: readonly CanvasBox[], x0: number, y0: number, x1: number, y1: number): string[] {
  const [l, r] = [Math.min(x0, x1), Math.max(x0, x1)];
  const [t, b] = [Math.min(y0, y1), Math.max(y0, y1)];
  return boxes.filter((v) => v.x < r && l < v.x + v.w && v.y < b && t < v.y + v.h).map((v) => v.key);
}

/** `at` pulled in so `extent` stays `near` clear of one edge of `paper` and `far` of the other; an extent too big for
 *  that is left where it is. */
const fit = (at: number, extent: number, paper: number, near: number, far: number) =>
  extent > paper - near - far ? at : Math.min(Math.max(at, near), paper - far - extent);

/**
 * Move the selected boxes by (`dx`, `dy`) on the canvas. With `cross` **a box is on the sheet its middle ends up on**, and
 * if any middle ends up off every sheet nothing moves (null: "anywhere else, nothing changes"); with `"nearest"` it is
 * on the sheet its middle is NEAREST to, however far off (the tasks page: Revit puts a viewport on the sheet its centre
 * is closest to, and the preview then says whether it is whole on it); without `cross` every box stays on its own sheet. With a grid the box that was grabbed (`anchor`) snaps its top left to the grid on its sheet and
 * the others keep their distance from it. The group is then pulled in to the sheet's `inset` when every box ends on one
 * sheet and fits there.
 */
export function moveBoxes(
  sheets: readonly SheetGeom[],
  all: readonly LocalBox[],
  keys: readonly string[],
  anchor: string,
  dx: number,
  dy: number,
  grid: number,
  cross: boolean | "nearest",
): Move[] | null {
  const origins = originsOf(sheets);
  const wanted = new Set(keys);
  const items = all.filter((b) => wanted.has(keyOf(b.sheet, b.id)));
  if (items.length === 0) return null;
  const target = items.map((b) => {
    if (!cross) return b.sheet;
    const [mx, my] = [(origins[b.sheet] ?? 0) + b.x + dx + b.w / 2, b.y + dy + b.h / 2];
    return cross === "nearest" ? nearestSheet(sheets, mx, my) : sheetAt(sheets, mx, my);
  });
  if (target.some((t) => t === null)) return null;
  // each box's place on its own (new) sheet: crossing sheets is the distance between their origins
  let local = items.map((b, n) => {
    const to = target[n]!;
    return { ...b, to, lx: b.x + dx + (origins[b.sheet] ?? 0) - (origins[to] ?? 0), ly: b.y + dy };
  });
  const pin = local.find((i) => keyOf(i.sheet, i.id) === anchor) ?? local[0]!;
  if (grid > 0) {
    const [sx, sy] = [snapTo(pin.lx, grid) - pin.lx, snapTo(pin.ly, grid) - pin.ly];
    local = local.map((i) => ({ ...i, lx: i.lx + sx, ly: i.ly + sy }));
  }
  const inset = sheets[local[0]!.to]?.inset;
  if (inset !== undefined && local.every((i) => i.to === local[0]!.to)) {
    const s = sheets[local[0]!.to]!;
    const [l, t] = [Math.min(...local.map((i) => i.lx)), Math.min(...local.map((i) => i.ly))];
    const [r, b] = [Math.max(...local.map((i) => i.lx + i.w)), Math.max(...local.map((i) => i.ly + i.h))];
    const [fx, fy] = [fit(l, r - l, s.width, inset.left, inset.right), fit(t, b - t, s.height, inset.top, inset.bottom)];
    local = local.map((i) => ({ ...i, lx: i.lx + fx - l, ly: i.ly + fy - t }));
  }
  return local.map((i) => ({ sheet: i.sheet, id: i.id, to: i.to, x: i.lx, y: i.ly }));
}

/** Align the selected boxes, each against the others' positions on their own sheets (see `alignRects`). */
export function alignBoxes(all: readonly LocalBox[], keys: readonly string[], mode: AlignMode): Move[] {
  const wanted = new Set(keys);
  const rects = all.filter((b) => wanted.has(keyOf(b.sheet, b.id))).map((b): Rect => ({ id: keyOf(b.sheet, b.id), x: b.x, y: b.y, w: b.w, h: b.h }));
  return alignRects(rects, mode).map((r) => {
    const { sheet, id } = parseKey(r.id);
    return { sheet, id, to: sheet, x: r.x, y: r.y };
  });
}

/** The least a box's label is drawn on screen, CSS pixels. */
const MIN_LABEL_PX = 9;

/** A view's label cut to what still tells it apart: its room's number and side without the scale, and for a schedule
 *  that it is one. `sub` is the label's second line, a room's number where the label has none. */
export const shortLabel = (label: string, sub?: string): string => {
  const items = /^Schedule · (\d+) items?$/.exec(label)?.[1];
  if (items) return sub ? `${sub} Sched` : `Sched · ${items}`;
  const marker = /^Elevation(?: 1:\d+)? · (#\d+|[NESW])$/.exec(label)?.[1];
  if (marker) return `${sub ?? "Elev"} ${marker}`;
  return label.replace(/ 1:\d+$/, "").replace(/ schedule$/, " sched").split(" ").slice(-2).join(" ");
};

/** What is written in a box `w` x `h` mm and how big, when the drawing is `scale` pixels to the mm: the label at the size
 *  that fits; the short one at a readable size where that would be too small to read, or where `brief` asks for it so a
 *  sheet's elevations read alike; on two lines, or its last word alone, where it is too wide, so the side survives. */
export function boxLabel(label: string, w: number, h: number, largest: number, scale: number, sub?: string, brief = false): { text: string; size: number; second?: string } | null {
  const fit = (text: string) => Math.min(largest, h * 0.4, (w * 0.9) / (Math.max(text.length, 1) * 0.62));
  const least = scale > 0 ? MIN_LABEL_PX / scale : 0;
  if (!brief && fit(label) >= least) return { text: label, size: fit(label) };
  const short = shortLabel(label, sub);
  const size = Math.max(least, fit(short));
  const chars = Math.floor((w * 0.95) / (size * 0.62));
  if (chars < 2 || h < size) return null;
  if (short.length <= chars) return { text: short, size };
  const [first, second] = short.split(" ");
  // two lines where both fit well inside the box
  if (first && second && h >= size * 2.8 && Math.max(first.length, second.length) <= chars) return { text: first, second, size };
  // else the side (or what ends the name) alone: the tooltip has the whole of it
  const end = second ?? short;
  return { text: end.length <= chars ? end : `${end.slice(0, chars - 1)}…`, size };
}

/** The places in `boxes` (one sheet's) of those covering another by more than half a millimetre, as pairs. */
export function overlapPairs(boxes: readonly { x: number; y: number; w: number; h: number }[]): [number, number][] {
  const covers = (a: (typeof boxes)[number], b: (typeof boxes)[number]) => a.x < b.x + b.w - 0.5 && b.x < a.x + a.w - 0.5 && a.y < b.y + b.h - 0.5 && b.y < a.y + a.h - 0.5;
  return boxes.flatMap((a, i) => boxes.flatMap((b, j): [number, number][] => (j > i && covers(a, b) ? [[i, j]] : [])));
}

/** A move stopped at the edge of its paper: a view that was on the sheet stays whole on it; one already past an edge may
 *  come back but goes no further. */
export function heldOnPaper(move: Move, boxes: readonly LocalBox[], sheets: readonly SheetGeom[]): Move {
  const box = boxes.find((b) => b.sheet === move.sheet && b.id === move.id);
  const sheet = sheets[move.to];
  if (!box || !sheet) return move;
  const held = (to: number, was: number, room: number) => Math.min(Math.max(to, Math.min(0, was)), Math.max(room, was));
  return { ...move, x: held(move.x, box.x, sheet.width - box.w), y: held(move.y, box.y, sheet.height - box.h) };
}
