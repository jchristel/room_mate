// One task, as a person checks what Revit was or will be told, and what the session said.

import { KIND_TEXT, STATE_TEXT, UPDATE_MODE_TEXT, canDismiss, canResend, findingText, needsAttention, shortTime } from "./model.js";
import type { SheetLayoutPolicy } from "../ui/sheet/area.js";
import { TaskSheets } from "./TaskSheets.js";
import type { CameraAimsBody, Task, ViewportMovesBody } from "./types.js";

export interface DetailProps {
  task: Task;
  busy: boolean;
  onDismiss(): void;
  onResend(): void;
  /** Save where viewports were moved (`POST .../viewports`); the page shows the task the server answers with. */
  onMoveViewports(body: ViewportMovesBody): void;
  /** Save the headings the 3D views were aimed along (`POST .../cameras`); the server works out what each hides again. */
  onAimCameras(body: CameraAimsBody): void;
  onDirty(dirty: boolean): void;
  /** The library sheet's number and name; absent until read, or when the library no longer holds it. */
  librarySheet?: string | undefined;
  /** The project's sheet layout, for the sheet previews. */
  layout?: SheetLayoutPolicy | undefined;
}

const yes = (b: boolean): string => (b ? "yes" : "no");

export function TaskDetail({ task, busy, onDismiss, onResend, onMoveViewports, onAimCameras, onDirty, librarySheet, layout }: DetailProps) {
  const t = task;
  const populate = t.kind === "populate_room";
  const update = t.kind === "update_room";
  return (
    <div className="detail">
      <div className="toolbar">
        <strong>{t.room.name}</strong>
        <span className={`badge ${t.state} ${needsAttention(t.state) ? "attention" : ""}`}>{STATE_TEXT[t.state]}</span>
        <span className="sub">{KIND_TEXT[t.kind]}</span>
        <span className="spacer" />
        <button type="button" disabled={busy || !canResend(t.state)} onClick={onResend}>
          Resend
        </button>
        <button type="button" className="danger" disabled={busy || !canDismiss(t.state)} onClick={onDismiss}>
          Dismiss
        </button>
      </div>

      <dl className="facts">
        <dt>Model</dt>
        <dd>{t.model_id}</dd>
        <dt>Room</dt>
        <dd>
          {t.room.name} · id {t.room.room_id} · {t.room.number ? `number ${t.room.number}` : "no number"}
          {t.rls_set && t.rls_set.rooms.length > 1 ? ` (lead of a set with ${t.rls_set.rooms.slice(1).map((r) => r.name).join(", ")})` : ""}
        </dd>
        {t.rls_set ? (
          <>
            <dt>Set</dt>
            <dd>
              {t.rls_set.sheets.length} {t.rls_set.sheet_size.toUpperCase()} sheet{t.rls_set.sheets.length === 1 ? "" : "s"},{" "}
              {t.rls_set.sheets.reduce((n, s) => n + s.views.length, 0)} views
            </dd>
          </>
        ) : null}
        <dt>Phase</dt>
        <dd>{t.phase}</dd>
        {populate || update ? (
          <>
            <dt>Blueprint</dt>
            <dd>{t.blueprint ? `${t.blueprint.name}, revision ${t.blueprint.revision}` : "—"}</dd>
            {update ? (
              <>
                <dt>Update</dt>
                <dd>{t.update_mode ? UPDATE_MODE_TEXT[t.update_mode] : "—"}</dd>
                <dt>Dry run</dt>
                <dd>{yes(t.dry_run)}</dd>
              </>
            ) : (
              <>
                <dt>Overwrite layout</dt>
                <dd>{yes(t.overwrite_layout)}</dd>
              </>
            )}
          </>
        ) : (
          <>
            <dt>Library sheet</dt>
            <dd>{librarySheet ?? t.library_sheet_id ?? "—"}</dd>
          </>
        )}
        {update || t.rls_set ? null : (
          <>
            <dt>Create RLS</dt>
            <dd>
              {yes(t.create_rls)}
              {t.create_rls ? ` · overwrite existing: ${yes(t.overwrite_rls)}` : ""}
            </dd>
          </>
        )}
        <dt>Made</dt>
        <dd>
          {shortTime(t.created_at)} · last change {shortTime(t.updated_at)}
        </dd>
      </dl>

      <TaskSheets task={t} layout={layout} busy={busy} onMoveViewports={onMoveViewports} onAimCameras={onAimCameras} onDirty={onDirty} />

      <h2>Findings</h2>
      {t.findings.length === 0 ? <p className="hint">None.</p> : null}
      <ul className="findings">
        {t.findings.map((f, i) => (
          <li key={i} className={f.kind}>
            {findingText(f, t)}
          </li>
        ))}
      </ul>

      <h2>Attempts</h2>
      {t.attempts.length === 0 ? <p className="hint">No Revit session has taken this task yet.</p> : null}
      <ol className="attempts">
        {t.attempts.map((a, i) => (
          <li key={i}>
            <div>
              {shortTime(a.started_at)} · {a.status ? <i className={`badge ${a.status} ${needsAttention(a.status) ? "attention" : ""}`}>{STATE_TEXT[a.status]}</i> : "no report yet"}
              {a.finished_at ? ` · ${shortTime(a.finished_at)}` : ""}
            </div>
            {(a.messages ?? []).length > 0 ? (
              <ul>
                {a.messages?.map((m, j) => (
                  <li key={j}>{m}</li>
                ))}
              </ul>
            ) : null}
          </li>
        ))}
      </ol>

      {t.sheets.length > 0 ? (
        <>
          {t.rls_set ? (
            <>
              <h2>Template sheet</h2>
              <p className="hint">The set's views take their scales and the plan's framing from this library sheet; the sheets themselves are laid out as the set says above.</p>
            </>
          ) : (
            <>
              <h2>Sheets to make ({t.sheets.length})</h2>
              <p className="hint">The source sheet's number, name and id are not used for the new sheets: the Revit side generates those from the room. Tags are not in the layout: the rules below say where they go.</p>
            </>
          )}
          <table>
            <thead>
              <tr>
                <th>Source number</th>
                <th>Name</th>
                <th>Viewports</th>
              </tr>
            </thead>
            <tbody>
              {t.sheets.map((s) => (
                <tr key={s.revit_sheet_id + s.document_title}>
                  <td>{s.sheet_number}</td>
                  <td>{s.sheet_name ?? ""}</td>
                  <td>{s.sheet.view_ports?.length ?? 0}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </>
      ) : null}

      {t.tag_rules.length > 0 ? (
        <>
          <h2>Tag rules ({t.tag_rules.length})</h2>
          <p className="hint">One rule per tagged type code, viewport type and view side, the median of the tags it was learned from. Which tag is placed is the model's RLS settings, so a rule names none. Offsets are in millimetres on the sheet, in the element's own frame (along its facing, then to its left).</p>
          <table>
            <thead>
              <tr>
                <th>Tagged</th>
                <th>Viewport</th>
                <th>Head (along, left)</th>
                <th>Leader</th>
                <th>Samples</th>
              </tr>
            </thead>
            <tbody>
              {t.tag_rules.map((r) => (
                <tr key={r.id}>
                  <td>{r.key.type_code || r.key.tagged_category}</td>
                  <td>{r.key.viewport_type}{r.key.view_side ? ` (${r.key.view_side})` : ""}</td>
                  <td>{r.placement.head.x.toFixed(1)}, {r.placement.head.y.toFixed(1)}</td>
                  <td>{r.placement.has_leader ? "yes" : "no"}</td>
                  <td>{r.sample_count}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </>
      ) : null}

      {t.items.length > 0 ? (
        <>
          <h2>{t.kind === "update_room" ? `What the update does (${t.items.length})` : `Items to place (${t.items.length})`}</h2>
          <p className="hint">Positions are in the target model's own frame, millimetres.</p>
          <table>
            <thead>
              <tr>
                {t.kind === "update_room" ? <th>Does</th> : null}
                <th>Family</th>
                <th>Type</th>
                <th>Placement</th>
                <th>x</th>
                <th>y</th>
                <th>Facing</th>
              </tr>
            </thead>
            <tbody>
              {t.items.map((i) => (
                <tr key={i.item_id}>
                  {t.kind === "update_room" ? <td>{i.action === "move" ? `move element ${i.element_id ?? "?"}` : i.action === "remove" ? `remove element ${i.element_id ?? "?"}` : "add"}</td> : null}
                  <td>{i.family_name ?? "—"}</td>
                  <td>{i.type_name}</td>
                  <td>{i.placement_type === "wall_device" ? "wall device" : "free"}</td>
                  <td>{Math.round(i.x_mm)}</td>
                  <td>{Math.round(i.y_mm)}</td>
                  <td>{Math.round((Math.atan2(i.facing_y, i.facing_x) * 180) / Math.PI)}°</td>
                </tr>
              ))}
            </tbody>
          </table>
        </>
      ) : null}
    </div>
  );
}
