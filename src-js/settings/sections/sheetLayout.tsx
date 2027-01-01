// The part of each paper size that takes viewports, and the room an elevation needs round its crop. Each row is "not
// set" until a person ticks "no offset" or types a number, which are kept apart: not set says nobody has looked.

import { useState } from "react";

import { Block, Check, Field, NumberInput } from "../fields.js";
import { cleared, SIDES, withNone, withSide, type LayoutKey, type Side } from "../sheetLayout.js";
import type { EdgeOffsets, Settings, SheetLayoutPolicy } from "../types.js";

const ROWS: readonly (readonly [LayoutKey, string])[] = [
  ["a0", "A0 sheet"],
  ["a1", "A1 sheet"],
  ["a2", "A2 sheet"],
  ["a3", "A3 sheet"],
  ["elevation", "Elevation viewport"],
];

/** One number, holding what is typed while it is not yet a number. */
function Offset({ value, onChange }: { value: number | undefined; onChange: (mm: number) => void }) {
  const [typing, setTyping] = useState<string | null>(null);
  return (
    <NumberInput
      size={5}
      text={typing ?? (value === undefined ? "" : String(value))}
      placeholder="mm"
      onChange={(text, parsed) => {
        setTyping(parsed === null || String(parsed) !== text ? text : null);
        if (parsed !== null) onChange(parsed);
      }}
    />
  );
}

export function SheetLayoutSection({
  settings,
  edit,
}: {
  settings: Settings;
  edit: (change: (s: Settings) => Settings) => void;
}) {
  const change = (f: (l: SheetLayoutPolicy) => SheetLayoutPolicy) => edit((s) => ({ ...s, sheet_layout: f(s.sheet_layout ?? {}) }));
  const entryOf = (key: LayoutKey): EdgeOffsets | undefined => settings.sheet_layout?.[key];

  return (
    <Block
      title="Sheet layout"
      section="sheet_layout"
      hint={
        <>
          All distances are in <strong>mm on paper</strong>. For a sheet size, how far the usable area is in from each
          edge (a title block takes the rest); previews draw it dashed. For elevations, how far out from each edge of the
          crop to keep clear, for a 2D overlay placed on them. A row left <strong>not set</strong> uses the whole sheet
          and adds nothing; tick <strong>no offset</strong> to say there is none.
        </>
      }
    >
      {ROWS.map(([key, label]) => {
        const entry = entryOf(key);
        return (
          <div className="row" key={key}>
            <span className="row-head">{label}</span>
            {SIDES.map((side: Side) => (
              <Field key={side} label={side}>
                <Offset
                  key={entry ? (entry.none ? "none" : "set") : "unset"}
                  value={entry && !entry.none ? entry[side] : undefined}
                  onChange={(mm) => change((l) => withSide(l, key, side, mm))}
                />
              </Field>
            ))}
            <Check checked={entry?.none ?? false} onChange={(none) => change((l) => withNone(l, key, none))}>
              no offset
            </Check>
            {entry ? (
              <button type="button" onClick={() => change((l) => cleared(l, key))}>
                Clear
              </button>
            ) : (
              <span className="hint">not set</span>
            )}
          </div>
        );
      })}
    </Block>
  );
}
