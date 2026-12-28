// Wires `viewMemory.ts` to the page: restore a project's view when the project becomes known, then save it whenever it
// changes. The pure parts (what is kept, how it is read back) are in `viewMemory.ts` and tested there.
//
// **Restore first, save after.** Saving is switched on only once a project has been adopted, so the page's defaults at
// start-up can never overwrite what the last visit left. A project with nothing saved keeps the zones as they are (a
// project switch does not reset the view; it just stops being saved under the old project).

import { COMPLIANCE_PLAN } from "../compliance.js";
import { isDocumentsPlan } from "../roomDocuments.js";
import { TASKS_PLAN } from "../taskStatus.js";
import { getState, setState, setZones, subscribe } from "./store.js";
import { loadView, saveView, snapshotView } from "./viewMemory.js";

let project: string | null = null;
let last = "";
let wired = false;

function save(): void {
  if (!project) return;
  const view = snapshotView(getState());
  const text = JSON.stringify(view);
  // The store notifies on every poll tick; only a changed view is worth a write.
  if (text === last) return;
  last = text;
  saveView(project, view);
}

/** Call when the project is known (and again when it changes). */
export function adoptProject(projectId: string): void {
  if (project === projectId) return;
  project = projectId;
  const saved = loadView(projectId);
  if (saved) {
    // A colour plan the project no longer offers (renamed, deleted in settings) falls back to what the zones have now,
    // which is the project's default.
    const { colourPlans, zones: now } = getState();
    const offered = (name: string) =>
      name === TASKS_PLAN || name === COMPLIANCE_PLAN || isDocumentsPlan(name) || colourPlans.some((p) => p.name === name);
    setZones(
      saved.zones.map((z, i) => ({
        ...z,
        colourPlan: z.colourPlan !== null && offered(z.colourPlan) ? z.colourPlan : (now[i] ?? now[0])?.colourPlan ?? null,
      })),
    );
    setState({ roomContents: { ...getState().roomContents, ...saved.roomContents }, filters: saved.filters });
  }
  last = JSON.stringify(snapshotView(getState()));
  if (!wired) {
    wired = true;
    subscribe(save);
  }
}
