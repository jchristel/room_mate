// The room-state audit of the room the blueprint tool is on: what the room holds against what its assigned blueprint
// says, by type code and place. A read, asked when the panel opens and again on Refresh (the FF&E may have been pushed
// since), never on a timer: the answer is a judgement a person reads, not a status.
//
// The server judges (`GET .../assignments/{id}/audit`); `auditRows.ts` only orders and words the answer, and says what an
// update of the room would do about each group, so "extra" and "missing" of one type side by side are not a puzzle.

import { useEffect, useState } from "react";

import { groups, mm, note, stateLine, turn, updateLine, type AssignmentAudit } from "../auditRows.js";
import { getAudit } from "./blueprintData.js";

type Answer = { state: "loading" } | { state: "error"; message: string } | { state: "done"; audit: AssignmentAudit };

/** The groups a person opens first: what an update would change, and what needs a look. */
const OPEN = new Set(["moved", "missing", "extra"]);

interface Props {
  project: string;
  assignmentId: string;
  /** Show one element of the room on the plan; answers why it could not, or null. */
  onShow: (elementId: string) => string | null;
  /** The element the plan has selected, so its row reads as the one being looked at. */
  selectedId: string | null;
  onClose: () => void;
}

export function AuditPanel({ project, assignmentId, onShow, selectedId, onClose }: Props) {
  const [answer, setAnswer] = useState<Answer>({ state: "loading" });
  const [notice, setNotice] = useState<string | null>(null);
  const [again, setAgain] = useState(0);

  useEffect(() => {
    const ac = new AbortController();
    setAnswer({ state: "loading" });
    getAudit(project, assignmentId, ac.signal).then(
      (audit) => setAnswer({ state: "done", audit }),
      (err: unknown) => {
        if (!ac.signal.aborted) setAnswer({ state: "error", message: String((err as Error).message ?? err) });
      },
    );
    return () => ac.abort();
  }, [project, assignmentId, again]);

  return (
    <div className="auditPanel" role="region" aria-label="Room audit">
      <div className="auditHead">
        <strong>Audit</strong>
        {answer.state === "done" ? (
          <span className="routeResult">
            {answer.audit.room_name} against {answer.audit.blueprint_name ?? "a deleted blueprint"} r{answer.audit.revision}
          </span>
        ) : null}
        <button className="chip" onClick={() => setAgain(again + 1)} title="Read the room again, after pushing its FF&E from Revit">
          Refresh
        </button>
        <button className="chip" onClick={onClose} title="Close the audit">
          Close
        </button>
      </div>
      {answer.state === "loading" ? <div className="meta">Reading…</div> : null}
      {answer.state === "error" ? <div className="routeNotice">Could not read the audit: {answer.message}</div> : null}
      {notice ? <div className="routeNotice">{notice}</div> : null}
      {answer.state === "done" ? <AuditBody audit={answer.audit} selectedId={selectedId} onShow={(id) => setNotice(onShow(id))} /> : null}
    </div>
  );
}

function AuditBody({ audit, selectedId, onShow }: { audit: AssignmentAudit; selectedId: string | null; onShow: (elementId: string) => void }) {
  const shown = groups(audit);
  return (
    <>
      <div className="auditSummary">
        <span>
          {audit.layout_items} blueprint items · {audit.elements} elements in the room
        </span>
        <span title="Judged by the project's type-code parameter">code: {audit.type_code_parameter}</span>
        <span title="In place within this; the same item within the near distance; a turn within the angle">
          in place {audit.place_tolerance_mm} mm · same item within {audit.near_tolerance_mm} mm · turn {audit.turn_tolerance_deg}°
        </span>
      </div>
      <div className="auditSummary">{stateLine(audit)}</div>
      <div className="auditSummary auditUpdate">{updateLine(audit)}</div>
      {audit.placement_assumed > 0 ? (
        <div className="routeNotice">
          {audit.placement_assumed} blueprint item(s) are judged by size because the blueprint did not record how they are hosted: push the blueprint again.
        </div>
      ) : null}
      {audit.kit_unknown > 0 ? <div className="meta">{audit.kit_unknown} matched item(s) could not have their nested parts compared.</div> : null}
      <div className="meta">Click a row to show that element on the plan. A missing item is not in the room, so there is nothing to show.</div>
      {shown.map((g) => (
        <details key={g.kind} className={`auditGroup kind-${g.kind}`} open={OPEN.has(g.kind)}>
          <summary>
            <strong>{g.title}</strong> <span className="auditCount">{g.rows.length}</span>
            <span className="auditSays">
              {g.says} {g.action === "reported only" ? "Reported only." : `An update ${g.action}.`}
            </span>
          </summary>
          <table className="auditRows">
            <thead>
              <tr>
                <th>Type</th>
                <th>Code</th>
                <th title="Revit element id in the room">Element</th>
                <th title="Blueprint item id">Item</th>
                <th>Off by</th>
                <th>Turn</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {g.rows.map((r, i) => (
                <tr
                  key={`${r.element_id ?? ""}|${r.item_id ?? ""}|${i}`}
                  className={r.element_id ? `clickable${r.element_id === selectedId ? " selected" : ""}` : ""}
                  onClick={r.element_id ? () => onShow(r.element_id as string) : undefined}
                  title={r.element_id ? "Show this element on the plan" : "Not in the room: nothing to show"}
                >
                  <td>{r.type_name}</td>
                  <td>{r.code ?? ""}</td>
                  <td>
                    {r.element_id ? (
                      <button className="link" onClick={(e) => { e.stopPropagation(); onShow(r.element_id as string); }} aria-label={`Show element ${r.element_id} on the plan`}>
                        {r.element_id}
                      </button>
                    ) : null}
                  </td>
                  <td>{r.item_id ?? ""}</td>
                  <td>{mm(r.distance_mm)}</td>
                  <td>{turn(r.turn_deg)}</td>
                  <td>{note(r)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </details>
      ))}
    </>
  );
}
