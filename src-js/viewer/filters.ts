// Plan filters: rules made in the viewer that colour or hide things on the plan, and colour the rooms that hold them.
//
// **A filter is `what it tests` + `what it does` + `who it does it to`.**
//   - `entity` is what its conditions are tested against: one of the six element layers, or the rooms themselves.
//   - `target` is who gets the action: `self` (the matched elements) or `rooms` (the rooms that hold a match, or with
//     `contains: "none"` the rooms that hold NONE, which is how "rooms with no ceiling of this type" is asked).
//   - `action` is `colour`, `hide`, or `only` (show nothing of that layer except the matches). Only `colour` is
//     meaningful for a room target, and a room is never hidden here: the Rooms toggle is the one that does that.
//
// **Several filters apply at once, in list order.** Hide beats colour; between two colours the LATER filter wins, so
// the order is the precedence and the panel lets a person move a rule. `only` rules of one layer are a union.
//
// **Pure and page-free**: the screen and the SVG export both call `evaluateFilters` over their own copy of the data,
// so an exported level agrees with the same level drawn (the rule `storeyElements` already follows).
//
// **Property lookup is the tiered one** (instance, then type, a tier winning only when it holds something), with the
// element's own `$id`, `$name`, `$type_name` and `$category` for what a property lookup cannot reach.
//
// **A room is identified by model + id**, since a room id is unique only within its model. An element names its rooms
// by id alone (`owner_rooms`), which is read in the element's OWN model; a surface names them with their model.

import type { ElementColours } from "../renderer/seam.js";
import type { Room } from "../renderer/types.js";
import type { ElementEntity } from "./elementUrls.js";
import { isEmptyPropValue, tieredValue } from "./properties.js";
import { matchesAll } from "../ui/match.js";

export type FilterEntity = ElementEntity | "rooms";
export type Operator = "is" | "is not" | "contains" | "does not contain" | "empty" | "not empty" | ">" | "<";
export type FilterAction = "colour" | "hide" | "only";
export type FilterTarget = "self" | "rooms";

export const OPERATORS: readonly Operator[] = ["is", "is not", "contains", "does not contain", "empty", "not empty", ">", "<"];
export const FILTER_ENTITIES: readonly FilterEntity[] = ["doors", "windows", "ffe", "spaces", "ceilings", "floors", "walls", "rooms"];

export interface Condition {
  /** A property name, or `$id`, `$name`, `$type_name`, `$category`. */
  property: string;
  op: Operator;
  value: string;
}

export interface FilterRule {
  id: string;
  name: string;
  /** Off keeps the rule in the list without applying it. */
  on: boolean;
  entity: FilterEntity;
  /** ALL of these must hold. An empty list matches every element of the entity. */
  conditions: Condition[];
  action: FilterAction;
  /** A CSS colour, used by `colour`. */
  colour: string;
  target: FilterTarget;
  /** For a room target: rooms holding at least one match (`any`) or none (`none`). */
  contains: "any" | "none";
}

type Bag = Record<string, { value?: string } | undefined> | undefined;

/** What a filter reads off an element. A subset of every layer's record. */
export interface FilterElement {
  id: string;
  model_id?: string | undefined;
  name?: string | undefined;
  type_name?: string | undefined;
  category?: string | undefined;
  properties?: Bag;
  owner_rooms?: readonly string[] | undefined;
  rooms?: readonly { room_id: string; model_id?: string }[] | undefined;
}

/** The data a filter set is evaluated against. */
export interface FilterWorld {
  /** Every element of a layer that is in scope (all storeys loaded), unfiltered. */
  elements: (entity: ElementEntity) => readonly FilterElement[];
  /** The element's type-property bag, resolved against the payload it came from. */
  typeBag: (entity: ElementEntity, element: FilterElement) => Bag;
  /** The rooms a room rule may colour. */
  rooms: readonly Room[];
}

export interface RuleCount {
  /** Elements (or rooms, for a rooms rule) the conditions matched. */
  matches: number;
  /** Rooms the action reached, for a room target. */
  rooms: number;
}

export interface FilterOutcome {
  colourOf: (entity: ElementEntity, element: object) => string | null;
  hidden: (entity: ElementEntity, element: object) => boolean;
  roomColour: (room: Room) => string | null;
  counts: ReadonlyMap<string, RuleCount>;
  /** Whether any rule is applying: lets a caller skip the work when none is. */
  active: boolean;
}

