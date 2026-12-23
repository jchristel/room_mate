// What the item table prints for a blueprint item: one row of plain text per item, so the table is only layout.

import type { BlueprintItem } from "./types.js";

export interface ItemRow {
  id: string;
  family: string;
  type: string;
  category: string;
  /** The value of the project's tag type code property ("" when it names none or the item has no value). */
  code: string;
  /** `wall` for a wall device, else `free`. */
  kind: string;
  edge: number;
  /** "684 mm, 33%": the distance along the edge, and the share of the edge it is. */
  along: string;
  /** "-7 mm" or "17% of the room's depth", as the recipe says it. */
  fromWall: string;
  size: string;
  host: string;
  height: string;
  note: string;
}

const mm = (v: number) => `${Math.round(v)} mm`;

const ALONG_MODE = { fixed_from_start: "from start", fixed_from_end: "from end", percent: "percent" } as const;

const blank = (v: string | undefined): boolean => (v ?? "").trim() === "" || (v ?? "").trim().toLowerCase() === "none";

/** An item's value of `name`: the instance's when it has one, else the type's (a blank instance value does not hide a real one). */
function propertyOf(item: BlueprintItem, name: string | null): string {
  if (!name) return "";
  const first = item.properties.find((p) => p.name === name)?.value;
  const value = !blank(first) ? first : item.type_properties.find((p) => p.name === name)?.value;
  return blank(value) ? "" : (value as string).trim();
}

export function rowOf(item: BlueprintItem, typeCodeProperty: string | null = null): ItemRow {
  const p = item.placement;
  const share = p.edge_len_mm > 0 ? Math.round((p.along_mm / p.edge_len_mm) * 100) : 0;
  const h = item.hosting;
  const host = h?.host_kind ? `${h.host_kind}${h.face_hosted ? " face" : ""}` : (h?.placement_type ?? "");
  const notes = [item.excluded ? "left out" : "", item.follows ? "follows another" : "", p.corner_anchored ? "corner" : ""].filter(Boolean);
  return {
    id: item.id,
    family: item.family_name ?? "",
    type: item.type_name,
    category: item.category,
    code: propertyOf(item, typeCodeProperty),
    kind: item.class === "wall_device" ? "wall" : "free",
    edge: p.edge,
    along: `${mm(p.along_mm)}, ${share}% (${ALONG_MODE[p.along_mode] ?? p.along_mode})`,
    fromWall: p.off_mode === "percent" && p.depth_mm > 0 ? `${Math.round((p.off_mm / p.depth_mm) * 100)}% of the room's depth` : mm(p.off_mm),
    size: `${Math.round(item.size_mm[0])} x ${Math.round(item.size_mm[1])}`,
    host,
    height: typeof item.height_mm === "number" ? mm(item.height_mm) : "",
    note: notes.join(", "),
  };
}
