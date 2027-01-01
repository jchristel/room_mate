// The tasks page, served at /tasks/.
//
// Left: the project's tasks, newest first, narrowed by model and by state. Right: the selected task
// (what Revit is told, the findings, and each attempt with what the session said). A person can dismiss
// a task or put it back in the queue; dismissing and resending are the only writes here. **Populate and update
// tasks are made on the blueprints page** (`blueprints/MakeTasks.tsx`), beside the blueprint and its rooms, and room
// layout sheet tasks in the viewer's RLS tool; this page lists and reads what they made. A Revit session asks for and reports tasks over its own endpoints,
// so the list is read again every few seconds to show what it did.
//
// A task is a RECORD (plan decision 21): it holds what Revit is told as of when it was made. The
// resolver is not asked again here.

import { useCallback, useEffect, useRef, useState } from "react";

import * as api from "./api.js";
import { Nav } from "../ui/Nav.js";
import { persistSelection, seedProjectId } from "../ui/common.js";
import { TaskDetail } from "./TaskDetail.js";
import { TaskList } from "./TaskList.js";
import { MultiPanel, useSelection } from "../ui/Selection.js";
import { canDismiss, canResend, confirmText, roomsLabel, shownTasks } from "./model.js";
import { Banners, useFading } from "../ui/Banner.js";
import { pollWhileVisible } from "../ui/poll.js";
import { discardOk, useUnsavedGuard } from "../ui/unsaved.js";
import { useReadSheetLayout } from "../ui/sheet/area.js";
import { sheetStatus, type SheetStatus } from "./sheetPreviews.js";
import type { ProjectRow, Task, TaskState, TaskSummary, ViewportMovesBody, CameraAimsBody } from "./types.js";
import { message } from "../ui/api.js";

const POLL_MS = 8000;
/** Full tasks read at once to look at their sheets. */
const LOOK_AT_ONCE = 4;

