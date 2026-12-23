// The blueprint endpoints, as the page calls them. Every write names the `taken_at` it read
// (`base`), and a 409 is shown to the person verbatim: two people editing one layout is the
// ordinary case for authored data, and the last writer winning unseen is what would make
// anyone distrust it.

import { send, projectBase as base, type Sent } from "../ui/api.js";

export type { Sent };
import { apiGet } from "../ui/common.js";
import type { AuditView } from "./roomLooks.js";
import type { RoomCompliance } from "../ui/compliance.js";
import { DEFAULT_TAG_FIELDS, tagFieldsOf } from "./tagText.js";
import type {
  Bundle,
  AssignmentRow,
  AssignOutcome,
  Blueprint,
  BlueprintImpact,
  BlueprintSummary,
  ItemAddition,
  ItemOverride,
  Mapping,
  UpdateMode,
  Made,
  Point,
  ProjectRow,
  ResolveResponse,
  RevisionContent,
  RoomRow,
  RoomSolve,
  SourceRoom,
} from "./types.js";


/** The project's `[tags] ffe` fields: the setting the main viewer's FF&E tags use. A project whose settings cannot
 *  be read gets the default, as the viewer does. */
export const getTagFields = (project: string): Promise<readonly string[]> =>
  apiGet<unknown>(`/api/settings/resolve/${encodeURIComponent(project)}`).then(tagFieldsOf, () => DEFAULT_TAG_FIELDS);

/** The property that holds an item's tag type code, `tag_type_code` in the project's settings; null when the project names none. */
export const getTypeCodeProperty = (project: string): Promise<string | null> =>
  apiGet<{ settings?: { tag_type_code?: unknown } }>(`/api/settings/resolve/${encodeURIComponent(project)}`).then(
    (r) => (typeof r.settings?.tag_type_code === "string" && r.settings.tag_type_code.trim() ? r.settings.tag_type_code.trim() : null),
    () => null,
  );

/** The colour the blueprint box is drawn in: `[appearance] blueprint_box`, else a blue. */
export const DEFAULT_BOX_COLOUR = "#2563eb";
export const getBoxColour = (project: string): Promise<string> =>
  apiGet<{ settings?: { appearance?: { blueprint_box?: unknown } } }>(`/api/settings/resolve/${encodeURIComponent(project)}`).then(
    (r) => (typeof r.settings?.appearance?.blueprint_box === "string" && r.settings.appearance.blueprint_box ? r.settings.appearance.blueprint_box : DEFAULT_BOX_COLOUR),
    () => DEFAULT_BOX_COLOUR,
  );

/** The content written again against an edited box: the items and doors keep their place in the room and
 *  become recipes against the new edges. A read of a draft; nothing is stored. */
export const reshape = (project: string, content: RevisionContent, target: { nodes: Point[] } | { to: "rectangle" | "room" }) =>
  send<RevisionContent>("POST", `${base(project)}/blueprints/reshape`, { content, ...target });

export const listProjects = () => apiGet<ProjectRow[]>("/projects");
export const listBlueprints = (project: string) => apiGet<BlueprintSummary[]>(`${base(project)}/blueprints`);
export const getBlueprint = (project: string, id: string) =>
  apiGet<Blueprint>(`${base(project)}/blueprints/${encodeURIComponent(id)}`);

/** The plan's rooms. A row names no model, so a room is addressed by id alone and the server
 *  looks it up (refusing, naming the models, if more than one has it). */
export const listRooms = (project: string) =>
  apiGet<{ rooms: RoomRow[]; levels: { id: string; name: string }[] }>(`/rooms?project=${encodeURIComponent(project)}`);

export const createBlueprint = (project: string, name: string, source: SourceRoom | null, content: RevisionContent, note?: string, bundle?: Bundle) =>
  send<Blueprint>("POST", `${base(project)}/blueprints`, { name, source, note, bundle, ...content });

/** The sheets and tag rules bound to a blueprint, for Export. */
export const getBundle = (project: string, id: string) =>
  apiGet<Bundle>(`${base(project)}/blueprints/${encodeURIComponent(id)}/bundle`);

export const addRevision = (project: string, id: string, baseStamp: string, content: RevisionContent, note: string | null) =>
  send<Blueprint>("POST", `${base(project)}/blueprints/${encodeURIComponent(id)}/revisions`, {
    base: baseStamp,
    note,
    make_current: true,
    ...content,
  });

export const updateBlueprint = (
  project: string,
  id: string,
  baseStamp: string,
  patch: { name?: string; current_revision?: number; in_use?: boolean },
) => send<Blueprint>("PUT", `${base(project)}/blueprints/${encodeURIComponent(id)}`, { base: baseStamp, ...patch });

export const pushPending = (project: string, id: string, origin: string, content: RevisionContent, note?: string, bundle?: Bundle) =>
  send<Blueprint>("POST", `${base(project)}/blueprints/${encodeURIComponent(id)}/pending`, { origin, note, bundle, ...content });

export const decidePending = (project: string, id: string, pendingId: number, baseStamp: string, accept: boolean) =>
  send<Blueprint>(
    "POST",
    `${base(project)}/blueprints/${encodeURIComponent(id)}/pending/${pendingId}/${accept ? "accept" : "reject"}`,
    { base: baseStamp },
  );