export const NO_FILTERS: FilterOutcome = {
  colourOf: () => null,
  hidden: () => false,
  roomColour: () => null,
  counts: new Map(),
  active: false,
};

const roomKey = (model: string | undefined, id: string): string => `${model ?? ""}\u0001${id}`;

function valueOf(
  property: string,
  element: FilterElement,
  bag: Bag,
): string | null {
  switch (property) {
    case "$id":
      return element.id;
    case "$name":
      return element.name ?? null;
    case "$type_name":
      return element.type_name ?? null;
    case "$category":
      return element.category ?? null;
    default:
      return tieredValue(property, element.properties, bag);
  }
}

/** Whether one condition holds for a value (`null` is "the element carries no such thing"). */
export function conditionHolds(c: Condition, value: string | null): boolean {
  const has = value !== null && !isEmptyPropValue(value);
  switch (c.op) {
    case "empty":
      return !has;
    case "not empty":
      return has;
    case "is":
      return has && value!.trim().toLowerCase() === c.value.trim().toLowerCase();
    case "is not":
      return !has || value!.trim().toLowerCase() !== c.value.trim().toLowerCase();
    case "contains":
      return has && matchesAll(value!, c.value);
    case "does not contain":
      // An element with no value for the property does not contain the text, so it passes (as `is not` does).
      return !has || !matchesAll(value!, c.value);
    case ">":
    case "<": {
      if (!has) return false;
      const a = Number.parseFloat(value!);
      const b = Number.parseFloat(c.value);
      if (Number.isNaN(a) || Number.isNaN(b)) return false;
      return c.op === ">" ? a > b : a < b;
    }
  }
}

/** A rule's usable conditions: one still being typed (no property yet) is ignored, not "matches nothing". */
function usable(rule: FilterRule): Condition[] {
  return rule.conditions.filter((c) => c.property.trim() !== "" && (c.op === "empty" || c.op === "not empty" || c.value.trim() !== ""));
}

/** The rooms an element is attributed to, as model-scoped keys. */
function roomsOf(el: FilterElement): string[] {
  if (el.rooms?.length) return el.rooms.map((r) => roomKey(r.model_id ?? el.model_id, r.room_id));
  return (el.owner_rooms ?? []).map((id) => roomKey(el.model_id, id));
}

/** Evaluate a filter set. Rules that are off, or cannot act, are skipped. */
export function evaluateFilters(rules: readonly FilterRule[], world: FilterWorld): FilterOutcome {
  const live = rules.filter((r) => r.on);
  if (!live.length) return NO_FILTERS;

  const colours = new Map<ElementEntity, Map<object, string>>();
  const hide = new Map<ElementEntity, Set<object>>();
  const only = new Map<ElementEntity, Set<object>>();
  const roomColours = new Map<string, string>();
  const counts = new Map<string, RuleCount>();

  const into = <V>(m: Map<ElementEntity, V>, entity: ElementEntity, make: () => V): V => {
    let v = m.get(entity);
    if (!v) m.set(entity, (v = make()));
    return v;
  };

  const roomsHolding = (matched: readonly FilterElement[]): Set<string> => {
    const out = new Set<string>();
    for (const el of matched) for (const k of roomsOf(el)) out.add(k);
    return out;
  };

  for (const rule of live) {
    const conditions = usable(rule);

    if (rule.entity === "rooms") {
      // A rooms rule tests the room's own properties and colours that room.
      const matched = world.rooms.filter((room) =>
        conditions.every((c) =>
          conditionHolds(c, valueOf(c.property, { id: room.id, name: room.name, properties: room.properties }, undefined)),
        ),
      );
      counts.set(rule.id, { matches: matched.length, rooms: matched.length });
      if (rule.action === "colour") for (const room of matched) roomColours.set(roomKey(room.model_id, room.id), rule.colour);
      continue;
    }

    const entity = rule.entity;
    const matched = world.elements(entity).filter((el) => {
      const bag = world.typeBag(entity, el);
      return conditions.every((c) => conditionHolds(c, valueOf(c.property, el, bag)));
    });

    if (rule.target === "rooms") {
      const holding = roomsHolding(matched);
      const reached = world.rooms.filter((room) => holding.has(roomKey(room.model_id, room.id)) === (rule.contains === "any"));
      counts.set(rule.id, { matches: matched.length, rooms: reached.length });
      if (rule.action === "colour") for (const room of reached) roomColours.set(roomKey(room.model_id, room.id), rule.colour);
      continue;
    }

    counts.set(rule.id, { matches: matched.length, rooms: 0 });
    if (rule.action === "colour") {
      const m = into(colours, entity, () => new Map<object, string>());
      for (const el of matched) m.set(el, rule.colour);
    } else if (rule.action === "hide") {
      const s = into(hide, entity, () => new Set<object>());
      for (const el of matched) s.add(el);
    } else {
      const s = into(only, entity, () => new Set<object>());
      for (const el of matched) s.add(el);
    }
  }

  return {
    active: true,
    counts,
    colourOf: (entity, el) => colours.get(entity)?.get(el) ?? null,
    hidden: (entity, el) => {
      if (hide.get(entity)?.has(el)) return true;
      const keep = only.get(entity);
      return keep !== undefined && !keep.has(el);
    },
    roomColour: (room) => roomColours.get(roomKey(room.model_id, room.id)) ?? null,
  };
}

