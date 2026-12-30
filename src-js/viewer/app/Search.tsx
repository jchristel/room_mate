// The search box and its field picker.
//
// One query and one set of enabled fields for the whole page: every zone
// highlights the same match set and differs only in which level's matches are
// on screen. The match set itself goes into the store, so the zones apply it
// to what is ALREADY drawn — a search can match thousands of rooms, and a
// keystroke must not re-upload a level.

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useDismiss } from "../../ui/dismiss.js";

import { availableSearchFields, computeMatches, searchFieldLabel } from "../search.js";
import { levelsForPayload } from "../levels.js";
import { detectReferenceSources } from "../properties.js";
import { select, setSearch } from "./store.js";
import { useViewer } from "./useViewer.js";
import { showRoomOnPlan } from "./zoneRegistry.js";

export function Search() {
  const { payload, search } = useViewer();
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement | null>(null);
  const close = useCallback(() => setOpen(false), []);
  useDismiss(open, root, close);
  const input = useRef<HTMLInputElement | null>(null);
  // "/" goes to the search from anywhere but a box being typed in.
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      const at = e.target;
      if (e.key !== "/" || e.ctrlKey || e.metaKey || at instanceof HTMLInputElement || at instanceof HTMLTextAreaElement || at instanceof HTMLSelectElement) return;
      e.preventDefault();
      input.current?.focus();
    };
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, []);
  /** Which match Enter last went to, as an index into `ordered`; -1 before the first. Back to -1 whenever the matches change. */
  const [cursor, setCursor] = useState(-1);
  const sources = useMemo(() => detectReferenceSources(payload), [payload]);
  const fields = useMemo(() => availableSearchFields(payload?.rooms ?? [], sources), [payload, sources]);

  // A field the page has not seen before defaults to ON — the same "new field
  // → on" rule the grid's source toggles follow. A field that arrived with a
  // new project and was silently off would make the search quietly narrower
  // than it says it is.
  useEffect(() => {
    if (!fields.length) return;
    setSearch((prev) => {
      const next = new Set(prev.fields);
      for (const f of fields) if (!prev.seen.has(f)) next.add(f);
      return { fields: next, seen: new Set([...prev.seen, ...fields]) };
    });
  }, [fields]);

  // The match set is recomputed here rather than in the store, because it
  // depends on the payload AND the field picker AND the query — and the zones
  // only ever read the answer.
  useEffect(() => {
    const matches = computeMatches(payload?.rooms ?? [], search.query, search.fields, sources);
    setSearch(() => ({ matches, active: search.query.trim().length > 0 }));
  }, [payload, search.query, search.fields, sources]);

  // The matches in level order, then by name, so "next" walks a floor at a time and the order is the same
  // however the models were pushed. Rooms, not ids, because showing one needs the room.
  const ordered = useMemo(() => {
    if (!payload || !search.matches?.size) return [];
    const order = new Map(levelsForPayload(payload).map((l, i) => [l.id, i]));
    return (payload.rooms ?? [])
      .filter((r) => search.matches!.has(r.id))
      .sort(
        (a, b) =>
          (order.get(a.level_id ?? "") ?? 1e9) - (order.get(b.level_id ?? "") ?? 1e9) ||
          (a.name ?? a.id).localeCompare(b.name ?? b.id, undefined, { numeric: true }),
      );
  }, [payload, search.matches]);
  useEffect(() => setCursor(-1), [ordered]);

  const go = (step: 1 | -1) => {
    if (!ordered.length) return;
    const n = ordered.length;
    const at = cursor < 0 ? (step === 1 ? 0 : n - 1) : (cursor + step + n) % n;
    const room = ordered[at]!;
    setCursor(at);
    select("room", room.id);
    showRoomOnPlan(room);
  };

  return (
    <div className="search" ref={root}>
      <input
        ref={input}
        type="search"
        placeholder="Search rooms…"
        aria-label="Search rooms"
        autoComplete="off"
        value={search.query}
        onChange={(e) => setSearch(() => ({ query: e.target.value }))}
        // Enter goes to the next match (Shift+Enter the previous) and Escape drops the query: a search that dims
        // the plan must have a way out and a way through that does not need the pointer.
        onKeyDown={(e) => {
          if (e.key === "Escape" && search.query) setSearch(() => ({ query: "" }));
          else if (e.key === "Enter") go(e.shiftKey ? -1 : 1);
        }}
      />
      {ordered.length ? (
        <>
          <span className="search-count" aria-live="polite">
            {cursor >= 0 ? `${cursor + 1} of ${ordered.length}` : `${ordered.length} match${ordered.length === 1 ? "" : "es"}`}
          </span>
          <button className="ctl" title="Previous match (Shift+Enter)" aria-label="Previous match" onClick={() => go(-1)}>
            ‹
          </button>
          <button className="ctl" title="Next match (Enter)" aria-label="Next match" onClick={() => go(1)}>
            ›
          </button>
        </>
      ) : null}
      <button
        className="ctl"
        title="Choose which fields to search"
        aria-expanded={open}
        onClick={(e) => {
          e.stopPropagation();
          setOpen(!open);
        }}
      >
        Fields ▾
      </button>
      <div className={`fields-panel${open ? "" : " hidden"}`} onClick={(e) => e.stopPropagation()}>
        <div className="fields-actions">
          <button type="button" onClick={() => setSearch((prev) => ({ fields: new Set(fields), seen: prev.seen }))}>All</button>
          <button type="button" onClick={() => setSearch(() => ({ fields: new Set() }))}>None</button>
        </div>
        {fields.map((f) => (
          <label key={f}>
            <input
              type="checkbox"
              checked={search.fields.has(f)}
              onChange={(e) =>
                setSearch((prev) => {
                  const next = new Set(prev.fields);
                  if (e.target.checked) next.add(f);
                  else next.delete(f);
                  return { fields: next };
                })
              }
            />{" "}
            {searchFieldLabel(f, sources)}
          </label>
        ))}
      </div>
    </div>
  );
}
