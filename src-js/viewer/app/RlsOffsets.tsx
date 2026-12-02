// The flag for rooms with a base offset, shown before room layout sheet tasks are made: each such room's elevations
// either honour the offset (start at the room's floor, as modelled) or ignore it (start at the level). Honoured unless
// a person says otherwise.

import { setIgnoreOffset, type OffsetRoom, type RlsToolState } from "../rlsTool.js";
import { patchZoneRls } from "./store.js";

export function RlsOffsets({ zoneId, tool, rooms }: { zoneId: string; tool: RlsToolState; rooms: readonly OffsetRoom[] }) {
  if (rooms.length === 0) return null;
  const ids = rooms.map((r) => r.id);
  const all = (ignore: boolean) => patchZoneRls(zoneId, setIgnoreOffset(tool, ids, ignore));
  return (
    <div className="rlsOffsets" role="group" aria-label="Rooms with a base offset">
      <strong>
        {rooms.length === 1 ? "1 room has" : `${rooms.length} rooms have`} a base offset. Elevations:
      </strong>
      <button className="chip" onClick={() => all(false)}>
        Honour all
      </button>
      <button className="chip" onClick={() => all(true)}>
        Ignore all
      </button>
      <ul>
        {rooms.map((r) => (
          <li key={r.id}>
            <span>
              {r.name}: {Math.round(r.mm)} mm
            </span>
            <select
              className="picker"
              value={tool.ignoreOffset.includes(r.id) ? "ignore" : "honour"}
              onChange={(e) => patchZoneRls(zoneId, setIgnoreOffset(tool, [r.id], e.target.value === "ignore"))}
              aria-label={`Base offset of ${r.name}`}
            >
              <option value="honour">Honour the offset</option>
              <option value="ignore">Ignore it (start at the level)</option>
            </select>
          </li>
        ))}
      </ul>
    </div>
  );
}
