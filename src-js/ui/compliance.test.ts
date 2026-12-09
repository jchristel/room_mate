import { describe, expect, it } from "vitest";

import { BANDS, columns, colourOf, EMPTY_COLOUR, NO_SCORE_COLOUR, scoreText, type RoomCompliance } from "./compliance.js";

const row = (extra: Partial<RoomCompliance>): RoomCompliance => ({
  assignment_id: "a",
  blueprint_id: "b",
  blueprint_name: "B",
  revision: 1,
  room: { model_id: "m", room_id: "r" },
  room_name: "WC",
  reading: "audited",
  items: 4,
  counts: {},
  ...extra,
});

describe("reading a room's compliance", () => {
  it("is green only for a score of 1, so a room that is all a little off is not", () => {
    expect(colourOf(row({ state: "tracked", score: 1 }))).toBe(BANDS[0]!.colour);
    expect(colourOf(row({ state: "tracked", score: 0.5 }))).toBe("#fee08b");
    expect(colourOf(row({ state: "mixed", score: 0.9 }))).toBe("#a6d96a");
    expect(colourOf(row({ state: "untracked", score: 0 }))).toBe("#d73027");
  });

  it("gives an empty room and a room with no score their own colours, not a low one", () => {
    expect(colourOf(row({ state: "empty", score: 0 }))).toBe(EMPTY_COLOUR);
    expect(colourOf(row({ state: "cannot_judge" }))).toBe(NO_SCORE_COLOUR);
    expect(colourOf(row({ reading: "room_gone" }))).toBe(NO_SCORE_COLOUR);
  });

  it("says the score in words", () => {
    expect(scoreText(row({ state: "tracked", score: 0.375 }))).toBe("38%");
    expect(scoreText(row({ state: "empty", score: 0 }))).toBe("empty");
    expect(scoreText(row({ state: "cannot_judge" }))).toBe("does not fit");
    expect(scoreText(row({ reading: "error" }))).toBe("not read");
  });

  it("groups the verdicts into table columns", () => {
    expect(columns({ in_place: 3, moved: 1, missing: 2, removed_by_hand: 1, not_yet_seen: 1, surplus: 2, foreign: 1, kit_differs: 1, no_code: 4 })).toEqual({
      inPlace: 3,
      moved: 1,
      missing: 2,
      gone: 2,
      extra: 3,
      other: 1,
    });
  });
});
