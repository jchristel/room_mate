// How this project's plan is coloured, per entity.
//
// **A grid, not a list of blocks**, because the question a reader brings here
// is comparative: "is the ceiling line going to be tellable apart from the room
// line underneath it?" Six rows against four columns answers that by being
// looked at; six separate panels would make anyone scroll to compare two
// colours that sit a few inches apart on the plan.
//
// **Every cell that exists is backed by something drawn.** The gaps in the grid
// are the point rather than an omission -- a space is never filled, and hover
// is a room-only FILL -- so a control for either would do nothing. The three
// Rust types behind this (`RoomAppearance`, `ElementAppearance`,
// `OutlineAppearance`) are shaped so those cells cannot be written by
// accident: there is no field to bind them to. When a gap is filled it is
// because the viewer grew, not because the grid looked untidy -- the three
// outline layers gained a selection cell when the per-zone selection filter
// gave them a pick index.
//
// The fallbacks below are the renderer's own hard defaults from
// `gl/colour.ts::readPalette`, not the live CSS variables. They are what the
// swatch SHOWS while a colour is unset, so they only need to be the right
// colour in spirit -- reading the live theme here would make the swatch chase
// the editor's theme rather than describe the viewer's.

import { Block, OptionalColour } from "../fields.js";
import type { Appearance, ElementAppearance, OutlineAppearance, RoomAppearance, Settings } from "../types.js";

/** `readPalette`'s fallbacks, and the theme token each one comes from. */
const INK = "#1f2421";
const FILL = "#e4ddc9";
const FILL_HOVER = "#d4c9a8";
const ACCENT = "#9c4719";
const BLUEPRINT_BOX = "#2563eb";

const EMPTY: Appearance = {};

