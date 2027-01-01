// The RLS tool's set mode: the rooms clicked on the plan make ONE set of adjacent rooms, and the composer under the
// bar lays the set's views out on sheets. The server says which views there are and how big each is on paper
// (`previewSet`); every rule about where they go is `rlsSet.ts`, so this file draws and turns gestures into calls.
//
// Gestures (`SheetsCanvas`): drag a view from the list onto a sheet; click a view to select it (shift adds, a box drawn
// round some selects them), drag the selection to move it, onto another sheet to move it there, or onto the list to
// take it off. The sheets are a preview here: the align and grid tools are not offered (the Tasks page lays a task out). The list says what is waiting
// and what is left out.

import { useEffect, useState } from "react";

import { usableInsets, useSheetLayout } from "../../ui/sheet/area.js";
import { keyOf } from "../../ui/sheet/canvas.js";
import { SheetsCanvas } from "../../ui/sheet/SheetsCanvas.js";
import { applyMoves, canvasSheets, takeOff } from "../rlsCanvas.js";

import {
  addSheet,
  insideBorder,
  autoLayout,
  carryLayout,
  findingText,
  layoutFindings,
  leaveOut,
  PAPER_MM,
  place,
  placeAgain,
  portsOf,
  putBack,
  removeSheet,
  saveBlocked,
  setTaskBody,
  sizeOfPaper,
  unplaced,
  type Layout,
  type PaperSize,
  type Port,
  type SetPreview,
} from "../rlsSet.js";
import { ignoredOf, planHidden, type RlsMode, type RlsToolState } from "../rlsTool.js";
import { makeRlsSetTask, previewSet, type LibrarySheet } from "./rlsData.js";
import { patchZoneRls, setZoneRlsMode } from "./store.js";

