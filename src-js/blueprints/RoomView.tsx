// The selected room, drawn: its outline, every element of it coloured by how it compares with the blueprint, and an outline
// where the blueprint puts an item the room lacks. A panel beside it lists the selected element's properties.
//
// **A drawing of the server's answer** (`GET .../audit-view`): the verdicts are the audit's, the places are the resolver's, the
// footprints and properties are the model's, and `roomLooks.ts` only joins and colours them. Green is a match, yellow a moved
// item (drawn where it is, with a dashed outline where the blueprint has it), red a mismatch, a red outline an item missing.

import { useMemo } from "react";

import { boundsOf, corners, pt, type Pt } from "./geometry.js";
import { drawn, LOOK_COLOUR, LOOK_LABEL, type AuditView, type Look, type ViewElement, type ViewPlacement, type ViewVerdict } from "./roomLooks.js";
import { usePanZoom, type View } from "./view.js";

const s = (p: Pt): string => `${p[0]},${-p[1]}`;

export type Selected = { kind: "element"; id: string } | { kind: "item"; id: string } | null;

function fit(view: AuditView): View {
  const points: Pt[] = view.outline.fine.map(pt);
  for (const e of view.room_elements) points.push(...(e.footprint ?? []), ...(e.centre ? [e.centre] : []));
  for (const p of view.placements) points.push(pt(p.centre));
  const b = boundsOf(points.length ? points : [[0, 0]]);
  const pad = Math.max(b.maxX - b.minX, b.maxY - b.minY, 1000) * 0.08;
  return { x: b.minX - pad, y: -(b.maxY + pad), w: b.maxX - b.minX + 2 * pad, h: b.maxY - b.minY + 2 * pad };
}

function placeBox(p: ViewPlacement): Pt[] {
  return corners({ centre: pt(p.centre), angle: Math.atan2(p.facing.y, p.facing.x) }, p.size_mm);
}

export function RoomView({ view, selected, onSelect }: { view: AuditView; selected: Selected; onSelect(s: Selected): void }) {
  const d = useMemo(() => drawn(view), [view]);
  const fitted = useMemo(() => fit(view), [view]);
  const { view: box, svg, onPointerDown, onPointerMove, onPointerUp } = usePanZoom(fitted);
  const dot = box.w / 140;
  return (
    <svg
      ref={svg}
      className="canvas roomview"
      viewBox={`${box.x} ${box.y} ${box.w} ${box.h}`}
      role="img"
      aria-label={`${view.room_name} against its blueprint`}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={() => {
        if (onPointerUp()) onSelect(null);
      }}
    >
      <polygon className="outline" points={view.outline.fine.map(pt).map(s).join(" ")} />
      {d.places.map(({ placement, look, verdict }) => {
        const on = selected?.kind === "item" && selected.id === placement.item_id;
        return (
          <g
            key={`p${placement.item_id}`}
            className={`place ${look}${on ? " selected" : ""}`}
            onPointerDown={(e) => e.stopPropagation()}
            onClick={(e) => {
              e.stopPropagation();
              onSelect({ kind: "item", id: placement.item_id });
            }}
          >
            <title>{`${placement.type_name}: ${LOOK_LABEL[look]} (blueprint place)`}</title>
            <polygon points={placeBox(placement).map(s).join(" ")} stroke={LOOK_COLOUR[look]} />
          </g>
        );
      })}
      {d.elements.map(({ element, look, verdict }) => {
        const on = selected?.kind === "element" && selected.id === element.id;
        const click = {
          onPointerDown: (e: React.PointerEvent) => e.stopPropagation(),
          onClick: (e: React.MouseEvent) => {
            e.stopPropagation();
            onSelect({ kind: "element", id: element.id });
          },
        };
        const fill = LOOK_COLOUR[look];
        const label = `${element.type_name}: ${verdict ? verdict.kind.replace(/_/g, " ") : "not judged"}`;
        if (element.footprint && element.footprint.length >= 3)
          return (
            <g key={`e${element.id}`} className={`el ${look}${on ? " selected" : ""}`} {...click}>
              <title>{label}</title>
              <polygon points={element.footprint.map(s).join(" ")} fill={fill} />
            </g>
          );
        if (element.ends)
          return (
            <g key={`e${element.id}`} className={`el line ${look}${on ? " selected" : ""}`} {...click}>
              <title>{label}</title>
              <line x1={element.ends[0][0]} y1={-element.ends[0][1]} x2={element.ends[1][0]} y2={-element.ends[1][1]} stroke={fill} />
            </g>
          );
        return element.centre ? (
          <g key={`e${element.id}`} className={`el point ${look}${on ? " selected" : ""}`} {...click}>
            <title>{label}</title>
            <circle cx={element.centre[0]} cy={-element.centre[1]} r={dot * 1.6} fill={fill} />
          </g>
        ) : null;
      })}
    </svg>
  );
}

export const verdictText = (v: ViewVerdict | undefined): string => {
  if (!v) return "not judged";
  // "face hosted: wall" says what the flag is about; a bare "unsupported host" does not
  const why = v.kind === "unsupported_host" && v.unsupported ? v.unsupported.replace(/_/g, " ") : "";
  const parts = [why ? (v.host_kind ? `${why}: ${v.host_kind.replace(/s$/i, "").toLowerCase()}` : why) : v.kind.replace(/_/g, " ")];
  if (v.distance_mm !== undefined) parts.push(`${Math.round(v.distance_mm)} mm from its place`);
  if (v.turn_deg !== undefined && v.turn_deg > 0.5) parts.push(`turned ${Math.round(v.turn_deg)} degrees`);
  if (v.paired_by === "ledger") parts.push("placed by a RoomMate task");
  if (v.paired_by === "source_id") parts.push("paired by its Revit id (the room the blueprint was captured from)");
  if (v.paired_by === "count") parts.push("the only one of its type, so paired by count");
  return parts.join(" · ");
};

