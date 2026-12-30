// The rooms grid: every room in scope, every column the payload offers.
//
// **Row windowing, not a full table.** Only the visible slice is ever in the
// DOM, with two spacer rows standing in for the rest of the scroll height —
// RHH is 3,013 rooms against 40-odd columns, and a full table is over a hundred
// thousand cells. It is the one-dimensional case of the plan's own cull.
//
// The head is NOT rebuilt on a sort or a filter keystroke, only when the column
// set changes. That is more than a cost: re-rendering it would detach the
// `<input>` being typed into, losing focus and caret mid-word — which React
// does for free here only because the inputs are keyed by column.

import { useEffect, useMemo, useRef, useState } from "react";

import { buildColumns, buildCsv, columnGroups, computeRows, displayValue, redundantColumns, visibleColumns, type SortState } from "../grid.js";
import { rowKeys } from "../../ui/rows.js";
import { detectReferenceSources, sourceDisplayName } from "../properties.js";
import { PropertyChooser } from "./PropertyChooser.js";
import { gridErrors } from "../validation.js";
import { levelsForPayload, resolveLevel, roomsOnLevel } from "../levels.js";
import { select } from "./store.js";
import { useViewer } from "./useViewer.js";
import { showRoomOnPlan } from "./zoneRegistry.js";

/** Row height in CSS pixels, and the old page's own number. The window
 *  arithmetic is wrong the moment these disagree, which is why it is stated
 *  here rather than measured per render. */
const ROW_H = 24;
/** Rows rendered beyond the viewport at each end, so a fast scroll does not
 *  show a band of empty table before the next frame lands. */
const OVERSCAN = 8;
/** How far the pointer may travel between press and release and still count as
 *  a click rather than a drag, in CSS pixels.
 *
 *  **This is how copying out of the grid keeps working.** A drag across a cell
 *  selects its text and ends in a `click`, which would otherwise select the
 *  room and yank the plan out from under the reader. Asking
 *  `window.getSelection()` at click time looks like the direct test and is
 *  not: the press that starts the NEXT click has already collapsed the
 *  selection in the DOM but not always by the time the handler runs, so the
 *  first click after a copy was swallowed — measured, on House A. Where the
 *  pointer went is a fact about this gesture alone. */
const DRAG_SLOP = 4;

