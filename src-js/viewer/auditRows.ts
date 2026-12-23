// What the audit panel says about an assignment's room, as plain rows. The server judges (`service::blueprint_audit`);
// this file only orders, words and groups its answer, so the page has no rule of its own about what a verdict means.
//
// The wording is the point: "extra" and "missing" of one type side by side look like a bug until it is said that
// "extra" means "too far from every blueprint item of its type to be one of them", so every group says what its verdict
// is and what the update task does about it (only `moved` and `missing` are acted on; the rest are reported).

export type VerdictKind =
  | "in_place"
  | "kit_differs"
  | "mirror_differs"
  | "parameters_differ"
  | "moved"
  | "present_by_code"
  | "missing"
  | "removed_by_hand"
  | "moved_out"
  | "not_yet_seen"
  | "extra"
  | "surplus"
  | "foreign"
  | "substituted"
  | "retired"
  | "no_code"
  | "unsupported_host";

export interface KitPart {
  depth?: number;
  family_name?: string | null;
  type_name?: string | null;
}

export interface Verdict {
  kind: VerdictKind;
  item_id?: string;
  element_id?: string;
  unique_id?: string;
  code?: string;
  type_name: string;
  distance_mm?: number;
  turn_deg?: number;
  side?: "layout" | "room";
  unsupported?: string;
  kit?: "same" | "differs" | "unknown";
  /** The pair is mirrored one way in the blueprint and the other in the room; set on a moved pair too. */
  mirror_differs?: boolean;
  /** Ticked instance parameters whose value differs between the blueprint and the room, by name; set on a moved pair too. */
  parameters_differ?: string[];
  kit_diff?: { missing: KitPart[]; extra: KitPart[] };
  /** Set when the pair is further apart than the near tolerance and was made because each side has only one of the code. */
  paired_by?: "count" | "ledger" | "source_id";
}

export interface AssignmentAudit {
  assignment_id: string;
  blueprint_id: string;
  blueprint_name: string | null;
  revision: number;
  room_name: string;
  fit: string;
  type_code_parameter: string;
  state: "empty" | "untracked" | "tracked" | "mixed" | "cannot_judge";
  place_tolerance_mm: number;
  near_tolerance_mm: number;
  turn_tolerance_deg: number;
  layout_items: number;
  elements: number;
  placement_assumed: number;
  kit_unknown: number;
  counts: Partial<Record<VerdictKind, number>>;
  verdicts: Verdict[];
}

/** What the update task does about a verdict: nothing is removed, retyped or replaced. */
export type Action = "adds it" | "moves it" | "removes it (items update)" | "reported only";

interface Copy {
  title: string;
  says: string;
  action: Action;
}

/** Groups in the order a person reads them: what an update would change first, then what needs a look, then what is fine. */
export const KIND_ORDER: readonly VerdictKind[] = [
  "moved",
  "missing",
  "retired",
  "removed_by_hand",
  "moved_out",
  "not_yet_seen",
  "extra",
  "surplus",
  "foreign",
  "substituted",
  "kit_differs",
  "mirror_differs",
  "parameters_differ",
  "present_by_code",
  "no_code",
  "unsupported_host",
  "in_place",
];

export const COPY: Record<VerdictKind, Copy> = {
  moved: { title: "Moved", says: "The right item, near its place but not in it (or facing another way).", action: "moves it" },
  missing: { title: "Missing", says: "A blueprint item that nothing in the room is.", action: "adds it" },
  removed_by_hand: {
    title: "Removed by hand",
    says: "A RoomMate task placed it and it is no longer in the model. An update leaves it out. To stop the blueprint asking for it, leave the item out of this room in the assign view.",
    action: "reported only",
  },
  moved_out: {
    title: "Moved to another room",
    says: "A RoomMate task placed it and it is now in another room. An update leaves it where it is and does not place another.",
    action: "reported only",
  },
  not_yet_seen: {
    title: "Not seen yet",
    says: "A RoomMate task placed it after the last FF&E push, so the room as read cannot say whether it is there. Push the FF&E again; an update now would be wrong either way.",
    action: "reported only",
  },
  retired: {
    title: "Retired",
    says: "A RoomMate task placed it for an item the blueprint no longer has, or that this room now leaves out. Only elements a task placed are ever removed.",
    action: "removes it (items update)",
  },
  extra: {
    title: "Extra",
    says: "The right type, but too far from every blueprint item of that type to be one of them.",
    action: "reported only",
  },
  surplus: { title: "Surplus", says: "More of this type than the blueprint has.", action: "reported only" },
  foreign: { title: "Not the blueprint's", says: "A type the blueprint does not have at all.", action: "reported only" },
  substituted: { title: "Substituted", says: "Something else stands where a blueprint item should.", action: "reported only" },
  kit_differs: { title: "Parts differ", says: "Right place, but the family brings different nested parts.", action: "reported only" },
  parameters_differ: { title: "Parameter values differ", says: "Right place, but a ticked instance parameter has another value than the blueprint's. Fitted values are a person's, so nothing says which is right.", action: "reported only" },
  mirror_differs: { title: "Mirrored the other way", says: "Right place, but mirrored when the blueprint item is not, or the reverse.", action: "reported only" },
  present_by_code: {
    title: "Present, place unknown",
    says: "The right type is in the room, but the blueprint does not fit the room, so its place cannot be judged.",
    action: "reported only",
  },
  no_code: { title: "No type code", says: "Nothing can be matched without the project's type code.", action: "reported only" },
  unsupported_host: {
    title: "Not judged",
    says: "Hosted on a wall, a face or something else the plan point cannot judge.",
    action: "reported only",
  },
  in_place: { title: "In place", says: "The right item, in its place and facing.", action: "reported only" },
};

