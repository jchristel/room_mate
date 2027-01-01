// A task's sheets as the preview draws them, and what a person can change on them while the task is queued: where a
// viewport goes (drag it) and which way a 3D view looks (drag the ends of its arrow). Nothing is changed until it is
// saved; the page then shows the task the server answers with.

import { useEffect, useState, useRef } from "react";

import type { SheetLayoutPolicy } from "../ui/sheet/area.js";
import { SheetsPreview } from "../ui/sheet/SheetPreview.js";
import { aimsBody, movesBody, type Aims, type Centres, type Relocated } from "./saveBodies.js";
import { sheetStatus, strandedViews, taskSheetPreviews } from "./sheetPreviews.js";
import type { CameraAimsBody, Task, ViewportMovesBody } from "./types.js";

export interface SheetsProps {
  task: Task;
  /** The project's sheet layout: the usable areas and the room round elevations. */
  layout?: SheetLayoutPolicy | undefined;
  busy: boolean;
  /** Save where viewports were moved (`POST .../viewports`). */
  onMoveViewports(body: ViewportMovesBody): void;
  /** Save the headings the 3D views were aimed along (`POST .../cameras`); the server works out what each hides again. */
  onAimCameras(body: CameraAimsBody): void;
  /** Told whether there are moves or directions not yet saved, so the page can ask before they are lost. */
  onDirty(dirty: boolean): void;
}

