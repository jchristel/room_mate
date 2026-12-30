# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

## Users
Primary: a BIM coordinator or manager who checks and fixes room data (rooms, doors, windows, ceilings, floors, FF&E, spaces)
across Revit models, repeatedly through the working day, at a desktop. Secondary: architects and interior designers who place and
review room layouts and furniture. An AI assistant reading the same data over MCP is also a user of the data, not of the screens.

## Product Purpose
RoomMate is a web-based 2D data repository built around rooms. Revit pushes room data to a server; the server joins it to reference
data (dRofus is the usual source), checks the pieces against each other, and serves it to a browser where people explore, analyse and
annotate the plan. Work then flows back: a room layout stored once is applied to other rooms and sent to Revit as tasks.

## Positioning
Rooms are the one join key. Revit geometry, dRofus reference data and stored room layouts are joined by room, checked against each
other, and fed back to Revit as tasks. A schedule or a reference-data viewer alone does not do that.

## Operating Context
Revit pushes through a plug-in; the server runs locally or on a LAN (default http://127.0.0.1:5151); the pages are the viewer, the
blueprints page, the library of room layout sheets, tasks, reports and settings. Applying changes happens in Revit, by a person
running the plug-in, never by the browser.

## Capabilities and Constraints
- Blueprints (stored room layouts) are created only from Revit, are never deleted, and a revision waits as pending until a person
  accepts it. An assignment is a request, not a result; updates are previewed as a dry run before they are queued.
- The server resolves and compares; the viewer draws the server's answers.
- Desktop first; a phone or narrow window is occasional use and must not break.
- Terminology in use: room, level, model, blueprint, revision, assignment, audit, task, RLS (room layout sheet), FF&E, dRofus.

## Evidence on Hand
Sample project at `samples/house-a/` (kept current by `src/sample_data.rs`); product documentation under `docs/` (README, STRATEGY-*.md,
`docs/notes/`). No user research, usage data or testimonials exist; do not invent them.

## Product Principles
- A room is the unit: every view, check and task starts from a room and says which model it belongs to.
- Preview before change: nothing reaches Revit without a visible dry run and a person's approval.
- The server's answer is shown, not recomputed: the screen explains what the server decided and why.
- Built for repeated expert use: speed, density and keyboard reach matter more than first-visit charm.

## Accessibility & Inclusion
Keyboard use is a priority for heavy users. No formal standard has been chosen; WCAG AA contrast was offered as an option and not
selected, so treat a standard as undecided.
