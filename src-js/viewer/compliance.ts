// Colour a plan by how closely each assigned room matches its blueprint.
//
// The reading of a row (bands, the empty and no-score colours) is `ui/compliance.ts`, shared with the blueprints page's
// table. This is only the index by room and the colour of a room that has no assignment. A colour mode of its own rather
// than a `ColourPlan`, for the reason tasks are one: compliance is not a property of a room.
// By model and room id, because a room id is unique only within a model.

import { NO_DATA_COLOUR } from "./colour.js";
import { colourOf, type RoomCompliance } from "../ui/compliance.js";
import type { Room } from "../renderer/types.js";

export const COMPLIANCE_PLAN = "Blueprint compliance";

export type ComplianceIndex = ReadonlyMap<string, RoomCompliance>;

const keyOf = (modelId: string, roomId: string) => JSON.stringify([modelId, roomId]);

export const indexCompliance = (rows: readonly RoomCompliance[]): ComplianceIndex =>
  new Map(rows.map((r) => [keyOf(r.room.model_id, r.room.room_id), r]));

export const complianceOf = (room: Room, index: ComplianceIndex): RoomCompliance | undefined => index.get(keyOf(room.model_id ?? "", room.id));

/** A room with no assignment is "no data", as in every other mode. */
export function complianceColourForRoom(room: Room, index: ComplianceIndex): string {
  const r = complianceOf(room, index);
  return r ? colourOf(r) : NO_DATA_COLOUR;
}
