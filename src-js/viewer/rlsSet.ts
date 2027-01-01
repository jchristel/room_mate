// The multi-room RLS composer's rules, with no store and no DOM (the RLS tool's shape).
//
// The server's set preview (`POST .../tasks/rls-set-preview`) says which views a set of adjacent rooms gets and how
// big each is on paper; it places none of them. Where they go is a person's decision, so the layout lives here: a
// list of sheets, each a list of views at a point in paper millimetres (y down, the box's top left corner), and the
// views left out. A first layout is made automatically, and a person moves views, adds and removes sheets, and leaves
// views out. Saving queues ONE `create_rls_set` task for the set (`setTaskBody`).
//
// **One view, one sheet, except a schedule**, which may be placed WHOLE on several sheets (decided 2026-11-14: repeated,
// never split), at most once on each. **Changing the paper size keeps every view where it is and at its size**; what no
// longer fits is a finding, never moved for the person.

/** The server's answer, as far as the composer reads it (`service::rls_set::SetPreview`). */
import { NO_INSETS, usableInsets, type SheetLayoutPolicy, MARKER_SIDE, PAPER_MM, sheetSizeOf, type PaperSize } from "../ui/sheet/area.js";

export interface SetPreview {
  valid: boolean;
  rooms: SetRoom[];
  lead_room?: string;
  suggestions: { sheet_id: string; sheet_number: string; sheet_name: string; fit: number }[];
  sheet_id?: string;
  views?: {
    plan: { scale: number; paper_mm: [number, number] };
    elevations: { room_id: string; marker_index: number; scale: number; paper_mm: [number, number]; height_mm: number }[];
    schedules: { room_id: string; paper_mm: [number, number]; estimate: boolean }[];
    three_d?: { paper_mm: [number, number]; estimate: boolean };
  };
  findings: { kind: string; message?: string; [k: string]: unknown }[];
}

export interface SetRoom {
  room_id: string;
  model_id: string;
  name: string;
  number?: string;
  area_m2: number;
  height_mm: number;
  height_from: string;
}

export type ViewKind = "plan" | "elevation" | "schedule" | "three_d";

/** A view to place: its size on paper and what to call it. `estimate`: Revit decides the real size. */
export interface Port {
  id: string;
  kind: ViewKind;
  roomId?: string;
  label: string;
  w: number;
  h: number;
  estimate: boolean;
}

export interface Place {
  port: string;
  x: number;
  y: number;
}

export interface Layout {
  sheets: Place[][];
  leftOut: string[];
}

export type { PaperSize };

export { PAPER_MM };

/** The space the first layout leaves between views. */
export const GAP_MM = 10;

/** The sheet size a template's measured paper is, or null when it is none of A0..A3 (within 5 mm, either way up). */
export function sizeOfPaper(mm: { width_mm: number; height_mm: number } | undefined): PaperSize | null {
  return mm ? sheetSizeOf(mm.width_mm, mm.height_mm) : null;
}

/** The usable rectangle of a sheet of `size`: its edges' places from the top left corner, paper mm, y down. */
export function areaOf(size: PaperSize, areas?: SheetLayoutPolicy): { left: number; top: number; right: number; bottom: number } {
  const [w, h] = PAPER_MM[size];
  const i = usableInsets(areas, w, h) ?? NO_INSETS;
  return { left: i.left, top: i.top, right: w - i.right, bottom: h - i.bottom };
}


/** The views of a preview, in the order a first layout takes them: the plan, the 3D view, then room by room (the
 *  lead first) its four elevations and its schedule, so a room's views stay together. */
