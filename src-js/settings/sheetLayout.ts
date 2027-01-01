// The edits of the settings page's sheet layout rows. An entry is absent ("not set") until a person ticks "no offset"
// or types a number, and absent again when they clear it.

import { PAPER_MM } from "../ui/sheet/area.js";
import type { EdgeOffsets, SheetLayoutPolicy } from "./types.js";

export type LayoutKey = keyof SheetLayoutPolicy;
export type Side = "left" | "right" | "top" | "bottom";

export const SIDES: readonly Side[] = ["left", "right", "top", "bottom"];

const EMPTY: EdgeOffsets = { none: false, left: 0, right: 0, top: 0, bottom: 0 };

function withEntry(layout: SheetLayoutPolicy, key: LayoutKey, entry: EdgeOffsets | null): SheetLayoutPolicy {
  const next = { ...layout };
  if (entry) next[key] = entry;
  else delete next[key];
  return next;
}

/** One side typed: the entry is made when it was absent, and is no longer "no offset". */
export const withSide = (layout: SheetLayoutPolicy, key: LayoutKey, side: Side, mm: number): SheetLayoutPolicy =>
  withEntry(layout, key, { ...(layout[key] ?? EMPTY), none: false, [side]: mm });

/** "No offset" ticked, or unticked. The numbers are kept under the tick (neither side of the app reads them then), so
 *  a stray click loses nothing; unticked with no numbers is back to not set. */
export const withNone = (layout: SheetLayoutPolicy, key: LayoutKey, none: boolean): SheetLayoutPolicy => {
  const entry = { ...(layout[key] ?? EMPTY), none };
  return withEntry(layout, key, none || SIDES.some((s) => entry[s] !== 0) ? entry : null);
};

export const cleared = (layout: SheetLayoutPolicy, key: LayoutKey): SheetLayoutPolicy => withEntry(layout, key, null);

/** The most an elevation keeps clear on one side, mm: the server's `SheetLayoutPolicy::MAX_ELEVATION_MM`. */
const MAX_ELEVATION_MM = 500;

export interface RowProblem {
  sides: readonly Side[];
  message: string;
}

/** Why the server would refuse this row, said before it is asked; null when it would take it. */
export function rowProblem(key: LayoutKey, entry: EdgeOffsets | undefined): RowProblem | null {
  if (!entry) return null;
  const negative = SIDES.filter((s) => entry[s] < 0);
  if (negative.length > 0) return { sides: negative, message: "an offset is 0 or more" };
  if (entry.none) return null;
  if (key === "elevation") {
    const over = SIDES.filter((s) => entry[s] > MAX_ELEVATION_MM);
    return over.length > 0 ? { sides: over, message: `at most ${MAX_ELEVATION_MM} mm` } : null;
  }
  const [w, h] = PAPER_MM[key];
  if (entry.left + entry.right >= w) return { sides: ["left", "right"], message: `left + right leave no room on ${w} mm of paper` };
  if (entry.top + entry.bottom >= h) return { sides: ["top", "bottom"], message: `top + bottom leave no room on ${h} mm of paper` };
  return null;
}

/** The other sheet sizes with offsets typed, for "copy from". */
export const copySources = (layout: SheetLayoutPolicy, key: LayoutKey): LayoutKey[] =>
  key === "elevation" ? [] : (["a0", "a1", "a2", "a3"] as const).filter((k) => k !== key && layout[k] && !layout[k].none);

export const copied = (layout: SheetLayoutPolicy, from: LayoutKey, to: LayoutKey): SheetLayoutPolicy => withEntry(layout, to, layout[from] ? { ...layout[from] } : null);
