// The part of a sheet that takes viewports, and the room an elevation needs round its crop, from the project's
// `[sheet_layout]` settings. Paper mm. An entry that is absent is "not set" (the whole sheet, no room); one with
// `none` is a person saying there is no offset, and its numbers are not read.

import { useEffect, useState } from "react";

import type { EdgeOffsets } from "../../settings/generated/EdgeOffsets.js";
import type { SheetLayoutPolicy } from "../../settings/generated/SheetLayoutPolicy.js";
import { projectBase } from "../api.js";
import { apiGet } from "../common.js";

export type { SheetLayoutPolicy };

export interface Insets {
  left: number;
  right: number;
  top: number;
  bottom: number;
}

export const NO_INSETS: Insets = { left: 0, right: 0, top: 0, bottom: 0 };

const sides = (o: EdgeOffsets): Insets => (o.none ? NO_INSETS : { left: o.left, right: o.right, top: o.top, bottom: o.bottom });

export type PaperSize = "a0" | "a1" | "a2" | "a3";

/** Width and height, landscape, paper mm. */
export const PAPER_MM: Record<PaperSize, [number, number]> = { a0: [1189, 841], a1: [841, 594], a2: [594, 420], a3: [420, 297] };

/** A title block is often drawn a little off its A size (426 x 297 for an A3). The same number as the server's
 *  `SheetLayoutPolicy::PAPER_TOLERANCE_MM`. */
const PAPER_TOLERANCE_MM = 10;

/** The A size a sheet of this paper is, or null. */
export function sheetSizeOf(width: number, height: number): PaperSize | null {
  const [long, short] = [Math.max(width, height), Math.min(width, height)];
  const near = (a: number, b: number) => Math.abs(a - b) <= PAPER_TOLERANCE_MM;
  return (Object.keys(PAPER_MM) as PaperSize[]).find((k) => near(long, PAPER_MM[k][0]) && near(short, PAPER_MM[k][1])) ?? null;
}

/** The offsets of a sheet of this paper, or null when none are set for its size (or it is no A size). */
export function usableInsets(layout: SheetLayoutPolicy | undefined, width: number, height: number): Insets | null {
  const size = sheetSizeOf(width, height);
  const entry = size && layout?.[size];
  return entry ? sides(entry) : null;
}

/** The room round an elevation's crop, or null when none is set. */
export function elevationInsets(layout: SheetLayoutPolicy | undefined): Insets | null {
  return layout?.elevation ? sides(layout.elevation) : null;
}

const NOTHING: SheetLayoutPolicy = {};

/** The project's sheet layout; empty until it is read, and when it cannot be. */
export const useSheetLayout = (project: string | null | undefined): SheetLayoutPolicy => useReadSheetLayout(project) ?? NOTHING;

/** The same, but null until it is read: for what must not be judged against an area that is only not here yet. */
export function useReadSheetLayout(project: string | null | undefined): SheetLayoutPolicy | null {
  const [read, setRead] = useState<{ project: string; layout: SheetLayoutPolicy } | null>(null);
  useEffect(() => {
    if (!project) return;
    let stale = false;
    apiGet<SheetLayoutPolicy>(`${projectBase(project)}/sheet-layout`).then(
      (layout) => !stale && setRead({ project, layout }),
      () => !stale && setRead({ project, layout: NOTHING }),
    );
    return () => {
      stale = true;
    };
  }, [project]);
  return read && read.project === project ? read.layout : null;
}

/** Revit draws a viewport's box this far outside the crop at the least. */
const REVIT_EDGE_MM = 3.175;

/** Where the view itself is inside a box sized with the elevation margin: the inset from each edge. */
export const keepClearOf = (margin: Insets): Insets => ({
  left: Math.max(margin.left, REVIT_EDGE_MM),
  right: Math.max(margin.right, REVIT_EDGE_MM),
  top: Math.max(margin.top, REVIT_EDGE_MM),
  bottom: Math.max(margin.bottom, REVIT_EDGE_MM),
});

/** Which side a set elevation looks at, by its slot on the marker the server made. */
export const MARKER_SIDE: Record<number, string> = { 0: "W", 2: "N", 4: "E", 6: "S" };