export function portsOf(p: SetPreview): Port[] {
  const v = p.views;
  if (!p.valid || !v) return [];
  const nameOf = (id: string) => {
    const r = p.rooms.find((x) => x.room_id === id);
    // A room's name often carries its number already (House A's "OFFICE 00.02"): say it once.
    if (!r) return id;
    return r.number && !r.name.includes(r.number) ? `${r.name} ${r.number}` : r.name;
  };
  const rooms = [...p.rooms.map((r) => r.room_id)].sort((a, b) => Number(b === p.lead_room) - Number(a === p.lead_room));
  const out: Port[] = [{ id: "plan", kind: "plan", label: `Plan 1:${v.plan.scale}`, w: v.plan.paper_mm[0], h: v.plan.paper_mm[1], estimate: false }];
  if (v.three_d) out.push({ id: "three_d", kind: "three_d", label: "3D", w: v.three_d.paper_mm[0], h: v.three_d.paper_mm[1], estimate: v.three_d.estimate });
  for (const room of rooms) {
    for (const e of v.elevations.filter((x) => x.room_id === room)) {
      out.push({
        id: `elevation:${room}:${e.marker_index}`,
        kind: "elevation",
        roomId: room,
        label: `${nameOf(room)} ${MARKER_SIDE[e.marker_index] ?? `#${e.marker_index}`} 1:${e.scale}`,
        w: e.paper_mm[0],
        h: e.paper_mm[1],
        estimate: false,
      });
    }
    const s = v.schedules.find((x) => x.room_id === room);
    if (s) out.push({ id: `schedule:${room}`, kind: "schedule", roomId: room, label: `${nameOf(room)} schedule`, w: s.paper_mm[0], h: s.paper_mm[1], estimate: s.estimate });
  }
  return out;
}

/** A first layout: views in `portsOf`'s order, left to right in rows, a new sheet when a row would run off the
 *  bottom. A view larger than the drawable area gets a sheet of its own and is left for the findings to report. */
export function autoLayout(ports: readonly Port[], size: PaperSize, leftOut: readonly string[] = [], areas?: SheetLayoutPolicy): Layout {
  const { left, top, right, bottom } = areaOf(size, areas);
  const sheets: Place[][] = [];
  let sheet: Place[] = [];
  let x = left;
  let y = top;
  let row = 0;
  const newSheet = () => {
    if (sheet.length > 0) sheets.push(sheet);
    sheet = [];
    x = left;
    y = top;
    row = 0;
  };
  for (const p of ports) {
    if (leftOut.includes(p.id)) continue;
    if (p.w > right - left || p.h > bottom - top) {
      newSheet();
      sheets.push([{ port: p.id, x: left, y: top }]);
      continue;
    }
    if (x + p.w > right && x > left) {
      x = left;
      y += row + GAP_MM;
      row = 0;
    }
    if (y + p.h > bottom && y > top) newSheet();
    sheet.push({ port: p.id, x, y });
    x += p.w + GAP_MM;
    row = Math.max(row, p.h);
  }
  if (sheet.length > 0 || sheets.length === 0) sheets.push(sheet);
  return { sheets, leftOut: [...leftOut] };
}

/** The sheet a view is on, or -1. */
export const sheetOf = (l: Layout, port: string): number => l.sheets.findIndex((s) => s.some((p) => p.port === port));

/** A schedule may be on several sheets, whole (the server's `rls_set_task` reads the same prefix). */
export const isRepeatable = (port: string): boolean => port.startsWith("schedule:");

/** Put a view on a sheet at a point (its top left corner). A view that was left out is put back. Whole millimetres, so
 *  a drag does not store float noise.
 *
 *  `from` is the sheet it is dragged from, or undefined for a drag from the list. Any other view leaves every other
 *  sheet (one view, one sheet). A schedule leaves only `from`: from the list it is placed AGAIN, as another copy,
 *  and a sheet holds one copy of it at most, so placing it where it already is moves that copy. */
export function place(l: Layout, port: string, sheet: number, x: number, y: number, from?: number): Layout {
  const at: Place = { port, x: Math.round(x), y: Math.round(y) };
  const repeat = isRepeatable(port);
  const sheets = l.sheets.map((s, i) => {
    const leaves = i === sheet || !repeat || i === from;
    const rest = leaves ? s.filter((p) => p.port !== port) : s;
    return i === sheet ? [...rest, at] : rest;
  });
  return { sheets, leftOut: l.leftOut.filter((p) => p !== port) };
}

/** Where a dropped view's top left corner goes so the view lies inside the border, when it fits at all. A drag is
 *  released wherever the pointer is, often just inside the sheet's edge with the view's own grab offset taken off, so
 *  the raw point would put most views past the edge (the `off_sheet` finding) for no reason a person chose. A view too
 *  big for the border is left where it was dropped: that is the `too_big` finding's to say. */
