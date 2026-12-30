// The view tool's bar: where the eye is, how high, how far it looks, and what it sees.
//
// Mounted inside a zone beside the route and reach bars, and renders nothing while the tool is
// off. A click on a room puts the eye there (a plan click puts it at the click), and the bar asks
// the server by itself: the answer is a fan of rays, cheap enough that waiting for a "Measure"
// button would only hide it. An edit to a number waits a moment so a half-typed 1.7 is not asked
// as 1, and any change to what is asked clears the answer so the plan never shows a stale one.

import { useEffect } from "react";

import { describeView, problem, type ViewState } from "../view.js";
import { abortView, currentView, lookFromEye } from "./viewMeasure.js";
import { patchZoneView, setZoneViewMode, type ZoneRow } from "./store.js";
import { useViewer } from "./useViewer.js";

/** How long a typed number rests before it is asked. */
const TYPING_MS = 350;

export function ViewPanel({ zone }: { zone: ZoneRow }) {
  const { scope, payload, toolFocus } = useViewer();
  const view = zone.view;
  const zoneId = zone.id;
  const active = view !== null;
  const asked = view ? `${view.eye?.roomId}|${view.eye?.at?.x}|${view.eye?.at?.y}|${view.height}|${view.range}` : "";

  const edit = (patch: Partial<ViewState>, keepAnswer = false) => {
    const now = currentView(zoneId);
    if (!now) return;
    abortView(zoneId);
    patchZoneView(zoneId, { ...now, ...patch, ...(keepAnswer ? {} : { result: { state: "idle" } }) });
  };

  // Ask whenever what is asked changes and can be asked.
  useEffect(() => {
    if (!active) return;
    const now = currentView(zoneId);
    if (!now || problem(now) !== null) return;
    const timer = window.setTimeout(() => void lookFromEye(zoneId, scope), TYPING_MS);
    return () => window.clearTimeout(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [active, asked, scope.projectId, scope.building, scope.milestone]);

  // Leaving a scope forgets the eye: a room id means a room in THAT project.
  useEffect(() => {
    if (!active) return;
    abortView(zoneId);
    const now = currentView(zoneId);
    if (now) patchZoneView(zoneId, { ...now, eye: null, result: { state: "idle" } });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [active, scope.projectId, scope.building, scope.milestone]);

  useEffect(() => () => abortView(zoneId), [zoneId]);

  // Escape leaves the tool, like every other transient thing on this page.
  useEffect(() => {
    if (!active) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && toolFocus === zoneId) setZoneViewMode(zoneId, false);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [active, toolFocus, zoneId]);

  if (!view) return null;
  const why = problem(view);
  const eyeRoom = view.eye ? payload?.rooms?.find((r) => r.id === view.eye!.roomId) : undefined;
  const done = view.result.state === "done" ? view.result.body : null;
  return (
    <div className="routeBar viewBar">
      <strong>View</strong>
      {view.eye ? (
        <span className="chip on" title={`${view.eye.roomId}${view.eye.at ? " (point set)" : " (room centre)"}`}>
          {eyeRoom?.name || view.eye.roomId}
        </span>
      ) : (
        <span className="meta">click a room to stand in</span>
      )}
      <label title="The eye's height above the floor, in metres (1.7 standing, 1.2 seated).">
        eye{" "}
        <input
          className="zoneName widthInput"
          inputMode="decimal"
          value={view.height}
          onChange={(e) => edit({ height: e.target.value })}
          aria-label="Eye height in metres"
          placeholder="eye m"
        />
      </label>
      <label title="How far to look, in metres.">
        range{" "}
        <input
          className="zoneName widthInput"
          inputMode="decimal"
          value={view.range}
          onChange={(e) => edit({ range: e.target.value })}
          aria-label="Range in metres"
          placeholder="range m"
        />
      </label>
      <label title="How opaque the visible region is. Lower shows more of the plan beneath it.">
        opacity{" "}
        <input
          type="range"
          min={10}
          max={100}
          value={view.opacity}
          onChange={(e) => edit({ opacity: Number(e.target.value) }, true)}
          aria-label="Visible region opacity"
        />
      </label>
      <span className="routeResult">{view.eye && why ? why : describeView(view.result)}</span>
      {done?.note ? <span className="meta">{done.note}</span> : null}
      <button className="chip" title="Leave the view tool (Esc)" onClick={() => setZoneViewMode(zoneId, false)}>
        Close
      </button>
    </div>
  );
}
