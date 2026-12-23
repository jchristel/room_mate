// The approve flow's rules: which rooms of an impact read a person may tick, and what to say about each. The impact itself
// is the server's (`service::blueprint_impact`); this file only chooses and words.

import type { AssignmentRow, RoomImpact, RoomStatus } from "./types.js";

/** A room can be approved when there is something to do, or nothing and the person wants it re-pinned. A held nudge, a
 *  fit that does not hold, a room that has gone and an error are all a person's to look at first. */
export const canTick = (status: RoomStatus): boolean => status === "changes" || status === "no_change";

/** Whether the room carries its own changes (nudges, leave-outs, additions) the person may want to look at before
 *  letting an update through. */
export const isOverridden = (a: AssignmentRow | undefined): boolean => (a?.overrides?.length ?? 0) + (a?.additions?.length ?? 0) > 0;

/** The rooms to tick for "everything with changes", or only those with no changes of their own ("all not overridden"). */
export function tickable(rooms: readonly RoomImpact[], byId: ReadonlyMap<string, AssignmentRow>, notOverridden: boolean): Set<string> {
  return new Set(
    rooms
      .filter((r) => r.status === "changes" && !(notOverridden && isOverridden(byId.get(r.assignment_id))))
      .map((r) => r.assignment_id),
  );
}

export const STATUS_TEXT: Record<RoomStatus, string> = {
  error: "could not be read",
  room_gone: "room is not in the model any more",
  model_changed: "the model has no data under this name: it was probably renamed",
  cannot_judge: "the revision does not fit this room",
  needs_decision: "a nudge is held: decide in the assign view first",
  changes: "has changes",
  no_change: "already as the revision has it",
};

/** "2 to add, 1 to move, 3 to look at", or "nothing to do". `replaced` is how many removals are paired with an add. */
export function planText(counts: RoomImpact["plan_counts"], replaced = 0): string {
  const parts: string[] = [];
  // A replace is a removal and an add: say it once, and the rest of each kind beside it.
  if (replaced) parts.push(`${replaced} to replace`);
  if (counts.add && counts.add - replaced > 0) parts.push(`${counts.add - replaced} to add`);
  if (counts.move) parts.push(`${counts.move} to move`);
  if (counts.remove && counts.remove - replaced > 0) parts.push(`${counts.remove - replaced} to remove`);
  if (counts.report) parts.push(`${counts.report} to look at`);
  return parts.length === 0 ? "nothing to do" : parts.join(", ");
}

/** "Move to this revision": which assigned rooms are re-pinned at `target`, and which are left for a person. The same
 *  rooms the approve flow would let a person tick, "already as the revision has it" included; one already on `target`
 *  is in neither list. */
export function movePlan(rooms: readonly RoomImpact[], target: number): { move: RoomImpact[]; leave: RoomImpact[] } {
  const elsewhere = rooms.filter((r) => r.pinned_revision !== target);
  return { move: elsewhere.filter((r) => canTick(r.status)), leave: elsewhere.filter((r) => !canTick(r.status)) };
}

/** "Bed 1: a nudge is held…; Bed 2: …" for the rooms a move left alone. */
export const leftText = (rooms: readonly RoomImpact[]): string => rooms.map((r) => `${r.room_name}: ${STATUS_TEXT[r.status]}`).join("; ");

/** How many removals the plan pairs with the add that takes their place. */
export const replacedCount = (plan: RoomImpact["plan"]): number => plan.filter((p) => p.action === "remove" && p.replaced_by).length;