export function insideBorder(size: PaperSize, x: number, y: number, w: number, h: number, areas?: SheetLayoutPolicy): { x: number; y: number } {
  const a = areaOf(size, areas);
  const fit = (at: number, extent: number, from: number, to: number) => (extent > to - from ? at : Math.min(Math.max(at, from), to - extent));
  return { x: fit(x, w, a.left, a.right), y: fit(y, h, a.top, a.bottom) };
}

/** Take a view off its sheet, or off `sheet` alone (one copy of a schedule); a view on no sheet waits in the list. */
export const unplace = (l: Layout, port: string, sheet?: number): Layout => ({
  ...l,
  sheets: l.sheets.map((s, i) => (sheet === undefined || i === sheet ? s.filter((p) => p.port !== port) : s)),
});

/** The schedules already on a sheet, which may be placed again on another. */
export function placeAgain(l: Layout, ports: readonly Port[]): Port[] {
  const on = new Set(l.sheets.flat().map((p) => p.port));
  return ports.filter((p) => isRepeatable(p.id) && on.has(p.id));
}

/** Leave a view out of the set: it is not made. */
export const leaveOut = (l: Layout, port: string): Layout => {
  const off = unplace(l, port);
  return { ...off, leftOut: off.leftOut.includes(port) ? off.leftOut : [...off.leftOut, port] };
};

/** Put a left-out view back in the list to place. */
export const putBack = (l: Layout, port: string): Layout => ({ ...l, leftOut: l.leftOut.filter((p) => p !== port) });

export const addSheet = (l: Layout): Layout => ({ ...l, sheets: [...l.sheets, []] });

/** Remove a sheet, only an empty one: a sheet with views on it is emptied by a person first, so nothing is dropped
 *  by a click on the wrong sheet. The last sheet stays. */
export function removeSheet(l: Layout, sheet: number): Layout {
  if (l.sheets.length <= 1 || (l.sheets[sheet]?.length ?? 0) > 0) return l;
  return { ...l, sheets: l.sheets.filter((_, i) => i !== sheet) };
}

/** The views neither on a sheet nor left out. */
export function unplaced(l: Layout, ports: readonly Port[]): Port[] {
  const on = new Set(l.sheets.flat().map((p) => p.port));
  return ports.filter((p) => !on.has(p.id) && !l.leftOut.includes(p.id));
}

export interface LayoutFinding {
  code: "too_big" | "not_placed" | "off_sheet" | "overlap" | "empty_sheet";
  sheet?: number;
  ports: string[];
  message: string;
  /** No moving of views fixes it: the paper, the scale or the set must change. Shown first and loudest. */
  serious?: boolean;
}

/** Whether a view fits inside the border of a paper size at all, wherever it is put. */
export const fitsOn = (p: Port, size: PaperSize, areas?: SheetLayoutPolicy): boolean => {
  const a = areaOf(size, areas);
  return p.w <= a.right - a.left && p.h <= a.bottom - a.top;
};

/** The smallest A size a view fits on, or null when not even A0 holds it. */
export function smallestFit(p: Port, areas?: SheetLayoutPolicy): PaperSize | null {
  return (["a3", "a2", "a1", "a0"] as const).find((s) => fitsOn(p, s, areas)) ?? null;
}

/** "Plan 1:50 is too big for the sheet: it is 900 x 700 mm, but an A1 sheet holds 811 x 564 mm ..." The way out depends
 *  on whether a larger paper would do: a plan of a large set at 1:50 can need a smaller scale, which is a library
 *  sheet's, or (not built) a plan split into dependent views. */
function tooBigText(p: Port, size: PaperSize, areas?: SheetLayoutPolicy): string {
  const a = areaOf(size, areas);
  const mm = (n: number) => Math.round(n);
  const fit = smallestFit(p, areas);
  const way = fit
    ? `It fits on ${fit.toUpperCase()}: choose that paper size, or a library sheet with a smaller scale.`
    : "No paper size up to A0 holds it: choose a library sheet with a smaller scale, fewer rooms, or leave it out.";
  return `${p.label} is too big for the sheet: it is ${mm(p.w)} x ${mm(p.h)} mm, but an ${size.toUpperCase()} sheet holds ${mm(a.right - a.left)} x ${mm(a.bottom - a.top)} mm in its usable area. ${way}`;
}

