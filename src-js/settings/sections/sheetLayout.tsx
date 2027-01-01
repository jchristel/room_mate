// The part of each paper size that takes viewports, and the room an elevation needs round its crop. A row is "not set"
// until a person ticks "no offset" or types a number, which are kept apart: not set says nobody has looked.

import { useState } from "react";

import { Block, NumberInput } from "../fields.js";
import { cleared, copied, copySources, rowProblem, SIDES, withNone, withSide, type LayoutKey, type Side } from "../sheetLayout.js";
import type { Settings, SheetLayoutPolicy } from "../types.js";

const SHEETS: readonly (readonly [LayoutKey, string])[] = [
  ["a0", "A0"],
  ["a1", "A1"],
  ["a2", "A2"],
  ["a3", "A3"],
];
const ELEVATION: readonly (readonly [LayoutKey, string])[] = [["elevation", "Elevation"]];

/** One number. What is typed is shown for as long as the setting is what that typing made it, so a half-typed or an
 *  emptied box stays as typed, and a discard or another project's settings replace it. */
function Offset({
  value,
  label,
  disabled,
  problem,
  onChange,
}: {
  value: number | undefined;
  label: string;
  disabled: boolean;
  problem: string | undefined;
  onChange: (mm: number) => void;
}) {
  const [typing, setTyping] = useState<{ text: string; value: number | undefined } | null>(null);
  const live = typing && Object.is(typing.value, value) ? typing.text : null;
  return (
    <NumberInput
      size={6}
      label={label}
      disabled={disabled}
      problem={problem}
      text={live ?? (value === undefined ? "" : String(value))}
      onBlur={() => setTyping((t) => (t && t.text.trim() === "" ? null : t))}
      onChange={(text, parsed) => {
        // an emptied box is 0 on a row that has an entry, and nothing on one that has none
        const next = parsed ?? (text.trim() === "" && value !== undefined ? 0 : null);
        setTyping({ text, value: next ?? value });
        if (next !== null) onChange(next);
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
  const layout: SheetLayoutPolicy = settings.sheet_layout ?? {};
  const change = (f: (l: SheetLayoutPolicy) => SheetLayoutPolicy) => edit((s) => ({ ...s, sheet_layout: f(s.sheet_layout ?? {}) }));

  const table = (title: string, rows: typeof SHEETS) => (
    <table className="offsets">
      <caption>{title}</caption>
      <thead>
        <tr>
          <th scope="col">mm on paper</th>
          {SIDES.map((side) => (
            <th key={side} scope="col">
              {side}
            </th>
          ))}
          <th scope="col">no offset</th>
          <th scope="col" />
        </tr>
      </thead>
      <tbody>
        {rows.map(([key, name]) => {
          const entry = layout[key];
          const problem = rowProblem(key, entry);
          const sources = entry ? [] : copySources(layout, key);
          return (
            <tr key={key}>
              <th scope="row">
                {name}
                {entry ? null : <span className="unset">not set</span>}
              </th>
              {SIDES.map((side: Side) => (
                <td key={side}>
                  <Offset
                    label={`${name} ${side}, mm`}
                    value={entry?.[side]}
                    disabled={entry?.none ?? false}
                    problem={problem?.sides.includes(side) ? problem.message : undefined}
                    onChange={(mm) => change((l) => withSide(l, key, side, mm))}
                  />
                </td>
              ))}
              <td>
                <input type="checkbox" aria-label={`${name}: no offset`} checked={entry?.none ?? false} onChange={(e) => change((l) => withNone(l, key, e.target.checked))} />
              </td>
              <td>
                {entry ? (
                  <button type="button" className="action" aria-label={`Clear ${name}: back to not set`} onClick={() => change((l) => cleared(l, key))}>
                    Clear
                  </button>
                ) : sources.length > 0 ? (
                  <select value="" aria-label={`${name}: copy from another size`} onChange={(e) => change((l) => copied(l, e.target.value as LayoutKey, key))}>
                    <option value="">copy from…</option>
                    {sources.map((s) => (
                      <option key={s} value={s}>
                        {s.toUpperCase()}
                      </option>
                    ))}
                  </select>
                ) : null}
                {problem ? (
                  <span className="offsets-problem" role="alert">
                    {problem.message}
                  </span>
                ) : null}
              </td>
            </tr>
          );
        })}
      </tbody>
    </table>
  );

  return (
    <Block
      title="Sheet layout"
      section="sheet_layout"
      hint={
        <>
          For room layout sheets. <strong>Not set</strong> means nobody has said: the whole sheet is used and nothing is
          added. Tick <strong>no offset</strong> to say there is none. A sheet within 10 mm of an A size counts as that size.
        </>
      }
    >
      {table("Usable area: how far in from each edge of the sheet (a title block takes the rest)", SHEETS)}
      {table("Elevation margin: how far out from each edge of the view to keep clear, for a 2D overlay", ELEVATION)}
    </Block>
  );
}
