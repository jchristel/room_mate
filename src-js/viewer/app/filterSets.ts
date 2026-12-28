// Saved filter sets: the Filters menu's rules kept ON THE SERVER with the project, so colleagues can load them and a
// person can reuse them. The working copy stays in the browser (the saved view); this is the shared one.
//
// The server stores the rules verbatim and checks only what protects the store (`filters_api`); what a loaded rule MEANS is
// `restoreFilters`, which repairs or drops anything it does not recognise.

import { message, send } from "../../ui/api.js";
import { restoreFilters, type FilterRule } from "../filters.js";

export interface FilterSetSummary {
  id: string;
  name: string;
  rules: number;
}

const base = (project: string): string => `/api/filters/projects/${encodeURIComponent(project)}`;

/** A file-name-safe id from a name. Two names that slug alike are the same set, which is how saving under an existing name replaces it. */
export function setIdFor(name: string): string {
  return name.trim().toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "").slice(0, 60) || "filters";
}

export async function listFilterSets(project: string): Promise<FilterSetSummary[]> {
  try {
    const res = await fetch(base(project), { cache: "no-store" });
    return res.ok ? ((await res.json()) as FilterSetSummary[]) : [];
  } catch {
    return [];
  }
}

export async function saveFilterSet(project: string, name: string, filters: readonly FilterRule[]): Promise<string | null> {
  const id = setIdFor(name);
  const sent = await send<unknown>("PUT", `${base(project)}/${encodeURIComponent(id)}`, { id, name: name.trim(), filters });
  return sent.ok ? null : sent.error;
}

export async function loadFilterSet(project: string, id: string): Promise<FilterRule[] | string> {
  try {
    const res = await fetch(`${base(project)}/${encodeURIComponent(id)}`, { cache: "no-store" });
    if (!res.ok) return `Could not read that set (${res.status}).`;
    return restoreFilters(((await res.json()) as { filters?: unknown }).filters);
  } catch (e) {
    return message(e);
  }
}

export async function deleteFilterSet(project: string, id: string): Promise<string | null> {
  const sent = await send<unknown>("DELETE", `${base(project)}/${encodeURIComponent(id)}`, undefined);
  return sent.ok ? null : sent.error;
}