const UNSUPPORTED: Record<string, string> = {
  placement_unknown: "the model did not say how it is placed",
  placement: "hosted on a wall, a line or another element",
  face_hosted: "hosted on a face",
  work_plane_not_on_level: "a work-plane family that names no level",
  wall_device: "a wall device",
};

/** One short line per row, for what the number columns cannot say. */
export function note(v: Verdict): string {
  const parts: string[] = [];
  if (v.kind === "unsupported_host") parts.push(UNSUPPORTED[v.unsupported ?? ""] ?? v.unsupported ?? "");
  if ((v.kind === "no_code" || v.kind === "unsupported_host") && v.side) parts.push(v.side === "layout" ? "blueprint item" : "in the room");
  if (v.kit_diff) {
    const name = (p: KitPart) => p.type_name ?? p.family_name ?? "part";
    if (v.kit_diff.missing.length) parts.push(`lacks ${v.kit_diff.missing.map(name).join(", ")}`);
    if (v.kit_diff.extra.length) parts.push(`also has ${v.kit_diff.extra.map(name).join(", ")}`);
  }
  if (v.mirror_differs && v.kind !== "mirror_differs") parts.push("mirrored the other way, which a move does not change");
  if (v.parameters_differ?.length) parts.push(`${v.parameters_differ.join(", ")} ${v.parameters_differ.length === 1 ? "differs" : "differ"}${v.kind === "moved" ? ", which a move does not change" : ""}`);
  if (v.kind === "in_place" && v.kit === "unknown") parts.push("parts not compared");
  if (v.paired_by === "ledger") parts.push("placed by a RoomMate task");
  if (v.paired_by === "source_id") parts.push("paired by its Revit id: this room is the one the blueprint was captured from");
  if (v.paired_by === "count") parts.push("paired by type only: the one of its type on each side, so an inference");
  return parts.filter(Boolean).join("; ");
}

/** Whole millimetres, or a dash when the verdict is not about a pair. */
export const mm = (v: number | undefined): string => (v === undefined ? "" : `${Math.round(v)} mm`);

/** Degrees, left out under half a degree (a turn that small is arithmetic noise, and the update task ignores it too). */
export const turn = (v: number | undefined): string => (v === undefined || Math.abs(v) < 0.5 ? "" : `${Math.round(v * 10) / 10}°`);

export interface Group {
  kind: VerdictKind;
  title: string;
  says: string;
  action: Action;
  rows: Verdict[];
}

/** The verdicts grouped by kind in reading order, each group's rows by type then element, a kind with none left out. */
export function groups(audit: AssignmentAudit): Group[] {
  return KIND_ORDER.flatMap((kind) => {
    const rows = audit.verdicts
      .filter((v) => v.kind === kind)
      .sort((a, b) => a.type_name.localeCompare(b.type_name) || (a.element_id ?? a.item_id ?? "").localeCompare(b.element_id ?? b.item_id ?? "", undefined, { numeric: true }));
    return rows.length ? [{ kind, ...COPY[kind], rows }] : [];
  });
}

const STATE: Record<AssignmentAudit["state"], string> = {
  empty: "The room holds nothing, so every blueprint item is missing.",
  untracked:
    "No element here is on record as placed by a RoomMate task, so each verdict is an inference from type code and place, not a proof.",
  tracked: "A RoomMate task placed everything in this room, so each pair is known from its record.",
  mixed:
    "A RoomMate task placed some of this room's items. The rest are matched by type code and place, which is an inference.",
  cannot_judge: "The blueprint does not fit this room, so there are no expected places: only which types are present.",
};

/** The sentence that says how far to trust the verdicts. */
export const stateLine = (audit: AssignmentAudit): string => STATE[audit.state];

/** What an update of this room would do, in one line. */
export function updateLine(audit: AssignmentAudit): string {
  const moves = audit.counts.moved ?? 0;
  const adds = audit.counts.missing ?? 0;
  if (audit.state === "cannot_judge") return "An update would be refused: the blueprint does not fit this room.";
  const removes = audit.counts.retired ?? 0;
  if (moves + adds + removes === 0) return "An update would be refused: the room already looks like the blueprint.";
  const said = [adds ? `add ${adds}` : "", moves ? `move ${moves}` : "", removes ? `remove ${removes}` : ""].filter(Boolean).join(" and ");
  return `An update would ${said}, and only report the rest.`;
}
