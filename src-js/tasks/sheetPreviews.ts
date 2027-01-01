// What a task's sheets look like, as drawings the library's `SheetPreview` can draw: the sheets a set task lays out,
// or the sheet(s) a task copies. Pure, tested in sheetPreviews.test.ts.
//
// A create-RLS task copies its template's layout onto paper of the size it names, so its drawing is the template's
// viewports on that paper, each sized for the task's room (`fitToRoom`) and centred where the template had it. A set task's sheets are its own layout (each view's centre and size), turned into
// the viewport shape the library preview reads. Nothing here places a view: the positions are the task's or the template's.

import { elevationInsets, type Insets, type SheetLayoutPolicy } from "../ui/sheet/area.js";
import type { ViewportInfo } from "../ui/sheet/types.js";
import type { SheetRecord } from "../library/types.js";
import { MARKER_SIDE } from "../ui/sheet/area.js";
import { kindOf, previewOf } from "../ui/sheet/preview.js";
import { aimed, boxExtent, headingOf, arrowLength, type Aims, type Vec } from "./camera.js";
import { nearestSheet, originsOf, overlapPairs } from "../ui/sheet/canvas.js";
import { savedCentres, setKey, templateKey, type Centres, type Relocated } from "./saveBodies.js";
import type { RlsPlan, RlsSetPlan, SetSheetView, Task } from "./types.js";

export interface TaskSheetPreview {
  title: string;
  record: Pick<SheetRecord, "size_mm" | "sheet">;
  /** Each viewport's key, in the order of `record.sheet.view_ports`: what a move is saved against. */
  keys: (string | undefined)[];
  /** This room's outline and its doors (model mm), drawn on the plan viewport; a create-RLS task made since the task kept them. */
  room?: { outline: [number, number][]; doors: [number, number][][] };
}

/** `p` with its box (size kept) centred on `centre`; its centre point follows, which the elevation lines and cameras drawn on the plan read. */
function placedAt(p: ViewportInfo, centre: [number, number]): ViewportInfo {
  const box = p.bounding_box;
  if (!box) return p;
  const [w, h] = [box.max_x - box.min_x, box.max_y - box.min_y];
  return {
    ...p,
    bounding_box: { min_x: centre[0] - w / 2, max_x: centre[0] + w / 2, min_y: centre[1] - h / 2, max_y: centre[1] + h / 2 },
    centre_point: { x: centre[0], y: centre[1] },
  };
}

/** A size token's paper, landscape, mm (the server's `paper_of`). */
const PAPER_MM: Record<string, [number, number]> = {
  a0: [1189, 841],
  a1: [841, 594],
  a2: [594, 420],
  a3: [420, 297],
};

export function paperOf(size: string | undefined): { width_mm: number; height_mm: number } | undefined {
  const p = PAPER_MM[(size ?? "").trim().toLowerCase()];
  return p ? { width_mm: p[0], height_mm: p[1] } : undefined;
}

const VP_TYPE: Record<SetSheetView["kind"], string> = {
  plan: "floor plan",
  elevation: "elevation",
  schedule: "schedule",
  three_d: "three d",
};

function setViewport(view: SetSheetView, plan: RlsSetPlan): ViewportInfo {
  const [cx, cy] = view.centre_mm;
  const [w, h] = view.size_mm;
  let scale: number | undefined;
  if (view.kind === "plan") scale = plan.plan?.scale;
  if (view.kind === "elevation") {
    scale = plan.markers
      ?.find((m) => m.room_id === view.room_id)
      ?.views.find((v) => v.marker_index === view.marker_index)?.scale;
  }
  return {
    vp_type: VP_TYPE[view.kind],
    bounding_box: { min_x: cx - w / 2, min_y: cy - h / 2, max_x: cx + w / 2, max_y: cy + h / 2 },
    centre_point: { x: cx, y: cy },
    view: { view_scale: scale, marker_index: view.marker_index, ...(view.kind === "elevation" && { side: MARKER_SIDE[view.marker_index ?? -1] }), ...((view.kind === "schedule" || view.kind === "elevation") && { room_number: plan.rooms.find((r) => r.room_id === view.room_id)?.number }) },
  } as ViewportInfo;
}

type Box = NonNullable<ViewportInfo["bounding_box"]>;

/** `box` grown (or shrunk) about its centre to `w` x `h`, so a view keeps the place the template gave it. */
function resized(box: Box, w: number, h: number): Box {
  const cx = (box.min_x + box.max_x) / 2;
  const cy = (box.min_y + box.max_y) / 2;
  return { min_x: cx - w / 2, max_x: cx + w / 2, min_y: cy - h / 2, max_y: cy + h / 2 };
}

