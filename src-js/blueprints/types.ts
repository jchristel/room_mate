// The wire shapes this page reads and writes, hand-written.
//
// **Not generated**, for the reason the reports page's types are not: these are the
// server's blueprint documents (`src/blueprints.rs`, `src/service/blueprint_model.rs`),
// which no ts-rs export covers. A field renamed in Rust is therefore NOT a type error
// here; it shows up as an empty inspector. A change to either file means re-reading this one.

export interface Point {
  x: number;
  y: number;
}

/** The room's outline at two tolerances. Placements index the COARSE outline's edges. */
export interface Outline {
  coarse: Point[];
  fine: Point[];
}

export type AlongMode = "fixed_from_start" | "fixed_from_end" | "percent";
export type OffMode = "fixed" | "percent";
export type ItemClass = "free" | "wall_device";

export interface Placement {
  edge: number;
  along_mm: number;
  along_mode: AlongMode;
  off_mm: number;
  off_mode: OffMode;
  edge_len_mm: number;
  depth_mm: number;
  facing_deg: number;
  corner_anchored?: boolean;
}

export interface Follow {
  item: string;
  gap_mm: number;
  inside: boolean;
}

export interface Property {
  name: string;
  value: string;
}

export interface BlueprintItem {
  id: string;
  family_name?: string | null;
  type_name: string;
  category: string;
  class: ItemClass;
  excluded: boolean;
  placement: Placement;
  /** Footprint in plan, mm: along the facing direction, then across it. */
  size_mm: [number, number];
  follows?: Follow | null;
  /** How the family was hosted when captured (absent on a blueprint captured before it was recorded). */
  hosting?: { placement_type?: string | null; host_kind?: string | null; face_hosted?: boolean } | null;
  /** Height above the room's level, mm, where the capture measured one. */
  height_mm?: number | null;
  properties: Property[];
  type_properties: Property[];
}

/** A door of the room, for orientation only: a blueprint never creates one. `edge` indexes the
 *  coarse outline; positions are mm along that edge. Absent on a revision captured before doors were. */
export interface BlueprintDoor {
  id: string;
  edge: number;
  along_mm: number;
  edge_len_mm: number;
  width_mm: number;
}

export interface RevisionContent {
  outline: Outline;
  items: BlueprintItem[];
  doors?: BlueprintDoor[];
}

export interface Revision extends RevisionContent {
  number: number;
  created_at: string;
  note?: string | null;
}

export interface PendingRevision extends RevisionContent {
  pending_id: number;
  received_at: string;
  origin?: string | null;
  note?: string | null;
  /** The sheets and tags that came with it; applied when it is accepted, dropped if it is rejected. */
  bundle?: unknown;
}

export interface RejectedRevision extends PendingRevision {
  rejected_at: string;
}

export interface SourceRoom {
  model_id: string;
  room_id: string;
  room_name: string;
}

/** A blueprint's sheets and tag rules, which it does not hold itself: they live in the sheet library and the
 *  tag rules, bound to it (plan decision 27). This is what Export puts beside the room and Import takes back in. */
export interface Bundle {
  sheets: { revit_sheet_id: string; document_title: string; sheet_number: string; sheet_name?: string; size_mm?: { width_mm: number; height_mm: number }; room_summary?: unknown; room_outline?: [number, number][]; sheet: unknown }[];
  type_code_parameter?: string;
  /** Tag rules with their samples, opaque to this page. */
  rules?: unknown;
  /** Bind the sheets even when another blueprint holds them. The server refuses an import without it. */
  take_over_sheets?: boolean;
}

export interface Blueprint {
  id: string;
  name: string;
  /** This version of the document: the `base` the next write must name. */
  taken_at: string;
  source?: SourceRoom | null;
  current_revision: number;
  /** A blueprint is never deleted, only marked not in use (plan decision 27). */
  in_use?: boolean;
  revisions: Revision[];
  pending?: PendingRevision[];
  rejected?: RejectedRevision[];
}

export interface BlueprintSummary {
  id: string;
  name: string;
  taken_at: string;
  source: SourceRoom | null;
  current_revision: number;
  in_use: boolean;
  revisions: number;
  pending: number;
  items: number;
  /** Library sheets bound to this blueprint (a blueprint holds none itself: plan decision 27). */
  sheets: number;
}

export interface ProjectRow {
  id: string;
  name: string;
}

export interface RoomRow {
  id: string;
  name: string;
  level_id: string;
}

// --- Placing a blueprint in another room (the resolver's answer) and the assignments kept ---

export type FitKind = "plain" | "mirror_image" | "no_fit" | "edge_count_differs" | "manual" | "framed" | "congruent";

export interface Fit {
  kind: FitKind;
  shift: number;
  cost: number | null;
  mirror_cost: number | null;
}

export interface Candidate {
  shift: number;
  cost: number;
  /** Mean mm from each blueprint door to the nearest door of the room; null when either has none. */
  door_gap_mm: number | null;
}

export interface Placed {
  item_id: string;
  type_name: string;
  category: string;
  class: ItemClass;
  /** Centre in the project's plan frame, mm. */
  centre: Point;
  /** Unit vector of the facing. */
  facing: Point;
  size_mm: [number, number];
  edge: number;
  rule: string;
  /** For a room's addition (`item_id` begins `add-`): the blueprint item it copies. */
  clone_of?: string;
  /** Why a task leaves it out, when it does. */
  unplaced?: { kind: string; why: string };
  /** For a line based item: where its two ends land, in the same frame as `centre`. */
  ends?: [Point, Point];
}

