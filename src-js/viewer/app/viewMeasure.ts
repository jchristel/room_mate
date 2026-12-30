// Asking the server what a zone's eye can see.
//
// One request per zone at a time, like `reachMeasure.ts`: a new one, or any edit, aborts the
// one in flight, and an answer that lands after is patched into the zone's CURRENT state.
// Unlike reach it is cheap (a fan of rays, not a storey of cells), so the bar runs it by
// itself when the eye or a number changes; this file only knows how to make the request.

import type { Scope } from "../scope.js";
import { viewRequest, type ViewBody, type ViewState } from "../view.js";
import { getState, patchZoneView } from "./store.js";

const inFlight = new Map<string, AbortController>();

/** The zone's view state now, or null when the tool is off. */
export const currentView = (zoneId: string): ViewState | null =>
  getState().zones.find((z) => z.id === zoneId)?.view ?? null;

/** Drop the request in flight for a zone, if any. */
export function abortView(zoneId: string): void {
  inFlight.get(zoneId)?.abort();
  inFlight.delete(zoneId);
}

/** Look from the zone's eye as it is now and put the answer in the zone. */
export async function lookFromEye(zoneId: string, scope: Scope): Promise<void> {
  const now = currentView(zoneId);
  const req = now ? viewRequest(scope, now) : null;
  if (!now || !req) return;
  abortView(zoneId);
  const ac = new AbortController();
  inFlight.set(zoneId, ac);
  patchZoneView(zoneId, { ...now, result: { state: "loading" } });
  let next: ViewState["result"];
  try {
    const res = await fetch(req.url, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: req.body,
      cache: "no-store",
      signal: ac.signal,
    });
    if (res.status === 204) next = { state: "error", message: "No rooms have been pushed to this project yet." };
    else if (!res.ok) next = { state: "error", message: (await res.text()).trim() || `${req.url} -> ${res.status}` };
    else next = { state: "done", body: (await res.json()) as ViewBody };
  } catch (err) {
    if (ac.signal.aborted) return;
    next = { state: "error", message: `Could not read ${req.url}: ${String(err)}` };
  }
  const after = currentView(zoneId);
  if (after && !ac.signal.aborted) patchZoneView(zoneId, { ...after, result: next });
  if (inFlight.get(zoneId) === ac) inFlight.delete(zoneId);
}