/**
 * The template 3D viewport sized for the task's footprint: the new view is cropped tight round its section box, whose
 * plan is the task's plan crop and whose height is the template's, seen along the template's camera. The paper size
 * is that extent over the view scale plus whatever the template's box had beyond its own crop (about 6 mm on House
 * A's sheets). The export gives a 3D view no scale (0), so the sheet's plan scale stands in for it: 50H sheets
 * draw their 3D view at the same scale as the plan. Null when any of those is unknown.
 */
function threeDBox(p: ViewportInfo, rls: RlsPlan, scale: number | undefined, heading: [number, number] | null): Box | null {
  const [v, box, crop, footprint] = [p.view, p.bounding_box, p.view?.bounding_box, rls.plan_crop];
  const [lo, hi, f, u] = [v?.section_box_min, v?.section_box_max, v?.forward_direction, v?.up_direction];
  if (!box || !crop || !footprint || !lo || !hi || !f || !u || !scale) return null;
  // a camera a person aimed looks another way, so the box seen along it has another extent
  const [forward, up] = heading ? aimed([f.x, f.y, f.z ?? 0], [u.x, u.y, u.z ?? 0], heading) : [[f.x, f.y, f.z ?? 0] as Vec, [u.x, u.y, u.z ?? 0] as Vec];
  const [w, h] = boxExtent(
    forward,
    up,
    [footprint.max[0] - footprint.min[0], footprint.max[1] - footprint.min[1], (hi.z ?? 0) - (lo.z ?? 0)],
  );
  const margin = [box.max_x - box.min_x - (crop.max_x - crop.min_x) / scale, box.max_y - box.min_y - (crop.max_y - crop.min_y) / scale];
  return resized(box, w / scale + margin[0]!, h / scale + margin[1]!);
}

/**
 * The template's viewports sized for THIS room, each still centred where the template put it. The plan follows the
 * task's crop and an elevation the width of its new line; both change by the model difference over the view scale,
 * added to the template's own box, so what the template drew round the view (title, annotation crop) is kept. An
 * elevation's height is the template's (it is cropped to the template's height), and a schedule's size is Revit's.
 * The plan's crop, the elevation lines (and their crop's width) and each 3D camera are replaced with the task's so the lines and arrows the
 * preview draws on the plan agree with the boxes. A 3D view is sized by `threeDBox`.
 */