const SIZES: PaperSize[] = ["a0", "a1", "a2", "a3"];
export function RlsSetPanel({
  zoneId,
  tool,
  project,
  sheets,
  name,
}: {
  zoneId: string;
  tool: RlsToolState;
  project: string | null;
  sheets: LibrarySheet[] | null;
  name: (roomId: string) => string;
}) {
  const [preview, setPreview] = useState<SetPreview | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  /** The library sheet asked for; null: the server's best match. */
  const [sheetId, setSheetId] = useState<string | null>(null);
  /** The paper size a person chose; null: the template's. */
  const [chosenSize, setChosenSize] = useState<PaperSize | null>(null);
  const [layout, setLayout] = useState<Layout | null>(null);
  /** The composer folded away, so the plan has the room to pick rooms on. */
  const [folded, setFolded] = useState(false);

  const roomKey = tool.roomIds.join("\u0000");
  useEffect(() => {
    // an empty set keeps the notice: it is what a save that just cleared the rooms said
    if (!project || tool.roomIds.length === 0) return setPreview(null);
    setNotice(null);
    const ac = new AbortController();
    setBusy(true);
    void previewSet(project, tool.roomIds, sheetId, ac.signal).then((answer) => {
      if (ac.signal.aborted) return;
      setBusy(false);
      if (typeof answer === "string") {
        if (answer) setNotice(answer);
        return;
      }
      setPreview(answer);
    });
    return () => ac.abort();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [project, roomKey, sheetId]);

  const areas = useSheetLayout(project);
  const template = sheets?.find((s) => s.id === preview?.sheet_id);
  const size: PaperSize = chosenSize ?? sizeOfPaper(template?.size_mm) ?? "a1";
  const ports = preview ? portsOf(preview) : [];
  const portKey = ports.map((p) => `${p.id}:${p.w}x${p.h}`).join(",");
  useEffect(() => {
    setLayout((old) => (ports.length === 0 ? null : carryLayout(old, ports, size, areas)));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [portKey]);

  const mode = (m: RlsMode) => patchZoneRls(zoneId, { ...tool, mode: m });
  const byId = new Map(ports.map((p) => [p.id, p]));
  const findings = layout ? layoutFindings(layout, ports, size, areas) : [];
  const waiting = layout ? unplaced(layout, ports) : [];
  const again = layout ? placeAgain(layout, ports) : [];
  const bigIds = new Set(findings.filter((f) => f.code === "too_big").flatMap((f) => f.ports));
  const leftOut = layout ? layout.leftOut.flatMap((id) => byId.get(id) ?? []) : [];
  const lead = preview?.lead_room ? name(preview.lead_room) : null;
  const blocked = !layout || !preview?.sheet_id ? "lay the set out first" : saveBlocked(findings);
  const save = async () => {
    if (!project || !layout || !preview?.sheet_id || blocked) return;
    setBusy(true);
    setNotice(null);
    const answer = await makeRlsSetTask(project, setTaskBody(tool.roomIds, preview.sheet_id, size, tool.overwrite, layout, ignoredOf(tool, tool.roomIds)));
    setBusy(false);
    if (typeof answer === "string") return setNotice(answer);
    const row = answer[0];
    if (!row || row.refused) return setNotice(`Not queued: ${row?.refused ?? "the server said nothing"}`);
    setNotice(`Queued one task for the set of ${tool.roomIds.length} rooms (${layout.sheets.length} sheet${layout.sheets.length === 1 ? "" : "s"}).`);
    // the set is done with: pick the next one
    patchZoneRls(zoneId, { ...tool, roomIds: [] });
  };
  const others = (sheets ?? []).filter((s) => !preview?.suggestions.some((x) => x.sheet_id === s.id));

  return (
    <>
      <div className="routeBar rlsBar">
        <strong>RLS</strong>
        <select className="picker" value={tool.mode} onChange={(e) => mode(e.target.value as RlsMode)} aria-label="RLS mode">
          <option value="manual">RLS manual</option>
          <option value="auto">RLS auto</option>
          <option value="set">RLS set</option>
        </select>
        <select className="picker" value={sheetId ?? ""} onChange={(e) => setSheetId(e.target.value || null)} aria-label="Library sheet the set starts from">
          <option value="">Best match{template && !sheetId ? `: ${template.sheet_number} ${template.sheet_name}` : ""}</option>
          {preview?.suggestions.map((s) => (
            <option key={s.sheet_id} value={s.sheet_id}>
              {Math.round(s.fit)}% {s.sheet_number} {s.sheet_name}
            </option>
          ))}
          {others.map((s) => (
            <option key={s.id} value={s.id}>
              {s.sheet_number} {s.sheet_name}
            </option>
          ))}
        </select>
        <select className="picker" value={chosenSize ?? ""} onChange={(e) => setChosenSize((e.target.value || null) as PaperSize | null)} aria-label="Paper size of every sheet of the set">
          <option value="">{`${size.toUpperCase()} (the template's)`}</option>
          {SIZES.map((s) => (
            <option key={s} value={s}>
              {s.toUpperCase()}
            </option>
          ))}
        </select>
        <span className="routeResult">
          {tool.roomIds.length === 0 ? "click adjacent rooms on the plan" : busy ? "Reading…" : lead ? `lead room ${lead}` : ""}
        </span>
        <span className="rlsRooms">
          {tool.roomIds.map((id) => (
            <button key={id} className="chip" title="Take this room off" onClick={() => patchZoneRls(zoneId, { ...tool, roomIds: tool.roomIds.filter((r) => r !== id) })}>
              {name(id)} ×
            </button>
          ))}
        </span>
        <button
          className={`chip${planHidden(tool) ? "" : " on"}`}
          disabled={!layout}
          title="Show or fold away the plan, to give the sheets all the space"
          onClick={() => {
            setFolded(false);
            patchZoneRls(zoneId, { ...tool, planCollapsed: !tool.planCollapsed });
          }}
        >
          Plan {planHidden(tool) ? "▸" : "▾"}
        </button>
        <button
          className={`chip${folded ? "" : " on"}`}
          disabled={!layout}
          title="Show or fold away the sheets, to give the plan room"
          onClick={() => {
            // folding the sheets away with the plan folded too would leave nothing: the plan comes back
            if (!folded && tool.planCollapsed) patchZoneRls(zoneId, { ...tool, planCollapsed: false });
            setFolded(!folded);
          }}
        >
          Sheets {folded ? "▸" : "▾"}
        </button>
        <button className="chip" disabled={!layout} title="Throw this layout away and lay the views out again" onClick={() => setLayout(autoLayout(ports, size, [], areas))}>
          Lay out again
        </button>
        <button className="chip" disabled={!layout} onClick={() => layout && setLayout(addSheet(layout))}>
          Add sheet
        </button>
        <label title="Replace sheets that already exist (off, they are skipped with a warning)">
          <input type="checkbox" checked={tool.overwrite} onChange={(e) => patchZoneRls(zoneId, { ...tool, overwrite: e.target.checked })} /> overwrite
        </label>
        <button
          className="chip on"
          disabled={busy || blocked !== null}
          title={blocked ?? "Queue one task for the set, for the Revit session to make (the Tasks button)"}
          onClick={() => void save()}
        >
          {busy ? "Working…" : "Save task"}
        </button>
        {notice ? <span className="meta">{notice}</span> : null}
        <a className="chip" href={`/tasks/?project=${encodeURIComponent(project ?? "")}`} title="See the tasks and what Revit did with them">
          Tasks page
        </a>
        <button className="chip" title="Leave the RLS tool (Esc)" onClick={() => setZoneRlsMode(zoneId, false)}>
          Close
        </button>
      </div>
      {preview && (!preview.valid || preview.findings.length > 0 || findings.length > 0) ? (
        <ul className="rlsFindings">
          {findings
            .filter((f) => f.serious)
            .map((f, i) => (
              <li key={`b${i}`} className="refused">
                {f.message}
              </li>
            ))}
          {preview.findings.map((f, i) => (
            <li key={`s${i}`} className={preview.valid ? "" : "refused"}>
              {findingText(f)}
            </li>
          ))}
          {findings
            .filter((f) => !f.serious)
            .map((f, i) => (
              <li key={`l${i}`}>{f.message}</li>
            ))}
        </ul>
      ) : null}
      {layout && !folded ? (
        <div className="rlsComposer">
          <div className="rlsPorts" aria-label="Views to place">
            <strong>To place</strong>
            {waiting.length === 0 ? <span className="meta">every view is on a sheet or left out</span> : null}
            {waiting.map((p) => (
              <div
                key={p.id}
                className={`rlsPort ${p.kind}${bigIds.has(p.id) ? " tooBig" : ""}`}
                draggable
                onDragStart={(e) => e.dataTransfer.setData("text/x-rls-port", p.id)}
                title="Drag onto a sheet"
              >
                <span>{portText(p)}</span>
                <button className="chip" title="Leave this view out of the set: it is not made" onClick={() => setLayout(leaveOut(layout, p.id))}>
                  Leave out
                </button>
              </div>
            ))}
            {again.length > 0 ? <strong title="A schedule may be on several sheets, whole: drag it onto another sheet">Place again</strong> : null}
            {again.map((p) => (
              <div
                key={`again-${p.id}`}
                className={`rlsPort ${p.kind} again`}
                draggable
                onDragStart={(e) => e.dataTransfer.setData("text/x-rls-port", p.id)}
                title="Drag onto another sheet: the whole schedule is shown there too"
              >
                <span>{portText(p)}</span>
              </div>
            ))}
            {leftOut.length > 0 ? <strong>Left out</strong> : null}
            {leftOut.map((p) => (
              <div key={p.id} className={`rlsPort ${p.kind} out`}>
                <span>{portText(p)}</span>
                <button className="chip" onClick={() => setLayout(putBack(layout, p.id))}>
                  Put back
                </button>
              </div>
            ))}
            <span className="meta">
              Sheets are {size.toUpperCase()}
              {usableInsets(areas, ...PAPER_MM[size]) ? ", the dashed border is the usable area set for it." : "; no usable area is set for this size, so the whole sheet is used."} Sizes marked ~ are estimates: Revit decides them.
            </span>
          </div>
          <div className="rlsCanvasPane">
            <SheetsCanvas
              sheets={canvasSheets(layout, byId, size, bigIds, areas)}
              editable
              alignTools={false}
              crossSheet
              fill
              onMoves={(moves) => setLayout(applyMoves(layout, moves))}
              onOutside={(keys, x, y) => {
                // let go over the list of waiting views: they come off their sheets
                if (!document.elementFromPoint(x, y)?.closest(".rlsPorts")) return false;
                setLayout(takeOff(layout, keys));
                return true;
              }}
              onExternalDrop={(data, sheet, x, y) => {
                const port = data.getData("text/x-rls-port");
                const v = byId.get(port);
                if (!port || !v) return;
                const top = insideBorder(size, x - v.w / 2, y - v.h / 2, v.w, v.h, areas);
                setLayout(place(layout, port, sheet, top.x, top.y));
                return keyOf(sheet, port);
              }}
              toolsExtra={
                layout.sheets.length > 1
                  ? layout.sheets.flatMap((sheet, i) =>
                      sheet.length === 0
                        ? [
                            <button key={`rm${i}`} type="button" className="chip" title="Remove this empty sheet" onClick={() => setLayout(removeSheet(layout, i))}>
                              Remove sheet {i + 1}
                            </button>,
                          ]
                        : [],
                    )
                  : null
              }
            />
          </div>
        </div>
      ) : null}
    </>
  );
}

const portText = (p: Port) => `${p.label} · ${Math.round(p.w)} x ${Math.round(p.h)} mm${p.estimate ? " ~" : ""}`;
