import { describe, expect, it } from "vitest";
import type { Room } from "../renderer/types.js";
import { conditionHolds, evaluateFilters, newFilter, restoreFilters, type FilterElement, type FilterRule, type FilterWorld } from "./filters.js";

const room = (id: string): Room => ({ id, model_id: "m", name: `Room ${id}`, properties: { Dept: { value: id === "r1" ? "Ward" : "Office", storage_type: null } } });
const prop = (v: string) => ({ value: v });

const chairs: FilterElement[] = [
  { id: "c1", model_id: "m", type_name: "Chair A", owner_rooms: ["r1"], properties: { Code: prop("X1") } },
  { id: "c2", model_id: "m", type_name: "Chair B", owner_rooms: ["r2"], properties: { Code: prop("None") } },
];
const walls: FilterElement[] = [{ id: "w1", model_id: "m", rooms: [{ room_id: "r1", model_id: "m" }] }];
const world: FilterWorld = {
  elements: (e) => (e === "ffe" ? chairs : e === "walls" ? walls : []),
  typeBag: (_e, el) => (el.id === "c2" ? { Code: prop("T9") } : undefined),
  rooms: [room("r1"), room("r2"), room("r3")],
};
const rule = (patch: Partial<FilterRule>): FilterRule => ({ ...newFilter(), ...patch });

describe("conditionHolds", () => {
  it("treats Revit's literal None as empty, and compares case-insensitively", () => {
    expect(conditionHolds({ property: "p", op: "empty", value: "" }, "None")).toBe(true);
    expect(conditionHolds({ property: "p", op: "is", value: "chair a" }, "Chair A")).toBe(true);
    expect(conditionHolds({ property: "p", op: "contains", value: "air a" }, "Chair A")).toBe(true);
    expect(conditionHolds({ property: "p", op: "does not contain", value: "chair" }, "Chair A")).toBe(false);
    expect(conditionHolds({ property: "p", op: "does not contain", value: "table" }, "Chair A")).toBe(true);
    expect(conditionHolds({ property: "p", op: "does not contain", value: "table" }, null)).toBe(true);
    expect(conditionHolds({ property: "p", op: ">", value: "3" }, "4.5 m")).toBe(true);
    expect(conditionHolds({ property: "p", op: ">", value: "3" }, "wide")).toBe(false);
  });
});

describe("evaluateFilters", () => {
  it("colours matched elements, the later rule winning", () => {
    const out = evaluateFilters(
      [
        rule({ id: "a", colour: "#111111", conditions: [{ property: "$type_name", op: "contains", value: "chair" }] }),
        rule({ id: "b", colour: "#222222", conditions: [{ property: "$type_name", op: "is", value: "Chair B" }] }),
      ],
      world,
    );
    expect(out.colourOf("ffe", chairs[0]!)).toBe("#111111");
    expect(out.colourOf("ffe", chairs[1]!)).toBe("#222222");
    expect(out.counts.get("a")).toEqual({ matches: 2, rooms: 0 });
  });

  it("reads the type tier only when the instance holds nothing", () => {
    const out = evaluateFilters([rule({ conditions: [{ property: "Code", op: "is", value: "T9" }] })], world);
    expect(out.colourOf("ffe", chairs[1]!)).not.toBeNull();
    expect(out.colourOf("ffe", chairs[0]!)).toBeNull();
  });

  it("hides, and 'only' hides everything else; hide beats colour", () => {
    const hide = evaluateFilters([rule({ action: "hide", conditions: [{ property: "$id", op: "is", value: "c1" }] })], world);
    expect(hide.hidden("ffe", chairs[0]!)).toBe(true);
    expect(hide.hidden("ffe", chairs[1]!)).toBe(false);
    const only = evaluateFilters([rule({ action: "only", conditions: [{ property: "$id", op: "is", value: "c1" }] })], world);
    expect(only.hidden("ffe", chairs[1]!)).toBe(true);
    expect(only.hidden("walls", walls[0]!)).toBe(false);
  });

  it("colours the rooms that hold a match, and those that hold none", () => {
    const cond = [{ property: "$id", op: "is" as const, value: "c1" }];
    const any = evaluateFilters([rule({ target: "rooms", contains: "any", conditions: cond })], world);
    expect(world.rooms.map((r) => any.roomColour(r) !== null)).toEqual([true, false, false]);
    const none = evaluateFilters([rule({ target: "rooms", contains: "none", conditions: cond })], world);
    expect(world.rooms.map((r) => none.roomColour(r) !== null)).toEqual([false, true, true]);
  });

  it("reaches rooms through a wall's named rooms, scoped to the model", () => {
    const out = evaluateFilters([rule({ entity: "walls", target: "rooms", conditions: [] })], world);
    expect(out.roomColour(world.rooms[0]!)).not.toBeNull();
    expect(out.roomColour({ ...world.rooms[0]!, model_id: "other" })).toBeNull();
  });

  it("filters rooms by their own properties", () => {
    const out = evaluateFilters([rule({ entity: "rooms", conditions: [{ property: "Dept", op: "is", value: "ward" }] })], world);
    expect(world.rooms.map((r) => out.roomColour(r) !== null)).toEqual([true, false, false]);
  });

  it("ignores a condition still being typed, and a rule that is off", () => {
    const typing = evaluateFilters([rule({ conditions: [{ property: "", op: "contains", value: "" }] })], world);
    expect(typing.counts.values().next().value).toEqual({ matches: 2, rooms: 0 });
    expect(evaluateFilters([rule({ on: false })], world).active).toBe(false);
  });
});

describe("restoreFilters", () => {
  it("keeps what is valid and repairs the rest", () => {
    const [r] = restoreFilters([{ entity: "nope", colour: "red", action: "hide", target: "rooms", conditions: [{ op: "zz" }] }, 5, null]);
    expect(r).toMatchObject({ entity: "ffe", action: "colour", target: "rooms", on: true });
    expect(r!.conditions[0]).toEqual({ property: "", op: "contains", value: "" });
    expect(restoreFilters("x")).toEqual([]);
  });
});