export function App() {
  const [projects, setProjects] = useState<ProjectRow[]>([]);
  const [projectId, setProjectId] = useState<string | null>(null);
  const [rows, setRows] = useState<TaskSummary[] | null>(null);
  const [selected, setSelected] = useState<Task | null>(null);
  const [model, setModel] = useState("");
  const [states, setStates] = useState<ReadonlySet<TaskState>>(new Set());
  const [onlyWarnings, setOnlyWarnings] = useState(false);
  const [filter, setFilter] = useState("");
  // What each queued sheet task looks like against its paper, keyed by task and stamped with the `updated_at` it was read at.
  const [status, setStatus] = useState<ReadonlyMap<string, SheetStatus & { at: string }>>(new Map());
  const selection = useSelection();
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  useFading(notice, setNotice);
  const [error, setError] = useState<string | null>(null);
  // Why the list could not be read, apart from why an action failed: the next good read clears it.
  const [loadError, setLoadError] = useState<string | null>(null);
  const [dirty, setDirty] = useState(false);
  // what each library sheet is called, so a task names its sheet and not the id it is stored under
  const [libraryNames, setLibraryNames] = useState<ReadonlyMap<string, string>>(new Map());
  useUnsavedGuard(dirty);
  const mayLeave = () => discardOk(dirty, "these sheets");

  useEffect(() => {
    api
      .listProjects()
      .then((list) => {
        setProjects(list);
        const first = list[0];
        if (!first) return;
        const seed = seedProjectId();
        const id = seed && list.some((p) => p.id === seed) ? seed : first.id;
        setProjectId(id);
        persistSelection(id);
      })
      .catch((e: unknown) => setLoadError(message(e)));
  }, []);

  const refresh = useCallback(
    (project: string) =>
      api
        .listTasks(project)
        .then((list) => {
          setRows(list);
          setLoadError(null);
        })
        .catch((e: unknown) => setLoadError(message(e))),
    [],
  );

  // A new project: start clean, read its tasks, and keep reading them.
  useEffect(() => {
    setRows(null);
    setSelected(null);
    setModel("");
    setStatus(new Map());
    if (!projectId) return;
    void refresh(projectId);
    return pollWhileVisible(() => void refresh(projectId), POLL_MS);
  }, [projectId, refresh]);

  // Look at the sheets of every queued task that makes some: a list row has no viewports, so the whole task is read
  // once per version (a task is a record, and `updated_at` moves when it does) and judged by `sheetStatus`. A read
  // already under way is not started again by the next poll, and one that finishes after a project change is dropped.
  const looking = useRef(new Set<string>());
  // null until read: a task judged before then would be judged against the whole sheet, and not looked at again
  const read = useReadSheetLayout(projectId);
  const areas = read ?? undefined;
  const current = useRef<string | null>(null);
  current.current = projectId;
  useEffect(() => {
    if (!projectId || !rows || !areas) return;
    const queue = rows.filter(
      (r) => r.state === "queued" && (r.kind === "create_rls" || r.kind === "create_rls_set") && status.get(r.id)?.at !== r.updated_at && !looking.current.has(`${projectId}/${r.id}@${r.updated_at}`),
    );
    for (const r of queue) looking.current.add(`${projectId}/${r.id}@${r.updated_at}`);
    const worker = async () => {
      for (let r = queue.shift(); r; r = queue.shift()) {
        const key = `${projectId}/${r.id}@${r.updated_at}`;
        try {
          const s = sheetStatus(await api.getTask(projectId, r.id), undefined, undefined, undefined, areas);
          if (current.current === projectId) setStatus((cur) => new Map(cur).set(r.id, { ...s, at: r.updated_at }));
        } catch {
          // a task that cannot be read now is looked at again on the next poll
        } finally {
          looking.current.delete(key);
        }
      }
    };
    for (let i = 0, n = Math.min(LOOK_AT_ONCE, queue.length); i < n; i += 1) void worker();
  }, [projectId, rows, status, areas]);

  const sheetId = selected?.library_sheet_id;
  useEffect(() => {
    if (!projectId || !sheetId) return;
    // a failed read leaves the id showing
    api.listSheets(projectId).then((list) => setLibraryNames(new Map(list.map((s) => [s.id, `${s.sheet_number} ${s.sheet_name}`])))).catch(() => {});
  }, [projectId, sheetId]);

  // Keep the open task in step with the list: the session may have reported on it.
  const updatedAt = rows?.find((r) => r.id === selected?.id)?.updated_at;
  useEffect(() => {
    // With moves not yet saved the task on screen is left as it is: reading it again would drop them.
    if (dirty || !projectId || !selected || !updatedAt || updatedAt === selected.updated_at) return;
    api.getTask(projectId, selected.id).then(setSelected).catch((e: unknown) => setError(message(e)));
  }, [projectId, selected, updatedAt, dirty]);

  const open = async (id: string) => {
    // The task already open has nothing to read again, and asking to discard for it would discard nothing.
    if (!projectId || (dirty && id === selected?.id) || !mayLeave()) return;
    setError(null);
    setNotice(null);
    try {
      setSelected(await api.getTask(projectId, id));
    } catch (e) {
      setError(message(e));
    }
  };

  const act = async (what: "dismiss" | "resend") => {
    if (!projectId || !selected || !mayLeave()) return;
    const ask = confirmText(what, [selected.state]);
    if (ask && !window.confirm(ask)) return;
    setBusy(true);
    const r = await (what === "dismiss" ? api.dismiss(projectId, selected.id) : api.resend(projectId, selected.id));
    setBusy(false);
    if (!r.ok) return setError(r.error);
    setError(null);
    setNotice(what === "dismiss" ? "Dismissed." : "Put back in the queue.");
    setSelected(r.value);
    void refresh(projectId);
  };

  // Several tasks at once. Only the ticked tasks the action applies to are sent; the rest are left as they are.
  const actOnPicked = async (what: "dismiss" | "resend") => {
    if (!projectId) return;
    const can = what === "dismiss" ? canDismiss : canResend;
    const todo = (rows ?? []).filter((t) => selection.picked.has(t.id) && can(t.state));
    if (todo.length === 0) return;
    const ask = confirmText(what, todo.map((t) => t.state));
    if (ask && !window.confirm(ask)) return;
    setBusy(true);
    const failed: string[] = [];
    for (const t of todo) {
      const r = await (what === "dismiss" ? api.dismiss(projectId, t.id) : api.resend(projectId, t.id));
      if (!r.ok) failed.push(`${roomsLabel(t)}: ${r.error}`);
    }
    setBusy(false);
    const done = todo.length - failed.length;
    setError(failed.length > 0 ? `Not ${what === "dismiss" ? "dismissed" : "resent"}: ${failed.join("; ")}` : null);
    setNotice(`${done} task${done === 1 ? "" : "s"} ${what === "dismiss" ? "dismissed" : "put back in the queue"}.`);
    void refresh(projectId);
  };

  // Only what is still in the list counts: a task can leave it between polls.
  const ticked = (rows ?? []).filter((t) => selection.picked.has(t.id));
  const shown = shownTasks(rows ?? [], { model, states, onlyWarnings, text: filter, warns: (id) => status.get(id)?.state === "clipping" });

  const aimCameras = async (body: CameraAimsBody) => {
    if (!projectId || !selected) return;
    setBusy(true);
    const r = await api.aimCameras(projectId, selected.id, body);
    setBusy(false);
    if (!r.ok) return setError(r.error);
    setError(null);
    setNotice("Directions saved.");
    setSelected(r.value);
    void refresh(projectId);
  };

  const moveViewports = async (body: ViewportMovesBody) => {
    if (!projectId || !selected) return;
    setBusy(true);
    const r = await api.moveViewports(projectId, selected.id, body);
    setBusy(false);
    if (!r.ok) return setError(r.error);
    setError(null);
    setNotice("Positions saved.");
    setSelected(r.value);
    void refresh(projectId);
  };

  const toggleState = (s: TaskState) =>
    setStates((cur) => {
      const n = new Set(cur);
      if (n.has(s)) n.delete(s);
      else n.add(s);
      return n;
    });

  return (
    <>
      <header>
        <h1>Tasks</h1>
        <select
          aria-label="Project"
          value={projectId ?? ""}
          onChange={(e) => {
            if (!mayLeave()) return;
            setProjectId(e.target.value);
            selection.set([]);
            persistSelection(e.target.value);
          }}
        >
          {projects.map((p) => (
            <option key={p.id} value={p.id}>
              {p.name}
            </option>
          ))}
        </select>
        <Nav current="tasks" />
      </header>
      <div className="page">
        <TaskList
          rows={rows}
          selectedId={selected?.id ?? null}
          model={model}
          states={states}
          status={status}
          onlyWarnings={onlyWarnings}
          onOnlyWarnings={setOnlyWarnings}
          onModel={setModel}
          onToggleState={toggleState}
          onSelect={(id) => void open(id)}
          failed={loadError !== null}
          selection={{ ...selection, setMulti: (on: boolean) => mayLeave() && selection.setMulti(on) }}
          shown={shown}
          filter={filter}
          onFilter={setFilter}
        />
        <main>
          <Banners error={loadError ?? error} notice={notice} onRetry={loadError && projectId ? () => void refresh(projectId) : loadError ? () => location.reload() : undefined} />
          {dirty && updatedAt && selected && updatedAt !== selected.updated_at ? (
            <p className="banner">This task changed since you started moving things. Save or discard your moves to see it.</p>
          ) : null}
          {selection.multi ? (
            <MultiPanel
              noun="task"
              shown={shown.length}
              ticked={ticked.length}
              busy={busy}
              onAll={() => selection.set(shown.map((t) => t.id))}
              onNone={() => selection.set([])}
              hint='Tick tasks on the left. A task an action does not apply to (resending one already queued, dismissing one already dismissed) is skipped. Switch "Select several" off to see one task.'
            >
              <button type="button" disabled={busy || ticked.every((t) => !canResend(t.state))} onClick={() => void actOnPicked("resend")}>
                Resend {ticked.filter((t) => canResend(t.state)).length}
              </button>
              <button type="button" className="danger" disabled={busy || ticked.every((t) => !canDismiss(t.state))} onClick={() => void actOnPicked("dismiss")}>
                Dismiss {ticked.filter((t) => canDismiss(t.state)).length}
              </button>
            </MultiPanel>
          ) : selected ? (
            <TaskDetail task={selected} layout={areas} busy={busy} onDismiss={() => void act("dismiss")} onResend={() => void act("resend")} onMoveViewports={(b) => void moveViewports(b)} onAimCameras={(b) => void aimCameras(b)} onDirty={setDirty} librarySheet={selected.library_sheet_id ? libraryNames.get(selected.library_sheet_id) : undefined} />
          ) : (
            <p className="hint empty">Choose a task on the left. Tasks are made on the blueprints page.</p>
          )}
        </main>
      </div>
    </>
  );
}