export function fitToRoom(sheet: SheetRecord["sheet"], rls: RlsPlan | undefined, aims?: Aims, around?: Insets | null): SheetRecord["sheet"] {
  if (!rls || !sheet.view_ports) return sheet;
  const lines = new Map<number, [[number, number], [number, number]]>();
  for (const m of rls.markers ?? []) for (const v of m.views) lines.set(v.view_id, [v.line_start, v.line_end]);
  const cameras = [...(rls.three_ds ?? [])].sort((a, b) => a.index - b.index);
  let threeD = 0;
  const planScale = sheet.view_ports.find((p) => kindOf(p.vp_type) === "plan")?.view?.view_scale || undefined;
  const view_ports = sheet.view_ports.map((p) => {
    const kind = kindOf(p.vp_type);
    const scale = p.view?.view_scale;
    const box = p.bounding_box;
    if (kind === "three_d") {
      // the server numbers a task's 3D views from 1
      const cam = cameras.find((c) => c.index === ++threeD);
      if (!cam || !p.view) return p;
      const heading = headingOf(cam, aims);
      // a heading a person chose (saved or not) changes the view; the template's own turned direction does not
      const chosen = aims?.get(cam.index) ?? cam.direction;
      const sized = threeDBox(p, rls, scale || planScale, chosen ? heading : null);
      // the preview draws a camera from its section box and direction: put the box where the task looks, with the
      // arrow a fixed length across (not the eye's distance, which is far outside the plan), so it ends at the room
      const [dx, dy] = heading ?? [0, 1];
      const half = arrowLength(rls) / Math.SQRT2;
      const [lo, hi] = [
        { x: cam.looks_at[0] - half, y: cam.looks_at[1] - half },
        { x: cam.looks_at[0] + half, y: cam.looks_at[1] + half },
      ];
      return {
        ...p,
        ...(sized && { bounding_box: sized }),
        view: { ...p.view, forward_direction: { x: dx, y: dy, z: 0 }, section_box_min: lo, section_box_max: hi },
      };
    }
    if (kind === "plan" && rls.plan_crop && p.view?.bounding_box) {
      const [old, crop] = [p.view.bounding_box, rls.plan_crop];
      const view = { ...p.view, bounding_box: { min_x: crop.min[0], min_y: crop.min[1], max_x: crop.max[0], max_y: crop.max[1] } };
      if (!box || !scale) return { ...p, view };
      const dw = (crop.max[0] - crop.min[0] - (old.max_x - old.min_x)) / scale;
      const dh = (crop.max[1] - crop.min[1] - (old.max_y - old.min_y)) / scale;
      return { ...p, view, bounding_box: resized(box, box.max_x - box.min_x + dw, box.max_y - box.min_y + dh) };
    }
    const line = kind === "elevation" ? lines.get((p as { view_id?: number }).view_id ?? NaN) : undefined;
    if (line && p.view) {
      const [[x0, y0], [x1, y1]] = line;
      const view = { ...p.view, line_start: { x: x0, y: y0 }, line_end: { x: x1, y: y1 } };
      // the crop's width is the line's length (its height is the template's), kept about its own middle
      const crop = p.view.bounding_box;
      if (crop) {
        const half = Math.hypot(x1 - x0, y1 - y0) / 2;
        const mid = (crop.min_x + crop.max_x) / 2;
        view.bounding_box = { ...crop, min_x: mid - half, max_x: mid + half };
      }
      const [a, b] = [p.view.line_start, p.view.line_end];
      if (!box || !scale || !a || !b) return { ...p, view };
      const dw = (Math.hypot(x1 - x0, y1 - y0) - Math.hypot(b.x - a.x, b.y - a.y)) / scale;
      const [w, h] = [box.max_x - box.min_x + dw, box.max_y - box.min_y];
      // the project keeps room round an elevation: never drawn smaller than the new crop with that room
      const grown = view.bounding_box as (typeof view.bounding_box & { min_z?: number; max_z?: number }) | undefined;
      const tall = grown && typeof grown.min_z === "number" && typeof grown.max_z === "number" ? (grown.max_z - grown.min_z) / scale : null;
      const least = around
        ? [Math.hypot(x1 - x0, y1 - y0) / scale + around.left + around.right, tall === null ? 0 : tall + around.top + around.bottom]
        : [0, 0];
      return { ...p, view, bounding_box: resized(box, Math.max(w, least[0]!), Math.max(h, least[1]!)) };
    }
    return p;
  });
  return { ...sheet, view_ports };
}

/**
 * Set views saved with a centre past their own sheet's edge, which the drawing shows on the sheet they are nearest to
 * (`taskSheetPreviews`): the centre on that sheet and the sheet. Revit reads what is STORED, so until these are saved
 * it would put them all on the sheet they were saved on, not where the page draws them.
 */
export function strandedViews(task: Task): { centres: Centres; to: Relocated } {
  const centres = new Map<string, [number, number]>();
  const to = new Map<string, number>();
  const set = task.rls_set;
  const size = set?.paper_mm ? { width_mm: set.paper_mm[0], height_mm: set.paper_mm[1] } : paperOf(set?.sheet_size ?? "");
  if (!set || !size) return { centres, to };
  const geoms = set.sheets.map(() => ({ width: size.width_mm, height: size.height_mm }));
  const origins = originsOf(geoms);
  set.sheets.forEach((s, from) =>
    s.views.forEach((v, j) => {
      const near = nearestSheet(geoms, (origins[from] ?? 0) + v.centre_mm[0], size.height_mm - v.centre_mm[1]) ?? from;
      if (near === from) return;
      centres.set(setKey(from, j), [v.centre_mm[0] + (origins[from] ?? 0) - (origins[near] ?? 0), v.centre_mm[1]]);
      to.set(setKey(from, j), near);
    }),
  );
  return { centres, to };
}

/**
 * The drawings for `task`, one per sheet it makes or copies, in order; empty when it has none. `draft` holds centres a
 * person has set and not saved; they go over the ones the task holds. A set's saved centres are in its views already.
 */