/** Where a blueprint revision's items go in one room. A read: nothing is stored. */
export const resolve = (project: string, id: string, roomId: string, revision: number, mapping: Mapping, overrides?: string, additions?: string) => {
  const q = new URLSearchParams({ room_id: roomId, revision: String(revision) });
  if (mapping.frame) q.set("frame", JSON.stringify(mapping.frame));
  else if (mapping.edge_map) q.set("edge_map", mapping.edge_map.join(","));
  else if (mapping.shift !== undefined) q.set("shift", String(mapping.shift));
  if (overrides) q.set("overrides", overrides);
  if (additions) q.set("additions", additions);
  return apiGet<ResolveResponse>(`${base(project)}/blueprints/${encodeURIComponent(id)}/resolve?${q.toString()}`);
};

export const listAssignments = (project: string) => apiGet<AssignmentRow[]>(`${base(project)}/assignments`);

/** Put a blueprint revision in a room, replacing the room's assignment if it has one. */
export const assign = (project: string, blueprintId: string, revision: number, roomId: string, mapping: Mapping, note?: string, overrides: ItemOverride[] = [], additions: ItemAddition[] = [], modelId?: string) =>
  send<unknown>("POST", `${base(project)}/assignments`, { blueprint_id: blueprintId, revision, room_id: roomId, model_id: modelId, mapping, note, overrides, additions });

/** Re-pin a room's assignment at another revision, sending its own mapping, note, nudges and additions again. */
export const repin = (project: string, a: AssignmentRow, revision: number) =>
  assign(project, a.blueprint_id, revision, a.room.room_id, a.mapping, a.note ?? undefined, a.overrides ?? [], a.additions ?? [], a.room.model_id);

export const deleteAssignment = (project: string, id: string) =>
  send<null>("DELETE", `${base(project)}/assignments/${encodeURIComponent(id)}`, null);

/** How a revision does in each of several rooms at the best fit. A read: nothing is stored. */
export const solve = (project: string, id: string, revision: number, roomIds: string[]) =>
  send<RoomSolve[]>("POST", `${base(project)}/blueprints/${encodeURIComponent(id)}/solve`, { revision, room_ids: roomIds });

/** Put a revision in each of several rooms at the best fit, replacing each room's assignment. */
export const assignMany = (project: string, blueprintId: string, revision: number, roomIds: string[], note?: string) =>
  send<AssignOutcome[]>("POST", `${base(project)}/assignments/many`, { blueprint_id: blueprintId, revision, room_ids: roomIds, note });

/** What moving the blueprint's assignments to an accepted revision, or to a pushed one still pending, would change in
 *  each room. A dry run: nothing is stored or queued. */
export const impact = (project: string, id: string, target: { revision?: number; pending?: number }) => {
  const q = new URLSearchParams();
  if (target.pending !== undefined) q.set("pending", String(target.pending));
  else if (target.revision !== undefined) q.set("revision", String(target.revision));
  return apiGet<BlueprintImpact>(`${base(project)}/blueprints/${encodeURIComponent(id)}/impact?${q.toString()}`);
};

/** How closely each room assigned this blueprint matches it, least compliant first. A read: nothing is stored. */
export const compliance = (project: string, blueprintId: string) =>
  apiGet<RoomCompliance[]>(`${base(project)}/blueprint-compliance?blueprint=${encodeURIComponent(blueprintId)}`);

/** One assigned room as a drawing needs it: the audit, the room's outline, the blueprint's places and every element. A read. */
export const auditView = (project: string, assignmentId: string) =>
  apiGet<AuditView>(`${base(project)}/assignments/${encodeURIComponent(assignmentId)}/audit-view`);

/** Settle one deviation of an assigned room for that room only: keep a moved item's position, or leave out an item the room
 *  no longer holds. Writes the room's item overrides; the server works the numbers out. */
export const settle = (project: string, assignmentId: string, action: "keep" | "leave_out" | "undo", itemId: string) =>
  send<unknown>("POST", `${base(project)}/assignments/${encodeURIComponent(assignmentId)}/deviation`, { action, item_id: itemId });

/** Queue a `populate_room` task per assignment: the blueprint's items (and, asked for, its sheets) put in the room. */
export const makePopulate = (
  project: string,
  assignmentIds: string[],
  options: { overwrite_layout: boolean; create_rls: boolean; overwrite_rls: boolean },
) => send<Made[]>("POST", `${base(project)}/tasks`, { kind: "populate_room", assignment_ids: assignmentIds, ...options });

/** Queue an `update_room` task per assignment (the Tasks page's own request). `onlyItems` limits it to those layout items,
 *  and names an item a person took out by hand to be added again. */
export const queueUpdates = (project: string, assignmentIds: string[], mode: UpdateMode, dryRun: boolean, onlyItems: string[] = []) =>
  send<Made[]>("POST", `${base(project)}/tasks`, {
    kind: "update_room",
    assignment_ids: assignmentIds,
    mode,
    dry_run: dryRun,
    only_items: onlyItems,
  });
