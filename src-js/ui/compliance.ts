// How closely a room matches the blueprint it is assigned: the rule for reading the server's row, shared by the blueprints
// page's table and the viewer's plan colouring so the two cannot disagree about what a score means.
//
// **The score is the server's** (`GET /projects/{id}/blueprint-compliance`, `service::blueprint_compliance`): the share of
// the blueprint's items that are right, a moved one counting half. Only the colour and the words are chosen here.
// A room with no score is a state, not a low number: an empty room has not been furnished yet, and a room the
// blueprint does not fit has no places to compare, so each has a colour of its own.

import { STATUS_COLOUR } from "./status.js";

export interface RoomCompliance {
  assignment_id: string;
  blueprint_id: string;
  blueprint_name: string;
  revision: number;
  current_revision?: number;
  room: { model_id: string; room_id: string };
  room_name: string;
  reading: "audited" | "room_gone" | "error";
  reason?: string;
  state?: "empty" | "untracked" | "tracked" | "mixed" | "cannot_judge";
  score?: number;
  items: number;
  counts: Partial<Record<string, number>>;
}

/** Best first. A room is in the first band whose `min` its score reaches. Only a score of 1 is "complies": a room that is all a
 *  little off scores one half and reads as such. */
export const BANDS: readonly { min: number; colour: string; label: string }[] = [
  { min: 1, colour: STATUS_COLOUR.good, label: "Complies" },
  { min: 0.75, colour: "#a6d96a", label: "75% or more" },
  { min: 0.5, colour: STATUS_COLOUR.middling, label: "50% or more" },
  { min: 0.25, colour: STATUS_COLOUR.poor, label: "25% or more" },
  { min: 0, colour: STATUS_COLOUR.bad, label: "Under 25%" },
];
/** An assigned room with nothing in it yet. */
export const EMPTY_COLOUR = "#74add1";
/** An assigned room with no score: the blueprint does not fit it, or it could not be read. */
export const NO_SCORE_COLOUR = "#8c8c8c";

export const percent = (score: number): string => `${Math.round(score * 100)}%`;

export function colourOf(r: RoomCompliance): string {
  if (r.state === "empty") return EMPTY_COLOUR;
  if (r.score === undefined) return NO_SCORE_COLOUR;
  return (BANDS.find((b) => r.score! >= b.min) ?? BANDS[BANDS.length - 1]!).colour;
}

/** The score in words: "75%", or why there is none. */
export function scoreText(r: RoomCompliance): string {
  if (r.reading === "room_gone") return "room gone";
  if (r.reading === "error") return "not read";
  if (r.state === "empty") return "empty";
  if (r.state === "cannot_judge") return "does not fit";
  return r.score === undefined ? "nothing judged" : percent(r.score);
}

/** The audit's verdict counts grouped into the columns a table can hold. `gone` is an item a task placed that is no longer
 *  there; `extra` is what the room holds that the blueprint has no item for; `other` is there but not as the blueprint has it,
 *  or something else stands in its place. */
export function columns(counts: Partial<Record<string, number>>): { inPlace: number; moved: number; missing: number; gone: number; extra: number; other: number } {
  const n = (...kinds: string[]) => kinds.reduce((sum, k) => sum + (counts[k] ?? 0), 0);
  return {
    inPlace: n("in_place"),
    moved: n("moved"),
    missing: n("missing"),
    gone: n("removed_by_hand", "moved_out", "not_yet_seen"),
    extra: n("extra", "surplus", "foreign", "retired"),
    other: n("kit_differs", "mirror_differs", "parameters_differ", "substituted"),
  };
}
