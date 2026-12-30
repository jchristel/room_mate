// Every room this blueprint is assigned to, side by side: how closely it matches, where it differs, and a drawing of the
// selected room.
//
// **A read of the audit, one row per room** (`GET .../blueprint-compliance?blueprint=`, `service::blueprint_compliance`):
// the score and the verdict counts are the server's, and the colour and the column grouping are `ui/compliance.ts`, shared
// with the viewer's plan colouring so a room reads the same in both. Least compliant first, so what needs a look is on top.
// A moved item counts half, so a room that is all a little off does not read as complying. Nothing here changes anything.
//
// The table shows ten rows and scrolls, and each column has a filter box that follows the one rule every filter here
// follows (`ui/match.ts`: every word typed must be found). One row is selected at a time; its room is drawn below
// (`RoomView`, from `.../audit-view`) with a panel for the properties of the item clicked and, under it, the room's FF&E as a table (`RoomTable`) that shares the selection.

import { useEffect, useMemo, useState, type CSSProperties } from "react";

import * as api from "./api.js";
import { useFading } from "../ui/Banner.js";
import { Resizer, usePanelWidth } from "../ui/Resizer.js";
import { ElementPanel, RoomLegend, RoomView, type Selected } from "./RoomView.js";
import { RoomTable } from "./RoomTable.js";
import type { AuditView } from "./roomLooks.js";
import { colourOf, columns, scoreText, type RoomCompliance } from "../ui/compliance.js";
import { matchesAll } from "../ui/match.js";
import type { Blueprint } from "./types.js";

const message = (e: unknown): string => (e instanceof Error ? e.message : String(e));

const STATE_TEXT: Record<NonNullable<RoomCompliance["state"]>, string> = {
  empty: "empty",
  untracked: "not placed by RoomMate",
  tracked: "placed by RoomMate",
  mixed: "part placed by RoomMate",
  cannot_judge: "blueprint does not fit",
};

interface Column {
  key: string;
  title: string;
  hint?: string;
  /** Text the filter reads, and the cell shows unless it draws more. */
  text(r: RoomCompliance): string;
  number?: boolean;
}

const count = (pick: (c: ReturnType<typeof columns>) => number) => (r: RoomCompliance) => (r.reading === "audited" ? String(pick(columns(r.counts))) : "");

const COLUMNS: readonly Column[] = [
  { key: "room", title: "Room", text: (r) => r.room_name },
  { key: "revision", title: "Revision", text: (r) => `r${r.revision}${r.current_revision !== undefined && r.current_revision > r.revision ? " behind" : ""}` },
  { key: "state", title: "State", text: (r) => (r.state ? STATE_TEXT[r.state] : (r.reason ?? "")) },
  { key: "score", title: "Compliance", text: (r) => scoreText(r) },
  { key: "inPlace", title: "In place", hint: "Right item, right place", text: count((c) => c.inPlace), number: true },
  { key: "moved", title: "Moved", hint: "Right item, near its place", text: count((c) => c.moved), number: true },
  { key: "missing", title: "Missing", hint: "A blueprint item nothing in the room is", text: count((c) => c.missing), number: true },
  { key: "gone", title: "Gone", hint: "Placed by a RoomMate task and since deleted, moved to another room, or not yet seen in a push", text: count((c) => c.gone), number: true },
  { key: "extra", title: "Extra", hint: "In the room, with no blueprint item to be: extra, surplus, or not the blueprint's", text: count((c) => c.extra), number: true },
  { key: "other", title: "Other", hint: "There but different inside or mirrored, a ticked parameter that differs, or another type in its place", text: count((c) => c.other), number: true },
];

