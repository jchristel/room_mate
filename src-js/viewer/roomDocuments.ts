// Which sheets and blueprints each room has, and the two plan colourings made of them.
//
// **The rule is the server's** (`GET /projects/{id}/room-documents`): what counts, and whether it came from a Revit
// push or from a task, is decided there so the plan and the reports cannot disagree. This only indexes and colours.
//
// Has-or-has-not only: how many sheets a room has is not what the plan is read for, and the room panel lists them.
// Colour modes of their own rather than a `ColourPlan`, for the reason tasks are one: neither is a property of a room.
// By model and room id, because a room id is unique only within a model.

import { STATUS_COLOUR } from "../ui/status.js";
import { NO_DATA_COLOUR } from "./colour.js";
import type { Room } from "../renderer/types.js";

export const SHEETS_PLAN = "Room sheets";
export const BLUEPRINT_PLAN = "Room blueprints";

export type DocumentsPlan = typeof SHEETS_PLAN | typeof BLUEPRINT_PLAN;

export const isDocumentsPlan = (name: string | null): name is DocumentsPlan => name === SHEETS_PLAN || name === BLUEPRINT_PLAN;

export const DOCUMENTS_KEY: Readonly<Record<DocumentsPlan, { colour: string; has: string; none: string }>> = {
  [SHEETS_PLAN]: { colour: STATUS_COLOUR.good, has: "Has a sheet", none: "No sheet" },
  [BLUEPRINT_PLAN]: { colour: STATUS_COLOUR.waiting, has: "Has a blueprint", none: "No blueprint" },
};

export interface RoomDocument {
  name: string;
  from_revit: boolean;
  from_task: boolean;
}

export interface RoomDocuments {
  sheets: RoomDocument[];
  blueprints: RoomDocument[];
}

export interface DocumentRow extends RoomDocuments {
  model_id: string;
  room_id: string;
}

export type DocumentIndex = ReadonlyMap<string, RoomDocuments>;

const keyOf = (modelId: string, roomId: string) => JSON.stringify([modelId, roomId]);

export const indexDocuments = (rows: readonly DocumentRow[]): DocumentIndex => new Map(rows.map((r) => [keyOf(r.model_id, r.room_id), r]));

export function documentsOf(room: Room, index: DocumentIndex): RoomDocuments {
  return index.get(keyOf(room.model_id ?? "", room.id)) ?? { sheets: [], blueprints: [] };
}

/** "From Revit", "From Task", or both: the words the report's `_from` columns use. */
export function originOf(d: RoomDocument): string {
  if (d.from_revit && d.from_task) return "From Revit and From Task";
  return d.from_task ? "From Task" : "From Revit";
}

/** "R-1 (From Revit), R-2 (From Task)", or "none". */
export const describeDocuments = (list: readonly RoomDocument[]): string => list.map((d) => `${d.name} (${originOf(d)})`).join(", ") || "none";

export function documentColourForRoom(room: Room, plan: DocumentsPlan, index: DocumentIndex): string {
  const d = documentsOf(room, index);
  const has = (plan === SHEETS_PLAN ? d.sheets : d.blueprints).length > 0;
  return has ? DOCUMENTS_KEY[plan].colour : NO_DATA_COLOUR;
}
