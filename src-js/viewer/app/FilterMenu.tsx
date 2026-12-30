// "Filters": rules made here that colour or hide things on the plan and colour the rooms that hold them.
//
// **Made in the viewer so the effect is seen at once**: every edit repaints the plan, and each rule shows how many
// things it matched. The rules are PAGE state (every zone applies them) kept per project in the saved view, in this
// browser only. What a rule does is `../filters.ts`; this file is the editor.
//
// Property names and values are suggested from the data already loaded for the rule's layer, so a person picks a
// parameter and a value that exist instead of typing them from memory.

import { useCallback, useEffect, useMemo, useState } from "react";

import { MAX_FILTERS, newFilter, OPERATORS, FILTER_ENTITIES, type Condition, type FilterEntity, type FilterOutcome, type FilterRule } from "../filters.js";
import { ColourInput } from "./ColourInput.js";
import { deleteFilterSet, listFilterSets, loadFilterSet, saveFilterSet, setIdFor, type FilterSetSummary } from "./filterSets.js";
import { DropMenu } from "./DropMenu.js";
import { layerPayload } from "./layers.js";
import { setFilters, type ZoneRow } from "./store.js";
import { useViewer } from "./useViewer.js";

const ENTITY_LABEL: Record<FilterEntity, string> = {
  doors: "Doors",
  windows: "Windows",
  ffe: "FF&E",
  spaces: "Spaces",
  ceilings: "Ceilings",
  floors: "Floors",
  walls: "Walls",
  rooms: "Rooms",
};

const BUILTIN = ["$id", "$name", "$type_name", "$category"];
const VALUE_CAP = 300;

type Bag = Record<string, { value?: string } | undefined> | undefined;

/** The property names, and the values of `property`, the layer's loaded data carries. */
function vocabulary(entity: FilterEntity, property: string, roomRows: readonly { properties?: Bag }[]) {
  const names = new Set<string>();
  const values = new Set<string>();
  const take = (bag: Bag) => {
    if (!bag) return;
    for (const [k, v] of Object.entries(bag)) {
      names.add(k);
      if (k === property && v?.value && values.size < VALUE_CAP) values.add(v.value);
    }
  };
  if (entity === "rooms") {
    for (const r of roomRows) take(r.properties);
  } else {
    const payload = layerPayload(entity) as Record<string, unknown> | null;
    for (const el of (payload?.[entity] ?? []) as { properties?: Bag }[]) take(el.properties);
    for (const bag of (payload?.["type_property_sets"] ?? []) as Bag[]) take(bag);
  }
  return { names: [...names].sort(), values: [...values].sort() };
}

function describe(rule: FilterRule, outcome: FilterOutcome): string {
  const c = outcome.counts.get(rule.id);
  if (!rule.on) return "off";
  if (!c) return "";
  if (rule.entity === "rooms") return `${c.matches} room${c.matches === 1 ? "" : "s"}`;
  const items = `${c.matches} match${c.matches === 1 ? "" : "es"}`;
  return rule.target === "rooms" ? `${items} · ${c.rooms} room${c.rooms === 1 ? "" : "s"}` : items;
}

export function FilterMenu({ zone, outcome }: { zone: ZoneRow; outcome: FilterOutcome }) {
  const { filters, payload, layersRevision, scope } = useViewer();
  const project = scope.projectId;
  const rooms = payload?.rooms ?? [];
  const live = filters.filter((f) => f.on).length;

  const update = (id: string, patch: Partial<FilterRule>) =>
    setFilters(filters.map((f) => (f.id === id ? normalise({ ...f, ...patch }) : f)));
  const move = (index: number, by: number) => {
    const to = index + by;
    if (to < 0 || to >= filters.length) return;
    const next = [...filters];
    [next[index], next[to]] = [next[to]!, next[index]!];
    setFilters(next);
  };

  return (
    <DropMenu label={`Filters: ${live}`} title="Colour or hide things on the plan with rules, and colour the rooms that hold them">
      <div className="filter-panel" data-zone={zone.id}>
        {filters.length === 0 ? (
          <p className="filter-empty">
            No filters. A filter tests one kind of thing (say FF&amp;E whose Type Name contains &ldquo;Chair&rdquo;) and then colours it,
            hides it, or colours every room that holds one.
          </p>
        ) : null}
        {filters.map((f, i) => (
          <FilterRow
            key={f.id}
            rule={f}
            summary={describe(f, outcome)}
            roomRows={rooms}
            revision={layersRevision}
            onChange={(patch) => update(f.id, patch)}
            onMove={(by) => move(i, by)}
            onRemove={() => setFilters(filters.filter((x) => x.id !== f.id))}
          />
        ))}
        <SavedSets project={project} filters={filters} />
        <div className="filter-actions">
          <button className="ctl" disabled={filters.length >= MAX_FILTERS} onClick={() => setFilters([...filters, newFilter()])}>
            + filter
          </button>
          <span className="filter-note">Later filters win over earlier ones. Kept in this browser, per project.</span>
        </div>
      </div>
    </DropMenu>
  );
}

