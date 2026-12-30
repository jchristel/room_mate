// The renderer seam: everything a zone asks of whatever draws its plan.
//
// There is ONE implementation now (../gl/renderer.ts). The interface earned its
// place before that was true: it existed so the SVG renderer and the WebGL one
// could be swapped under a running page and compared on the same data in the
// same session, which is what kept the WebGL change from being a thousand-line
// diff nobody could read.
//
// It is kept rather than inlined because it is the contract that says what a
// plan renderer OWES the page — paint, pan, highlight, mark, pick, dispose —
// independently of how any of it is drawn. That was worth writing down while
// two implementations disagreed about the how, and it is still worth having
// written down now that the surviving one is several files of shaders and
// buffers whose entry points would otherwise be guesswork.
//
// Note what is NOT here any more: `cull()`. Viewport culling was an SVG
// necessity — the DOM charges per element per frame — and the WebGL renderer
// has nothing to cull, because its frame is four draw calls regardless of room
// count. It went with the SVG path rather than surviving as a no-op nobody
// could delete.
//
// Two rules about what belongs here, both from HANDOVER-webgl-renderer.md's
// Decision 1 (hybrid, only the bulk layer moves):
//
//   - Things there are THOUSANDS of are behind the seam: fills, holes,
//     outlines, labels, the cull and the pick.
//   - Things there are DOZENS of are not: the areas overlay stays SVG and stays
//     entirely outside this interface. `renderAreasOverlay` and `areaAtNode` are
//     untouched by the whole exercise.
//
// `setSelection` and `setHover` sit inside the seam even though each concerns
// exactly ONE element, and that is deliberate: they began as a CSS class on a
// room node, and the GL renderer draws them into a thin SVG overlay instead.
// Same call site, two implementations — which is the entire point of having a
// seam.

import type { TagsRequest } from "./elementTags.js";
import type { Ceiling, Door, Floor, Item, Rect, Room, Space, Wall, WindowOpening } from "./types.js";

/** Search state, applied WITHOUT a re-render. Preserving that property is an
 *  explicit obligation: a search can match thousands of rooms, and a keystroke
 *  must not re-upload a level. */
export interface HighlightState {
  searchActive: boolean;
  matchRoomIds: ReadonlySet<string> | null;
}

/**
 * Per-entity colour overrides, read from the project's settings.
 *
 * Structural rather than imported from `settings/generated/`: the renderer is a
 * drawing library that knows nothing about the settings contract, and pulling
 * that type in would make every viewer build depend on the Rust crate's ts-rs
 * output. The shapes are deliberately the same three the Rust side declares,
 * for the reason it declares three — an entity is offered only the colours it
 * can actually draw.
 *
 * Every field absent means "use the theme", which is the behaviour that
 * predates this type and is what an unconfigured project still gets.
 */
export interface PlanAppearance {
  rooms?: { line?: string | null; fill?: string | null; hover?: string | null } | undefined;
  doors?: { line?: string | null; fill?: string | null } | undefined;
  windows?: { line?: string | null; fill?: string | null } | undefined;
  ffe?: { line?: string | null; fill?: string | null } | undefined;
  spaces?: { line?: string | null } | undefined;
  ceilings?: { line?: string | null } | undefined;
  floors?: { line?: string | null } | undefined;
  walls?: { line?: string | null } | undefined;
}

/** Everything needed to draw a level. Mirrors the appearance context plus the
 *  toggles that are page state rather than per-room state. */
export interface PaintRequest {
  colourFor?: ((room: Room) => string | null) | undefined;
  errorRoomIds?: ReadonlySet<string> | null | undefined;
  showErrors?: boolean | undefined;
  matchRoomIds?: ReadonlySet<string> | null | undefined;
  searchActive?: boolean | undefined;
  showLabels?: boolean | undefined;
  /**
   * Per-entity colour overrides (see `PlanAppearance`).
   *
   * SELECTION colours are not here, and that is not an oversight: a selection
   * ring is an SVG element in the marks overlay, styled by the stylesheet, so
   * its colour is set by a CSS custom property rather than by a vertex. The
   * page sets those; this carries only what GL paints.
   */
  appearance?: PlanAppearance | undefined;
  /**
   * Whether to draw the ROOMS themselves -- fills, outlines, hole strokes and
   * labels. Absent means yes, which is why every existing call site keeps
   * working: rooms are the base layer and nothing before this could hide them.
   *
   * The rooms are still PASSED when this is false, and that is the whole
   * design. They are what `fitted` was computed from and what every overlay is
   * scoped to, so dropping them from the request would blank the plan instead
   * of undressing it. What the flag removes is the drawing and the PICKING --
   * a room that is not on screen must not answer a click, on the same rule the
   * opening toggles follow.
   */
  showRooms?: boolean | undefined;
  /**
   * The doors to draw on this level, already scoped by the caller.
   *
   * Carried in the paint REQUEST rather than as a second positional argument
   * to `paint`, so every existing call site keeps working unchanged. That is
   * not only convenience: `static/index.html` is thousands of lines of inline
   * JavaScript that TypeScript cannot check, so a signature change there is a
   * change no compiler would verify.
   */
  doors?: readonly Door[] | undefined;
  /** Whether to draw them. Absent means yes when `doors` is non-empty — the
   *  toggle is the page's state, and a renderer given doors and no instruction
   *  should draw them. */
  showDoors?: boolean | undefined;

