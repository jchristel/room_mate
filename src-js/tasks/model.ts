// What the tasks page knows about a task that is not drawing: the words for a state, what a person
// may do with a task in each state, and how a finding reads. Pure, so it is tested.

import { matchesAll } from "../ui/match.js";
import type { Finding, Task, TaskKind, TaskState, TaskSummary, UpdateMode } from "./types.js";

export const STATES: readonly TaskState[] = [
  "queued",
  "in_progress",
  "completed",
  "completed_with_warnings",
  "failed",
  "aborted",
  "dismissed",
];

export const STATE_TEXT: Record<TaskState, string> = {
  queued: "queued",
  in_progress: "in progress",
  completed: "completed",
  completed_with_warnings: "completed with warnings",
  failed: "failed",
  aborted: "aborted",
  dismissed: "dismissed",
};

export const KIND_TEXT: Record<TaskKind, string> = {
  populate_room: "Populate room",
  create_rls: "Create RLS",
  update_room: "Update room",
  create_rls_set: "Create RLS set",
};

/** "OFFICE 00.02" for a one-room task, "OFFICE 00.02 + 2 rooms" for a set (the lead room first). */
export function roomsLabel(t: { room: { name: string }; set_rooms?: unknown[] }): string {
  const more = (t.set_rooms?.length ?? 0) - 1;
  return more > 0 ? `${t.room.name} + ${more} room${more === 1 ? "" : "s"}` : t.room.name;
}

/** Tasks whose room (every room of a set), room number, model, kind, state or blueprint contains every word of `text`. */
export function matchesTask(t: TaskSummary, text: string): boolean {
  const rooms = (t.set_rooms?.length ? t.set_rooms : [t.room]).flatMap((r) => [r.name, r.number ?? ""]);
  return matchesAll([...rooms, t.model_id, KIND_TEXT[t.kind], STATE_TEXT[t.state], t.blueprint?.name ?? ""].join(" "), text);
}

/** The tasks the list shows, newest first: in the chosen model, in one of the chosen states (none chosen is all), with a
 * sheet warning when asked for, and matching the words typed. */
export function shownTasks(
  rows: readonly TaskSummary[],
  want: { model: string; states: ReadonlySet<TaskState>; onlyWarnings: boolean; text: string; warns(id: string): boolean },
): TaskSummary[] {
  return newestFirst(
    rows.filter(
      (r) =>
        (!want.model || r.model_id === want.model) &&
        (want.states.size === 0 || want.states.has(r.state)) &&
        (!want.onlyWarnings || want.warns(r.id)) &&
        matchesTask(r, want.text),
    ),
  );
}

export const UPDATE_MODE_TEXT: Record<UpdateMode, string> = {
  items: "items (add, remove, change, move)",
  locations: "locations only (move)",
};

/** A task a person can still drop: any that is not already dismissed (including one in progress,
 *  which is how a session that will never report is cleared). */
export const canDismiss = (state: TaskState): boolean => state !== "dismissed";

/** A task a person can put back in the queue: any but one already waiting. */
export const canResend = (state: TaskState): boolean => state !== "queued";

/** What a person is asked before several tasks are dismissed or resent, or one whose work is done or under way:
 *  both actions replace what the task says happened, and a resent one is written to Revit again. */
export function confirmText(what: "dismiss" | "resend", states: readonly TaskState[]): string | null {
  const count = (s: TaskState) => states.filter((x) => x === s).length;
  const held = count("in_progress");
  const done = count("completed") + count("completed_with_warnings");
  if (states.length === 1 && held === 0 && done === 0) return null;
  const n = states.length === 1 ? "this task" : `${states.length} tasks`;
  const by = STATES.filter((s) => count(s) > 0).map((s) => `${count(s)} ${STATE_TEXT[s]}`);
  const lines = [`${what === "dismiss" ? "Dismiss" : "Put back in the queue"} ${n}? (${by.join(", ")})`];
  if (done > 0)
    lines.push(
      what === "resend"
        ? `${done} already ran. Resending writes to Revit again.`
        : `${done} already ran. Dismissing replaces that result, and it cannot be restored.`,
    );
  if (held > 0) lines.push(`${held} held by a Revit session. A late report from that session will be refused.`);
  return lines.join("\n\n");
}

/** Needs a person's eye: the session said it did not finish cleanly. */
export const needsAttention = (state: TaskState): boolean =>
  state === "failed" || state === "aborted" || state === "completed_with_warnings";

export function countByState(rows: readonly TaskSummary[]): Record<TaskState, number> {
  const out = Object.fromEntries(STATES.map((s) => [s, 0])) as Record<TaskState, number>;
  for (const r of rows) out[r.state] += 1;
  return out;
}

/** The models the tasks are for, sorted, for the filter. */
export const modelsOf = (rows: readonly TaskSummary[]): string[] => [...new Set(rows.map((r) => r.model_id))].sort();

/** Newest first: what a person wants to see after making or running tasks. */
export const newestFirst = (rows: readonly TaskSummary[]): TaskSummary[] =>
  [...rows].sort((a, b) => b.created_at.localeCompare(a.created_at) || a.id.localeCompare(b.id));

const GROUPS: readonly [string, readonly TaskState[]][] = [
  ["Needs attention", ["failed", "aborted", "completed_with_warnings"]],
  ["Waiting for Revit", ["queued", "in_progress"]],
  ["Done", ["completed", "dismissed"]],
];

/** The list in the order it is worked: what went wrong, what has not run, then history. Empty groups are left out and
 *  each keeps the order it was given. */
export const groupTasks = <T extends { state: TaskState }>(rows: readonly T[]): [string, T[]][] =>
  GROUPS.map(([title, states]) => [title, rows.filter((r) => states.includes(r.state))] as [string, T[]]).filter(([, group]) => group.length > 0);

/** A finding as one sentence. The resolver's findings name items by id, which the task can turn
 *  into the item's type; a finding that carries its own message is shown as it is. */
export function findingText(f: Finding, task: Pick<Task, "items">): string {
  const name = (id: string): string => task.items.find((i) => i.item_id === id)?.type_name ?? `item ${id}`;
  switch (f.kind) {
    case "outside":
      return `${name(String(f.item))} is outside the room (it was inside the blueprint's)`;
    case "overlap":
      return `${name(String(f.a))} and ${name(String(f.b))} overlap (they did not in the blueprint)`;
    case "follow_broken":
      return `${name(String(f.item))}: ${String(f.reason)}`;
    case "corner_anchored":
      return `${name(String(f.item))} had no wall beside it when captured; its position is approximate`;
    default:
      return typeof f.message === "string" ? f.message : f.kind;
  }
}

/** "2026-10-20T09:10:22.430142Z" as "2026-10-20 09:10". */
export const shortTime = (iso: string): string => iso.slice(0, 16).replace("T", " ");