/** A rule's fields must agree: a room is only ever coloured, and a room rule colours itself. */
function normalise(rule: FilterRule): FilterRule {
  if (rule.entity === "rooms") return { ...rule, target: "self", action: "colour" };
  if (rule.target === "rooms") return { ...rule, action: "colour" };
  return rule;
}

function FilterRow({
  rule,
  summary,
  roomRows,
  revision,
  onChange,
  onMove,
  onRemove,
}: {
  rule: FilterRule;
  summary: string;
  roomRows: readonly { properties?: Bag }[];
  revision: number;
  onChange: (patch: Partial<FilterRule>) => void;
  onMove: (by: number) => void;
  onRemove: () => void;
}) {
  // Suggestions follow the first condition's property, which is the one being typed most often. Recomputed when the
  // layer's data moves, not on every keystroke elsewhere.
  const focus = rule.conditions[0]?.property ?? "";
  const vocab = useMemo(
    () => vocabulary(rule.entity, focus, roomRows),
    // eslint-disable-next-line react-hooks/exhaustive-deps -- `revision` stands for "the layer's data moved"
    [rule.entity, focus, revision, roomRows],
  );
  const listId = `filter-${rule.id}`;
  const setCondition = (i: number, patch: Partial<Condition>) =>
    onChange({ conditions: rule.conditions.map((c, j) => (j === i ? { ...c, ...patch } : c)) });
  const isRoom = rule.entity === "rooms";
  const toRooms = !isRoom && rule.target === "rooms";

  return (
    <div className={`filter-row${rule.on ? "" : " off"}`}>
      <datalist id={`${listId}-names`}>
        {[...BUILTIN, ...vocab.names].map((n) => (
          <option key={n} value={n} />
        ))}
      </datalist>
      <datalist id={`${listId}-values`}>
        {vocab.values.map((v) => (
          <option key={v} value={v} />
        ))}
      </datalist>
      <div className="filter-head">
        <input type="checkbox" checked={rule.on} title="Apply this filter" onChange={(e) => onChange({ on: e.target.checked })} />
        <input
          type="text"
          className="filter-name"
          value={rule.name}
          placeholder="Filter name"
          onChange={(e) => onChange({ name: e.target.value })}
        />
        <span className="filter-count">{summary}</span>
        <button className="ctl" title="Move up (earlier filters lose to later ones)" onClick={() => onMove(-1)}>↑</button>
        <button className="ctl" title="Move down" onClick={() => onMove(1)}>↓</button>
        <button className="ctl" title="Delete this filter" onClick={onRemove}>✕</button>
      </div>
      <div className="filter-line">
        <span>Test</span>
        <select value={rule.entity} onChange={(e) => onChange({ entity: e.target.value as FilterEntity })}>
          {FILTER_ENTITIES.map((e) => (
            <option key={e} value={e}>
              {ENTITY_LABEL[e]}
            </option>
          ))}
        </select>
        <span>where</span>
      </div>
      {rule.conditions.map((c, i) => (
        <div className="filter-line cond" key={i}>
          <input
            type="text"
            list={`${listId}-names`}
            value={c.property}
            placeholder="property"
            onChange={(e) => setCondition(i, { property: e.target.value })}
          />
          <select value={c.op} onChange={(e) => setCondition(i, { op: e.target.value as Condition["op"] })}>
            {OPERATORS.map((o) => (
              <option key={o} value={o}>
                {o}
              </option>
            ))}
          </select>
          {c.op === "empty" || c.op === "not empty" ? null : (
            <input
              type="text"
              list={i === 0 ? `${listId}-values` : undefined}
              value={c.value}
              placeholder="value"
              onChange={(e) => setCondition(i, { value: e.target.value })}
            />
          )}
          <button
            className="ctl"
            title="Remove this condition (a filter with none matches everything)"
            onClick={() => onChange({ conditions: rule.conditions.filter((_, j) => j !== i) })}
          >
            ✕
          </button>
        </div>
      ))}
      <div className="filter-line">
        <button className="ctl" onClick={() => onChange({ conditions: [...rule.conditions, { property: "", op: "contains", value: "" }] })}>
          + condition
        </button>
        <span>(all must hold)</span>
      </div>
      <div className="filter-line">
        <span>then</span>
        <select value={rule.action} disabled={isRoom || toRooms} onChange={(e) => onChange({ action: e.target.value as FilterRule["action"] })}>
          <option value="colour">colour</option>
          <option value="hide">hide</option>
          <option value="only">show only</option>
        </select>
        {rule.action === "colour" ? (
          <ColourInput value={rule.colour} label="Filter colour" onCommit={(colour) => onChange({ colour })} />
        ) : null}
        {isRoom ? (
          <span>these rooms</span>
        ) : (
          <select
            value={rule.target === "rooms" ? rule.contains : "self"}
            onChange={(e) => {
              const v = e.target.value;
              if (v === "self") onChange({ target: "self" });
              else onChange({ target: "rooms", contains: v as "any" | "none" });
            }}
          >
            <option value="self">these {rule.entity === "ffe" ? "FF&E" : ENTITY_LABEL[rule.entity].toLowerCase()}</option>
            <option value="any">the rooms holding any of these</option>
            <option value="none">the rooms holding none of these</option>
          </select>
        )}
      </div>
    </div>
  );
}

