// Making room tasks from this blueprint's assignments: **populate** (put the blueprint's items, and if asked its sheets,
// in a room) and **update** (bring a room already populated back in line with its blueprint). An update is a dry run
// unless the person turns that off. They were made on the Tasks page until 2026-12-23; they belong beside the blueprint,
// where the rooms it is assigned to are chosen and the impact of a revision is read. The Tasks page lists what was made,
// and nothing here writes to Revit: a task waits for a session. Room layout sheet tasks are made in the main viewer.
//
// The server makes each room on its own, so the answer is a row per room: the task, or why it could not be made.

import { useEffect, useMemo, useState } from "react";

import * as api from "./api.js";
import { SearchBox } from "../ui/ListPane.js";
import { matchesAll } from "../ui/match.js";
import type { AssignmentRow, Blueprint, Made, UpdateMode } from "./types.js";

export interface MakeProps {
  project: string;
  blueprint: Blueprint;
  onClose(): void;
}

type Kind = "populate_room" | "update_room";

const MODE_TEXT: Record<UpdateMode, string> = {
  locations: "locations only (move)",
  items: "items (add, move, remove)",
};

const message = (e: unknown): string => (e instanceof Error ? e.message : String(e));

export function MakeTasks({ project, blueprint, onClose }: MakeProps) {
  const [assignments, setAssignments] = useState<AssignmentRow[] | null>(null);
  const [kind, setKind] = useState<Kind>("populate_room");
  const [filter, setFilter] = useState("");
  const [picked, setPicked] = useState<ReadonlySet<string>>(new Set());
  const [overwriteLayout, setOverwriteLayout] = useState(false);
  const [createRls, setCreateRls] = useState(false);
  const [overwriteRls, setOverwriteRls] = useState(false);
  const [mode, setMode] = useState<UpdateMode>("locations");
  const [dryRun, setDryRun] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [made, setMade] = useState<Made[] | null>(null);

  useEffect(() => {
    api.listAssignments(project).then(setAssignments).catch((e: unknown) => setError(message(e)));
  }, [project]);

  // This blueprint's rooms only: the page is about one blueprint, and a task takes the revision the assignment pins.
  const rows = useMemo(
    () => (assignments ?? []).filter((a) => a.blueprint_id === blueprint.id && matchesAll(a.room_name, filter)),
    [assignments, blueprint.id, filter],
  );

  const toggle = (id: string) =>
    setPicked((p) => {
      const n = new Set(p);
      if (n.has(id)) n.delete(id);
      else n.add(id);
      return n;
    });

  const switchKind = (k: Kind) => {
    setKind(k);
    setPicked(new Set());
    setMade(null);
    setError(null);
  };

  const submit = async () => {
    setBusy(true);
    setError(null);
    const ids = [...picked];
    const r =
      kind === "populate_room"
        ? await api.makePopulate(project, ids, { overwrite_layout: overwriteLayout, create_rls: createRls, overwrite_rls: overwriteRls })
        : await api.queueUpdates(project, ids, mode, dryRun);
    setBusy(false);
    if (!r.ok) return setError(r.error);
    setMade(r.value);
    // Ones made are done with; ones refused stay ticked so the reason can be dealt with.
    setPicked(new Set(r.value.filter((m) => m.refused).map((m) => m.subject)));
  };

  const queued = made ? made.filter((m) => !m.refused).length : 0;

  return (
    <main className="impact make">
      <div className="toolbar">
        <strong>{blueprint.name}</strong>
        <span className="sub">make populate or update tasks for the rooms it is assigned to</span>
        <button type="button" style={{ marginLeft: "auto" }} onClick={onClose}>
          Back to the blueprint
        </button>
      </div>
      <div className="actions">
        <button type="button" className={kind === "populate_room" ? "on" : ""} onClick={() => switchKind("populate_room")}>
          Populate rooms
        </button>
        <button type="button" className={kind === "update_room" ? "on" : ""} onClick={() => switchKind("update_room")}>
          Update rooms
        </button>
      </div>

      {kind === "update_room" ? (
        <>
          <label className="stack">
            What to update
            <select value={mode} onChange={(e) => setMode(e.target.value as UpdateMode)}>
              {(Object.keys(MODE_TEXT) as UpdateMode[]).map((m) => (
                <option key={m} value={m}>
                  {MODE_TEXT[m]}
                </option>
              ))}
            </select>
          </label>
          <label>
            <input type="checkbox" checked={dryRun} onChange={(e) => setDryRun(e.target.checked)} /> Dry run: report what would change and write nothing
          </label>
        </>
      ) : (
        <>
          <label>
            <input type="checkbox" checked={overwriteLayout} onChange={(e) => setOverwriteLayout(e.target.checked)} /> Overwrite the room's existing layout (deletes its content in the phase; off, the task aborts if the room has any)
          </label>
          <label>
            <input type="checkbox" checked={createRls} onChange={(e) => setCreateRls(e.target.checked)} /> Create the room layout sheets from the blueprint
          </label>
          {createRls ? (
            <label>
              <input type="checkbox" checked={overwriteRls} onChange={(e) => setOverwriteRls(e.target.checked)} /> Overwrite sheets that already exist (off, they are skipped with a warning)
            </label>
          ) : null}
        </>
      )}

      <h3>Rooms with this blueprint</h3>
      <SearchBox value={filter} onChange={setFilter} placeholder="Filter by name" label="Filter" />
      {assignments && rows.length === 0 ? <p className="hint">{assignments.some((a) => a.blueprint_id === blueprint.id) ? "No room matches." : "No room has this blueprint yet. Use Assign to rooms first."}</p> : null}
      <ul className="picks">
        {rows.map((a) => (
          <li key={a.id}>
            <label>
              <input type="checkbox" checked={picked.has(a.id)} onChange={() => toggle(a.id)} /> {a.room_name} <span>r{a.revision}</span>
            </label>
          </li>
        ))}
      </ul>
      <div className="actions">
        <button type="button" disabled={busy || picked.size === 0} onClick={() => void submit()}>
          {busy ? "Working…" : `Make ${picked.size} task${picked.size === 1 ? "" : "s"}`}
        </button>
        <button type="button" disabled={picked.size === 0} onClick={() => setPicked(new Set())}>
          Clear
        </button>
        <button type="button" disabled={rows.length === 0} onClick={() => setPicked(new Set(rows.map((a) => a.id)))}>
          Tick all
        </button>
      </div>
      {error ? <p className="banner error">{error}</p> : null}
      {made ? (
        <>
          <p className="hint">
            {queued} task{queued === 1 ? "" : "s"} queued{made.length > queued ? `, ${made.length - queued} refused` : ""}.{" "}
            <a href={`/tasks/?project=${encodeURIComponent(project)}`}>See them on the Tasks page</a>
          </p>
          <ul className="findings">
            {made.map((m) => (
              <li key={m.subject} className={m.refused ? "refused" : "made"}>
                {m.refused ? "✗" : "✓"} <b>{m.room_name || m.subject}</b>: {m.refused ?? "queued"}
              </li>
            ))}
          </ul>
        </>
      ) : null}
    </main>
  );
}