export function Compliance({ project, blueprint, onClose }: { project: string; blueprint: Blueprint; onClose(): void }) {
  const [rows, setRows] = useState<RoomCompliance[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [filters, setFilters] = useState<Record<string, string>>({});
  const [picked, setPicked] = useState<string | null>(null);
  const [view, setView] = useState<AuditView | null>(null);
  const [viewError, setViewError] = useState<string | null>(null);
  const [selected, setSelected] = useState<Selected>(null);
  const [panelW, setPanelW] = usePanelWidth("compare-item-panel", 320, 220, 720);
  // Bumped when a deviation is settled, so the table and the drawing are read again without losing the pick.
  const [version, setVersion] = useState(0);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  useFading(notice, setNotice);

  useEffect(() => {
    setPicked(null);
  }, [project, blueprint.id]);

  useEffect(() => {
    let live = true;
    setError(null);
    api
      .compliance(project, blueprint.id)
      .then((r) => live && setRows(r))
      .catch((e: unknown) => live && setError(message(e)));
    return () => {
      live = false;
    };
  }, [project, blueprint.id, version]);

  // The selected room's drawing is read when it is picked, and a read that finishes after another pick is dropped.
  useEffect(() => {
    setViewError(null);
    if (!picked) {
      setView(null);
      return;
    }
    let live = true;
    api
      .auditView(project, picked)
      .then((v) => live && setView(v))
      .catch((e: unknown) => live && setViewError(message(e)));
    return () => {
      live = false;
    };
  }, [project, picked, version]);

  // Another room starts from nothing selected; settling one in this room keeps what was clicked.
  useEffect(() => {
    setSelected(null);
    setNotice(null);
    setView(null);
  }, [picked]);

  const act = {
    busy,
    addBack: (itemId: string) => {
      setBusy(true);
      setNotice(null);
      api
        .queueUpdates(project, [picked!], "items", false, [itemId])
        .then((made) => {
          if (!made.ok) setNotice(`Not queued: ${made.error}`);
          else setNotice(made.value[0]?.refused ? `Not queued: ${made.value[0].refused}` : "Queued: an update task adds this item again. Run it from the Tasks button in Revit, then push FF&E.");
        })
        .catch((e: unknown) => setNotice(message(e)))
        .finally(() => setBusy(false));
    },
    settle: (action: "keep" | "leave_out" | "undo", itemId: string) => {
      setBusy(true);
      setNotice(null);
      api
        .settle(project, picked!, action, itemId)
        .then(() => {
          setNotice(
            action === "keep"
              ? "Kept: this room's layout now has the item where it stands."
              : action === "leave_out"
                ? "Left out: this room no longer expects the item."
                : "Taken back: this room follows the blueprint for that item again.",
          );
          setVersion((n) => n + 1);
        })
        .catch((e: unknown) => setNotice(message(e)))
        .finally(() => setBusy(false));
    },
  };

  const shown = useMemo(() => (rows ?? []).filter((r) => COLUMNS.every((c) => matchesAll(c.text(r), filters[c.key] ?? ""))), [rows, filters]);
  const room = rows?.find((r) => r.assignment_id === picked);

  return (
    <main className="impact compliance">
      <div className="toolbar">
        <strong>{blueprint.name}</strong>
        <span className="sub">
          how closely each assigned room matches the revision it is on
          {rows ? ` · ${shown.length === rows.length ? rows.length : `${shown.length} of ${rows.length}`} room${rows.length === 1 ? "" : "s"}` : ""}
        </span>
        <button type="button" style={{ marginLeft: "auto" }} onClick={onClose}>
          Back to the blueprint
        </button>
      </div>
      {error ? <p className="banner error">{error}</p> : null}
      {!rows && !error ? <p className="hint">Reading the rooms…</p> : null}
      {rows ? (
        <>
          <p className="hint">
            The score is the share of the blueprint's items that are right: in place counts 1, moved or different inside counts a half, anything else 0. Extras do not lower it. Least compliant first. Click a row to draw its room.
          </p>
          {rows.length === 0 ? <p className="hint">This blueprint is not assigned to any room.</p> : null}
          {rows.length > 0 ? (
            <div className="compliance-scroll">
              <table className="compliance-table">
                <thead>
                  <tr>
                    {COLUMNS.map((c) => (
                      <th key={c.key} title={c.hint} className={c.number ? "figure" : ""}>
                        {c.title}
                      </th>
                    ))}
                  </tr>
                  <tr className="filters">
                    {COLUMNS.map((c) => (
                      <th key={c.key} className={c.number ? "figure" : ""}>
                        <input
                          type="search"
                          aria-label={`Filter ${c.title}`}
                          placeholder="filter"
                          value={filters[c.key] ?? ""}
                          onChange={(e) => setFilters({ ...filters, [c.key]: e.target.value })}
                        />
                      </th>
                    ))}
                  </tr>
                </thead>
                <tbody>
                  {shown.map((r) => (
                    <tr
                      key={r.assignment_id}
                      className={`${r.reading}${r.assignment_id === picked ? " picked" : ""}`}
                      aria-selected={r.assignment_id === picked}
                      onClick={() => setPicked(r.assignment_id === picked ? null : r.assignment_id)}
                    >
                      {COLUMNS.map((c) => (
                        <td key={c.key} className={c.number ? "figure" : ""}>
                          {c.key === "score" ? <i className="swatch" style={{ background: colourOf(r) }} /> : null}
                          {c.text(r)}
                          {c.key === "score" && r.score !== undefined && r.items > 0 ? <span className="sub"> of {r.items} items</span> : null}
                        </td>
                      ))}
                    </tr>
                  ))}
                  {shown.length === 0 ? (
                    <tr>
                      <td colSpan={COLUMNS.length} className="hint">
                        No room matches the filters.
                      </td>
                    </tr>
                  ) : null}
                </tbody>
              </table>
            </div>
          ) : null}
          {picked ? (
            <section className="room-view" aria-label="Selected room">
              <h2>{room?.room_name}</h2>
              {viewError ? <p className="banner error">{viewError}</p> : null}
              {!view && !viewError ? <p className="hint">Reading the room…</p> : null}
              {view ? (
                <>
                  <RoomLegend />
                  {notice ? <p className="sub">{notice}</p> : null}
                  {view.changes?.length ? (
                    <ul className="room-changes" aria-label="Changes this room makes to the blueprint">
                      {view.changes.map((c) => (
                        <li key={c.item_id}>
                          {c.kind === "left_out" ? "Left out" : "Moved or turned"}: {c.type_name || `item ${c.item_id}`}{" "}
                          <button type="button" disabled={busy} onClick={() => act.settle("undo", c.item_id)}>
                            Undo
                          </button>
                        </li>
                      ))}
                    </ul>
                  ) : null}
                  <div className="room-view-body" style={{ "--panel-w": `${panelW}px` } as CSSProperties}>
                    <RoomView view={view} selected={selected} onSelect={setSelected} />
                    <Resizer side="right" width={panelW} onChange={setPanelW} label="Resize the item panel" className="in-view" />
                    <ElementPanel view={view} selected={selected} act={act} />
                  </div>
                  <RoomTable view={view} selected={selected} onSelect={setSelected} />
                </>
              ) : null}
            </section>
          ) : null}
        </>
      ) : null}
    </main>
  );
}