/** One key/value row, as the viewer's inspector draws it (`ui/inspector.css`). */
function Row({ k, v }: { k: string; v: string }) {
  return (
    <div className="insp-row">
      <div className="insp-k">{k}</div>
      <div className="insp-v">{v}</div>
    </div>
  );
}

function Properties({ title, list }: { title: string; list: { name: string; value: string }[] }) {
  if (list.length === 0) return null;
  return (
    <details open={title === "Instance"}>
      <summary>
        {title} ({list.length})
      </summary>
      <div className="insp-rows">
        {list.map((p) => (
          <Row key={p.name} k={p.name} v={p.value} />
        ))}
      </div>
    </details>
  );
}

export interface SettleActions {
  busy: boolean;
  settle(action: "keep" | "leave_out", itemId: string): void;
  /** Queue a one-item update task that puts back an item a person took out by hand. */
  addBack(itemId: string): void;
}

const GONE = new Set(["missing", "removed_by_hand", "moved_out", "not_yet_seen"]);

/** What a person can decide about one deviation, for THIS room only: keep a moved item where it stands, or stop expecting
 *  an item the room no longer holds. The server works out the numbers from its own audit (`blueprint_deviation`). */
function Settle({ verdict, act }: { verdict: ViewVerdict | undefined; act: SettleActions }) {
  const id = verdict?.item_id;
  if (!verdict || !id) return null;
  if (verdict.kind === "moved")
    return (
      <p className="insp-actions">
        <button type="button" disabled={act.busy} onClick={() => act.settle("keep", id)} title="This room's layout takes the item's current place and turn, so it counts as matching and an update leaves it alone. The blueprint is not changed.">
          Keep this position
        </button>
      </p>
    );
  if (GONE.has(verdict.kind))
    return (
      <p className="insp-actions">
        {verdict.kind === "removed_by_hand" ? (
          <button type="button" disabled={act.busy} onClick={() => act.addBack(id)} title="Queues an update task, for the Tasks button in Revit, that adds this one item again. Nothing else in the room is touched, and nothing is stored: if the item is taken out again it reads as removed by hand again.">
            Add it back
          </button>
        ) : null}{" "}
        <button type="button" disabled={act.busy} onClick={() => act.settle("leave_out", id)} title="This room stops expecting the item, so it does not count against the score and an update does not add it. The blueprint is not changed.">
          Leave this item out of this room
        </button>
      </p>
    );
  return null;
}

export function ElementPanel({ view, selected, act }: { view: AuditView; selected: Selected; act: SettleActions }) {
  const d = useMemo(() => drawn(view), [view]);
  if (!selected) return <aside className="element-panel insp-panel"><div className="insp-note">Click an item on the plan to see its properties.</div></aside>;
  if (selected.kind === "item") {
    const hit = d.places.find((p) => p.placement.item_id === selected.id);
    if (!hit) return <aside className="element-panel insp-panel"><div className="insp-note">That item is no longer drawn.</div></aside>;
    return (
      <aside className="element-panel insp-panel">
        <div className="insp-head">
          <div className="insp-title">{hit.placement.type_name}</div>
          <div className="insp-sub">
            <i className="swatch" style={{ background: LOOK_COLOUR[hit.look] }} />
            {verdictText(hit.verdict)}
          </div>
        </div>
        <div className="insp-note">A blueprint item: {hit.look === "missing" ? "nothing in the room is it" : hit.look === "unjudged" ? "the audit does not judge it, so it is only drawn where the blueprint puts it" : "drawn here where the blueprint puts it"}. {hit.placement.rule}</div>
        <Settle verdict={hit.verdict} act={act} />
      </aside>
    );
  }
  const hit = d.elements.find((e) => e.element.id === selected.id);
  if (!hit) return <aside className="element-panel insp-panel"><div className="insp-note">That element is no longer in the room.</div></aside>;
  const e: ViewElement = hit.element;
  return (
    <aside className="element-panel insp-panel">
      <div className="insp-head">
        <div className="insp-title">{e.type_name}</div>
        <div className="insp-sub">
          <i className="swatch" style={{ background: LOOK_COLOUR[hit.look] }} />
          {verdictText(hit.verdict)}
        </div>
      </div>
      <h4>Element</h4>
      <div className="insp-rows">
        {e.family_name ? <Row k="Family" v={e.family_name} /> : null}
        {e.code ? <Row k="Type code" v={e.code} /> : null}
        <Row k="Element id" v={e.id} />
      </div>
      <Settle verdict={hit.verdict} act={act} />
      <Properties title="Instance" list={e.properties} />
      <Properties title="Type" list={e.type_properties} />
    </aside>
  );
}

export function RoomLegend() {
  const looks: Look[] = ["match", "moved", "mismatch", "missing", "unjudged"];
  return (
    <p className="legend">
      {looks.map((k) => (
        <span key={k}>
          <i className={`swatch ${k === "missing" ? "outline-only" : ""}`} style={k === "missing" ? { borderColor: LOOK_COLOUR[k] } : { background: LOOK_COLOUR[k] }} />
          {LOOK_LABEL[k]}
        </span>
      ))}
      <span>
        <i className="swatch dashed" />
        Where the blueprint has a moved item
      </span>
    </p>
  );
}
