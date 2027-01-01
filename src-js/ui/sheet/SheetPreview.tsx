// A drawing of sheets: each one's outline and a labelled box per viewport, coloured by what the viewport is (plan,
// elevation, 3D, schedule), with the elevation lines and each 3D view's camera drawn on the plan. Geometry is
// `previewOf`; the drawing, selection, moving, aligning and zoom are `SheetsCanvas`, which the viewer's set composer
// uses too. This only turns a sheet record into what the canvas draws, and a move on the canvas into a viewport's centre.

import { useState, type ReactNode } from "react";

import type { SheetLayoutPolicy } from "./area.js";
import type { CanvasBoxView, CanvasSheet } from "./SheetsCanvas.js";
import { SheetsCanvas } from "./SheetsCanvas.js";
import { KIND_LABEL, previewOf, type PortKind } from "./preview.js";
import type { SheetDrawing } from "./types.js";

const KINDS: PortKind[] = ["plan", "elevation", "three_d", "schedule", "other"];

const tenth = (v: number) => Math.round(v * 10) / 10;

type Room = { outline: readonly (readonly [number, number])[]; doors: readonly (readonly (readonly [number, number])[])[] };

export interface SheetInput {
  record: SheetDrawing;
  /** The room's outline and its doors (the model's own frame, mm), drawn on the plan viewport, under the lines. */
  room?: Room;
  /** Named above the sheet; "Sheet 1" when omitted. */
  title?: string;
}

export interface SheetsPreviewProps {
  sheets: readonly SheetInput[];
  /** The project's usable sheet areas: drawn dashed, and a viewport past one is marked. */
  layout?: SheetLayoutPolicy;
  /** When given, each 3D view's camera has a grip at each end: called with the sheet, the view's index (from 1) and the
   * heading the grips now make, a unit vector in the model's frame, when a grip is let go. Nothing is changed here. */
  onAim?: (sheet: number, index: number, heading: [number, number]) => void;
  /** When given, the boxes can be selected (click; shift or Ctrl/Cmd adds; a box drawn round some), moved by a drag (the
   * whole selection moves), aligned and snapped to a grid: called with the sheet, the viewport's index in
   * `record.sheet.view_ports` and its new centre, paper mm from the bottom left (y up), rounded to 0.1, once for each
   * viewport that moved, and the sheet it is now on (another one when `crossSheet`). Nothing is moved here: the caller
   * puts the centre in the record and draws again. */
  onMove?: (sheet: number, port: number, centre: [number, number], to: number) => void;
  /** A viewport may be dragged onto another sheet and goes to the one its centre is nearest to. Off: it stays on its own. */
  crossSheet?: boolean;
  /** One sheet on its own in a page: held to a readable width, where several sheets take the page's. */
  single?: boolean;
  /** A thumbnail: only the drawing, no tools or caption. */
  compact?: boolean;
  /** More controls in the tools column (the tasks page's "Remove sheet"). */
  toolsExtra?: ReactNode;
}

