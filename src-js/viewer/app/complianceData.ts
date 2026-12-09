// The rows behind the "Blueprint compliance" colouring.
//
// **Read only while a zone shows it**, and again every minute. An audit assembles the project's FF&E and resolves each
// assigned room, so this is read less often than the cheaper documents and tasks, and a push from Revit is what changes
// the answer. Counted rather than owned by one reader, as the room tasks are.

import { fetchJson } from "./api.js";
import { getState, setRoomCompliance } from "./store.js";
import { indexCompliance } from "../compliance.js";
import type { RoomCompliance } from "../../ui/compliance.js";

const EVERY_MS = 60000;

let watchers = 0;
let timer: ReturnType<typeof setInterval> | null = null;
let busy = false;

async function read(): Promise<void> {
  const project = getState().scope.projectId;
  if (!project || busy) return;
  busy = true;
  try {
    const rows = await fetchJson<RoomCompliance[]>(`/projects/${encodeURIComponent(project)}/blueprint-compliance`);
    setRoomCompliance(indexCompliance(rows));
  } catch {
    // A failed read keeps what is drawn.
  } finally {
    busy = false;
  }
}

/** Start reading; returns the stop function, for an effect's cleanup. */
export function watchRoomCompliance(): () => void {
  watchers += 1;
  if (watchers === 1) {
    void read();
    timer = setInterval(() => void read(), EVERY_MS);
  } else if (getState().roomCompliance === null) void read();
  return () => {
    watchers -= 1;
    if (watchers === 0 && timer !== null) {
      clearInterval(timer);
      timer = null;
      setRoomCompliance(null);
    }
  };
}
