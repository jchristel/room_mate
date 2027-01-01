// The set composer's layout as what the shared sheet canvas draws (`ui/sheet/SheetsCanvas`), and what it hands back
// applied to the layout. The geometry (where a sheet stands, which sheet a box is on, snapping, aligning) is
// `ui/sheet/canvas.ts`; the rules about where a view may go are `rlsSet.ts`. This is only the translation.

import type { CanvasSheet } from "../ui/sheet/SheetsCanvas.js";
import { parseKey, type Move } from "../ui/sheet/canvas.js";
import { elevationInsets, keepClearOf, usableInsets, type SheetLayoutPolicy } from "../ui/sheet/area.js";
import { areaOf, PAPER_MM, place, unplace, type Layout, type PaperSize, type Port } from "./rlsSet.js";

/** The layout's sheets as the canvas draws them: paper with the usable area a view is pulled into, a box for each place. */
export function canvasSheets(layout: Layout, byId: ReadonlyMap<string, Port>, size: PaperSize, bigIds: ReadonlySet<string>, areas?: SheetLayoutPolicy): CanvasSheet[] {
  const [width, height] = PAPER_MM[size];
  const inset = usableInsets(areas, width, height);
  // an elevation's box is its crop plus the margin, or Revit's own edge where that is more (the server's `viewport_mm`)
  const margin = elevationInsets(areas);
  const keepClear = margin && Object.values(margin).some((v) => v > 0) ? keepClearOf(margin) : null;
  const area = areaOf(size, areas);
  return layout.sheets.map((places, i) => ({
    width,
    height,
    ...(inset && { inset }),
    title: `Sheet ${i + 1}`,
    boxes: places.flatMap((pl) => {
      const v = byId.get(pl.port);
      if (!v) return [];
      const className = [v.estimate ? "estimate" : "", bigIds.has(pl.port) ? "tooBig" : "", pl.x < area.left || pl.y < area.top || pl.x + v.w > area.right || pl.y + v.h > area.bottom ? "clipped" : ""].filter(Boolean).join(" ");
      return [
        {
          id: pl.port,
          x: pl.x,
          y: pl.y,
          w: v.w,
          h: v.h,
          kind: v.kind,
          label: v.label,
          tip: `${v.label} · ${Math.round(v.w)} x ${Math.round(v.h)} mm${v.estimate ? " ~" : ""}`,
          ...(className && { className }),
          ...(v.kind === "elevation" && keepClear && { keepClear }),
        },
      ];
    }),
  }));
}

/** The layout once the canvas's moves (a drag, an align) are in it: each view where it ended up, on the sheet it ended on. */
export function applyMoves(layout: Layout, moves: readonly Move[]): Layout {
  return moves.reduce((l, m) => place(l, m.id, m.to, m.x, m.y, m.sheet), layout);
}

/** Take the selected views off their sheets (they wait in the list again). */
export function takeOff(layout: Layout, keys: readonly string[]): Layout {
  return keys.reduce((l, k) => {
    const { sheet, id } = parseKey(k);
    return unplace(l, id, sheet);
  }, layout);
}
