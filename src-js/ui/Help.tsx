// What the words and the keys mean, one press away on every page. The pages use a handful of terms of their own
// (revision, pin, milestone, dry run) and several keys that nothing on screen mentions.

import { useCallback, useRef, useState } from "react";

import { useDismiss } from "./dismiss.js";

const KEYS: readonly [string, string][] = [
  ["/", "Viewer: go to the room search"],
  ["Enter, Shift+Enter", "Viewer search: next or previous match"],
  ["Arrows, + -, 0", "A plan in focus: pan, zoom, fit"],
  ["Arrows, Shift+arrows", "Blueprint box node in focus: move 10 or 100 mm; Delete removes it"],
  ["Ctrl or Cmd + S", "Save, on Blueprints, Reports and Settings"],
  ["Tab, Enter, arrows", "Sheet views: select, and move 1 mm (10 with Shift)"],
  ["Page Up, Page Down", "Sheet views: to the sheet before or after"],
  ["Ctrl or Cmd + Z", "RLS set composer: undo the last layout change"],
  ["Esc", "Close a menu, a tool or the Areas overlay; clear the search"],
];

const TERMS: readonly [string, string][] = [
  ["Snapshot", "What one push from Revit held, kept as it arrived"],
  ["Milestone", "A named set of snapshots: the project as it was issued"],
  ["Blueprint", "A room's furniture, stored against its walls so it can be laid into other rooms"],
  ["Revision", "One saved version of a blueprint. Older ones are never changed"],
  ["Assignment, pinned", "A room asked to hold a blueprint, at one revision of it"],
  ["Task", "Work queued for Revit. Nothing changes in the model until Revit runs it"],
  ["Dry run", "A task that reports what it would change and writes nothing"],
  ["RLS, RLS set", "A room layout sheet; a set is one group of sheets for adjacent rooms"],
  ["Lead room", "The room of a set whose number and plan lead its sheets"],
  ["Usable area", "The part of a sheet left for views (Settings, Sheet layout)"],
  ["Overlay margin", "Room kept round an elevation for 2D drawn over it"],
];

export function Help() {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement | null>(null);
  const close = useCallback(() => setOpen(false), []);
  useDismiss(open, root, close);
  return (
    <div className="help" ref={root}>
      <button type="button" aria-expanded={open} onClick={() => setOpen(!open)}>
        help
      </button>
      {open ? (
        <div className="help-panel" role="group" aria-label="Keys and terms">
          {(
            [
              ["Keys", KEYS],
              ["Terms", TERMS],
            ] as const
          ).map(([title, rows]) => (
            <section key={title}>
              <strong>{title}</strong>
              <dl>
                {rows.map(([k, v]) => (
                  <div key={k}>
                    <dt>{k}</dt>
                    <dd>{v}</dd>
                  </div>
                ))}
              </dl>
            </section>
          ))}
        </div>
      ) : null}
    </div>
  );
}
