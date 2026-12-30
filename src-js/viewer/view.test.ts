import { describe, expect, it } from "vitest";

import { describeView, newView, pickEye, problem, viewRequest, type ViewBody } from "./view.js";

const scope = { projectId: "House A", building: null, milestone: null } as never;

describe("the view tool's rules", () => {
  it("a click puts the eye there and a second click moves it", () => {
    const one = pickEye(newView(), "a", { x: 1, y: 2 });
    expect(one.eye).toEqual({ roomId: "a", at: { x: 1, y: 2 } });
    expect(pickEye(one, "b", null).eye?.roomId).toBe("b");
  });

  it("a click on the eye's own room without a point leaves it where it is", () => {
    const one = pickEye(newView(), "a", { x: 1, y: 2 });
    expect(pickEye(one, "a", null)).toBe(one);
  });

  it("says why it cannot ask yet, and asks in millimetres", () => {
    expect(problem(newView())).toMatch(/click a room/i);
    const v = pickEye(newView(), "a", { x: 1, y: 2 });
    expect(problem(v)).toBeNull();
    expect(problem({ ...v, height: "tall" })).toMatch(/eye height/i);
    expect(problem({ ...v, range: "0" })).toMatch(/range/i);
    const req = viewRequest(scope, v)!;
    expect(req.url).toBe("/projects/House%20A/field-of-view");
    expect(JSON.parse(req.body)).toEqual({ room_id: "a", x: 1, y: 2, eye_height_mm: 1700, range_mm: 30000 });
    expect(viewRequest(scope, newView())).toBeNull();
  });

  it("reads the answer as a line", () => {
    const body = {
      eye: { room_id: "a" },
      visible_area_m2: 21.68,
      farthest_mm: 3524,
      rooms: [{ room_id: "a" }, { room_id: "b" }],
    } as unknown as ViewBody;
    expect(describeView({ state: "done", body })).toBe("21.7 m² seen, out to 3.5 m, 1 other room in view");
  });
});
