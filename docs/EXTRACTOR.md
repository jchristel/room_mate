# The extractor and the Revit-side status

Moved out of the README so the landing page stays short.

## The extractor and the server move together

`extractor/` and `src/` share one versioned wire contract, and the rule is
stated there: **update the extractor and the server together — there is no
transition window.** A producer on the wrong version is rejected loudly rather
than silently misparsed. Each entity carries its own version, all under
[`src/contract/`](../src/contract): rooms are at `SUPPORTED_SCHEMA` (v7), and doors,
windows, ceilings, floors, FF&E and spaces each have their own constant beside
it.

That is the reason the extractor lives in this repo rather than beside the other
Revit tooling: a contract change becomes one commit instead of two repos
drifting. The cost of *not* having it here is on record — `room_boundary` was
added to the upload envelope, and the server accepted, resolved and echoed it,
while nothing sent it: for as long as the two halves sat apart, every model fell
back to a *guessed* boundary regime. Closing that was a handful of lines on the
producer once both halves were in one place. See
[Area calculation](STRATEGY-AREA-CALCULATION.md).

Two constraints follow from where the extractor runs:

- **IronPython 2.7, inside Revit** — not CPython 3. Modern syntax and most
  linters do not apply, which is also why it does not live in `scripts/`. The tests run on CPython 3,
  so `extractor/tests/test_py2_syntax.py` fails on what Python 2 cannot parse (`print` used as a value,
  f-strings, `nonlocal`, `yield from`): such a line passes every other test and fails only when Revit imports it.
- **CI covers only what can run without Revit.** `.github/workflows/extractor.yml`
  checks that the extension bundles (no non-ASCII byte, every entry point exists), runs
  the pure parts on CPython (`extractor/tests`: the task planner, the RLS planner, the
  settings forms, the geometry) and checks the duHast pin. Anything that calls
  Revit is verified by running it against a real model.
- **Its pyRevit buttons live in this repository**
  (`extractor/pyRevit/RoomMate.extension`, the `RoomMate` panel on the duHast tab) and the installer ships them.
  A checkout is not loadable as it stands: `installer\build-extension.ps1 -Deploy`
  assembles an extension (`room_m` plus a pinned duHast, or a local one with `-DuHastPath`) into
  `%APPDATA%\pyRevit\Extensions`. The Tasks button, which makes room layout sheets
  from the server's tasks, has run in Revit end to end (2026-11-01); see [`notes/tasks-and-rls.md`](notes/tasks-and-rls.md) for what has and has not.

## Revit-side status

The `RoomMate` panel (on the duHast tab) has six buttons: **Export** (one window: what to
push, the project, the phase, whole model or chosen levels), **Blueprint**, **Sheets**,
**Tasks**, **RLS settings** and **Server**. Each is described, with its icon, in
[the Revit plugin](REVIT-BUTTONS.md). The extension is built with
`installer\build-extension.ps1 -Deploy` (`-DuHastPath` uses a local duHast instead of the pinned one).

| | State |
|---|---|
| Pushing the seven entities | Built and in daily use. The Export, Sheets and Blueprint windows share their rules (`match_rule`, `prefs`, `phase_hint`), report one readable line per result with one Finished line (`report`), and were checked in Revit on 2026-11-05. |
| **Tasks → room layout sheets** | **Run in Revit end to end** (2026-11-01 onwards). A window lists the open model's queued tasks (filter by room, kind and level); the checked ones are claimed, checked as a whole before anything is made, and each sheet is built in one transaction group: the plan view, the elevations (each marker and its views placed from the template, the elevation line moved by its view pointer, cropped to the room's floor and the template's height), a 3D view with a section box at the template's height on the plan crop's footprint, the schedule, viewport types, titles and detail numbers, the annotation crop, and the room tag. Everything it needs is set in **RLS settings** (stored in the model). |
| Tasks → 3D views see into the room | **Run in Revit** (2026-11-08): the walls between the camera and the room are hidden (edges named by the server, walls found by a face within 200 mm) and the items along them are 70% transparent. |
| Tasks → plan crop | **Run in Revit** (2026-11-08): the plan keeps the template crop's offsets from its room on every side, and a 3D view's section box takes the same footprint. |
| Tasks → a room at an angle | **Run in Revit** (2027-01-01, House A: a single room and a set, turned -31 degrees; no viewport is ever rotated, only the views). When the room is at an angle to its template's room, the server says how far to turn the plan (chosen by pairing the walls, the smaller turn on a tie) and the plug-in crops as before and then turns the view, so the room sits on the sheet the way the template's does. The 3D views turn with it (direction, up and section box), and the elevations and room tag are matched to the same walls. A turn that fails is a note: the crop stays right, unturned. Needs duHast with PR #116 or later; `duhast.lock` pins it. |
| Tasks → a set of adjacent rooms | Built; **run in Revit 2026-12-20, confirmed in its entirety** (sheets, views, contents and locations, including views saved onto a second sheet). A `create_rls_set` task (laid out in the viewer's RLS set mode) is planned by `rls_set_plan` and written by `rls_set_write` in one transaction group: the sheets, one plan round every room (turned to their walls together), each room's elevations on its own marker as tall as its clear height, a schedule per room placed whole on every sheet the layout put it on, and one 3D view (no walls hidden). Each viewport goes where the layout put it, measured from the sheet's bottom left corner, which is taken to be the title block's origin. Named by the **Sets of rooms** templates in RLS settings (`{Rooms:Parameter}`, `{Sheet_Counter}`), falling back to the single-room ones; elevations and schedules by their own room. Rooms are tagged at Revit's default place; no item tags. |
| Sheets → the room's outline | **Run in Revit** (2027-01-02: 20 sheets, each with its outline). With one room ticked against a sheet, the Sheets button sends that room's outline (`room_figures.single_outline`, from duHast's `get_room_outline_mm`); several rooms or none send none. The server stores it with the sheet and carries the elevations, plan crop and turn against it, so a sheet needs no room link. Checked on the server with a hand-made push (2026-11-19). |
| Tasks → Title on Sheet | **Run in Revit** (2026-11-08): a template per kind of view. |
| Tasks → 2D grid along each elevation | **Run in Revit** (2026-11-08). "Place 2D grid" in the Elevation group: a line based detail family from the crop's bottom left, as long as the elevation is wide, placed after every tag; a failure is a note and the sheet is still made. Needs duHast `b5767658` (release `v1.0.5+net8`) or later; `duhast.lock` pins a later one. |
| RLS settings → a view name per kind of view | **Run in Revit** (2027-01-02, not through the settings window). Plan, elevation, 3D and schedule each have their own view name template (`{Seq_Counter}` allowed, and required for elevations); a model set up with the single old view name reads it per kind until saved. |
| Tasks → placing items | **Run in Revit** (populate and update, 2026-12-23 and 2027-01-01). What has not run is listed in [the blueprints plan](PLAN-blueprints.md). |
| Tags on items, FF&E tags in elevations | Prototype. Plan and elevation tags follow rules learned by type code (an elevation's by whether the item is seen front on or from the side, measured from the item's box centre). A nested part is tagged only when a rule exists for its type code, and that **works in Revit** (2026-11-08). |
| Shared nested families on export | Built. A choice per entity in the Export window, and every door, window and FF&E item lists the nested families it holds. **Run in Revit for FF&E** (2026-11-08); doors and windows not checked. |

What each Revit-side rule rests on (including the measured facts about elevation markers and
`Level.Elevation`) is in [`notes/tasks-and-rls.md`](notes/tasks-and-rls.md); the design is in
[the blueprints plan](PLAN-blueprints.md).
