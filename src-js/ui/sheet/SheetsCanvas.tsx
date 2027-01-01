// The sheets drawn as ONE drawing (`canvas.ts`): every sheet a fixed outline side by side, a box per viewport on them,
// and a column of tools to the right that does not scroll with the sheets and serves all of them: align the selection,
// a grid to snap to, and zoom. The viewer's set composer and the tasks page's sheet previews are both this component,
// each saying what its boxes are (data in) and what a move means (`onMoves` out); the gestures are written once.
//
// A box is selected by clicking it (shift or Ctrl/Cmd adds or takes one off) or by dragging a box round some, and is
// moved by dragging it (the whole selection moves). The sheet outlines are not boxes: they are never selected or moved.
// Zoom sizes the drawing and the scroll area pans it; Ctrl/Cmd with the wheel (a pinch is one) zooms too.

import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";

import { ALIGN_MODES, GRID_STEPS, pixelsPerUnit, pointInViewBox } from "./align.js";
import {
  alignBoxes,
  canvasBoxes,
  boxLabel,
  canvasView,
  heldOnPaper,
  keyOf,
  keysIn,
  LABEL_MM,
  moveBoxes,
  originsOf,
  overlapPairs,
  sheetAt,
  type LocalBox,
  type Move,
  type SheetGeom,
} from "./canvas.js";
import "./canvas.css";

/** A press moves a box only after the pointer has gone this far on the paper (mm), so a click selects without nudging. */
const DRAG_FROM_MM = 1;
const MAX_ZOOM = 12;

export interface CanvasBoxView {
  /** Unique on its sheet. */
  id: string;
  /** Top left corner on its sheet, paper mm, y down. */
  x: number;
  y: number;
  w: number;
  h: number;
  /** What colours it: plan, elevation, three_d, schedule or other. */
  kind: string;
  label: string;
  /** A second line, centred under the label. */
  sub?: string;
  tip?: string;
  /** More classes: estimate, tooBig, clipped. */
  className?: string;
  /** Drawn inside the box's group, under its label (crop outlines). */
  extra?: ReactNode;
  /** Room kept inside the box round the view's crop, paper mm: drawn dotted. */
  keepClear?: { left: number; right: number; top: number; bottom: number };
}

/** What an overlay needs to turn a pointer into its sheet's own paper mm, and how far the drawing is zoomed. */
export interface OverlayCtx {
  local: (e: { clientX: number; clientY: number }) => { x: number; y: number } | null;
  zoom: number;
}

export interface CanvasSheet extends SheetGeom {
  title: string;
  boxes: CanvasBoxView[];
  /** Drawn over the boxes in the sheet's own paper mm (elevation lines, camera arrows, the room). */
  overlay?: (ctx: OverlayCtx) => ReactNode;
}

export interface SheetsCanvasProps {
  sheets: readonly CanvasSheet[];
  /** Boxes can be selected, moved and aligned. Off: the sheets are only drawn (and zoomed). */
  editable?: boolean;
  /** A box may be moved onto another sheet: on the sheet its middle ends up on (true; off every sheet, nothing moves), or on the one
   * its middle is nearest to ("nearest"). Off: it stays on its own. */
  crossSheet?: boolean | "nearest";
  /** The align buttons and the snap grid in the tools column. Off where the sheets are a preview and the layout is not worked at here
   * (the viewer's set composer): a box still moves by drag, and zoom stays. */
  alignTools?: boolean;
  /** Outline the views covering another on the same sheet (a sheet laid out by hand). */
  markOverlaps?: boolean;
  /** The drawing is fitted to the height of its box too (the box must have a height of its own), not only its width. */
  fill?: boolean;
  /** Where the boxes ended up after a move or an align. Nothing is moved here: the caller changes its data and draws again. */
  onMoves?: (moves: Move[]) => void;
  /** A move was let go at (x, y) on the screen, off the drawing: true when the caller took the keys (the selection clears). */
  onOutside?: (keys: string[], clientX: number, clientY: number) => boolean;
  /** Something from outside (a drag out of a list) was dropped on `sheet` at its (x, y), paper mm: the key to select, if any. */
  onExternalDrop?: (data: DataTransfer, sheet: number, x: number, y: number) => string | void;
  /** More in the tools column, under the zoom. */
  toolsExtra?: ReactNode;
  caption?: ReactNode;
  /** Only the drawing: no tools column, no caption (a thumbnail). */
  bare?: boolean;
  className?: string;
}