export type Finding =
  | { kind: "outside"; item: string }
  | { kind: "overlap"; a: string; b: string }
  | { kind: "follow_broken"; item: string; reason: string }
  | { kind: "corner_anchored"; item: string }
  | { kind: "mirror_image"; message: string }
  | { kind: "shape_mismatch"; message: string }
  | { kind: "doors_disagree"; message: string }
  | { kind: "override_unused"; item: string }
  /** A nudge or turn made against a recipe the item no longer has: held, not applied. */
  | { kind: "override_stale"; item: string }
  | { kind: "addition_unused"; item: string; reason: string };

export interface ResolveResponse {
  blueprint_id: string;
  revision: number;
  room_name: string;
  fit: Fit;
  outline: Outline;
  placements: Placed[];
  findings: Finding[];
  excluded: number;
  candidates: Candidate[];
  /** The room's doors on its coarse outline. */
  doors: BlueprintDoor[];
  /** The blueprint's doors as the mapping lands them on the room. */
  mapped_doors: BlueprintDoor[];
}

/** How the blueprint's edges were put on the room's: neither field means the best fit. */
export interface Mapping {
  shift?: number;
  edge_map?: number[];
  /** A box laid over the room by hand in the main viewer's Blueprint tool (src/assignments/model.rs `Frame`):
   *  the blueprint's outline moved, turned and stretched. Edited there, shown and kept here. */
  frame?: { dx_mm: number; dy_mm: number; rotate_deg: number; sx: number; sy: number };
}

/** A room's change to one blueprint item, kept with its assignment (src/assignments/model.rs). Whole
 *  millimetres and degrees, in the plan's frame; zero fields are left out. */
export interface ItemOverride {
  item_id: string;
  exclude?: boolean;
  dx_mm?: number;
  dy_mm?: number;
  /** Along the edge the item stands against, and into the room (the item's own frame: follows a turned room). */
  along_mm?: number;
  off_mm?: number;
  /** The recipe the override was made against; the server fills it in and never overwrites one sent. */
  base?: string;
  rotate_deg?: number;
}

/** An item this room has that the blueprint does not: a copy of a blueprint item on the ROOM's own coarse edge
 *  (src/assignments/model.rs `ItemAddition`). Whole mm and degrees. `id` begins `add-`. */
export interface ItemAddition {
  id: string;
  clone_of: string;
  edge: number;
  along_mm: number;
  off_mm: number;
  facing_deg?: number;
}

export interface AssignmentRow {
  id: string;
  blueprint_id: string;
  revision: number;
  room: { model_id: string; room_id: string };
  room_name: string;
  mapping: Mapping;
  /** This room's changes to single items. Absent when there are none. */
  overrides?: ItemOverride[];
  /** Items this room has that the blueprint does not. Absent when there are none. */
  additions?: ItemAddition[];
  note?: string | null;
  taken_at: string;
  blueprint_name: string | null;
  current_revision: number | null;
  newer_revision: boolean;
  blueprint_missing: boolean;
}

// --- Several rooms at once ---

export type Verdict = "clear" | "check" | "cannot";

/** How the blueprint does in one room at the best fit: the resolver's answer boiled down to a row. */
export interface RoomSolve {
  room_id: string;
  model_id?: string;
  room_name: string;
  verdict: Verdict;
  reason: string;
  fit?: FitKind;
  shift?: number;
  cost?: number | null;
  door_gap_mm?: number | null;
  placed: number;
  items: number;
  outside: number;
  overlap: number;
  doors_disagree: boolean;
}

export interface AssignOutcome {
  room_id: string;
  assigned: boolean;
  error?: string;
}

// --- What a revision would change in every assigned room (`service::blueprint_impact`): a dry run ---

export type Action = "add" | "move" | "remove" | "report";

export type RoomStatus = "error" | "room_gone" | "model_changed" | "cannot_judge" | "needs_decision" | "changes" | "no_change";

export type ChangeKind = "moved" | "type_changed" | "kit_changed" | "mirror_changed" | "properties_changed" | "added" | "retired";

export interface ItemDiff {
  item_id: string;
  old_item_id?: string;
  matched?: "by_id" | "by_position";
  type_name: string;
  family_name?: string;
  changes: ChangeKind[];
  moved_mm?: number;
}

/** The audit's verdict a planned action came from; only what the list shows is typed. */
export interface PlanVerdict {
  kind: string;
  item_id?: string;
  element_id?: string;
  type_name: string;
  distance_mm?: number;
}

export interface PlannedAction {
  action: Action;
  verdict: PlanVerdict;
  /** On a remove: the item that takes its place (one replace, shown as one step). */
  replaced_by?: string;
  /** On an add: the element it replaces. */
  replaces?: string;
}

export interface RoomImpact {
  assignment_id: string;
  room: { model_id: string; room_id: string };
  room_name: string;
  pinned_revision: number;
  status: RoomStatus;
  reason?: string;
  fit?: FitKind;
  held: string[];
  findings: Finding[];
  item_changes: ItemDiff[];
  plan: PlannedAction[];
  plan_counts: Partial<Record<Action, number>>;
}

export interface BlueprintImpact {
  blueprint_id: string;
  blueprint_name: string;
  current_revision: number;
  /** The revision the target is, or would become if accepted. */
  target: { revision: number; pending_id?: number };
  outline: { old_edges: number; new_edges: number; changed: boolean };
  rooms: RoomImpact[];
  status_counts: Partial<Record<RoomStatus, number>>;
}

export type UpdateMode = "items" | "locations";

/** What happened to one room of a make-tasks request: the task made, or why not. */
export interface Made {
  subject: string;
  room_name: string;
  refused?: string;
  /** The task that was queued; its kind tells a sheet task from the populate task it came with. */
  task?: { kind: string };
}