export function taskSheetPreviews(task: Task, draft?: Centres, aims?: Aims, to?: Relocated, layout?: SheetLayoutPolicy): TaskSheetPreview[] {
  const set = task.rls_set;
  if (set) {
    const size_mm = set.paper_mm ? { width_mm: set.paper_mm[0], height_mm: set.paper_mm[1] } : paperOf(set.sheet_size);
    // A view is drawn on the sheet a person dragged it to; else on the sheet its centre is NEAREST to, which is its own
    // unless it was saved with a centre past that sheet's edge (the drag before sheets could be crossed): Revit puts
    // a viewport on the sheet its centre is closest to, so that is the sheet it is drawn on, and it is not past an edge.
    const geoms = set.sheets.map(() => ({ width: size_mm?.width_mm ?? 0, height: size_mm?.height_mm ?? 0 }));
    const origins = originsOf(geoms);
    const placed = set.sheets.flatMap((s, from) =>
      s.views.map((v, j) => {
        const key = setKey(from, j);
        const dragged = to?.get(key);
        const centre = draft?.get(key) ?? v.centre_mm;
        if (dragged !== undefined || !size_mm) return { v: draft?.has(key) ? { ...v, centre_mm: centre } : v, from, key, at: dragged ?? from };
        const near = nearestSheet(geoms, (origins[from] ?? 0) + centre[0], size_mm.height_mm - centre[1]) ?? from;
        // its centre on the sheet it is drawn on: the distance between the two sheets' corners
        const shifted: [number, number] = [centre[0] + (origins[from] ?? 0) - (origins[near] ?? 0), centre[1]];
        return { v: near === from && !draft?.has(key) ? v : { ...v, centre_mm: shifted }, from, key, at: near };
      }),
    );
    return set.sheets.map((_, i) => {
      const all = placed.filter((x) => x.at === i);
      const own = [...all.filter((x) => x.from === i), ...all.filter((x) => x.from !== i)];
      const sheet = { view_ports: own.map(({ v }) => setViewport(v, set)) };
      return {
        title: `Sheet ${i + 1} of ${set.sheets.length} (${set.sheet_size.toUpperCase()})`,
        record: size_mm ? { size_mm, sheet } : { sheet },
        keys: own.map((x) => x.key),
      };
    });
  }
  const asked = task.kind === "create_rls" ? paperOf(task.rls?.sheet_size) : undefined;
  const centres = new Map([...savedCentres(task), ...(draft ?? [])]);
  return task.sheets.map((s) => {
    const size_mm = asked ?? s.size_mm;
    const fitted = (task.kind === "create_rls" ? fitToRoom(s.sheet as SheetRecord["sheet"], task.rls, aims, elevationInsets(layout)) : s.sheet) as SheetRecord["sheet"];
    const outline = task.kind === "create_rls" ? (task.rls?.room_outline ?? []) : [];
    const keys = (fitted.view_ports ?? []).map((p) => templateKey((p as { view_id?: unknown }).view_id));
    // the viewport keeps the size the room gave it and goes where it was put
    const view_ports = fitted.view_ports?.map((p, i) => {
      const at = task.kind === "create_rls" && keys[i] ? centres.get(keys[i]!) : undefined;
      return at ? placedAt(p, at) : p;
    });
    const sheet = (view_ports ? { ...fitted, view_ports } : fitted) as SheetRecord["sheet"];
    return {
      title: `${s.sheet_number}${s.sheet_name ? ` ${s.sheet_name}` : ""}${asked ? ` on ${String(task.rls?.sheet_size).toUpperCase()}` : ""}`,
      record: size_mm ? { size_mm, sheet } : { sheet },
      keys,
      ...(outline.length > 0 && { room: { outline, doors: task.rls?.doors ?? [] } }),
    };
  });
}

/** Whether the task's sheets fit their paper: `clipping` when any viewport reaches past the usable area. `unknown` for a task
 * with no sheet drawing or no measured paper, which says nothing either way. */
export interface SheetStatus {
  state: "ok" | "clipping" | "unknown";
  /** Viewports past the edge, over every sheet of the task. */
  clipped: number;
  /** Pairs of views covering each other, on a set task: the composer warns of the same. */
  overlaps: number;
}

export function sheetStatus(task: Task, draft?: Centres, aims?: Aims, to?: Relocated, layout?: SheetLayoutPolicy): SheetStatus {
  let measured = 0;
  let clipped = 0;
  let overlaps = 0;
  for (const p of taskSheetPreviews(task, draft, aims, to, layout)) {
    const preview = previewOf(p.record, layout);
    if (!preview?.measured) continue;
    measured += 1;
    clipped += preview.boxes.filter((b) => b.clipped).length;
    // a template's viewports may be drawn over each other on purpose; a set's are laid out by hand here
    if (task.kind === "create_rls_set")
      overlaps += overlapPairs(preview.boxes).length;
  }
  return { state: measured === 0 ? "unknown" : clipped + overlaps > 0 ? "clipping" : "ok", clipped, overlaps };
}