export function AppearanceSection({
  settings,
  edit,
}: {
  settings: Settings;
  edit: (change: (s: Settings) => Settings) => void;
}) {
  const appearance: Appearance = settings.appearance ?? EMPTY;

  const editAppearance = (change: (a: Appearance) => Appearance) =>
    edit((s) => ({ ...s, appearance: change(s.appearance ?? EMPTY) }));

  const rooms: RoomAppearance = appearance.rooms ?? {};
  const editRooms = (change: (r: RoomAppearance) => RoomAppearance) =>
    editAppearance((a) => ({ ...a, rooms: change(a.rooms ?? {}) }));

  // One row builder for the three element layers: they share a shape because
  // they share a drawing convention (footprint, glyph over it, selection ring),
  // which is the same reason `ElementAppearance` is one type rather than three.
  const elementRow = (
    key: "doors" | "windows" | "ffe",
    label: string,
    glyph: string,
  ) => {
    const current: ElementAppearance = appearance[key] ?? {};
    const editElement = (change: (e: ElementAppearance) => ElementAppearance) =>
      editAppearance((a) => ({ ...a, [key]: change(a[key] ?? {}) }));
    return (
      <tr key={key}>
        <th scope="row">{label}</th>
        <td>
          <OptionalColour
            value={current.line}
            label={`${label} line colour`}
            fallback={INK}
            title={`The ${glyph} drawn over the footprint.`}
            onChange={(line) => editElement((e) => ({ ...e, line }))}
          />
        </td>
        <td>
          <OptionalColour
            value={current.fill}
            label={`${label} fill colour`}
            fallback={INK}
            title="The footprint rectangle under the glyph. Drawn semi-transparent whatever colour it is given, so it never hides the room beneath it."
            onChange={(fill) => editElement((e) => ({ ...e, fill }))}
          />
        </td>
        <td>
          <OptionalColour
            value={current.selection}
            label={`${label} selection colour`}
            fallback={ACCENT}
            title="The ring drawn around this element when it is selected."
            onChange={(selection) => editElement((e) => ({ ...e, selection }))}
          />
        </td>
        <td className="cell-absent" title="Hover is a room-only state today, so there is nothing here to colour.">
          &mdash;
        </td>
      </tr>
    );
  };

  const outlineRow = (
    key: "spaces" | "ceilings" | "floors" | "walls",
    label: string,
    fallback: string,
    note: string,
  ) => {
    const current: OutlineAppearance = appearance[key] ?? {};
    const editOutline = (change: (o: OutlineAppearance) => OutlineAppearance) =>
      editAppearance((a) => ({ ...a, [key]: change(a[key] ?? {}) }));
    return (
      <tr key={key}>
        <th scope="row">{label}</th>
        <td>
          <OptionalColour
            value={current.line}
            label={`${label} line colour`}
            fallback={fallback}
            title={note}
            onChange={(line) => editOutline((o) => ({ ...o, line }))}
          />
        </td>
        <td className="cell-absent" title="Drawn as an outline over the rooms, never filled.">
          &mdash;
        </td>
        <td>
          <OptionalColour
            value={current.selection}
            label={`${label} selection colour`}
            fallback={ACCENT}
            title="The solid ring around the selected element, and the pick list's fainter preview of it. Thicker than this layer's own line, which is what separates the selected piece from the layer around it."
            onChange={(selection) => editOutline((o) => ({ ...o, selection }))}
          />
        </td>
        <td className="cell-absent" title="Hover is a room-only state today, so there is nothing here to colour.">
          &mdash;
        </td>
      </tr>
    );
  };

  return (
    <Block
      title="Appearance"
      hint={
        <>
          What each layer is drawn in. A colour left on <strong>theme</strong> uses RoomMate&apos;s own palette, which
          is where every project starts &mdash; override what needs telling apart and leave the rest. A dash is a colour
          this layer has nothing to apply it to.
        </>
      }
    >
      <table className="appearance-grid">
        <thead>
          <tr>
            <th scope="col">layer</th>
            <th scope="col">line</th>
            <th scope="col">fill</th>
            <th scope="col">selection</th>
            <th scope="col">hover</th>
          </tr>
        </thead>
        <tbody>
          <tr>
            <th scope="row">Rooms</th>
            <td>
              <OptionalColour
                value={rooms.line}
                label="Rooms line colour"
                fallback={INK}
                title="The room outline."
                onChange={(line) => editRooms((r) => ({ ...r, line }))}
              />
            </td>
            <td>
              <OptionalColour
                value={rooms.fill}
                label="Rooms fill colour"
                fallback={FILL}
                title="The room fill. A room coloured by an active colour plan keeps the plan's colour -- the plan is the more specific answer and already wins."
                onChange={(fill) => editRooms((r) => ({ ...r, fill }))}
              />
            </td>
            <td>
              <OptionalColour
                value={rooms.selection}
                label="Rooms selection colour"
                fallback={ACCENT}
                title="The dashed ring around the selected room."
                onChange={(selection) => editRooms((r) => ({ ...r, selection }))}
              />
            </td>
            <td>
              <OptionalColour
                value={rooms.hover}
                label="Rooms hover colour"
                fallback={FILL_HOVER}
                title="The fill under the pointer. A room flagged by the QA report still hovers to the accent, which is a state beating a preference."
                onChange={(hover) => editRooms((r) => ({ ...r, hover }))}
              />
            </td>
          </tr>
          {elementRow("doors", "Doors", "swing arc and leaf")}
          {elementRow("windows", "Windows", "pane symbol")}
          {elementRow("ffe", "FF&E", "marker and orientation tick")}
          {outlineRow(
            "spaces",
            "Spaces",
            ACCENT,
            "The space ring. It draws in the accent by default because a space is a SERVICES boundary held up against the architecture -- colouring it like the rooms is a way to lose that contrast.",
          )}
          {outlineRow(
            "ceilings",
            "Ceilings",
            INK,
            "The ceiling ring. It draws in the room ink by default and is told apart from the room outline beneath it by its DASH, which is not settable here.",
          )}
          {outlineRow(
            "floors",
            "Floors",
            INK,
            "The floor ring. It draws in the room ink by default, like ceilings, and is told apart from both the room outline and the ceiling ring by its DOT, which is not settable here.",
          )}
          {outlineRow(
            "walls",
            "Walls",
            INK,
            "The wall outline. The fill is always an opaque mix of this colour and the paper, so it is not set separately.",
          )}
          <tr>
            <th scope="row">Blueprint box</th>
            <td>
              <OptionalColour
                value={appearance.blueprint_box}
                label="Blueprint box colour"
                fallback={BLUEPRINT_BOX}
                title="The box a blueprint's items are written against: its outline in the blueprint viewer (where its nodes are edited) and over the plan when a blueprint is laid into a room."
                onChange={(blueprint_box) => editAppearance((a) => ({ ...a, blueprint_box }))}
              />
            </td>
            <td className="cell-absent">&mdash;</td>
            <td className="cell-absent">&mdash;</td>
            <td className="cell-absent">&mdash;</td>
          </tr>
        </tbody>
      </table>
    </Block>
  );
}
