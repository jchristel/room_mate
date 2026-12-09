// Every room this blueprint is assigned to, side by side: how closely it matches, and where it differs.
//
// **A read of the audit, one row per room** (`GET .../blueprint-compliance?blueprint=`, `service::blueprint_compliance`):
// the score and the verdict counts are the server's, and the colour and the column grouping are `ui/compliance.ts`, shared
// with the viewer's plan colouring so a room reads the same in both. Least compliant first, so what needs a look is on top.
// A moved item counts half, so a room that is all a little off does not read as complying. Nothing here changes anything.

import { useEffect, useState } from "react";

import * as api from "./api.js";
import { colourOf, columns, scoreText, type RoomCompliance } from "../ui/compliance.js";
import type { Blueprint } from "./types.js";

const message = (e: unknown): string => (e instanceof Error ? e.message : String(e));

const STATE_TEXT: Record<NonNullable<RoomCompliance["state"]>, string> = {
  empty: "empty",
  untracked: "furnished by hand",
  tracked: "placed by RoomMate",
  mixed: "part placed by RoomMate",
  cannot_judge: "blueprint does not fit",
};

export function Compliance({ project, blueprint, onClose }: { project: string; blueprint: Blueprint; onClose(): void }) {
  const [rows, setRows] = useState<RoomCompliance[] | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    setRows(null);
    setError(null);
    api
      .compliance(project, blueprint.id)
      .then((r) => live && setRows(r))
      .catch((e: unknown) => live && setError(message(e)));
    return () => {
      live = false;
    };
  }, [project, blueprint.id]);

  return (
    <main className="impact compliance">
      <div className="toolbar">
        <strong>{blueprint.name}</strong>
        <span className="sub">how closely each assigned room matches the revision it is on{rows ? ` · ${rows.length} room${rows.length === 1 ? "" : "s"}` : ""}</span>
        <button type="button" style={{ marginLeft: "auto" }} onClick={onClose}>
          Back to the blueprint
        </button>
      </div>
      {error ? <p className="banner error">{error}</p> : null}
      {!rows && !error ? <p className="hint">Reading the rooms…</p> : null}
      {rows ? (
        <>
          <p className="hint">
            The score is the share of the blueprint's items that are right: in place counts 1, moved or different inside counts a half, anything else 0. Extras do not lower it. Least compliant first.
          </p>
          {rows.length === 0 ? <p className="hint">This blueprint is not assigned to any room.</p> : null}
          {rows.length > 0 ? (
            <table className="compliance-table">
              <thead>
                <tr>
                  <th>Room</th>
                  <th>Revision</th>
                  <th>State</th>
                  <th>Compliance</th>
                  <th title="Right item, right place">In place</th>
                  <th title="Right item, near its place">Moved</th>
                  <th title="A blueprint item nothing in the room is">Missing</th>
                  <th title="Placed by a RoomMate task and since deleted, moved to another room, or not yet seen in a push">Gone</th>
                  <th title="In the room, with no blueprint item to be: extra, surplus, or not the blueprint's">Extra</th>
                  <th title="There but different inside or mirrored, a ticked parameter that differs, or another type in its place">Other</th>
                </tr>
              </thead>
              <tbody>
                {rows.map((r) => {
                  const c = columns(r.counts);
                  const audited = r.reading === "audited";
                  return (
                    <tr key={r.assignment_id} className={r.reading}>
                      <td>{r.room_name}</td>
                      <td>
                        r{r.revision}
                        {r.current_revision !== undefined && r.current_revision > r.revision ? <span className="badge" title={`r${r.current_revision} is current`}> behind</span> : null}
                      </td>
                      <td>{r.state ? STATE_TEXT[r.state] : (r.reason ?? "")}</td>
                      <td>
                        <i className="swatch" style={{ background: colourOf(r) }} />
                        {scoreText(r)}
                        {r.score !== undefined && r.items > 0 ? <span className="sub"> of {r.items}</span> : null}
                      </td>
                      <td>{audited ? c.inPlace : ""}</td>
                      <td>{audited ? c.moved : ""}</td>
                      <td>{audited ? c.missing : ""}</td>
                      <td>{audited ? c.gone : ""}</td>
                      <td>{audited ? c.extra : ""}</td>
                      <td>{audited ? c.other : ""}</td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          ) : null}
        </>
      ) : null}
    </main>
  );
}
