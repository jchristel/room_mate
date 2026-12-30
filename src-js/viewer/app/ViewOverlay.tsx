// The view tool's layer on the plan: the region the eye can see and the eye itself.
//
// SVG over the plan like the route and the open zones, for the same rule in STRATEGY-BROWSER:
// a translucent fill adds colour without removing the room outline or label beneath it. World
// coordinates with Y flipped, inside the viewBox the renderer keeps in step with the projection.
// Drawn only on the storey the eye stands on: the answer is a plan view at one height.

import type { ViewState } from "../view.js";
import { handleOf } from "./zoneRegistry.js";
import { useViewer } from "./useViewer.js";

export function ViewOverlay({ zoneId, levelId, view }: { zoneId: string; levelId: string | null; view: ViewState | null }) {
  const { payload } = useViewer();
  if (!view || levelId === null || view.result.state !== "done") return null;
  const body = view.result.body;
  const eyeRoom = payload?.rooms?.find((r) => r.id === body.eye.room_id);
  if (!eyeRoom || eyeRoom.level_id !== levelId || body.polygon.length < 3) return null;

  const fitted = handleOf(zoneId)?.fitted;
  const r = fitted ? Math.max(fitted.w, fitted.h) * 0.0055 : 0.5;
  const d = `M${body.polygon.map((p) => `${p.x},${-p.y}`).join("L")}Z`;
  return (
    <g className="view-overlay">
      <path className="view-region" d={d} style={{ fillOpacity: view.opacity / 100 }} />
      <circle className="view-eye" cx={body.eye.at.x} cy={-body.eye.at.y} r={r} />
    </g>
  );
}
