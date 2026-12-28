import { describe, expect, it } from "vitest";
import { setIdFor } from "./filterSets.js";

describe("setIdFor", () => {
  it("makes a file-name-safe id, so one name always lands on one file", () => {
    expect(setIdFor("Chairs by room!")).toBe("chairs-by-room");
    expect(setIdFor("  CHAIRS   by room ")).toBe("chairs-by-room");
    expect(setIdFor("../../etc")).toBe("etc");
    expect(setIdFor("???")).toBe("filters");
  });
});