export function SheetsPreview({ sheets, layout, onAim, onMove, crossSheet, single, compact, toolsExtra }: SheetsPreviewProps) {
  const [aim, setAim] = useState<{ sheet: number; index: number; end: "tail" | "tip"; x: number; y: number } | null>(null);
  const drawings = sheets.map((s) => ({ ...s, preview: previewOf(s.record, layout) }));
  if (drawings.every((d) => !d.preview)) return <p className="hint">Nothing to draw: the export has no viewport outlines and the paper size was not measured.</p>;
  const used = KINDS.filter((k) => drawings.some((d) => d.preview?.boxes.some((b) => b.kind === k)));
  const all = drawings.flatMap((d) => d.preview?.boxes ?? []);

  // a sheet the export cannot draw keeps its place as an empty one, so the sheets' numbers stay what the task says
  const canvasSheets: CanvasSheet[] = drawings.map((d, sheet) => {
    const p = d.preview;
    if (!p) return { width: 420, height: 297, title: d.title ?? `Sheet ${sheet + 1}`, boxes: [] };
    const fontSize = Math.max(p.width, p.height) / 45;
    const grip = Math.max(p.width, p.height) / 80;
    const frame = p.frame;
    const path = (ring: readonly (readonly [number, number])[]) => (frame ? ring.map((q) => frame.toPaper(q).join(",")).join(" ") : "");
    const arrowOf = (a: (typeof p.arrows)[number]) => {
      const [tail, tip] = [{ x: a.x1, y: a.y1 }, a.head[0]!];
      if (aim?.sheet !== sheet || aim.index !== a.index) return { tail, tip, shaft: { x: a.x2, y: a.y2 }, head: a.head };
      // a grip is being dragged: the arrow is redrawn between the grips as they are now
      const [t, h] = aim.end === "tail" ? [{ x: aim.x, y: aim.y }, tip] : [tail, { x: aim.x, y: aim.y }];
      const len = Math.hypot(h.x - t.x, h.y - t.y) || 1;
      const size = Math.max(2, len * 0.12);
      const [ux, uy] = [(h.x - t.x) / len, (h.y - t.y) / len];
      const [bx, by] = [h.x - ux * size, h.y - uy * size];
      return { tail: t, tip: h, shaft: { x: bx, y: by }, head: [h, { x: bx - uy * size * 0.5, y: by + ux * size * 0.5 }, { x: bx + uy * size * 0.5, y: by - ux * size * 0.5 }] };
    };
    const boxes: CanvasBoxView[] = p.boxes.map((b) => ({
      id: String(b.port),
      x: b.x,
      y: b.y,
      w: b.w,
      h: b.h,
      kind: b.kind,
      label: b.label,
      ...(b.sub && { sub: b.sub }),
      ...(b.clipped && { className: "clipped" }),
      ...((b.crop || b.annotation) && {
        extra: (
          <>
            {b.crop ? <rect className="view-crop" x={b.crop.x} y={b.crop.y} width={b.crop.w} height={b.crop.h} /> : null}
            {b.annotation ? <rect className="annotation-crop" x={b.annotation.x} y={b.annotation.y} width={b.annotation.w} height={b.annotation.h} /> : null}
          </>
        ),
      }),
    }));
    return {
      width: p.width,
      height: p.height,
      ...(p.inset && { inset: p.inset }),
      title: d.title ?? `Sheet ${sheet + 1}`,
      boxes,
      overlay: ({ local, zoom }) => (
        <>
          {d.room && frame ? (
            <g className="room" aria-label="Room">
              {d.room.doors.map((door, i) => (
                <polygon key={`door${i}`} className="door" points={path(door)} />
              ))}
              <polygon className="room-outline" points={path(d.room.outline)} />
            </g>
          ) : null}
          {p.lines.map((l, i) => (
            <g key={`line${i}`} className="elevation-line">
              <line x1={l.x1} y1={l.y1} x2={l.x2} y2={l.y2} />
              <text x={(l.x1 + l.x2) / 2} y={(l.y1 + l.y2) / 2} fontSize={fontSize} textAnchor="middle" dominantBaseline="central">
                {l.label}
              </text>
            </g>
          ))}
          {p.arrows.map((a, i) => {
            const s = arrowOf(a);
            // a grip at each end: dragging either sets the heading (the arrow's direction), the other end stays
            const gripOf = (end: "tail" | "tip", at: { x: number; y: number }) => (
              <circle
                key={end}
                className={`grip ${end}${aim?.sheet === sheet && aim.index === a.index && aim.end === end ? " dragging" : ""}`}
                cx={at.x}
                cy={at.y}
                r={grip / zoom}
                onPointerDown={(e) => {
                  e.stopPropagation();
                  e.currentTarget.setPointerCapture(e.pointerId);
                  setAim({ sheet, index: a.index, end, x: at.x, y: at.y });
                }}
                onPointerMove={(e) => {
                  const q = aim?.sheet === sheet && aim.index === a.index && aim.end === end ? local(e) : null;
                  if (q) setAim({ sheet, index: a.index, end, x: q.x, y: q.y });
                }}
                onPointerUp={() => {
                  if (!(aim?.sheet === sheet && aim.index === a.index && aim.end === end) || !frame) return setAim(null);
                  const [t, h] = [frame.toModel(s.tail.x, s.tail.y), frame.toModel(s.tip.x, s.tip.y)];
                  const len = Math.hypot(h[0] - t[0], h[1] - t[1]);
                  setAim(null);
                  if (len > 1e-6) onAim?.(sheet, a.index, [h[0] / len, h[1] / len]);
                }}
                onPointerCancel={() => setAim(null)}
              />
            );
            return (
              <g key={`camera${i}`} className="camera-arrow">
                <line x1={s.tail.x} y1={s.tail.y} x2={s.shaft.x} y2={s.shaft.y} />
                <polygon points={s.head.map((h) => `${h.x},${h.y}`).join(" ")} />
                <text x={s.tail.x} y={s.tail.y} fontSize={fontSize} textAnchor="middle" dominantBaseline="central">
                  {a.label}
                </text>
                {onAim && frame ? [gripOf("tail", s.tail), gripOf("tip", s.tip)] : null}
              </g>
            );
          })}
        </>
      ),
    };
  });

  const measured = drawings.every((d) => d.preview?.measured !== false);
  const sizes = drawings.flatMap((d) => (d.preview ? [`${Math.round(d.preview.width)} x ${Math.round(d.preview.height)} mm`] : [])).filter((x, i, a) => a.indexOf(x) === i);
  return (
    <SheetsCanvas
      className={`preview${single ? " single" : ""}${compact ? " compact" : ""}`}
      {...(compact && { bare: true })}
      sheets={canvasSheets}
      {...(toolsExtra && { toolsExtra })}
      {...(onMove && {
        editable: true,
        ...(crossSheet && { crossSheet: "nearest" as const }),
        onMoves: (moves) => {
          for (const m of moves) {
            // the box is as it was on the sheet it came from; its centre is on the sheet it goes to
            const b = drawings[m.sheet]?.preview?.boxes.find((x) => String(x.port) === m.id);
            const height = drawings[m.to]?.preview?.height;
            if (b && height !== undefined) onMove(m.sheet, b.port, [tenth(m.x + b.w / 2), tenth(height - (m.y + b.h / 2))], m.to);
          }
        },
      })}
      caption={
        <>
          {measured ? sizes.join(", ") : "Paper size not measured: outline drawn round the viewports"}
          {all.some((b) => b.annotation) ? " · dashed: view crop (short) and annotation crop (long), centred in the box" : ""}
          {all.some((b) => b.clipped) ? " · red outline: past the usable area" : ""}
          {drawings.some((d) => d.preview?.inset) ? " · dashed border: usable area" : ""}
          {" · "}
          {used.map((k) => (
            <span key={k} className={`key ${k}`}>
              {KIND_LABEL[k]}
            </span>
          ))}
        </>
      }
    />
  );
}

export interface PreviewProps {
  record: SheetDrawing;
  layout?: SheetLayoutPolicy;
  room?: Room;
  /** See `SheetsPreviewProps.onAim`, for the one sheet. */
  onAim?: (index: number, heading: [number, number]) => void;
  /** See `SheetsPreviewProps.onMove`, for the one sheet. */
  onMove?: (port: number, centre: [number, number]) => void;
  /** A thumbnail: only the drawing, no tools or caption. */
  compact?: boolean;
}

/** One sheet. */
export function SheetPreview({ record, layout, room, onAim, onMove, compact }: PreviewProps) {
  return (
    <SheetsPreview
      single
      {...(layout && { layout })}
      {...(compact && { compact })}
      sheets={[{ record, ...(room && { room }) }]}
      {...(onAim && { onAim: (_sheet: number, index: number, heading: [number, number]) => onAim(index, heading) })}
      {...(onMove && { onMove: (_sheet: number, port: number, centre: [number, number]) => onMove(port, centre) })}
    />
  );
}
