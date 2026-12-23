// Aligning and snapping viewports on a sheet, with no DOM (the viewer's set composer and the tasks page's sheet
// preview share it). Everything is paper millimetres with y DOWN and a box's top left corner as its position.

export interface Rect {
  id: string;
  x: number;
  y: number;
  w: number;
  h: number;
}

export type AlignMode = "left" | "centre" | "right" | "top" | "middle" | "bottom";

/** The buttons, in the order a toolbar shows them: the horizontal edges first, then the vertical ones. */
export const ALIGN_MODES: { mode: AlignMode; label: string; title: string }[] = [
  { mode: "left", label: "⇤ Left", title: "Line the left edges up on the leftmost one" },
  { mode: "centre", label: "↔ Centre", title: "Line the middles up, left to right, on the middle of the selection" },
  { mode: "right", label: "⇥ Right", title: "Line the right edges up on the rightmost one" },
  { mode: "top", label: "⤒ Top", title: "Line the top edges up on the highest one" },
  { mode: "middle", label: "↕ Middle", title: "Line the middles up, top to bottom, on the middle of the selection" },
  { mode: "bottom", label: "⤓ Bottom", title: "Line the bottom edges up on the lowest one" },
];

/**
 * The new top left corner of each box once the set is aligned, the other axis left as it was. **Positions are the
 * ones on each box's own sheet**, so boxes on different sheets line up on the same distance from their paper's corner
 * ("the same left edge" on two sheets); on one sheet that is the same thing. Fewer than two boxes align to nothing.
 */
export function alignRects(rects: readonly Rect[], mode: AlignMode): { id: string; x: number; y: number }[] {
  if (rects.length < 2) return rects.map((r) => ({ id: r.id, x: r.x, y: r.y }));
  const left = Math.min(...rects.map((r) => r.x));
  const right = Math.max(...rects.map((r) => r.x + r.w));
  const top = Math.min(...rects.map((r) => r.y));
  const bottom = Math.max(...rects.map((r) => r.y + r.h));
  return rects.map((r) => {
    switch (mode) {
      case "left":
        return { id: r.id, x: left, y: r.y };
      case "right":
        return { id: r.id, x: right - r.w, y: r.y };
      case "centre":
        return { id: r.id, x: (left + right) / 2 - r.w / 2, y: r.y };
      case "top":
        return { id: r.id, x: r.x, y: top };
      case "bottom":
        return { id: r.id, x: r.x, y: bottom - r.h };
      case "middle":
        return { id: r.id, x: r.x, y: (top + bottom) / 2 - r.h / 2 };
    }
  });
}

/** The nearest multiple of `step` (from `origin`) to `v`; no grid (`step` of 0 or less) leaves it alone. */
export function snapTo(v: number, step: number, origin = 0): number {
  return step > 0 ? origin + Math.round((v - origin) / step) * step : v;
}

/** The grids a person can pick, paper mm; 0 is none. */
export const GRID_STEPS = [0, 5, 10, 25, 50] as const;

/**
 * A pointer's place in an SVG's own units (its `viewBox`), from the element's screen box alone. **It does not ask the
 * browser for the SVG's transform matrix** (`getScreenCTM`): Safari answers that wrongly for an outer SVG, which put a
 * drag on the wrong sheet. The default `preserveAspectRatio` (`xMidYMid meet`) is the one assumed: the picture is
 * scaled to fit the box and centred in it.
 */
export function pointInViewBox(
  box: { left: number; top: number; width: number; height: number },
  view: { x: number; y: number; w: number; h: number },
  clientX: number,
  clientY: number,
): { x: number; y: number } | null {
  if (box.width <= 0 || box.height <= 0 || view.w <= 0 || view.h <= 0) return null;
  const scale = Math.min(box.width / view.w, box.height / view.h);
  const offX = (box.width - view.w * scale) / 2;
  const offY = (box.height - view.h * scale) / 2;
  return { x: view.x + (clientX - box.left - offX) / scale, y: view.y + (clientY - box.top - offY) / scale };
}

/** Screen pixels per unit of the viewBox, under the same rule. */
export function pixelsPerUnit(box: { width: number; height: number }, view: { w: number; h: number }): number {
  return view.w > 0 && view.h > 0 ? Math.min(box.width / view.w, box.height / view.h) : 1;
}