export function TaskSheets({ task, layout, busy, onMoveViewports, onAimCameras, onDirty }: SheetsProps) {
  const t = task;
  // centres a person has dragged and not saved, by viewport key; gone when the task is read again
  const [draft, setDraft] = useState<Centres>(new Map());
  // headings a person has set for the 3D views and not saved, by view index
  const [aims, setAims] = useState<Aims>(new Map());
  // set viewports dragged onto another sheet and not saved: the sheet each is now on, by key
  const [onto, setOnto] = useState<Relocated>(new Map());
  // sheets a person chose to remove, by place; taken off when saved, and only while still empty
  const [gone, setGone] = useState<ReadonlySet<number>>(new Set());
  // Which of the two saves is on its way: the task it answers with ends those drafts and leaves the other's.
  const sent = useRef<{ id: string; what: "moves" | "aims" } | null>(null);
  useEffect(() => {
    // A task no longer queued takes no edits, so nothing is kept for it (a failed save leaves `sent` behind).
    const what = t.state === "queued" && sent.current?.id === t.id ? sent.current.what : null;
    sent.current = null;
    if (what !== "aims") {
      setGone(new Set());
      setDraft(new Map());
      setOnto(new Map());
    }
    if (what !== "moves") setAims(new Map());
  }, [t.id, t.updated_at]);
  const saveMoves = (body: ViewportMovesBody) => {
    sent.current = { id: t.id, what: "moves" };
    onMoveViewports(body);
  };
  const saveAims = (body: CameraAimsBody) => {
    sent.current = { id: t.id, what: "aims" };
    onAimCameras(body);
  };
  const unsaved = draft.size + aims.size + onto.size + gone.size > 0;
  useEffect(() => {
    onDirty(unsaved);
    return () => onDirty(false);
  }, [unsaved, onDirty]);
  const previews = taskSheetPreviews(t, draft, aims, onto, layout);
  const fit = sheetStatus(t, draft, aims, onto, layout);
  // only a task still waiting in the queue: a session holds the others and a finished one is history
  const editable = t.state === "queued" && (t.kind === "create_rls" || t.kind === "create_rls_set");
  // views saved past their sheet's edge are drawn on the sheet they are nearest to, so saving puts them there for Revit
  const stranded = editable && t.kind === "create_rls_set" ? strandedViews(t) : null;
  // a sheet may be removed once its views are all moved off it
  const empty = previews.map((p) => p.keys.length === 0);
  const removing = [...gone].filter((i) => empty[i]).sort((a, b) => a - b);
  const body = movesBody(
    t,
    new Map([...(stranded?.centres ?? []), ...draft]),
    new Map([...(stranded?.to ?? []), ...onto]),
    removing,
  );
  const moved = (t.rls?.viewport_moves?.length ?? 0) > 0;
  // the 3D views can be aimed on a task that kept its room's outline, which the server turns them over again against
  const aimable = editable && t.kind === "create_rls" && (t.rls?.room_outline?.length ?? 0) >= 3 && (t.rls?.three_ds?.length ?? 0) > 0;
  const aimBody = aimsBody(t, aims);
  const aimed = (t.rls?.three_ds ?? []).some((c) => c.direction);
  if (previews.length === 0) return null;
  return (
    <>
      <h2>{previews.length === 1 ? "Sheet preview" : `Sheet previews (${previews.length})`}</h2>
      <p className="hint">
        {t.rls_set
          ? "The sheets as the set lays them out. Schedule and 3D sizes are estimates: Revit decides them."
          : "The template's viewports on the paper the task asks for, where the template puts them. The plan, the elevations and the 3D views are sized for this room; schedules keep the template's size, which Revit decides."}
      </p>
      {stranded && stranded.to.size > 0 ? (
        <p className="banner error">
          ⚠ {stranded.to.size} viewport{stranded.to.size === 1 ? " was" : "s were"} saved past the edge of {stranded.to.size === 1 ? "its" : "their"} sheet and {stranded.to.size === 1 ? "is" : "are"} drawn on the sheet nearest. Revit places what is saved, so press Save positions to put {stranded.to.size === 1 ? "it" : "them"} there.
        </p>
      ) : null}
      {fit.state === "clipping" ? (
        <p className="banner error">
          ⚠ {fit.clipped} viewport{fit.clipped === 1 ? "" : "s"} past the sheet's usable area (outlined in red). Revit will place {fit.clipped === 1 ? "it" : "them"} there.
        </p>
      ) : null}
      <div className="sheet-previews">
        <SheetsPreview
          {...(layout && { layout })}
          sheets={previews.map((p, i) => ({
            record: p.record,
            title: removing.includes(i) ? `${p.title}: removed when saved` : p.title,
            ...(p.room && { room: p.room }),
          }))}
          {...(editable && t.kind === "create_rls_set" && previews.length > 1 && {
            toolsExtra: previews.flatMap((_, i) =>
              empty[i]
                ? [
                    <button key={`rm${i}`} type="button" className="chip" title="Take this empty sheet off the task when saved" onClick={() => setGone((cur) => (cur.has(i) ? new Set([...cur].filter((x) => x !== i)) : new Set(cur).add(i)))}>
                      {gone.has(i) ? `Keep sheet ${i + 1}` : `Remove sheet ${i + 1}`}
                    </button>,
                  ]
                : [],
            ),
          })}
          {...(aimable && {
            onAim: (_sheet: number, index: number, heading: [number, number]) => setAims((cur) => new Map(cur).set(index, heading)),
          })}
          {...(editable && {
            // a set's viewports may go to another sheet (the one their centre is nearest); a template's stay on theirs
            ...(t.kind === "create_rls_set" && { crossSheet: true }),
            onMove: (sheet: number, port: number, centre: [number, number], to: number) => {
              const key = previews[sheet]?.keys[port];
              if (!key) return;
              setDraft((cur) => new Map(cur).set(key, centre));
              if (t.kind === "create_rls_set") setOnto((cur) => new Map(cur).set(key, to));
            },
          })}
        />
      </div>
      {editable ? (
        <div className="toolbar">
          <span className="hint">Click a viewport to select it (shift adds; draw a box round several) and drag to move it, onto another sheet too (it goes to the sheet its centre is nearest; the warning above says when it is not whole on one); its size stays. The tools at the right align the selection and snap to a grid.</span>
          <span className="spacer" />
          <button type="button" disabled={busy || (draft.size === 0 && gone.size === 0)} onClick={() => (setDraft(new Map()), setOnto(new Map()), setGone(new Set()))}>
            Discard moves
          </button>
          {t.kind === "create_rls" && moved ? (
            <button type="button" disabled={busy} onClick={() => saveMoves({ moves: [] })}>
              Back to the template's places
            </button>
          ) : null}
          <button type="button" disabled={busy || !body} onClick={() => body && saveMoves(body)}>
            Save positions
          </button>
        </div>
      ) : null}
      {aimable ? (
        <div className="toolbar">
          <span className="hint">Drag either end of a 3D view's green arrow on the plan to turn it. The walls it hides are worked out again when you save.</span>
          <span className="spacer" />
          <button type="button" disabled={busy || aims.size === 0} onClick={() => setAims(new Map())}>
            Discard directions
          </button>
          {aimed ? (
            <button type="button" disabled={busy} onClick={() => saveAims({ cameras: [] })}>
              Back to the template's direction
            </button>
          ) : null}
          <button type="button" disabled={busy || !aimBody} onClick={() => aimBody && saveAims(aimBody)}>
            Save directions
          </button>
        </div>
      ) : null}
    </>
  );
}
