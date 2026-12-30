// The blueprints page, served at /blueprints/.
//
// Left: the project's blueprints, one selected at a time, with New, Import and Export. Centre: the
// room's outline, its FF&E and its edge numbers, with a toggle for item tags. Top: the revision
// timeline. Right: the selected item and its dimension constraints.
//
// **A blueprint is viewed one revision at a time and edited as a DRAFT.** Revisions are
// append-only (plan decision 9), so editing never changes one: the items of the revision being
// viewed are copied into a draft, changed freely, and Save sends them as the NEXT revision. The
// draft is the only mutable thing on the page, and the page says when it has unsaved changes.
//
// **A pending revision is shown read-only.** One that has arrived (an import) is not part of the
// history and nothing pins it; you look at it and accept or reject it on the timeline.
//
// Placing a blueprint in ANOTHER room is the server's resolver, behind the "Assign to rooms" button
// (`Assign.tsx`); the rest of this page edits a blueprint in its own room.

import { useCallback, useEffect, useMemo, useState, type CSSProperties } from "react";

import * as api from "./api.js";
import { Nav } from "../ui/Nav.js";
import { Assign } from "./Assign.js";
import { leftText, movePlan } from "./approve.js";
import { Compliance } from "./Compliance.js";
import { Impact } from "./Impact.js";
import { BlueprintList } from "./BlueprintList.js";
import { Canvas } from "./Canvas.js";
import { ItemTable } from "./ItemTable.js";
import { persistSelection, seedProjectId } from "../ui/common.js";
import { Resizer, usePanelWidth } from "../ui/Resizer.js";
import { attentionReasons } from "./common.js";
import { alignEdge, dominantAngle, rotatePoint } from "./boxEdit.js";
import { sameItems } from "./draft.js";
import { saveJson } from "../ui/file.js";
import { Banners, isUnreachable, useFading } from "../ui/Banner.js";
import { useSaveShortcut, useUnsavedGuard } from "../ui/unsaved.js";
import { fileNameFor, toFile, type Imported } from "./exchange.js";
import { pt, type Pt } from "./geometry.js";
import { DEFAULT_TAG_FIELDS } from "./tagText.js";
import { ImportBlueprint } from "./ImportBlueprint.js";
import { Inspector } from "./Inspector.js";
import { Timeline } from "./Timeline.js";
import type { Blueprint, BlueprintDoor, BlueprintItem, BlueprintSummary, Outline, PendingRevision, ProjectRow } from "./types.js";
import { message } from "../ui/api.js";

type Panel = "none" | "import";