/** The outcome's per-element colours, in the shape the painters take. */
export function elementColours(outcome: FilterOutcome): ElementColours {
  const of = (entity: ElementEntity) => (element: object) => outcome.colourOf(entity, element);
  return {
    doors: of("doors"),
    windows: of("windows"),
    ffe: of("ffe"),
    spaces: of("spaces"),
    ceilings: of("ceilings"),
    floors: of("floors"),
    walls: of("walls"),
  };
}

// ---------------------------------------------------------------------------------------------------------------------
// Saved form. Restore never trusts what it reads: anything unknown is dropped and the rest merged onto defaults.

const isObject = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v);
const str = (v: unknown, fallback: string): string => (typeof v === "string" ? v : fallback);
const oneOf = <T extends string>(v: unknown, all: readonly T[], fallback: T): T =>
  typeof v === "string" && (all as readonly string[]).includes(v) ? (v as T) : fallback;

export const MAX_FILTERS = 40;
export const DEFAULT_COLOUR = "#e8590c";

let counter = 0;
export function newFilter(): FilterRule {
  counter += 1;
  return {
    id: `f${Date.now().toString(36)}${counter}`,
    name: "",
    on: true,
    entity: "ffe",
    conditions: [{ property: "$type_name", op: "contains", value: "" }],
    action: "colour",
    colour: DEFAULT_COLOUR,
    target: "self",
    contains: "any",
  };
}

/** A saved filter list, read defensively; anything that is not a filter is dropped. */
export function restoreFilters(raw: unknown): FilterRule[] {
  if (!Array.isArray(raw)) return [];
  const out: FilterRule[] = [];
  for (const entry of raw.slice(0, MAX_FILTERS)) {
    if (!isObject(entry)) continue;
    const entity = oneOf(entry["entity"], FILTER_ENTITIES, "ffe");
    const conditions = Array.isArray(entry["conditions"])
      ? entry["conditions"].filter(isObject).map((c) => ({
          property: str(c["property"], ""),
          op: oneOf(c["op"], OPERATORS, "contains"),
          value: str(c["value"], ""),
        }))
      : [];
    const target = entity === "rooms" ? "self" : oneOf(entry["target"], ["self", "rooms"] as const, "self");
    // A room is only ever coloured here, and hide / only mean nothing for a room target.
    const action = target === "rooms" || entity === "rooms" ? "colour" : oneOf(entry["action"], ["colour", "hide", "only"] as const, "colour");
    out.push({
      id: str(entry["id"], "") || newFilter().id,
      name: str(entry["name"], ""),
      on: entry["on"] !== false,
      entity,
      conditions,
      action,
      colour: /^#[0-9a-fA-F]{3,8}$/.test(str(entry["colour"], "")) ? (entry["colour"] as string) : DEFAULT_COLOUR,
      target,
      contains: oneOf(entry["contains"], ["any", "none"] as const, "any"),
    });
  }
  return out;
}
