// The view tool's rules, with no store and no DOM.
//
// A view is one eye: a room, where in it when a plan click said so, an eye height and a
// range. The server answers (`POST /projects/{id}/field-of-view`) with the region that
// eye can see at that height and the rooms and walls involved. What lives here is the
// part that is a RULE rather than plumbing: what a click does to the eye, how the typed
// numbers become the request, and how the answer reads in a sentence. Pure for the
// reason `route.ts` and `reach.ts` are.

import type { PlanPoint } from "./route.js";
import type { Scope } from "./scope.js";

/** The eye: a room, and where in it when a plan click set that (else the room's centre). */
export interface ViewEye {
  roomId: string;
  at: PlanPoint | null;
}

/** The parts of the server's answer the page reads (`service::field_of_view::FieldOfView`). */
export interface ViewBody {
  eye: { room_id: string; model_id?: string; name: string; level_id: string; at: PlanPoint; height_mm: number };
  range_mm: number;
  /** The eye, then the end of each ray, in the plan frame (feet, y up). */
  polygon: PlanPoint[];
  visible_area_m2: number;
  farthest_mm: number;
  nearest_mm: number;
  open_rays: number;
  blocked_rays: number;
  walls_pushed: boolean;
  walls_without_heights: number;
  doors_open: boolean;
  rooms: { room_id: string; name: string; visible_fraction: number }[];
  blockers: { wall_id: string; rays: number; uncertain: boolean }[];
  /** What is special about this answer; absent when nothing is. */
  note?: string;
  /** What the method never models, the same every time. */
  limits?: string;
}

export type ViewResult =
  | { state: "idle" }
  | { state: "loading" }
  | { state: "error"; message: string }
  | { state: "done"; body: ViewBody };

export interface ViewState {
  eye: ViewEye | null;
  /** The eye's height above the floor in metres, as typed. */
  height: string;
  /** How far to look in metres, as typed. */
  range: string;
  /** Whether doors let the view through. Windows always do: see `service::field_of_view`. */
  doorsOpen: boolean;
  /** How opaque the visible region is, in percent. */
  opacity: number;
  result: ViewResult;
}

/** The server's own bounds, in mm, repeated so a bad number is said here and not as a 400. */
const MAX_HEIGHT_MM = 10_000;
const MAX_RANGE_MM = 1_000_000;

export function newView(): ViewState {
  return { eye: null, height: "1.7", range: "30", doorsOpen: true, opacity: 25, result: { state: "idle" } };
}

/**
 * What a room click does: the eye goes where it was clicked. Unlike reach there is one
 * eye, so a second click MOVES it rather than adding a source, and clicking the room the
 * eye is already in without a point (a grid row, a search chip) leaves it where it is.
 */
export function pickEye(state: ViewState, roomId: string, at: PlanPoint | null = null): ViewState {
  if (at === null && state.eye?.roomId === roomId) return state;
  return { ...state, eye: { roomId, at }, result: { state: "idle" } };
}

/** A typed length in metres as millimetres: a number, `"bad"` when it is not a positive one, `null` when blank. */
export function parseMetres(text: string): number | "bad" | null {
  const t = text.trim();
  if (t === "") return null;
  const n = Number(t);
  return Number.isFinite(n) && n > 0 ? Math.round(n * 1000) : "bad";
}

/** Why the request cannot be made yet, in the reader's words, or `null` when it can. */
export function problem(state: ViewState): string | null {
  if (!state.eye) return "Click a room to stand in.";
  const h = parseMetres(state.height);
  if (h === null || h === "bad" || h > MAX_HEIGHT_MM) return `Eye height must be a length in metres, up to ${MAX_HEIGHT_MM / 1000}.`;
  const r = parseMetres(state.range);
  if (r === null || r === "bad" || r > MAX_RANGE_MM) return `Range must be a length in metres, up to ${MAX_RANGE_MM / 1000}.`;
  return null;
}

/** The URL and body of the request, or `null` when it cannot be made. */
export function viewRequest(scope: Scope, state: ViewState): { url: string; body: string } | null {
  if (!scope.projectId || !state.eye || problem(state) !== null) return null;
  const body = {
    room_id: state.eye.roomId,
    ...(state.eye.at ? { x: state.eye.at.x, y: state.eye.at.y } : {}),
    eye_height_mm: parseMetres(state.height),
    range_mm: parseMetres(state.range),
    doors_open: state.doorsOpen,
    ...(scope.building ? { building: scope.building } : {}),
    ...(scope.milestone ? { milestone: scope.milestone } : {}),
  };
  return { url: `/projects/${encodeURIComponent(scope.projectId)}/field-of-view`, body: JSON.stringify(body) };
}

/** The rooms the eye sees other than its own, most seen first, as `{ id, name, percent }`. */
export function seenRooms(body: ViewBody): { id: string; name: string; percent: number }[] {
  return body.rooms
    .filter((r) => r.room_id !== body.eye.room_id)
    .map((r) => ({ id: r.room_id, name: r.name, percent: Math.round(r.visible_fraction * 100) }))
    .sort((a, b) => b.percent - a.percent);
}

/** The answer as one line. */
export function describeView(result: ViewResult): string {
  switch (result.state) {
    case "idle":
      return "";
    case "loading":
      return "Looking…";
    case "error":
      return result.message;
    case "done": {
      const b = result.body;
      const seen = seenRooms(b).length;
      const far = (b.farthest_mm / 1000).toFixed(1);
      return `${b.visible_area_m2.toFixed(1)} m² seen, out to ${far} m, ${seen} other room${seen === 1 ? "" : "s"} in view`;
    }
  }
}