  /**
   * The windows to draw on this level, already scoped by the caller.
   *
   * A second list rather than one merged `openings` list, because the two draw
   * differently and are toggled independently -- a reader turning doors off to
   * read circulation still wants the windows. Merging them would mean carrying
   * a discriminant per element and splitting it again in the renderer.
   */
  windows?: readonly WindowOpening[] | undefined;
  /** Whether to draw them. Absent means yes when `windows` is non-empty. */
  showWindows?: boolean | undefined;

  /**
   * The FF&E to draw on this level, already scoped by the caller.
   *
   * A third list for the reason there is a second: the three draw differently
   * and are toggled independently. It matters more here than it did for
   * windows -- a furnished level carries hundreds of items against tens of
   * openings, so a reader reading circulation turns this off first.
   */
  ffe?: readonly Item[] | undefined;
  /** Whether to draw them. Absent means yes when `ffe` is non-empty. */
  showFfe?: boolean | undefined;

  /**
   * Spaces for this level, drawn as OUTLINES over the rooms.
   *
   * The fourth list, and the first that is not a glyph: a space is
   * room-shaped, so it draws as a ring rather than a mark. It is also the first
   * that deliberately overlaps the rooms rather than sitting on their edges --
   * which is the point, since a reader turns this on to see where the two
   * disagree.
   */
  spaces?: readonly Space[] | undefined;
  /** Whether to draw them. Absent means yes when `spaces` is non-empty. */
  showSpaces?: boolean | undefined;

  /**
   * Ceilings for this level, drawn as DASHED outlines over the rooms.
   *
   * The fifth list, and the second that is not a glyph. It differs from
   * `spaces` in what the reader is being asked to compare: a space is a
   * services boundary held up against the architecture, so it draws in the
   * accent; a ceiling IS the architecture, so it draws in the room ink and is
   * told apart from the room outline underneath it by the dash rather than by
   * colour.
   */
  ceilings?: readonly Ceiling[] | undefined;
  /** Whether to draw them. Absent means yes when `ceilings` is non-empty. */
  showCeilings?: boolean | undefined;

  /**
   * Floors for this level, drawn as DOTTED outlines over the rooms.
   *
   * The sixth list, and the third that is not a glyph. In the room ink like
   * ceilings, because a floor is architecture too; told apart from the room
   * outline and from a ceiling ring by its dot. Painted BELOW the ceilings,
   * which is also where a floor is.
   */
  floors?: readonly Floor[] | undefined;
  /** Whether to draw them. Absent means yes when `floors` is non-empty. */
  showFloors?: boolean | undefined;

  /**
   * A colour for one element, from the viewer's plan filters: a CSS colour replaces the layer's own, `null` leaves it.
   * Asked once per element at build time. Rooms are not here: a room's colour is `colourFor`.
   */
  elementColour?: ElementColours | undefined;

  /**
   * Walls for this level, drawn as FILLED footprints under the rooms (the poche of the plan), each piece filled and
   * outlined. Painted beneath the room fills: a room's own boundary stops at the wall's finish face, so nothing
   * overlaps, and a wall drawn over a room would hide its edge.
   */
  walls?: readonly Wall[] | undefined;
  /** Whether to draw them. Absent means yes when `walls` is non-empty. */
  showWalls?: boolean | undefined;

  /**
   * A reach heat map for this level: the walk from some start points, as a
   * translucent colour per grid cell.
   *
   * Painted above every element layer and directly BELOW the labels, so a room's
   * name stays legible over its own coverage, and translucent so the plan under
   * it still reads. A layer of cells rather than rooms, so it is neither
   * pickable nor in the pick index: it answers a question about the plan and is
   * not a thing on it.
   */
  reach?: ReachLayer | undefined;

  /**
   * The text written on FF&E items, spaces, ceilings and floors, per entity. Absent for
   * an entity means no tags on it. Placed on each element's own outline and sized to
   * it (`elementTags.ts`), above the element layers with the room labels; an entity
   * whose layer is off draws none.
   */
  tags?: TagsRequest | undefined;
}

/**
 * One storey's reach grid, as the server answers it (`service::reach::ReachLevel`).
 *
 * `distance_mm[row * cols + col]` is `-1` for no room, `-2` for a room beyond the
 * limit or unreached, else the walk in whole mm. Cell `(col, row)` starts at
 * `origin + (col, row) * spacing_ft`, in the plan's frame (feet, y up).
 */
