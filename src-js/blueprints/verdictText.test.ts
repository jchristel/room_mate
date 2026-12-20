import { describe, expect, it } from "vitest";

import { verdictText } from "./RoomView.js";

describe("verdictText", () => {
  it("says what a face hosted flag's face belongs to", () => {
    expect(verdictText({ kind: "unsupported_host", type_name: "t", unsupported: "face_hosted", host_kind: "Walls" })).toBe("face hosted: wall");
  });
  it("says only why when the face is unnamed, and keeps the kind for every other verdict", () => {
    expect(verdictText({ kind: "unsupported_host", type_name: "t", unsupported: "face_hosted" })).toBe("face hosted");
    expect(verdictText({ kind: "no_code", type_name: "t" })).toBe("no code");
  });
});
