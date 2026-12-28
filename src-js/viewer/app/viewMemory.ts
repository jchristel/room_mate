// What the viewer remembers between visits and between pages: **how the plan is being looked at**, per project.
//
// Remembered: how many zones there are and, for each, its level, colour plan, layers, rooms/labels/tags, what a click can
// reach (`pickable`), the areas overlay, the spaces model and the FF&E models switched off; and what the room panel lists.
// **Not remembered, on purpose:** a selection, an open route, reach, zone-editor, blueprint or RLS tool (each is an
// unfinished question about particular rooms), the pan and zoom (`zoneRegistry`), and anything about the data itself.
//
// Kept in `localStorage` per project (a convenience: a viewer without it simply starts from the defaults, nothing breaks).
// **Restore never trusts what it reads.** The saved value is merged onto the defaults key by key and only booleans, known
// keys and known shapes are taken, so a value from an older build, a hand-edit or another project cannot put the page in a
// state it cannot leave. A saved LEVEL that the project no longer has is harmless: the zone resolves it against the payload
// (`resolveLevel`) and falls back to the first.

import { restoreFilters, type FilterRule } from "../filters.js";
import { MAX_ZONES, newZone, type ContentsEntity, type ViewerState, type ZoneRow } from "./store.js";

const VERSION = 1;
const PREFIX = "viewer-view:";

/** The part of a zone that is remembered. */
export type SavedZone = Pick<
  ZoneRow,
  | "levelId"
  | "colourPlan"
  | "areasMode"
  | "areasTier"
  | "layers"
  | "showRooms"
  | "showLabels"
  | "showRouteTags"
  | "showReachTags"
  | "tags"
  | "pickable"
  | "spacesModel"
  | "ffeModelsOff"
>;

export interface SavedView {
  v: number;
  zones: SavedZone[];
  roomContents: ViewerState["roomContents"];
  filters: FilterRule[];
}

/** What to keep of the page now. Pure. */
export function snapshotView(s: Pick<ViewerState, "zones" | "roomContents" | "filters">): SavedView {
  return {
    v: VERSION,
    zones: s.zones.map((z) => ({
      levelId: z.levelId,
      colourPlan: z.colourPlan,
      areasMode: z.areasMode,
      areasTier: z.areasTier,
      layers: { ...z.layers },
      showRooms: z.showRooms,
      showLabels: z.showLabels,
      showRouteTags: z.showRouteTags,
      showReachTags: z.showReachTags,
      tags: { ...z.tags },
      pickable: { ...z.pickable },
      spacesModel: z.spacesModel,
      ffeModelsOff: [...z.ffeModelsOff],
    })),
    roomContents: { ...s.roomContents },
    filters: s.filters.map((f) => ({ ...f, conditions: f.conditions.map((c) => ({ ...c })) })),
  };
}

const isObject = (x: unknown): x is Record<string, unknown> => typeof x === "object" && x !== null && !Array.isArray(x);

/** Take the booleans of `saved` whose keys `base` already has. */
function flags<T extends Record<string, boolean>>(base: T, saved: unknown): T {
  if (!isObject(saved)) return base;
  const out: Record<string, boolean> = { ...base };
  for (const k of Object.keys(base)) if (typeof saved[k] === "boolean") out[k] = saved[k];
  return out as T;
}

const text = (x: unknown): string | null => (typeof x === "string" ? x : null);

/** Zones as they were left, or `null` when there is nothing usable to restore. Pure: reads nothing but its argument. */
export function restoreView(raw: unknown): { zones: ZoneRow[]; roomContents: Partial<ViewerState["roomContents"]>; filters: FilterRule[] } | null {
  if (!isObject(raw) || raw.v !== VERSION || !Array.isArray(raw.zones) || raw.zones.length === 0) return null;
  const zones = raw.zones.slice(0, MAX_ZONES).map((entry, i) => {
    const base = newZone(`zone-${i}`);
    if (!isObject(entry)) return base;
    const tier = entry.areasTier;
    return {
      ...base,
      levelId: text(entry.levelId),
      colourPlan: text(entry.colourPlan),
      areasMode: entry.areasMode === true,
      areasTier: typeof tier === "number" && Number.isInteger(tier) && tier >= 0 && tier < 10 ? tier : 0,
      layers: flags(base.layers, entry.layers),
      showRooms: typeof entry.showRooms === "boolean" ? entry.showRooms : base.showRooms,
      showLabels: typeof entry.showLabels === "boolean" ? entry.showLabels : base.showLabels,
      showRouteTags: typeof entry.showRouteTags === "boolean" ? entry.showRouteTags : base.showRouteTags,
      showReachTags: typeof entry.showReachTags === "boolean" ? entry.showReachTags : base.showReachTags,
      tags: flags(base.tags, entry.tags),
      pickable: flags(base.pickable, entry.pickable),
      spacesModel: text(entry.spacesModel) ?? "",
      ffeModelsOff: Array.isArray(entry.ffeModelsOff) ? entry.ffeModelsOff.filter((m): m is string => typeof m === "string") : [],
    };
  });
  const contents = isObject(raw.roomContents) ? flags({ doors: true, windows: true, ffe: true, ceilings: false, floors: false, walls: false } satisfies Record<ContentsEntity, boolean>, raw.roomContents) : {};
  return { zones, roomContents: contents, filters: restoreFilters(raw.filters) };
}

export function loadView(projectId: string): ReturnType<typeof restoreView> {
  try {
    const text = window.localStorage.getItem(PREFIX + projectId);
    return text ? restoreView(JSON.parse(text)) : null;
  } catch {
    return null;
  }
}

export function saveView(projectId: string, view: SavedView): void {
  try {
    window.localStorage.setItem(PREFIX + projectId, JSON.stringify(view));
  } catch {
    /* no storage: the view is remembered for this visit only */
  }
}
