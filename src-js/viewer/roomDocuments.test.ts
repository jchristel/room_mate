import { describe, expect, it } from "vitest";

import { NO_DATA_COLOUR } from "./colour.js";
import { BLUEPRINT_PLAN, DOCUMENTS_KEY, SHEETS_PLAN, describeDocuments, documentColourForRoom, documentsOf, indexDocuments } from "./roomDocuments.js";
import type { Room } from "../renderer/types.js";

const room = (model_id: string, id: string): Room => ({ model_id, id });

describe("room documents", () => {
  const index = indexDocuments([
    {
      model_id: "a",
      room_id: "1",
      sheets: [
        { name: "R-1", from_revit: true, from_task: false },
        { name: "R-2", from_revit: true, from_task: true },
        { name: "R-3", from_revit: false, from_task: true },
      ],
      blueprints: [],
    },
  ]);

  it("says how each arrived", () => {
    expect(describeDocuments(documentsOf(room("a", "1"), index).sheets)).toBe("R-1 (From Revit), R-2 (From Revit and From Task), R-3 (From Task)");
    expect(describeDocuments(documentsOf(room("a", "9"), index).sheets)).toBe("none");
  });

  it("colours has and has not", () => {
    expect(documentColourForRoom(room("a", "1"), SHEETS_PLAN, index)).toBe(DOCUMENTS_KEY[SHEETS_PLAN].colour);
    expect(documentColourForRoom(room("a", "1"), BLUEPRINT_PLAN, index)).toBe(NO_DATA_COLOUR);
  });

  it("keeps the same room id in another model apart", () => {
    expect(documentColourForRoom(room("b", "1"), SHEETS_PLAN, index)).toBe(NO_DATA_COLOUR);
  });
});