export function App() {
  const [projects, setProjects] = useState<ProjectRow[]>([]);
  const [projectId, setProjectId] = useState<string | null>(null);
  const [rows, setRows] = useState<BlueprintSummary[] | null>(null);
  const [blueprint, setBlueprint] = useState<Blueprint | null>(null);
  const [viewing, setViewing] = useState(1);
  const [pendingView, setPendingView] = useState<PendingRevision | null>(null);
  const [draft, setDraft] = useState<BlueprintItem[]>([]);
  const [selected, setSelected] = useState<ReadonlySet<string>>(new Set());
  const [showTags, setShowTags] = useState(false);
  // What the tags say: the project's `[tags] ffe`, the setting the main viewer's FF&E tags use.
  const [tagFields, setTagFields] = useState<readonly string[]>(DEFAULT_TAG_FIELDS);
  // the property whose value is an item's tag type code (the project's `tag_type_code`), for the item table
  const [typeCodeProperty, setTypeCodeProperty] = useState<string | null>(null);
  const [showExcluded, setShowExcluded] = useState(true);
  // The two side panels' widths: dragged by the handles, kept per browser, and the same on every view of this page.
  const [leftW, setLeftW] = usePanelWidth("blueprints-left", 272, 160, 520);
  const [rightW, setRightW] = usePanelWidth("blueprints-right", 336, 220, 720);
  // The box as edited: its outline and the doors written against it. Null is the revision's own.
  const [boxEdited, setBoxEdited] = useState<{ outline: Outline; doors: BlueprintDoor[] } | null>(null);
  const [boxColour, setBoxColour] = useState(api.DEFAULT_BOX_COLOUR);
  const [aligning, setAligning] = useState(false);
  // The box and the items as they were before each box change, newest last: one gesture, one step back.
  const [steps, setSteps] = useState<{ draft: BlueprintItem[]; box: { outline: Outline; doors: BlueprintDoor[] } | null }[]>([]);
  const [panel, setPanel] = useState<Panel>("none");
  const [assigning, setAssigning] = useState(false);
  const [updating, setUpdating] = useState(false);
  const [comparing, setComparing] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  useFading(notice, setNotice);

  const revision = blueprint?.revisions.find((r) => r.number === viewing) ?? null;
  const dirty = !!revision && !pendingView && (boxEdited !== null || !sameItems(draft, revision.items));
  useUnsavedGuard(dirty);
  const summary = rows?.find((r) => r.id === blueprint?.id) ?? null;
  const stored = pendingView ?? revision;
  const content = stored && !pendingView && boxEdited ? { ...stored, outline: boxEdited.outline, doors: boxEdited.doors } : stored;
  const items = pendingView ? pendingView.items : draft;
  const ring = useMemo(() => (content ? content.outline.coarse.map(pt) : []), [content]);

  // Projects, once.
  useEffect(() => {
    api
      .listProjects()
      .then((rows) => {
        setProjects(rows);
        const first = rows[0];
        if (!first) return;
        const seed = seedProjectId();
        const id = seed && rows.some((p) => p.id === seed) ? seed : first.id;
        setProjectId(id);
        persistSelection(id);
      })
      .catch((e: unknown) => setError(message(e)));
  }, []);

  const refreshRows = useCallback(
    (project: string) => api.listBlueprints(project).then(setRows).catch((e: unknown) => setError(message(e))),
    [],
  );

  const show = useCallback((b: Blueprint, number?: number) => {
    const n = number ?? b.current_revision;
    setBlueprint(b);
    setViewing(n);
    setPendingView(null);
    setDraft(b.revisions.find((r) => r.number === n)?.items ?? []);
    setBoxEdited(null);
    setSteps([]);
    setAligning(false);
    setSelected(new Set());
  }, []);

  useEffect(() => {
    setBlueprint(null);
    setRows(null);
    setPanel("none");
    setAssigning(false);
    if (projectId) void refreshRows(projectId);
  }, [projectId, refreshRows]);

  useEffect(() => {
    setTagFields(DEFAULT_TAG_FIELDS);
    setBoxColour(api.DEFAULT_BOX_COLOUR);
    if (projectId) {
      void api.getTagFields(projectId).then(setTagFields);
      void api.getBoxColour(projectId).then(setBoxColour);
      void api.getTypeCodeProperty(projectId).then(setTypeCodeProperty);
    }
  }, [projectId]);

  /** Ask before throwing an unsaved draft away. */
  const discardOk = (): boolean => !dirty || window.confirm("Discard the unsaved changes to this revision?");

  const open = async (id: string) => {
    if (!projectId || !discardOk()) return;
    setError(null);
    setNotice(null);
    setPanel("none");
    setAssigning(false);
    try {
      show(await api.getBlueprint(projectId, id));
    } catch (e) {
      setError(message(e));
    }
  };

  /** Apply a write's answer: show the blueprint it returns, or say why it was refused. */
  const settle = async (r: api.Sent<Blueprint>, done: string, number?: number): Promise<boolean> => {
    setBusy(false);
    if (!r.ok) {
      setError(r.error);
      return false;
    }
    setError(null);
    setNotice(done);
    show(r.value, number);
    if (projectId) await refreshRows(projectId);
    return true;
  };

  const save = async () => {
    if (!projectId || !blueprint || !revision || !dirty) return;
    const note = window.prompt("A note for the new revision (optional):", "");
    if (note === null) return;
    setBusy(true);
    const r = await api.addRevision(projectId, blueprint.id, blueprint.taken_at, { outline: content?.outline ?? revision.outline, items: draft, doors: content?.doors ?? [] }, note.trim() || null);
    const number = r.ok ? Math.max(...r.value.revisions.map((x) => x.number)) : undefined;
    await settle(r, "Saved as a new revision. The earlier one is untouched.", number);
  };

  const setCurrent = async (n: number) => {
    if (!projectId || !blueprint) return;
    setBusy(true);
    await settle(await api.updateBlueprint(projectId, blueprint.id, blueprint.taken_at, { current_revision: n }), `r${n} is now the current revision.`, n);
  };

  const decide = async (pendingId: number, accept: boolean) => {
    if (!projectId || !blueprint) return;
    setBusy(true);
    const r = await api.decidePending(projectId, blueprint.id, pendingId, blueprint.taken_at, accept);
    await settle(r, accept ? "Accepted: it is the new current revision." : "Rejected. It is kept, marked rejected.");
  };

  /** Accept a pending revision for the approve flow, which carries on from the answer. */
  const acceptPending = async (pendingId: number): Promise<boolean> => {
    if (!projectId || !blueprint) return false;
    setBusy(true);
    const r = await api.decidePending(projectId, blueprint.id, pendingId, blueprint.taken_at, true);
    const number = r.ok ? Math.max(...r.value.revisions.map((x) => x.number)) : undefined;
    return settle(r, "Accepted: it is the new current revision.", number);
  };

  /** Re-pin every assigned room that can take the viewed revision, queuing no task. The impact read says which can,
   *  so the rule is the approve flow's own. */
  const moveRooms = async () => {
    if (!projectId || !blueprint) return;
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const [read, rows] = await Promise.all([api.impact(projectId, blueprint.id, { revision: viewing }), api.listAssignments(projectId)]);
      const { move, leave } = movePlan(read.rooms, viewing);
      const left = leave.length > 0 ? ` Left where they are: ${leftText(leave)}.` : "";
      const rooms = `${move.length} room${move.length === 1 ? "" : "s"}`;
      if (move.length === 0) return setNotice(`No room to move to r${viewing}.${left}`);
      if (!window.confirm(`Move ${rooms} to r${viewing}? No task is queued and nothing changes in Revit.${left}`)) return;
      const byId = new Map(rows.map((a) => [a.id, a] as const));
      const failed: string[] = [];
      for (const r of move) {
        const a = byId.get(r.assignment_id);
        const sent = a ? await api.repin(projectId, a, viewing) : null;
        if (!sent?.ok) failed.push(`${r.room_name}: ${sent ? sent.error : "its assignment is gone"}`);
      }
      const done = move.length - failed.length;
      const said = `Moved ${done} room${done === 1 ? "" : "s"} to r${viewing}.${left}`;
      // The notice is hidden behind an error, so a failure says both.
      if (failed.length > 0) setError(`${said} Not moved: ${failed.join("; ")}`);
      else setNotice(said);
      await refreshRows(projectId);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const rename = async () => {
    if (!projectId || !blueprint) return;
    const name = window.prompt("Rename the blueprint:", blueprint.name);
    if (!name?.trim() || name.trim() === blueprint.name) return;
    setBusy(true);
    await settle(await api.updateBlueprint(projectId, blueprint.id, blueprint.taken_at, { name: name.trim() }), "Renamed.", viewing);
  };

  // A blueprint is never deleted: it is marked not in use, which stops new assignments and suggestions
  // and keeps everything bound to it.
  const toggleUse = async () => {
    if (!projectId || !blueprint) return;
    const inUse = blueprint.in_use !== false;
    setBusy(true);
    await settle(
      await api.updateBlueprint(projectId, blueprint.id, blueprint.taken_at, { in_use: !inUse }),
      inUse ? "Marked not in use: it takes no new assignment and its sheets are not suggested." : "Marked in use.",
      viewing,
    );
  };

  const exportFile = async () => {
    if (!projectId || !blueprint) return;
    // The room, and the sheets and tag rules bound to it.
    const bundle = await api.getBundle(projectId, blueprint.id).catch(() => undefined);
    const file = toFile(blueprint, viewing, projectId, bundle);
    if (!file) return;
    saveJson(fileNameFor(blueprint.name, viewing), file);
    setNotice(`Exported r${viewing}.`);
  };

  const imported = async (r: Imported) => {
    setPanel("none");
    if (!projectId) return;
    await refreshRows(projectId);
    show(r.blueprint);
    setNotice(
      r.kind === "created"
        ? `Imported as a new blueprint, "${r.blueprint.name}".`
        : `"${r.into}" already exists, so the import is waiting on its timeline as a pending revision.`,
    );
  };

  /** Write the draft's items and doors against a new box. The server places them (the page has no
   *  placement rule of its own); the answer becomes the draft, and a save is the usual new revision. */
  const reshape = async (target: { nodes: Pt[] } | { to: "rectangle" | "room" }): Promise<void> => {
    if (!projectId || !content || pendingView) return;
    const wire = "nodes" in target ? { nodes: target.nodes.map(([x, y]) => ({ x, y })) } : target;
    const r = await api.reshape(projectId, { outline: content.outline, items: draft, doors: content.doors ?? [] }, wire);
    if (!r.ok) return setError(r.error);
    setError(null);
    setSteps((s) => [...s, { draft, box: boxEdited }]);
    setDraft(r.value.items);
    setBoxEdited({ outline: r.value.outline, doors: r.value.doors ?? [] });
    setNotice(`The box has ${r.value.outline.coarse.length} nodes. Items kept their place in the room; save to keep it as a new revision.`);
  };

  /** Turn the whole blueprint so the room's walls run along the axes. Only the outlines turn: an item is a
   *  distance along an edge and its facing is measured from the edge, so no recipe changes. */
  const squareUp = () => {
    if (!content || pendingView) return;
    const angle = dominantAngle(content.outline.fine.map(pt));
    if (angle === 0) return setNotice("The room's walls already run along the axes.");
    const turn = (ps: { x: number; y: number }[]) => ps.map((q) => {
      const [x, y] = rotatePoint([q.x, q.y], -angle);
      return { x, y };
    });
    setSteps((s) => [...s, { draft, box: boxEdited }]);
    setBoxEdited({ outline: { coarse: turn(content.outline.coarse), fine: turn(content.outline.fine) }, doors: content.doors ?? [] });
    setNotice(`Turned the blueprint ${(-angle).toFixed(1)}° so its walls run along the axes. Nothing in it moved relative to the walls.`);
  };

  const undoStep = () => {
    const last = steps[steps.length - 1];
    if (!last) return;
    setSteps(steps.slice(0, -1));
    setDraft(last.draft);
    setBoxEdited(last.box);
    setNotice("Undid the last box change.");
  };

  useSaveShortcut(() => {
    if (!busy) void save();
  });

  const select = (id: string | null, additive: boolean) => {
    if (id === null) return setSelected(new Set());
    setSelected((cur) => {
      const next = new Set(additive ? cur : []);
      if (additive && cur.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  return (
    <>
      <header>
        <h1>Blueprints</h1>
        <select
          aria-label="Project"
          value={projectId ?? ""}
          onChange={(e) => {
            if (!discardOk()) return;
            setProjectId(e.target.value);
            persistSelection(e.target.value);
          }}
        >
          {projects.map((p) => (
            <option key={p.id} value={p.id}>
              {p.name}
            </option>
          ))}
        </select>
        <Nav current="blueprints" />
      </header>

      <div className="page" style={{ "--left-w": `${leftW}px`, "--right-w": `${rightW}px` } as CSSProperties}>
        <Resizer side="left" width={leftW} onChange={setLeftW} label="Resize the blueprint list" className="at-left" />
        <Resizer side="right" width={rightW} onChange={setRightW} label="Resize the side panel" className="at-right" />
        <div className="left">
          <BlueprintList
            rows={rows}
            selectedId={blueprint?.id ?? null}
            busy={busy}
            onSelect={(id) => void open(id)}
            onImport={() => setPanel("import")}
            onExport={() => void exportFile()}
            onRename={() => void rename()}
            inUse={blueprint ? blueprint.in_use !== false : true}
            onToggleUse={() => void toggleUse()}
          />
          {projectId && panel === "import" ? (
            <ImportBlueprint project={projectId} projects={projects} existing={rows ?? []} onImported={(r) => void imported(r)} onCancel={() => setPanel("none")} />
          ) : null}
        </div>

        {comparing && projectId && blueprint ? (
          <Compliance project={projectId} blueprint={blueprint} onClose={() => setComparing(false)} />
        ) : updating && projectId && blueprint ? (
          <Impact
            project={projectId}
            blueprint={blueprint}
            target={pendingView ? { pending: pendingView.pending_id } : { revision: viewing }}
            onAccept={(id) => acceptPending(id)}
            onDone={(m) => {
              setNotice(m);
              void refreshRows(projectId);
            }}
            onClose={() => setUpdating(false)}
          />
        ) : assigning && projectId && blueprint ? (
          <Assign project={projectId} blueprint={blueprint} revision={viewing} tagFields={tagFields} onClose={() => setAssigning(false)} />
        ) : (
          <>
            <main>
              <Banners error={error} notice={notice} onRetry={error && isUnreachable(error) ? () => location.reload() : undefined} />
              {blueprint && summary && summary.sheets === 0 ? (
                <p className="banner attention">
                  This blueprint has {attentionReasons(summary)[0]}. It still assigns and populates rooms, but a task cannot create sheets from it.
                  Push it again from Revit with the Blueprint button, choosing its sheets; they are kept in the sheet library, bound to this blueprint.
                </p>
              ) : null}
              {blueprint && content ? (
                <>
                  <Timeline
                    blueprint={blueprint}
                    viewing={viewing}
                    viewingPending={pendingView?.pending_id ?? null}
                    busy={busy}
                    onView={(n) => {
                      if (!discardOk()) return;
                      show(blueprint, n);
                    }}
                    onViewPending={(p) => {
                      if (!discardOk()) return;
                      setPendingView(p);
                      setSelected(new Set());
                    }}
                    onSetCurrent={(n) => void setCurrent(n)}
                    onDecide={(id, accept) => void decide(id, accept)}
                    onMoveRooms={() => void moveRooms()}
                    moveBlocked={
                      pendingView ? "Accept the pending revision first" : dirty ? "Save the changes first" : blueprint.in_use === false ? "A blueprint not in use takes no assignment" : null
                    }
                  />
                  <div className="toolbar">
                    <strong>{blueprint.name}</strong>
                    <span className="sub">
                      {pendingView ? "pending revision (read-only)" : `r${viewing}${viewing === blueprint.current_revision ? " · current" : ""}`} ·{" "}
                      {items.filter((i) => !i.excluded).length} items
                      {items.some((i) => i.excluded) ? `, ${items.filter((i) => i.excluded).length} removed` : ""}
                    </span>
                    <label>
                      <input type="checkbox" checked={showTags} onChange={(e) => setShowTags(e.target.checked)} /> FF&amp;E tags
                    </label>
                    <label>
                      <input type="checkbox" checked={showExcluded} onChange={(e) => setShowExcluded(e.target.checked)} /> removed items
                    </label>
                    <button
                      type="button"
                      disabled={!!pendingView || dirty}
                      title={pendingView ? "Accept the pending revision first" : dirty ? "Save the changes first: an assignment pins a saved revision" : "Place this revision in other rooms"}
                      onClick={() => setAssigning(true)}
                    >
                      Assign to rooms
                    </button>
                    <button type="button" title="Every room this blueprint is assigned to, and how closely it matches" onClick={() => setComparing(true)}>
                      Compare rooms
                    </button>
                    <button
                      type="button"
                      className="primary"
                      disabled={dirty}
                      title={dirty ? "Save the changes first" : "What this revision would change in the rooms it is assigned to; approve it to update or populate them"}
                      onClick={() => setUpdating(true)}
                    >
                      Update / populate assigned rooms
                    </button>
                    {dirty ? (
                      <span className="dirty">
                        Unsaved changes
                        <button type="button" className="primary" disabled={busy} onClick={() => void save()}>
                          Save as new revision
                        </button>
                        <button type="button" disabled={busy} onClick={() => { setDraft(revision?.items ?? []); setBoxEdited(null); setSteps([]); setAligning(false); }}>
                          Discard
                        </button>
                      </span>
                    ) : null}
                  </div>
                  {!pendingView ? (
                    <div className="toolbar box-bar">
                      <strong>Box</strong>
                      <span className="sub">
                        {content.outline.coarse.length} nodes · drag a node (Alt: no snap) or move it with the arrows · double-click the line to add one · double-click a node to remove it
                      </span>
                      <button type="button" title="The rectangle round the room, squared to its walls" onClick={() => void reshape({ to: "rectangle" })}>
                        Rectangle
                      </button>
                      <button type="button" title="The room's own outline, as blueprints were made before they started from a rectangle" onClick={() => void reshape({ to: "room" })}>
                        Room outline
                      </button>
                      <button type="button" title="Turn the whole blueprint so the room's walls run along the axes" onClick={squareUp}>
                        Square up
                      </button>
                      <button type="button" className={aligning ? "on" : ""} aria-pressed={aligning} title="Pick a side of the box, then a wall of the room (dashed): the side is laid along it" onClick={() => setAligning(!aligning)}>
                        Align side with wall
                      </button>
                      <button type="button" disabled={steps.length === 0} onClick={undoStep}>
                        Undo box change
                      </button>
                    </div>
                  ) : null}
                  <Canvas
                    outline={content.outline}
                    items={items}
                    doors={content.doors ?? []}
                    selected={selected}
                    showTags={showTags}
                    tagFields={tagFields}
                    showExcluded={showExcluded}
                    onSelect={select}
                    boxColour={boxColour}
                    {...(pendingView
                      ? {}
                      : {
                          box: {
                            onNodes: (ring: Pt[]) => reshape({ nodes: ring }),
                            onRefuse: (text: string) => setNotice(text),
                            aligning,
                            onAlign: (side: number, wall: number) => {
                              const fine = content.outline.fine.map(pt);
                              const a = fine[wall];
                              const b = fine[(wall + 1) % fine.length];
                              if (!a || !b) return;
                              setAligning(false);
                              void reshape({ nodes: alignEdge(content.outline.coarse.map(pt), side, a, b) });
                            },
                          },
                        })}
                  />
                  <ItemTable items={items} selected={selected} onSelect={select} typeCodeProperty={typeCodeProperty} />
                </>
              ) : (
                <p className="hint empty">{rows?.length ? "Choose a blueprint on the left." : rows ? "No blueprints yet. Make one in Revit with the Blueprint button, or import one here." : ""}</p>
              )}
            </main>

            {blueprint && content ? (
              <Inspector
                items={items}
                ring={ring}
                selected={selected}
                revisions={blueprint.revisions}
                viewing={viewing}
                readOnly={!!pendingView}
                onItems={(next, msg) => {
                  setDraft(next);
                  // A box step holds the items as they were then: going back past this edit would undo it too.
                  setSteps([]);
                  if (msg) setNotice(msg);
                }}
              />
            ) : (
              <aside className="inspector" />
            )}
          </>
        )}
      </div>
    </>
  );
}
