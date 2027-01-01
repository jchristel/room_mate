// The edits of the settings page's sheet layout rows. An entry is absent ("not set") until a person ticks "no offset"
// or types a number, and absent again when they clear it.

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

/** "No offset" ticked (an entry saying so) or unticked (back to not set). */
export const withNone = (layout: SheetLayoutPolicy, key: LayoutKey, none: boolean): SheetLayoutPolicy =>
  withEntry(layout, key, none ? { ...EMPTY, none: true } : null);

export const cleared = (layout: SheetLayoutPolicy, key: LayoutKey): SheetLayoutPolicy => withEntry(layout, key, null);
