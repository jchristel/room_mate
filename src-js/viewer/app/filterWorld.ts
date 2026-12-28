// What the plan filters are evaluated against on one level: the page's rooms and, for each layer a filter names, the
// layer's elements on that storey, loaded whether or not the layer is DRAWN (a rule about "rooms holding a ceiling"
// needs the ceilings fetched without drawing them -- `layerWanted`).
//
// One function for the screen and the SVG export, which each hand over their own lists, so an exported level agrees
// with the same level drawn.

import type { Room } from "../../renderer/types.js";
import type { ElementEntity } from "../elementUrls.js";
import type { FilterElement, FilterRule, FilterWorld } from "../filters.js";
import { typePropertiesOf, type ElementPayload } from "./layers.js";

/** The layers some live rule tests, so only those lists are gathered. */
export function entitiesUsed(filters: readonly FilterRule[]): ElementEntity[] {
  const out = new Set<ElementEntity>();
  for (const f of filters) if (f.on && f.entity !== "rooms") out.add(f.entity);
  return [...out];
}

export function makeFilterWorld(
  rooms: readonly Room[],
  lists: Partial<Record<ElementEntity, readonly unknown[]>>,
  payloads: Partial<Record<ElementEntity, ElementPayload | null | undefined>>,
): FilterWorld {
  return {
    rooms,
    elements: (entity) => (lists[entity] ?? []) as readonly FilterElement[],
    typeBag: (entity, element) => {
      const payload = payloads[entity];
      return payload ? typePropertiesOf(payload, element as { type_properties_ref?: number | null }) : undefined;
    },
  };
}