export function Grid() {
  const { payload, scope, validation, selection, hiddenProperties, zones, search } = useViewer();
  const [showModel, setShowModel] = useState(true);
  /** Whether a row click also brings the room into view. Checked by default —
   *  "where is this room" is what a reader clicking a row is asking — and
   *  deliberately NOT remembered across reloads, like every other view
   *  preference here. */
  const [panTo, setPanTo] = useState(true);
  /** Whether the table lists every level, or only the one the first plan shows. Off by default: the table sat at
   *  "33 rooms" beside a plan of 18, in an order unrelated to either, so a row was rarely the room on screen.
   *  Not remembered across reloads, like the rest of the grid's view choices. */
  const [allLevels, setAllLevels] = useState(false);
  /** Columns with nothing to say (`redundantColumns`) are left out unless asked for. */
  const [showEmpty, setShowEmpty] = useState(false);
  const [enabled, setEnabled] = useState<ReadonlySet<string>>(new Set());
  const [filters, setFilters] = useState<ReadonlyMap<string, string>>(new Map());
  const [sort, setSort] = useState<SortState>({ key: null, asc: true });
  const [scrollTop, setScrollTop] = useState(0);
  /** Where the press that may become a row click started. See `DRAG_SLOP`. */
  const downAt = useRef<{ x: number; y: number } | null>(null);
  const [viewH, setViewH] = useState(200);
  /** Folded to its bar, so the plans reclaim the height. */
  const [collapsed, setCollapsed] = useState(false);
  const scrollRef = useRef<HTMLDivElement | null>(null);

  const sources = useMemo(() => detectReferenceSources(payload), [payload]);
  // QA marks at the finest address the report supports: a field-level finding
  // is a (row, column) here, so a mismatch is marked ON the disagreeing cell
  // rather than only listed in band 1. Room-level findings have no column and
  // mark the Id cell instead.
  const errors = useMemo(() => gridErrors(validation), [validation]);
  // A newly discovered source defaults to SHOWN, the same "new field → on" rule
  // the search field picker follows: a source that arrives and is invisible
  // looks like a join that failed.
  useEffect(() => {
    setEnabled((prev) => {
      const next = new Set(prev);
      for (const s of sources) if (!next.has(s)) next.add(s);
      return next;
    });
  }, [sources]);

  const columns = useMemo(() => buildColumns(payload, scope.projectId, sources), [payload, scope.projectId, sources]);
  // TWO steps, and they answer different questions. The source toggles switch
  // a whole source on and off; the chooser picks WITHIN what is left, which is
  // why it lists the survivors of the toggles rather than every column the
  // payload offers. The menu is what a reader sees, so offering a column its
  // source has switched off would be offering a control with no effect.
  const offered = useMemo(() => visibleColumns(columns, showModel, enabled), [columns, showModel, enabled]);
  const hiddenCols = hiddenProperties["grid"];
  const redundant = useMemo(() => redundantColumns(payload?.rooms ?? [], offered, errors.cells), [payload, offered, errors]);
  const cols = useMemo(
    () => offered.filter((c) => !hiddenCols?.has(c.key) && (showEmpty || !redundant.has(c.key))),
    [offered, hiddenCols, redundant, showEmpty],
  );
  // Grouped by source, because two sources' columns are two COLUMNS here even
  // when they share a name -- the model's Area and dRofus's Area are the
  // comparison band 2 exists for -- so the entries are keyed by column key and
  // the group heading is what tells the two apart in the menu.
  const choices = useMemo(
    () => offered.map((c) => ({ id: c.key, label: c.label, group: sourceDisplayName(c.source) })),
    [offered],
  );
  // The level the first plan shows, resolved the way the plan itself resolves it, so the table and the plan agree even
  // before the zone has written its resolved level back to the store.
  const levels = useMemo(() => (payload ? levelsForPayload(payload) : []), [payload]);
  const shownLevel = resolveLevel(levels, zones[0]?.levelId ?? null);
  const levelName = levels.find((l) => l.id === shownLevel)?.name ?? "";
  const scoped = useMemo(() => {
    if (!payload) return [];
    if (!allLevels && shownLevel) return roomsOnLevel(payload, shownLevel);
    // Every level, in level order and then by name, rather than the order the models happened to push in.
    const order = new Map(levels.map((l, i) => [l.id, i]));
    return (payload.rooms ?? [])
      .slice()
      .sort(
        (a, b) =>
          (order.get(a.level_id ?? "") ?? 1e9) - (order.get(b.level_id ?? "") ?? 1e9) ||
          (a.name ?? a.id).localeCompare(b.name ?? b.id, undefined, { numeric: true }),
      );
  }, [payload, allLevels, shownLevel, levels]);
  // The header's search narrows the table as it dims the plan: the same match set, within the levels listed.
  const searched = useMemo(() => (search.active && search.matches ? scoped.filter((r) => search.matches!.has(r.id)) : scoped), [scoped, search.active, search.matches]);
  const elsewhere = search.active && search.matches ? search.matches.size - searched.length : 0;
  const rows = useMemo(() => computeRows(searched, cols, filters, sort), [searched, cols, filters, sort]);
  useEffect(() => {
    setScrollTop(0);
    if (scrollRef.current) scrollRef.current.scrollTop = 0;
  }, [search.query]);

  // Measured, and RE-measured on resize: the window arithmetic needs the real
  // height of the scroller, and it changes when the region is dragged, when a
  // band opens, and when the window itself resizes. Measuring once on the
  // first payload left the estimate stale and rendered far too many rows.
  useEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    const measure = () => setViewH(el.clientHeight || 200);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, [collapsed, cols.length]);

  const first = Math.max(0, Math.floor(scrollTop / ROW_H) - OVERSCAN);
  const last = Math.min(rows.length, first + Math.ceil(viewH / ROW_H) + OVERSCAN * 2);
  const before = first * ROW_H;
  const after = Math.max(0, (rows.length - last) * ROW_H);
  const total = payload?.rooms?.length ?? 0;
  // the one row in the tab order: the selected room when it is rendered, else the first rendered row
  const entryId = rows.slice(first, last).find((r) => selection?.kind === "room" && selection.id === r.id)?.id ?? null;

  return (
    <div id="gridBand" tabIndex={-1} className={collapsed ? "collapsed" : ""}>
      <div id="gridBar" className="dataBar">
        {/* The Rooms label doubles as the collapse toggle, the same affordance
            the band-1 blocks carry — folding the table away when the plans
            matter more than the numbers. */}
        <button
          className="grid-collapse"
          id="gridHead"
          title={collapsed ? "Show the table" : "Collapse the table"}
          onClick={() => setCollapsed(!collapsed)}
        >
          {collapsed ? "▸" : "▾"} Rooms
        </button>
        <label>
          <input type="checkbox" checked={showModel} onChange={(e) => setShowModel(e.target.checked)} /> Model
        </label>
        <label title="A row click also centres the room on every plan showing its storey, and shows its storey when no plan does">
          <input type="checkbox" checked={panTo} onChange={(e) => setPanTo(e.target.checked)} /> Pan to room
        </label>
        <label title="Off: only the rooms on the level the first plan shows">
          <input type="checkbox" checked={allLevels} onChange={(e) => setAllLevels(e.target.checked)} /> All levels
        </label>
        <span id="srcToggles">
          {sources.map((name) => (
            <label key={name}>
              <input
                type="checkbox"
                checked={enabled.has(name)}
                onChange={(e) => {
                  const next = new Set(enabled);
                  if (e.target.checked) next.add(name);
                  else next.delete(name);
                  setEnabled(next);
                }}
              />{" "}
              {sourceDisplayName(name)}
            </label>
          ))}
        </span>
        {redundant.size > 0 ? (
          <label title="Columns that are empty for every room, or repeat the level or name">
            <input type="checkbox" checked={showEmpty} onChange={(e) => setShowEmpty(e.target.checked)} /> Empty columns ({redundant.size})
          </label>
        ) : null}
        <PropertyChooser scope="grid" items={choices} />
        <button title="Clear all column filters" onClick={() => setFilters(new Map())}>
          Clear filters
        </button>
        <button onClick={() => downloadCsv(rows, cols, scope.projectId)} disabled={!rows.length}>
          Download CSV
        </button>
        <span className="count" id="gridCount">{rows.length === total ? `${total} rooms` : `${rows.length} of ${total} rooms`}{!allLevels && levelName ? ` · ${levelName}` : ""}{search.active ? " · matching the search" : ""}{elsewhere > 0 && !allLevels ? ` · ${elsewhere} more on other levels` : ""}</span>
      </div>
      {cols.length === 0 ? (
        <div id="gridEmpty">No columns shown — enable Model or a reference source above, or tick some in Customize.</div>
      ) : (
        <div id="gridScroll" className="dataScroll" ref={scrollRef} onScroll={(e) => setScrollTop(e.currentTarget.scrollTop)}>
          <table id="gridTable" className="dataTable">
            <thead>
              <tr className="group">
                {columnGroups(cols).map((g) => (
                  <th
                    key={g.source}
                    className={`group-cell src-${cssIdent(g.source)}${g.source === "model" ? "" : " src-reference"}`}
                    colSpan={g.span}
                  >
                    <span>{g.label}</span>
                  </th>
                ))}
              </tr>
              <tr className="names">
                {cols.map((c) => (
                  <th
                    key={c.key}
                    scope="col"
                    aria-sort={sort.key !== c.key ? undefined : sort.asc ? "ascending" : "descending"}
                    className={`src-${cssIdent(c.source)}${c.source === "model" ? "" : " src-reference"}${
                      sort.key === c.key ? ` sorted${sort.asc ? " asc" : ""}` : ""
                    }${c.unmapped ? " unmapped" : ""}`}
                    {...(c.unmapped ? { title: `${c.label} — no Revit property mapped (not QA-checked)` } : {})}
                  >
                    <button type="button" className="sort" onClick={() => setSort(sort.key === c.key ? { key: c.key, asc: !sort.asc } : { key: c.key, asc: true })}>
                      {c.label}
                    </button>
                  </th>
                ))}
              </tr>
              <tr id="gridFilters" className="filters">
                {cols.map((c) => (
                  <th key={c.key} className={`src-${cssIdent(c.source)}${c.source === "model" ? "" : " src-reference"}`}>
                    <input
                      value={filters.get(c.key) ?? ""}
                      placeholder="filter"
                      aria-label={`Filter ${c.label}`}
                      onChange={(e) => {
                        const next = new Map(filters);
                        const v = e.target.value.trim().toLowerCase();
                        if (v) next.set(c.key, v);
                        else next.delete(c.key);
                        setFilters(next);
                        // Back to the top: a filter that leaves fewer rows than
                        // the current scroll offset would otherwise show an
                        // empty table and read as "no matches".
                        setScrollTop(0);
                        if (scrollRef.current) scrollRef.current.scrollTop = 0;
                      }}
                    />
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {before > 0 ? (
                <tr className="spacer">
                  <td colSpan={cols.length} style={{ height: before }} />
                </tr>
              ) : null}
              {/* The selected class is DERIVED as the rows render, never
                  written onto a node: the table is windowed, so a row that
                  scrolls out and back is a different element and a mark
                  applied by hand would not survive the trip. It also means a
                  room selected on the plan marks its row for free. */}
              {rows.slice(first, last).map((room, i) => (
                <tr
                  key={room.id}
                  data-room={room.id}
                  className={selection?.kind === "room" && selection.id === room.id ? "selected" : ""}
                  style={{ height: ROW_H }}
                  tabIndex={room.id === entryId || (!entryId && i === 0) ? 0 : -1}
                  aria-selected={selection?.kind === "room" && selection.id === room.id}
                  onKeyDown={(e) =>
                    rowKeys(e, () => {
                      select("room", room.id);
                      if (panTo) showRoomOnPlan(room);
                    })
                  }
                  onMouseDown={(e) => {
                    downAt.current = { x: e.clientX, y: e.clientY };
                  }}
                  // Selected with NO zone: this did not come from a plan, and
                  // the panel's "from zone-N" line would be a lie. A room whose
                  // storey no zone shows is still selected and the panel says
                  // so, which is why the pan is a separate step rather than a
                  // condition on the selection.
                  onClick={(e) => {
                    const from = downAt.current;
                    downAt.current = null;
                    if (from && Math.hypot(e.clientX - from.x, e.clientY - from.y) > DRAG_SLOP) return;
                    select("room", room.id);
                    if (panTo) showRoomOnPlan(room);
                  }}
                >
                  {cols.map((c) => {
                    const v = c.get(room);
                    const bad = errors.cells.has(`${room.id}\x00${c.key}`) || (c.key === "$id" && errors.rooms.has(room.id));
                    return (
                      <td
                        key={c.key}
                        className={`src-${cssIdent(c.source)}${c.source === "model" ? "" : " src-reference"}${bad ? " err" : ""}`}
                        title={v}
                      >
                        {c.show ? c.show(room) : displayValue(v)}
                      </td>
                    );
                  })}
                </tr>
              ))}
              {rows.length === 0 && total > 0 ? (
                <tr className="none">
                  <td colSpan={cols.length}>
                    {search.active && searched.length === 0
                      ? elsewhere > 0
                        ? `No match on ${levelName}. Tick "All levels" to list the ${elsewhere} on other levels.`
                        : "No rooms match the search."
                      : 'No rooms match the column filters. "Clear filters" above shows them all.'}
                  </td>
                </tr>
              ) : null}
              {after > 0 ? (
                <tr className="spacer">
                  <td colSpan={cols.length} style={{ height: after }} />
                </tr>
              ) : null}
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
}

/** A source name as a CSS class fragment. */
function cssIdent(name: string): string {
  return name.replace(/[^a-zA-Z0-9_-]/g, "-");
}

/** Client-side, like every other export here: a CSV is a presentation
 *  reshuffle of data the browser already holds. */
function downloadCsv(rows: Parameters<typeof buildCsv>[0], cols: Parameters<typeof buildCsv>[1], projectId: string | null): void {
  const csv = buildCsv(rows, cols);
  if (!csv) return;
  const blob = new Blob([csv], { type: "text/csv;charset=utf-8" });
  const a = document.createElement("a");
  a.href = URL.createObjectURL(blob);
  a.download = `rooms-${projectId || "project"}.csv`;
  a.click();
  URL.revokeObjectURL(a.href);
}