type Gesture =
  | { kind: "move"; anchor: string; x: number; y: number; dx: number; dy: number; moved: boolean; alone: boolean; cx: number; cy: number }
  | { kind: "marquee"; x0: number; y0: number; x1: number; y1: number; add: boolean };

export function SheetsCanvas({ sheets, editable = false, crossSheet = false, fill = false, alignTools = true, onMoves, onOutside, onExternalDrop, toolsExtra, caption, bare = false, className, markOverlaps = false }: SheetsCanvasProps) {
  const svg = useRef<SVGSVGElement>(null);
  const scroller = useRef<HTMLDivElement>(null);
  const geoms: SheetGeom[] = sheets.map(({ width, height, inset }) => ({ width, height, ...(inset !== undefined && { inset }) }));
  const locals: LocalBox[] = sheets.flatMap((s, sheet) => s.boxes.map((b) => ({ sheet, id: b.id, x: b.x, y: b.y, w: b.w, h: b.h })));
  const view = canvasView(geoms);
  const origins = originsOf(geoms);
  const boxes = canvasBoxes(geoms, locals);
  const [selected, setSelected] = useState<ReadonlySet<string>>(new Set());
  const [grid, setGrid] = useState(0);
  const [zoom, setZoom] = useState(1);
  const [room, setRoom] = useState<{ w: number; h: number } | null>(null);

  // the selection as far as it still names a box (a move, a removal or a new task may have taken one)
  const present = new Set(boxes.map((b) => b.key));
  const chosen: ReadonlySet<string> = new Set([...selected].filter((k) => present.has(k)));

  // the gesture is kept in a ref (the window's handlers read the latest at once) and mirrored in state to draw it
  const gesture = useRef<Gesture | null>(null);
  const [drawn, setDrawn] = useState<Gesture | null>(null);
  const commit = (g: Gesture | null) => {
    gesture.current = g;
    setDrawn(g);
  };
  const live = useRef({ geoms, locals, boxes, view, chosen, grid, crossSheet, onMoves, onOutside });
  live.current = { geoms, locals, boxes, view, chosen, grid, crossSheet, onMoves, onOutside };

  const worldOf = (e: { clientX: number; clientY: number }) => {
    const el = svg.current;
    return el ? pointInViewBox(el.getBoundingClientRect(), live.current.view, e.clientX, e.clientY) : null;
  };

  // the drawing is sized in pixels from the room it has (a ResizeObserver, not CSS: the browsers differ on how an SVG
  // with a viewBox fills a flex box), times the zoom
  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el) return;
    const read = () => setRoom({ w: el.clientWidth, h: el.clientHeight });
    read();
    const ro = new ResizeObserver(read);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  // Ctrl or Cmd with the wheel zooms (a trackpad's pinch is one); a plain wheel still scrolls. Native, not React's,
  // which is passive and cannot stop the page zooming too.
  useEffect(() => {
    const el = scroller.current;
    if (!el) return;
    const on = (e: WheelEvent) => {
      if (!(e.ctrlKey || e.metaKey)) return;
      e.preventDefault();
      setZoom((k) => Math.min(MAX_ZOOM, Math.max(1, k * (e.deltaY < 0 ? 1.25 : 0.8))));
    };
    el.addEventListener("wheel", on, { passive: false });
    return () => el.removeEventListener("wheel", on);
  }, []);

  const active = drawn !== null;
  useEffect(() => {
    if (!active) return;
    const move = (e: PointerEvent) => {
      const g = gesture.current;
      const p = worldOf(e);
      if (!g || !p) return;
      if (g.kind === "marquee") return commit({ ...g, x1: p.x, y1: p.y });
      const [dx, dy] = [p.x - g.x, p.y - g.y];
      commit({ ...g, dx, dy, cx: e.clientX, cy: e.clientY, moved: g.moved || Math.hypot(dx, dy) > DRAG_FROM_MM });
    };
    const finish = (e: PointerEvent) => {
      const g = gesture.current;
      commit(null);
      if (!g || e.type === "pointercancel") return;
      const L = live.current;
      if (g.kind === "marquee") {
        const hit = keysIn(L.boxes, g.x0, g.y0, g.x1, g.y1);
        return setSelected(new Set(g.add ? [...L.chosen, ...hit] : hit));
      }
      if (!g.moved) {
        // a click on one of several selected boxes makes it the only one
        if (g.alone) setSelected(new Set([g.anchor]));
        return;
      }
      const keys = [...L.chosen];
      const rect = svg.current?.getBoundingClientRect();
      const off = rect ? e.clientX < rect.left || e.clientX > rect.right || e.clientY < rect.top || e.clientY > rect.bottom : false;
      // let go off the drawing: the caller may take the boxes (the viewer's list of waiting views)
      if (off && L.onOutside?.(keys, e.clientX, e.clientY)) return setSelected(new Set());
      const moves = moveBoxes(L.geoms, L.locals, keys, g.anchor, g.dx, g.dy, L.grid, L.crossSheet);
      if (!moves) return;
      // a drag stops at the paper's edge, as an arrow key does: a view past it cannot be seen to be brought back
      L.onMoves?.(moves.map((m) => heldOnPaper(m, L.locals, L.geoms)));
      setSelected(new Set(moves.map((m) => keyOf(m.to, m.id))));
    };
    const noSelect = (e: Event) => e.preventDefault();
    // belt and braces for Safari: nothing on the page is selectable while a gesture runs
    const body = document.body.style as CSSStyleDeclaration & { webkitUserSelect: string };
    const [wasUser, wasWebkit] = [body.userSelect, body.webkitUserSelect];
    body.userSelect = body.webkitUserSelect = "none";
    window.getSelection()?.removeAllRanges();
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", finish);
    window.addEventListener("pointercancel", finish);
    document.addEventListener("selectstart", noSelect);
    document.addEventListener("dragstart", noSelect);
    return () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", finish);
      window.removeEventListener("pointercancel", finish);
      document.removeEventListener("selectstart", noSelect);
      document.removeEventListener("dragstart", noSelect);
      body.userSelect = wasUser;
      body.webkitUserSelect = wasWebkit;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [active]);

  const pressBox = (e: React.PointerEvent, key: string) => {
    const p = worldOf(e);
    if (!p) return;
    // Not preventDefault: cancelling a pointerdown suppresses the mousedown, and the svg's onMouseDown cancel is what
    // stops Safari starting a text selection, which cancels the pointer stream once the pointer leaves the box.
    e.stopPropagation();
    const toggle = e.shiftKey || e.metaKey || e.ctrlKey;
    let keys: ReadonlySet<string> = chosen;
    if (toggle) {
      keys = chosen.has(key) ? new Set([...chosen].filter((k) => k !== key)) : new Set([...chosen, key]);
      setSelected(keys);
      if (!keys.has(key)) return;
    } else if (!chosen.has(key)) {
      keys = new Set([key]);
      setSelected(keys);
    }
    commit({ kind: "move", anchor: key, x: p.x, y: p.y, dx: 0, dy: 0, moved: false, alone: !toggle && keys.size > 1, cx: e.clientX, cy: e.clientY });
  };

  const pressBackground = (e: React.PointerEvent) => {
    const p = worldOf(e);
    if (!p) return;
    const add = e.shiftKey || e.metaKey || e.ctrlKey;
    if (!add && chosen.size > 0) setSelected(new Set());
    commit({ kind: "marquee", x0: p.x, y0: p.y, x1: p.x, y1: p.y, add });
  };

  const maxDim = Math.max(...sheets.map((s) => Math.max(s.width, s.height)), 1);
  const moving = drawn?.kind === "move" && drawn.moved ? drawn : null;
  // the box being dragged, drawn over the page too when the pointer has left the drawing
  const rect = svg.current?.getBoundingClientRect();
  const out = moving && rect ? moving.cx < rect.left || moving.cx > rect.right || moving.cy < rect.top || moving.cy > rect.bottom : false;
  const anchorBox = moving ? boxes.find((b) => b.key === moving.anchor) : undefined;
  const anchorView = anchorBox ? sheets[anchorBox.sheet]?.boxes.find((b) => b.id === anchorBox.boxId) : undefined;
  const px = rect ? pixelsPerUnit(rect, view) : 1;

  // pixels for the drawing: the room's width (and height when it fills) at zoom 1, 2px less so no scrollbar appears
  const fitScale = room ? Math.max(0, fill ? Math.min((room.w - 2) / view.w, (room.h - 2) / view.h) : (room.w - 2) / view.w) : 0;
  const size = fitScale > 0 ? { width: view.w * fitScale * zoom, height: view.h * fitScale * zoom } : { width: "100%" };

  const scale = fitScale * zoom;
  const covering = new Set(markOverlaps ? sheets.flatMap((s, sheet) => overlapPairs(s.boxes).flat().map((i) => keyOf(sheet, s.boxes[i]!.id))) : []);
  // a sheet where one elevation has to be named briefly names them all so
  const brief = sheets.map((s) => s.boxes.some((b) => b.kind === "elevation" && boxLabel(b.label, b.w, b.h, maxDim / 50, scale, b.sub)?.text !== b.label));
  const nudge = (e: React.KeyboardEvent, key: string) => {
    const step = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key];
    const toggle = e.shiftKey || e.metaKey || e.ctrlKey;
    if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      return setSelected(new Set(chosen.has(key) ? [...chosen].filter((k) => k !== key) : toggle ? [...chosen, key] : [key]));
    }
    const turn = { PageUp: -1, PageDown: 1 }[e.key];
    if (turn && crossSheet) {
      e.preventDefault();
      const keys = new Set(chosen.has(key) ? [...chosen] : [key]);
      const moves = boxes.flatMap((b) => {
        const to = b.sheet + turn;
        const at = locals.find((l) => l.sheet === b.sheet && l.id === b.boxId);
        return keys.has(b.key) && at && to >= 0 && to < sheets.length ? [{ sheet: b.sheet, to, id: b.boxId, x: at.x, y: at.y }] : [];
      });
      if (moves.length === 0) return;
      onMoves?.(moves);
      setSelected(new Set(moves.map((m) => keyOf(m.to, m.id))));
      // the view is drawn again on its new sheet: the focus goes with it
      const to = moves.find((m) => keyOf(m.sheet, m.id) === key);
      if (to) requestAnimationFrame(() => svg.current?.querySelector<SVGGElement>(`g[data-sheet="${to.to}"][data-port="${CSS.escape(to.id)}"]`)?.focus());
      return;
    }
    if (!step) return;
    e.preventDefault();
    e.stopPropagation();
    const keys = chosen.has(key) ? [...chosen] : [key];
    const mm = e.shiftKey ? 10 : 1;
    const dragged = moveBoxes(geoms, locals, keys, key, step[0]! * mm, step[1]! * mm, 0, crossSheet);
    if (!dragged) return;
    const moves = dragged.map((m) => heldOnPaper(m, locals, geoms));
    onMoves?.(moves);
    setSelected(new Set(moves.map((m) => keyOf(m.to, m.id))));
  };

  const align = (mode: Parameters<typeof alignBoxes>[2]) => {
    const moves = alignBoxes(locals, [...chosen], mode);
    onMoves?.(moves);
  };

  return (
    <figure className={`sheetsFigure${className ? ` ${className}` : ""}${fill ? " fill" : ""}`}>
      <div className="sheetsRow">
        <div className="sheetsScroll" ref={scroller}>
          <svg
            ref={svg}
            className={`sheetsCanvas${editable ? " editable" : ""}`}
            viewBox={`${view.x} ${view.y} ${view.w} ${view.h}`}
            style={size}
            role={editable ? "group" : "img"}
            aria-label={editable ? "The sheets. Tab to a view, Enter selects it, arrows move it 1 mm, Shift arrows 10 mm, Page Up and Down to another sheet." : "The sheets"}
            {...(editable && {
              onPointerDown: pressBackground,
              onMouseDown: (e: React.MouseEvent) => e.preventDefault(),
            })}
            {...(onExternalDrop && {
              onDragOver: (e: React.DragEvent) => e.preventDefault(),
              onDrop: (e: React.DragEvent) => {
                e.preventDefault();
                const p = worldOf(e);
                const sheet = p ? sheetAt(geoms, p.x, p.y) : null;
                if (!p || sheet === null) return;
                const key = onExternalDrop(e.dataTransfer, sheet, p.x - (origins[sheet] ?? 0), p.y);
                if (key) setSelected(new Set([key]));
              },
            })}
          >
            {sheets.map((s, i) => (
              <g key={`sheet${i}`} className="sheetOutline" transform={`translate(${origins[i]} 0)`}>
                <text className="sheetName" x={0} y={-4} fontSize={LABEL_MM * 0.65}>
                  {s.title}
                </text>
                <rect className="paper" x={0} y={0} width={s.width} height={s.height} />
                {grid > 0 && editable ? (
                  <path
                    className="grid"
                    d={[
                      ...Array.from({ length: Math.floor(s.width / grid) }, (_, k) => `M${(k + 1) * grid} 0V${s.height}`),
                      ...Array.from({ length: Math.floor(s.height / grid) }, (_, k) => `M0 ${(k + 1) * grid}H${s.width}`),
                    ].join("")}
                  />
                ) : null}
                {s.inset ? <rect className="margin" x={s.inset.left} y={s.inset.top} width={s.width - s.inset.left - s.inset.right} height={s.height - s.inset.top - s.inset.bottom} /> : null}
              </g>
            ))}
            {boxes.map((b) => {
              const v = sheets[b.sheet]?.boxes.find((x) => x.id === b.boxId);
              if (!v) return null;
              const drag = moving && chosen.has(b.key);
              const label = boxLabel(v.label, v.w, v.h, maxDim / 50, scale, v.sub, v.kind === "elevation" && brief[b.sheet]);
              const sub = label?.second ?? (v.sub && label?.text === v.label ? v.sub : null);
              const [x, y] = [b.x + (drag ? moving.dx : 0), b.y + (drag ? moving.dy : 0)];
              // the words sit in the middle of the view itself, clear of the dotted line round it
              const clear = v.keepClear ?? { left: 0, right: 0, top: 0, bottom: 0 };
              const [cx, cy] = [x + (v.w + clear.left - clear.right) / 2, y + (v.h + clear.top - clear.bottom) / 2];
              return (
                <g
                  key={b.key}
                  data-sheet={b.sheet}
                  data-port={b.boxId}
                  className={`port ${v.kind}${v.className ? ` ${v.className}` : ""}${chosen.has(b.key) ? " selected" : ""}${drag ? " dragging" : ""}${covering.has(b.key) ? " overlapping" : ""}`}
                  {...(editable && {
                    tabIndex: 0,
                    role: "button",
                    "aria-label": `${v.tip ?? v.label}, sheet ${b.sheet + 1}`,
                    "aria-pressed": chosen.has(b.key),
                    onPointerDown: (e: React.PointerEvent) => pressBox(e, b.key),
                    onKeyDown: (e: React.KeyboardEvent) => nudge(e, b.key),
                  })}
                >
                  <title>{v.tip ?? v.label}</title>
                  <rect className="box" x={x} y={y} width={v.w} height={v.h} />
                  {v.extra ? <g transform={`translate(${(origins[b.sheet] ?? 0) + (drag ? moving.dx : 0)} ${drag ? moving.dy : 0})`}>{v.extra}</g> : null}
                  {v.keepClear ? (
                    <rect
                      className="keep-clear"
                      x={x + v.keepClear.left}
                      y={y + v.keepClear.top}
                      width={Math.max(0, v.w - v.keepClear.left - v.keepClear.right)}
                      height={Math.max(0, v.h - v.keepClear.top - v.keepClear.bottom)}
                    />
                  ) : null}
                  {label ? (
                    <text x={cx} y={cy - (sub ? label.size * 0.6 : 0)} fontSize={label.size} textAnchor="middle" dominantBaseline="central">
                      {label.text}
                    </text>
                  ) : null}
                  {label && sub ? (
                    <text x={cx} y={cy + label.size * 0.6} fontSize={label.size} textAnchor="middle" dominantBaseline="central">
                      {sub}
                    </text>
                  ) : null}
                </g>
              );
            })}
            {sheets.map((s, i) =>
              s.overlay ? (
                <g key={`over${i}`} className="sheetOverlay" transform={`translate(${origins[i]} 0)`}>
                  {s.overlay({
                    local: (e) => {
                      const p = worldOf(e);
                      return p ? { x: p.x - (origins[i] ?? 0), y: p.y } : null;
                    },
                    zoom,
                  })}
                </g>
              ) : null,
            )}
            {drawn?.kind === "marquee" ? (
              <rect
                className="marquee"
                x={Math.min(drawn.x0, drawn.x1)}
                y={Math.min(drawn.y0, drawn.y1)}
                width={Math.abs(drawn.x1 - drawn.x0)}
                height={Math.abs(drawn.y1 - drawn.y0)}
              />
            ) : null}
          </svg>
        </div>
        {bare ? null : (
        <aside className="sheetsTools" role="toolbar" aria-label="Sheet tools">
          {editable ? (
            <>
              <span className="meta">{chosen.size === 0 ? "Click a view to select it (shift adds; draw a box round several), drag to move." : `${chosen.size} selected`}</span>
              {alignTools ? ALIGN_MODES.map((a) => (
                <button
                  key={a.mode}
                  type="button"
                  className="chip"
                  disabled={chosen.size < 2}
                  title={`${a.title}. Boxes on different sheets line up on the same distance from their sheet's corner.`}
                  onClick={() => align(a.mode)}
                >
                  {a.label}
                </button>
              )) : null}
              {alignTools ? <label title="Snap a dropped box to this grid, from the sheet's corner">
                Grid{" "}
                <select className="picker" value={grid} onChange={(e) => setGrid(Number(e.target.value))} aria-label="Snap grid">
                  {GRID_STEPS.map((g) => (
                    <option key={g} value={g}>
                      {g === 0 ? "off" : `${g} mm`}
                    </option>
                  ))}
                </select>
              </label> : null}
            </>
          ) : null}
          <div className="sheetsZoom" role="group" aria-label="Zoom">
            <button type="button" className="chip" disabled={zoom >= MAX_ZOOM} onClick={() => setZoom((k) => Math.min(MAX_ZOOM, k * 1.5))} aria-label="Zoom in" title="Zoom in (or Ctrl/Cmd + wheel)">
              +
            </button>
            <button type="button" className="chip" disabled={zoom <= 1} onClick={() => setZoom((k) => Math.max(1, k / 1.5))} aria-label="Zoom out" title="Zoom out">
              −
            </button>
            <button type="button" className="chip" disabled={zoom === 1} onClick={() => setZoom(1)} title="Show every sheet whole">
              Fit
            </button>
            {zoom > 1 ? <span className="meta">{Math.round(zoom * 100)}%</span> : null}
          </div>
          {toolsExtra}
        </aside>
        )}
      </div>
      {moving && out && anchorBox && anchorView ? (
        <div
          className={`sheetsGhost ${anchorView.kind}`}
          style={{
            left: moving.cx - (moving.x - anchorBox.x) * px,
            top: moving.cy - (moving.y - anchorBox.y) * px,
            width: anchorBox.w * px,
            height: anchorBox.h * px,
          }}
        >
          {anchorView.label}
        </div>
      ) : null}
      {caption && !bare ? <figcaption className="hint">{caption}</figcaption> : null}
    </figure>
  );
}
