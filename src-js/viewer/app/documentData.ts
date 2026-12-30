// The rows behind the "Room sheets" and "Room blueprints" colourings and the room
// panel's list of them.
//
// **Read only while something shows them**, and again now and then, because a push or a task report
// from Revit is what changes them. Counted rather than owned by one reader, as the room tasks are.

import { fetchJson } from "./api.js";
import { getState, setRoomDocuments } from "./store.js";
import { indexDocuments, type DocumentRow } from "../roomDocuments.js";
import { pollWhileVisible } from "../../ui/poll.js";

const EVERY_MS = 20000;

let watchers = 0;
let stop: (() => void) | null = null;
let busy = false;

async function read(): Promise<void> {
  const project = getState().scope.projectId;
  if (!project || busy) return;
  busy = true;
  try {
    const rows = await fetchJson<DocumentRow[]>(`/projects/${encodeURIComponent(project)}/room-documents`);
    setRoomDocuments(indexDocuments(rows));
  } catch {
    // A failed read keeps what is drawn.
  } finally {
    busy = false;
  }
}

/** Start reading; returns the stop function, for an effect's cleanup. */
export function watchRoomDocuments(): () => void {
  watchers += 1;
  if (watchers === 1) {
    void read();
    stop = pollWhileVisible(() => void read(), EVERY_MS);
  } else if (getState().roomDocuments === null) void read();
  return () => {
    watchers -= 1;
    if (watchers === 0 && stop !== null) {
      stop();
      stop = null;
      setRoomDocuments(null);
    }
  };
}