/** What is wrong with a layout. Advice, never a gate: a person may save a layout with an overlap they mean. A view too
 *  big for the paper is said on its own, whether or not it is placed, and not again as running past an edge. */
export function layoutFindings(l: Layout, ports: readonly Port[], size: PaperSize, areas?: SheetLayoutPolicy): LayoutFinding[] {
  const a = areaOf(size, areas);
  const byId = new Map(ports.map((p) => [p.id, p]));
  const out: LayoutFinding[] = [];
  const tooBig = new Set<string>();
  for (const p of ports) {
    if (l.leftOut.includes(p.id) || fitsOn(p, size, areas)) continue;
    tooBig.add(p.id);
    out.push({ code: "too_big", ports: [p.id], message: tooBigText(p, size, areas), serious: true });
  }
  const waiting = unplaced(l, ports);
  if (waiting.length > 0)
    out.push({ code: "not_placed", ports: waiting.map((p) => p.id), message: `${waiting.length} view${waiting.length === 1 ? " is" : "s are"} not on a sheet` });
  l.sheets.forEach((sheet, i) => {
    if (sheet.length === 0) out.push({ code: "empty_sheet", sheet: i, ports: [], message: `Sheet ${i + 1} is empty` });
    const boxes = sheet.flatMap((p) => {
      const port = byId.get(p.port);
      return port ? [{ id: p.port, label: port.label, x: p.x, y: p.y, w: port.w, h: port.h }] : [];
    });
    for (const b of boxes) {
      if (tooBig.has(b.id)) continue;
      if (b.x < a.left || b.y < a.top || b.x + b.w > a.right || b.y + b.h > a.bottom)
        out.push({ code: "off_sheet", sheet: i, ports: [b.id], message: `${b.label} runs past the usable area of sheet ${i + 1}` });
    }
    for (let a = 0; a < boxes.length; a++) {
      for (let b = a + 1; b < boxes.length; b++) {
        const p = boxes[a]!;
        const q = boxes[b]!;
        if (p.x < q.x + q.w && q.x < p.x + p.w && p.y < q.y + q.h && q.y < p.y + p.h)
          out.push({ code: "overlap", sheet: i, ports: [p.id, q.id], message: `${p.label} overlaps ${q.label} on sheet ${i + 1}` });
      }
    }
  });
  return out;
}

/** Keep a layout across a new preview when it names the same views (a new scale changes sizes, not which views
 *  there are); otherwise lay out again. */
export function carryLayout(old: Layout | null, ports: readonly Port[], size: PaperSize, areas?: SheetLayoutPolicy): Layout {
  if (old) {
    const ids = new Set(ports.map((p) => p.id));
    const had = new Set([...old.sheets.flat().map((p) => p.port), ...old.leftOut]);
    if (ids.size === had.size && [...ids].every((id) => had.has(id))) return old;
  }
  return autoLayout(ports, size, [], areas);
}

/** The text of a server finding, for the bar. */
export function findingText(f: SetPreview["findings"][number]): string {
  return typeof f.message === "string" && f.message ? f.message : f.kind.replace(/_/g, " ");
}

/** The `create_rls_set` request (`service::rls_set_task::SetTaskRequest`): the rooms, the library sheet the views were
 *  worked out from, the paper, and per sheet each view's id at its top left corner. The server works the views out
 *  again from the rooms and sheet, so only WHERE goes over the wire, never a size or a crop. */
export interface SetTaskBody {
  kind: "create_rls_set";
  room_ids: string[];
  sheet_id: string;
  sheet_size: PaperSize;
  overwrite_rls: boolean;
  sheets: { views: { view: string; x_mm: number; y_mm: number }[] }[];
  left_out: string[];
  /** The rooms whose base offset their elevations ignore. */
  ignore_base_offset?: string[];
}