export interface ReachLayer {
  origin: { x: number; y: number };
  spacing_ft: number;
  cols: number;
  rows: number;
  distance_mm: readonly number[];
  /** The walk the colours are scaled against, in mm: the far end of the ramp. */
  limit_mm: number;
  /** Opacity of the cells, 0 to 1. Absent is `REACH_ALPHA`. */
  alpha?: number | undefined;
  /** Write each covered cell's walk on it, in metres. Off when absent. */
  tags?: boolean | undefined;
}

/**
 * What the pick found. A discriminated union rather than `Room | Door`, because
 * the two share `id` and `loops` and would otherwise be told apart by
 * duck-typing on a field that both may carry.
 */
/** One layer's per-element colour. */
export type ElementColour<E> = (element: E) => string | null;
export interface ElementColours {
  doors?: ElementColour<Door> | undefined;
  windows?: ElementColour<WindowOpening> | undefined;
  ffe?: ElementColour<Item> | undefined;
  spaces?: ElementColour<Space> | undefined;
  ceilings?: ElementColour<Ceiling> | undefined;
  floors?: ElementColour<Floor> | undefined;
  walls?: ElementColour<Wall> | undefined;
}

export type Pick =
  | { kind: "room"; room: Room }
  | { kind: "door"; door: Door }
  | { kind: "window"; window: WindowOpening }
  | { kind: "item"; item: Item }
  | { kind: "space"; space: Space }
  | { kind: "ceiling"; ceiling: Ceiling }
  | { kind: "floor"; floor: Floor }
  | { kind: "wall"; wall: Wall };

/** A kind of thing the plan can mark: the `kind`s of `Pick`, by construction. */
export type ElementKind = Pick["kind"];

/**
 * One element on the plan, named by kind and id.
 *
 * The kind is part of the name, not a hint, because ids are only unique within
 * an entity: a door and a room may carry the same id, and a mark keyed on the
 * id alone would ring both.
 */
export interface ElementRef {
  kind: ElementKind;
  id: string;
}

export interface PlanRenderer {
  /** Draw a level, framed to `fitted`. Replaces whatever was drawn before. */
  paint(rooms: readonly Room[], fitted: Rect, opts?: PaintRequest): void;

  /** Pan/zoom. Must NOT rebuild geometry — this is the per-frame path. */
  setView(view: Rect): void;

  /** Search match/dim, as a state change over already-drawn rooms. */
  applyHighlight(state: HighlightState): void;

  /**
   * The one selected element, or `null`. Never drawn into an export.
   *
   * ONE setter for every kind. It used to be one per kind — room, door, window,
   * item — each added beside the last so no existing call site had to change,
   * and the page ended up clearing three of them to set the fourth. A tagged
   * argument makes "one thing is selected" a property of the type rather than
   * of every caller's discipline.
   */
  setSelection(ref: ElementRef | null): void;

  /**
   * The one hovered element, or `null`.
   *
   * Any kind, not only rooms, because the pick menu previews each entry it
   * lists. A room keeps its hover FILL; every other kind is ringed, since it is
   * drawn over a room and a fill would hide the room it sits in.
   */
  setHover(ref: ElementRef | null): void;

  /** Areas mode ghosts the rooms beneath the footprint overlay. A cross-layer
   *  rule: the overlay is SVG, the rooms may be GL, and it is easy to miss and
   *  visibly wrong when missed. */
  setAreasActive(on: boolean): void;

  /**
   * A viewport point in world coordinates, or `null` when the plan has no size.
   *
   * The page owns pan and zoom — it holds the view rect and hands it back
   * through `setView` — but it cannot convert a pointer position itself,
   * because the rect it holds is not the rect on screen: aspect correction sits
   * between them, and only the renderer knows the canvas. A caller that does
   * the division itself gets one axis right and the other wrong by whatever
   * letterboxing added, which is a pan that drifts on one axis only.
   */
  toWorld(clientX: number, clientY: number): { x: number; y: number } | null;

  /** The room under a viewport point, or `null` for empty space. Where rooms
   *  overlap, the smallest -- the room `pickAllAt` would list first. */
  roomAt(clientX: number, clientY: number): Room | null;

  /**
   * EVERYTHING under a viewport point, in pick order: element layers before the
   * room, smallest first within a layer.
   *
   * A list rather than a better single answer, because where one thing covers
   * another no single answer reaches both. **Which of them may be picked is the
   * caller's question** — the viewer filters this per zone (its selection
   * filter), selects when one entry survives and lists them when several do.
   * There used to be a `pickAt` here returning the first of the four kinds a
   * plain click could land on; the filter replaced it.
   */
  pickAllAt(clientX: number, clientY: number): Pick[];

  /** Release everything held. For the GL renderer this frees a WebGL context,
   *  which browsers cap (commonly ~16) and silently kill the oldest of past the
   *  limit — a blanked zone with no error anyone can act on. */
  dispose(): void;
}
