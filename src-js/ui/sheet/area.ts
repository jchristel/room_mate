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

const LONG_SIDES = [
  ["a0", 1189],
  ["a1", 841],
  ["a2", 594],
  ["a3", 420],
] as const;

/** The offsets of a sheet of this paper, or null when none are set for its size (or it is no A size, within 5 mm). */
export function usableInsets(layout: SheetLayoutPolicy | undefined, width: number, height: number): Insets | null {
  const long = Math.max(width, height);
  const size = LONG_SIDES.find(([, mm]) => Math.abs(long - mm) <= 5)?.[0];
  const entry = size && layout?.[size];
  return entry ? sides(entry) : null;
}

/** The room round an elevation's crop, or null when none is set. */
export function elevationInsets(layout: SheetLayoutPolicy | undefined): Insets | null {
  return layout?.elevation ? sides(layout.elevation) : null;
}

const NOTHING: SheetLayoutPolicy = {};

/** The project's sheet layout; empty until it is read, and when it cannot be. */
export function useSheetLayout(project: string | null | undefined): SheetLayoutPolicy {
  const [read, setRead] = useState<{ project: string; layout: SheetLayoutPolicy } | null>(null);
  useEffect(() => {
    if (!project) return;
    let stale = false;
    apiGet<SheetLayoutPolicy>(`${projectBase(project)}/sheet-layout`).then(
      (layout) => !stale && setRead({ project, layout }),
      () => undefined,
    );
    return () => {
      stale = true;
    };
  }, [project]);
  return read && read.project === project ? read.layout : NOTHING;
}