export function setTaskBody(roomIds: readonly string[], sheetId: string, size: PaperSize, overwrite: boolean, l: Layout, ignoreBaseOffset: readonly string[] = []): SetTaskBody {
  return {
    ...(ignoreBaseOffset.length > 0 ? { ignore_base_offset: [...ignoreBaseOffset] } : {}),
    kind: "create_rls_set",
    room_ids: [...roomIds],
    sheet_id: sheetId,
    sheet_size: size,
    overwrite_rls: overwrite,
    sheets: l.sheets.map((s) => ({ views: s.map((p) => ({ view: p.port, x_mm: p.x, y_mm: p.y })) })),
    left_out: [...l.leftOut],
  };
}

/** Why the layout cannot be saved yet, or null. The server refuses the same two (the layout must say exactly what is
 *  made); every other finding is advice and saves. */
export function saveBlocked(findings: readonly LayoutFinding[]): string | null {
  const waiting = findings.find((f) => f.code === "not_placed");
  if (waiting) return `${waiting.message}: place each view or leave it out`;
  const empty = findings.find((f) => f.code === "empty_sheet");
  if (empty) return `${empty.message}: remove it or put a view on it`;
  return null;
}

/** The findings as the composer lists them: the same fault on one sheet is one line, so a smaller paper does not make a
 *  wall of them. The views are still named, in `names`. */
export function groupedFindings(findings: readonly LayoutFinding[]): (LayoutFinding & { names?: string[]; relay?: boolean })[] {
  const out: (LayoutFinding & { names?: string[]; relay?: boolean })[] = [];
  const done = new Set<string>();
  for (const f of findings) {
    const key = `${f.code}:${f.sheet ?? ""}`;
    if (done.has(key)) continue;
    const same = findings.filter((g) => `${g.code}:${g.sheet ?? ""}` === key);
    if (same.length === 1 || (f.code !== "off_sheet" && f.code !== "overlap" && f.code !== "too_big")) {
      out.push(...(f.code === "off_sheet" || f.code === "overlap" ? [{ ...f, relay: true }] : same));
      done.add(key);
      continue;
    }
    const ports = same.flatMap((g) => g.ports);
    const names = same.map((g) => g.message);
    const sheet = (f.sheet ?? 0) + 1;
    const message =
      f.code === "off_sheet"
        ? `${same.length} views run past the usable area of sheet ${sheet}`
        : f.code === "overlap"
          ? `${same.length} pairs of views overlap on sheet ${sheet}`
          : `${same.length} views are too big for the paper: choose a larger size, or a library sheet with a smaller scale`;
    out.push({ ...f, ports, message, names, ...(f.code !== "too_big" && { relay: true }) });
    done.add(key);
  }
  return out;
}

/** The first place a waiting view fits without covering another, sheet by sheet; the top of the last sheet when none. */
export function freeSpot(l: Layout, ports: readonly Port[], id: string, size: PaperSize, areas?: SheetLayoutPolicy): { sheet: number; x: number; y: number } {
  const a = areaOf(size, areas);
  const byId = new Map(ports.map((p) => [p.id, p]));
  const v = byId.get(id);
  const STEP = 5;
  for (let sheet = 0; v && sheet < l.sheets.length; sheet++) {
    const taken = (l.sheets[sheet] ?? []).flatMap((p) => {
      const q = byId.get(p.port);
      return q ? [{ x: p.x, y: p.y, w: q.w, h: q.h }] : [];
    });
    for (let y = a.top; y + v.h <= a.bottom; y += STEP)
      for (let x = a.left; x + v.w <= a.right; x += STEP)
        if (!taken.some((q) => x < q.x + q.w && q.x < x + v.w && y < q.y + q.h && q.y < y + v.h)) return { sheet, x, y };
  }
  return { sheet: Math.max(0, l.sheets.length - 1), x: a.left, y: a.top };
}

/** A layout under a changed set of views: those still there stay where they were put, new ones wait to be placed. */
export function keepViews(l: Layout, ports: readonly Port[]): Layout {
  const ids = new Set(ports.map((p) => p.id));
  return { sheets: l.sheets.map((s) => s.filter((p) => ids.has(p.port))), leftOut: l.leftOut.filter((id) => ids.has(id)) };
}