/** The project's saved sets: save the filters as they stand, or load / add / delete one. Shared by everyone using the project. */
function SavedSets({ project, filters }: { project: string | null; filters: readonly FilterRule[] }) {
  const [sets, setSets] = useState<FilterSetSummary[]>([]);
  const [name, setName] = useState("");
  const [note, setNote] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const refresh = useCallback(async () => {
    if (project) setSets(await listFilterSets(project));
  }, [project]);
  useEffect(() => {
    void refresh();
  }, [refresh]);

  if (!project) return null;
  const exists = sets.some((s) => s.id === setIdFor(name));
  const run = async (work: () => Promise<string | null>) => {
    setBusy(true);
    setNote(null);
    const problem = await work();
    setBusy(false);
    if (problem) setNote(problem);
    else await refresh();
  };

  return (
    <div className="filter-saved">
      <div className="filter-saved-head">Saved for this project (shared)</div>
      <div className="filter-line">
        <input type="text" value={name} placeholder="Name this set" onChange={(e) => setName(e.target.value)} />
        <button
          className="ctl"
          disabled={busy || name.trim() === "" || filters.length === 0}
          title={filters.length === 0 ? "Nothing to save: add a filter first" : exists ? "A set with this name exists and will be replaced" : "Save the filters as they are now"}
          onClick={() =>
            run(async () => {
              const problem = await saveFilterSet(project, name, filters);
              if (!problem) setName("");
              return problem;
            })
          }
        >
          {exists ? "Replace" : "Save"}
        </button>
      </div>
      {sets.length === 0 ? <div className="filter-note">Nothing saved yet.</div> : null}
      {sets.map((s) => (
        <div className="filter-line" key={s.id}>
          <span className="filter-saved-name">
            {s.name} ({s.rules})
          </span>
          <button
            className="ctl"
            disabled={busy}
            title="Replace the current filters with this set"
            onClick={() =>
              run(async () => {
                const loaded = await loadFilterSet(project, s.id);
                if (typeof loaded === "string") return loaded;
                setFilters(loaded);
                return null;
              })
            }
          >
            Load
          </button>
          <button
            className="ctl"
            disabled={busy}
            title="Add this set's filters to the current ones"
            onClick={() =>
              run(async () => {
                const loaded = await loadFilterSet(project, s.id);
                if (typeof loaded === "string") return loaded;
                // Fresh ids, so adding a set twice (or one that shares ids with the current list) cannot collide.
                setFilters([...filters, ...loaded.map((f) => ({ ...f, id: newFilter().id }))].slice(0, MAX_FILTERS));
                return null;
              })
            }
          >
            Add
          </button>
          <button className="ctl" disabled={busy} title="Delete this saved set for everyone" onClick={() => run(() => deleteFilterSet(project, s.id))}>
            ✕
          </button>
        </div>
      ))}
      {note ? <div className="filter-note filter-error">{note}</div> : null}
    </div>
  );
}
