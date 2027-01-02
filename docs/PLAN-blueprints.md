# Plan: blueprints (room layouts that travel)

**Status (2026-12-07): blueprints work end to end on House A**: pushed from Revit, assigned, populated into a room,
audited and updated. First written 2026-10-19 from the stage 0 results ([PLAN-blueprints-stage0.md](PLAN-blueprints-stage0.md)),
revised 2026-10-20. What is built is described in the code and in [`docs/notes/`](notes/blueprints.md); this says where each
stage stands.

| Stage | State |
|---|---|
| 0 Prove the model | Done |
| 1 Export gaps (family name, hosting, placement type, `unique_id`) | Built, run in Revit |
| 2 Store and API, 3 Capture, 4 Resolver | Built |
| 5 Blueprint page, 6 Assigning (page and viewer tool, per-room overrides and additions) | Built |
| 7 Revit write, thin slice | Built, run in Revit |
| 8 Revit write, full content | Partly: see below |
| 9 Elevation and 3D preview in the browser | Not built (optional) |
| Track B: sheet library, tag rules, creating room layout sheets | Built; creating one room's sheets runs in Revit |

**Stage 8, run in Revit:** level based items; items on a ceiling, a floor or a level's plane; populating a line based item;
update tasks adding and moving; copying ticked instance parameters; mirroring on populate; reporting the elements a task wrote
(the ledger, [room state plan](PLAN-blueprint-room-state.md) section 3; 2026-12-09).

**Also run (2027-01-02, House A):** an update moving a line and adding a deleted one back, for lines on a floor's top and
a ceiling's underside. **A line on a wall face** is placed, audited and updated like one on a floor or ceiling (2027-01-02, House A WC 01.11:
populated where captured, a flipped one included; an update re-added a deleted one and moved one back along its wall).
Its line must be level: an upright or sloping one records no height and is not placed. An update moves it only within
its own face: Revit leaves a line set onto another wall hosted by the old one, and fails on one set off the face, so
such a step is reported and not run. Not run: placing one into another room than it was captured in.

**Also run (2027-01-02, House A):** sheets from a populate task (made, refused, replaced, and aborted with a refused
populate), `overwrite_rls` for one room's sheet and a set's, and a failed rebuild rolling the old sheet back.

**Built and never run in Revit:** a line placed into another room than the one it was captured in.
(`overwrite_layout` and a set of rooms, `create_rls_set`, have since been run: the blueprint tests and the room layout sheet tests of
2027-01-01.)

**Not built:** items on another family's face, a roof or stairs (a task reports them as not placed); a wall's face is built and not run in Revit; retyping an item (dropped 2026-12-23; replacing is a removal plus an add, shown as one step in the impact plan); **removing a ledger-placed item is built (2026-12-10; run in Revit 2026-12-13, House A WC 01.11)**; a mirrored copy (left out on purpose, decision 7);
view template in the sheet export; for a set of rooms, item tags and hidden walls. (The title block's drawable area is a project setting,
`[sheet_layout]`, since 2027-01-01; it is typed, not read from the title block.)

**Decided 2026-12-23:** populate and update tasks are made on the blueprints page, not the tasks page (which lists them).

## Why it is staged

Blueprints are three products in one: a constraint model, an editor, and the first write path into Revit. They have very
different risk, which drives the staging.

## Design decisions

1. **A blueprint is stored as a recipe, not as coordinates.** Every placed thing is
   described in the room's own frame: *which edge, how far along it (a fixed distance from
   either end, or a percentage), how far off it, which way it faces relative to the edge
   normal*. The room's current outline plus a recipe gives coordinates; nothing derived is
   stored (the rule `reach` and `passage` follow).
2. **One resolver, in Rust under `service/`.** The blueprint viewer, the assign UI and the
   Revit task all call the same function. Two copies of "where does the bed go" is how a
   preview and a Revit result disagree. The viewer POSTs and draws the answer, as it does
   for reach.
3. **Placement findings, never refusals.** An item that falls outside the room, overlaps
   another, or whose edge no longer exists is a reported state on that item. The resolver
   always returns the placements it could make.
4. **Anchors are edges and doors, plus runs.** v1 relates items to room edges and door
   positions, and to one item-to-item relation only: an item may *follow* the previous item
   in a run (abut it) or be a child of a containing item. Stage 0: 183 of 256 new overlaps
   when a room shrank 15% were between items that had been within 50 mm of each other
   (casework runs, units inside wardrobes), which independent percentages squash. Every
   other item-to-item relation stays out.
5. **Items are the FF&E record as exported** (decided 2026-10-18): category, type name,
   instance and type properties verbatim, plus location and rotation relative to the room.
   Matched in another room by **family, then type name, then instance properties** (type
   properties expected equal), never by `type_id`, which is per Revit document. A missing
   type is a reported state with a mapping table the user can fill.
6. **Scaling is the room's size and proportions, never the items'** (decided 2026-10-19).
   Items keep their exported size. A *fixed* constraint keeps its distance in mm; a
   *percentage* constraint stretches with the room, measured along the edge it is anchored to, not the
   assign box's axes (decided 2026-10-19).
7. **No mirroring, at assignment or by copy** (decided 2026-10-19, confirmed 2026-10-20).
   Handed items are most likely a different family, and a reflection would place the wrong
   one in a way that looks right. Rotation is supported; mirror is not offered. Stage 0
   shows handedness is common (37% and 43% of ensuite pairs on Sample Project are mirror images), so the
   resolver reports "this room is the mirror image of the blueprint" instead of resolving
   badly, and the other hand is **authored by a person as its own blueprint**. No mirrored
   copy is generated. A link between the two ("handed pair", so the finding can offer the
   other blueprint) is possible later.
8. **Blueprints are a separate endpoint**, not part of the connections document
   (decided 2026-10-19). Same write rules as connections (optimistic concurrency), own
   routes, own storage.
9. **Revisions.** A blueprint has an ordered timeline of revisions, one marked *current*.
   Constraint edits are stored against the selected revision only. A revision can be made
   current by the user. An assignment pins a revision and shows "newer revision available".
10. **A pushed blueprint never overwrites an active one.** A push (import, or later a
    Revit-originated one) is stored as a pending revision on the timeline; the user
    reviews it and either accepts it as the new current or rejects it.
11. **Removing an item from a blueprint marks it excluded; it is never deleted.** It can be
    added back, and an earlier revision's settings can be imported onto it.
12. **Revit stays the source of truth for the model; the blueprint is the intent.**
    *Replaced 2026-11-23: no marker is written; the server keeps a ledger instead
    ([room state plan](PLAN-blueprint-room-state.md) section 3). As first decided:* Items
    written from a blueprint carry a marker (blueprint id, revision, item id), so a re-run
    modifies instead of duplicating, and **drift from the blueprint becomes detectable**
    (a QA report falls out of this, and may be the first thing people value).
13. **The Revit side is pull-based, and a task is checked as a whole before anything is written**
    (revised 2026-10-20 from the "Revit interactions" tab). The server holds tasks; a Revit
    button asks for the tasks of one model, validates the entire list (decision 22), reports
    anything aborted before work starts, shows warnings with *abort* or *ignore and proceed*,
    and reports a status per task afterwards. One transaction per room. The earlier "dry-run
    diff by default" is kept for the update task type; the populate task's safety is its
    validation, since the room must be empty in the phase (or overwrite is chosen).
14. **The reference outline is a general polygon, held at two tolerances** (stage 0).
    The standardised repeated rooms on Sample Project (patient rooms, ensuites) are 5 to 9-edge angled
    polygons, so rectangles are a case, not the scope. A blueprint stores a **coarse outline**
    (jogs under about 350 mm removed) for matching and edge mapping, and the **true outline**
    (about 30 mm) for checking findings: on the coarse outline items near column jogs fall
    outside it (1% of `1 BED B` items on the fine outline, 21% on the coarse).
15. **A blueprint fits a room by shape, not edge count.** Edge lengths plus turn angles,
    cyclic shifts only (no reflection), with the door position choosing between rotations
    that score the same. Even among same-named patient rooms 14 to 54% of pairs differ in
    edge count because of jogs at columns and risers.
16. **Wall devices are their own class of item.** Items under 100 mm thick (43% of House A's
    usable items: switches, sockets, rails) are placed by wall, along-distance and height,
    carry no footprint check, and are left out of overlap findings. Nested components
    (`super_component_id`) are excluded from capture; they move with their parent.
17. **Platform: pyRevit** (decided 2026-10-19). The Revit side stays in the existing
    pyRevit extension; no C# add-in and no platform spike. Revisit only if a stage 7 or 8
    obstacle forces it.
18. **A blueprint comes only from Revit** (decided 2026-10-20; where its sheets live was changed by decision 27). A layout
    borrowed from another room's sheet would carry that room's viewports and sizes, so a blueprint is created only by the
    Revit push, which carries the room's sheets (the server refuses a push with none). The viewer has no "New from a room".
    **Its sheets are library sheets bound to it** (decision 27), not a copy inside it: one store, matched by sheet identity, a
    re-push of a sheet updates it and a changed number waits for a person (decision 10). Layout only, no tags (decision 24).
    A blueprint with no bound sheet is valid and flagged; a task from it cannot create sheets and says why.
19. **The user chooses which sheets are exported, and which room each belongs to.** Nothing is
    inferred from sheet names or parameters: the export has no marker for a room layout sheet
    and no link from a sheet to a room. In Revit the user picks rooms and, per room, its
    sheets. Through the **blueprint button** they go into a blueprint (with the room data, as a
    pending revision of the blueprint of that name, or a new blueprint; the same rule as
    import). Through the **Sheets button** they go to the library as generic sheets, with the rooms
    they cover chosen in the export window (a sheet needs no room; the figures of those rooms travel with it, and for one room its outline, which is what
    carries the sheet's views to another room: 2026-11-19).
20. **A sheet reaches a room in one of two ways.** *Through a blueprint:* the sheets bound to the assignment's blueprint
    (no separate association record; sheets follow the blueprint's latest accepted push, and a pin covers the items only). *Suggested:* in sheet creation mode
    only, the server ranks library sheets by how close their room is to the target room (size,
    proportions, number of items), the three weighed **equally** (decided 2026-10-19). A
    suggestion is offered, never applied, and never made outside sheet creation.
21. **Revit tasks (design from the user's "Revit interactions" tab, 2026-10-20).** Once a
    blueprint is assigned to rooms the user can create tasks to be actioned in Revit. Kinds
    (decision 26 adds the second): **populate room from blueprint**, **create RLS from a
    library sheet**, and **update room from blueprint** (items update or location update after a
    room-size or design change; not now). **Populate is built first.** Its properties:
    - `phase`: the phase to create content in.
    - `overwrite_layout`: true deletes the room's existing content in that phase; false aborts the
      task if the room already has content in it.
    - `create_rls` and `overwrite_rls` (default false): the server queues a `create_rls` task beside the populate task,
      built by the same builder as the RLS tool's (`task_build::rls_for_populate`), from the sheet bound to the
      blueprint. A room gets one sheet (number and name come from the room); further bound sheets are named in a finding.
      The plug-in places items first, and aborts the sheet task where the populate did not complete. Where it did, the
      plug-in sends the room's items to `POST /tasks/{id}/replan` (not stored) and the server plans the sheet again,
      tags included: the first plan was made before the room held them.
    - **items**: family name, family type name, placement type, related data.
    - **RLS data**, from the sheets bound to the blueprint (decision 27): number and size of sheets,
      each viewport's type and location. **Tags are not in it** (decision 24): they come from the
      tag rules, per type code and view type, applied to the items placed.
    A task is a record, **unlike an assignment**: it holds the resolver's placements and the
    sheet data as they were when the task was made, so what Revit is told cannot change
    underneath it. The resolver stays on the server (decision 2); the plugin only validates and
    writes.
22. **Task validation, all before work starts.** The whole list is checked; any abort is
    reported to the server first.
    - Phase name does not exist in the model: **abort**.
    - Room (found by its number) no longer exists: **abort**.
    - Room already has content in the phase and `overwrite_layout` is false: **abort**.
    - A specified family or type is in neither the model nor the library location: **warning**.
    - The sheet checks (number taken, view name taken, no title block for the size, a missing view
      type or schedule, incomplete settings) belong to the sheet handler of the Tasks button, which **aborts** on each.
    A warning is shown to the person with two choices: abort, or ignore and proceed.
23. **Task transport and states.** A new endpoint, `roomtasks`, takes a **model name**
    and returns that model's queued tasks and marks them *in progress*, so another Revit
    session is not given the same ones. The plugin then posts a status per task: *completed*,
    *completed with warnings*, *failed* or *aborted* (an abort from the validation above is
    reported before work, with its reason). On the server the person can read the task list,
    **dismiss** a task, or **resend** one (back into the queue, which is also the way out of a
    session that died holding tasks *in progress*). Ideally a room's last task status is
    drawn on the plan viewer through a colouring option.
24. **Tags are not part of a sheet.** A task may put a library sheet into a room whose items
    differ from those the sheet was made for, so tags tied to items cannot travel with it. Tag
    placement is a **separate store** (the tag rules), keyed by the item's type code (decision 27) plus
    tag type and viewport type, holding where the tag goes relative to the element. A task applies those
    rules to whichever items it places or finds, whether the sheets are bound to a blueprint or generic.
    The plugin takes tags out of a sheet before pushing it and sends them as observations. A sheet's
    name, number and id are not used on assignment: the Revit side generates them from the target room.

    **Tag data (decided 2026-10-21).** The export holds raw observations as duHast data classes
    (`DataTag`, `DataTaggedElement`, `DataTagType`, in `Data/Objects/Collectors`): positions in mm in the
    model's own coordinates, the tag's category, family and type name, and the tagged element's category,
    family and type name. **The ids in them are provenance, never the lookup**: a blueprint places new
    elements with new ids, so a rule is found by the item's type code (decision 27). **One rule per key**
    (type code, tag family + type, viewport type; a bound rule also its blueprint and item): several observations of
    one key are reduced to a single rule (median offset) when the rules are made, so the same blueprint always tags the same way. Where a tag
    is placed relative to its element is derived from the raw observation, never stored in the export.
    **Built:** observations endpoint, the rules store (paper mm in the element's own frame, median of
    samples, a re-pushed sheet replaces its samples), rules carried in a task, the extractor sending tags, and the RLS
    create button placing them from the server's tag plan. Sheet creation with its tags runs in Revit.
25. **A library sheet carries a stored summary of its room(s)** (decided 2026-10-20, replacing
    "worked out at read time, never stored"): the room's bounding box X and Y dimensions and
    its number of items, as at push. They make a sheet comparable with a task's room without
    the sheet's own room being on the server, or unchanged. No room geometry is stored. The
    server works them out from the rooms and FF&E at push time (the one source of both);
    dimensions are of the smallest enclosing rectangle, so a rotated room reads the same, and
    the item count is counted as capture counts. Suggest ranks on these figures against the
    target room's current ones. The Sheets button sends the figures of the rooms the person chose (one
    combined figure when a sheet covers several, and the outline when it covers one); a generic sheet's `room_key` is built from them (decision 27).
    A blueprint needs no such summary: it holds the room itself.
26. **Two task kinds read different inputs** (decided 2026-10-20), both validated as in
    decision 22 where the check applies:
    - **Create RLS from a sheet.** Input: a library sheet, the target room, the phase and
      `overwrite_rls`. No items are placed, so there is no layout check; the stored room
      summary against the target room's size is a warning when they differ widely, and tags
      come from the tag rules applied to the items found in the room.
    - **Populate room from blueprint, and create RLS** (decision 21). Input: an assignment
      (revision and mapping), the phase, `overwrite_layout`, `create_rls`, `overwrite_rls`; the
      sheets are the ones bound to the blueprint now. With `create_rls` the sheet itself is a Create RLS task queued
      with it (decision 21).
    - **`overwrite_rls` in Revit:** off, a sheet number or view name the model holds aborts that sheet task. On, the
      sheets of those numbers are deleted and made again, with the views of the planned names that are on them or on no
      sheet, in the task's own transaction group. A view on another sheet, or the open view, is never deleted.

27. **Three kinds of blueprint, one scope rule** (decided 2026-10-31; **built**, in four steps and the not-in-use marking; it replaces
    decisions 18, 24 and 25 where they differ). Supersedes the embedded sheets and the name-keyed tag rules.
    - **RBP (room blueprint)**: outline, items, doors, as now. It holds no sheets and no tags. An RBP is never deleted, only
      marked **not in use** (it leaves suggestions and new assignments; what is bound to it stays bound).
    - **SBP (sheet blueprint)**: the sheet library record, kept by sheet identity, with `blueprint: Option<id>`. `None` is
      generic. A sheet belongs to at most one RBP. Size, viewports and their boxes are as exported.
    - **TBP (tag blueprint)**, two kinds, each with the same `blueprint: Option<id>`:
      - **FFE tag**: keyed by the item's **type code** (a project setting names the type parameter; every instance of the
        type shares it), the tag type and the viewport type. Location and orientation are in paper mm in the item's frame
        (the rule store as built). A **bound** tag also names its **instance** (the blueprint item id, which is the Revit
        element id and survives a re-capture), so a bound tag holds exactly one sample; a generic tag has no instance and
        holds the median of its samples. **Code only, no fall-back to family and type names**: an item with no code is
        untagged and reported (`skipped`, `items_without_tags`).
      - **Room tag**: keyed by the viewport type; its location is relative to the room **boundary** in plan.
    - **Invariant**: bound means `blueprint` set and, for an FFE tag, `instance` set; generic means both empty.
    - **A re-push of an RBP is pending, as ever (decision 10); its sheets and observations wait in the pending revision.**
      **Accepting reconciles**: the bound SBPs and TBPs become the pushed ones; one that is no longer in the push is
      **unlinked** (`blueprint` and `instance` cleared) and **merged into the generic rule with its key**; a sheet that
      disappears is unlinked the same way. A first push has nothing pending and reconciles at once. Rejecting drops the
      payload. A sample's identity is its source sheet plus the tagged element, so a sheet pushed again replaces its own
      samples wherever they now are and a merged orphan is never counted twice.
    - **Looking tags up for an RLS**: bound room tags (the chosen sheet is bound; they need no assignment); bound FFE
      tags by instance, for the items an assignment placed; generic FFE tags by type code for every other item. A room with
      no assignment of the sheet's RBP gets generic tags for its items.
    - **A pin covers an assignment's ITEMS only.** Sheets and tags follow the latest accepted push; a task copies them when
      made, so a task is unaffected.
    - **Import and export carry the bound sheets and tags**, and an import goes through the same reconcile.
    - **Room tags** are relative to the room boundary in plan: bound ones use the wall recipe (edge by the cyclic shift that
      fits, fraction along, distance from it: decision 24's elevation marker rule), generic ones the nearest side of the room's
      smallest enclosing rectangle (decided 2026-10-31, built in step 3).
    - **A generic sheet is identified by its room's bounding rectangle and item count** (`room_key`, built in step 3).
    - **Built in four steps** (all four are built, and the not-in-use marking): (1) the type-code setting and rules keyed by it (old rules discarded); (2) `blueprint` on the
      sheet record, embedded sheets and `offer_to_library` removed; (3) scope and instance on tag rules and the lookup
      order above; (4) pending payload, reconcile, import and export.

### Constraint grammar (sketch; stage 0 added `follows` and `class`)

```
Placement {
  edge:    index into the blueprint's reference outline
  along:   Fixed(mm, from start) | Fixed(mm, from end) | Percent(0..100)
  off:     Flush | Fixed(mm) | Percent(0..100)   // distance into the room
  facing:  ToEdge | AwayFromEdge | Angle(deg, relative to edge normal)
  z:       FromFloor(mm)      // mounting height; not constrained to the room
  follows: None | ItemRef(gap mm)   // runs: abut the previous item, or sit inside a parent
  class:   Free | WallDevice        // wall devices: no footprint, no overlap check
}
```

Every dimension can be switched between a fixed value and a percentage by the user, and a
change moves the object. An item may carry a second anchor ("2 m from this corner" is
`Fixed(2000, from start)` on an edge) and a list of edges it may move to when the room
does not match. There is no mirror field. Defaults for the fixed-or-percent rule, from stage 0:
an item within 300 mm of a corner keeps that gap, an item within 150 mm of its wall keeps that
gap, anything else is a percentage (both thresholds user-adjustable).

## Stages

Each stage ends in something usable and reviewable. The blueprint viewer (the editor)
moves ahead of the Revit write path from the earlier draft: it is where constraints are
authored and checked, and the author has now specified it concretely.

**Stage 0 — Prove the model on real data (no product code). Done 2026-10-19** on House A and
Sample Project: [PLAN-blueprints-stage0.md](PLAN-blueprints-stage0.md). Capture and resolve with throwaway
scripts reproduce a captured layout exactly on its own room and, on Sample Project patient rooms and
ensuites, land the median item within 27 to 97 mm of the real item in a sibling room (74 to
96% of shape-compatible pairs within 150 mm). Findings folded into decisions 4, 7 and 14 to
16. The platform question is decided (pyRevit), so there is no spike.

**Stage 1 — Close the export gaps. Done.** Family name, hosting, the family's placement type and `unique_id` are on every
FF&E item and have run in Revit.

**Stage 2 — Blueprint store and API (own endpoint).** Blueprint document (id, name, ordered
revisions, current revision, reference outline, items with excluded flag, doors; its sheets and tags live in
the library and the tag rules, decision 27), assignment records (room ref, pinned revision, mapping), pending pushed
revisions. Optimistic concurrency, MCP tool parity per
the one-tool-per-read-route rule. **Import and export between projects on the same server**
(cross-server later). *Built; the UI is stage 5.*

**Stage 3 — Capture from a room.** `service::blueprints::capture(room)` reads the room's
outline, FF&E and doors and proposes recipes: each item snaps to the edge it lies beside
(the nearest edge whose span contains it; nearest-segment distance failed on notched rooms),
records along/off distance, and picks fixed or percentage by the decision 4 and grammar
rules. Nested components are excluded, wall devices get their own class, and abutting items
become runs. Both outlines are stored (decision 14). The capture is a service and a read
(MCP `capture_blueprint`) that the Revit push uses; there is no "Create blueprint" action in the
viewer (decision 18). *Value on its own: a catalogue of the project's repeated layouts.*

**Stage 4 — Resolver.** Blueprint revision + target room + transform (rotation, edge
mapping by shape, bounding-box scale) to placements plus findings, including the
mirror-image case (decision 7). Pure and heavily unit-tested with
the stage 0 fixtures. The core: everything after depends on it being right.

**Stage 5 — Blueprint viewer (a new view in RoomMate).**
- **Left pane:** the list of blueprints, single selection, like routes and reaches.
  Import and export of blueprints (same-server projects for now). Blueprints are created only
  by the Revit push (decision 18), and there is no "New from a room".
- **Centre:** the room outline drawn as a polygon with a circle at each vertex, the
  FF&E and the doors, with an on/off toggle for FF&E tags.
- **Top:** a timeline of the blueprint's revisions. Select another revision and set it
  current. Pending pushed revisions appear here to accept or reject.
- **Right pane:** appears on selecting an item. Remove from blueprint (marks excluded), add
  back, and the item's dimension constraints.
- **Constraints:** shown only for the selected item. Each can be switched between fixed
  and percentage, and a change moves the object (the stage 4 resolver, live). Stored against
  the selected revision only. Import the dimension settings from another revision, with
  multi-select for bulk updates.
Built as its own page in SVG, not on the Pixi renderer: one room and a few hundred rectangles
need the hit-testing and labels SVG gives for free. *The biggest UI piece; the first with a real
brief.*

**Stage 6 — Assign UI. Built:** as a mode of the blueprint page (one room at a time with rotations and a hand
mapping, or several rooms at once from a solver pass, saving assignments), and as the **Blueprint tool in the main
viewer** (a fourth per-zone tool beside route, reach and connections). **The box is the room reference.** Rooms are
never exactly the blueprint's shape, so a person moves, turns and stretches the blueprint's own outline over the room
by hand (handles on the plan, or numbers), and the recipes resolve against the box, not the room (decision 6: items
keep their size, a fixed distance keeps its mm, a percentage stretches with the box). The room's real outline only
judges the findings. It is stored on the assignment as `mapping.frame` (relative to the room, so a room that moves is
followed; stretch between 0.2 and 5, never a mirror) and is one of three mappings with a shift and an edge map. The
best fit by shape (click a room, Rotate through the rotations that fit) is the starting point, "Adjust by hand" turns
it into a box. Not in the SVG export. **Per-item overrides are built** (leave out, nudge in whole mm, turn in whole
degrees; one per item, this room's only, applied to the resolver's poses before the `outside` and `overlap`
findings, so a follower keeps its place unless it is overridden itself).
*Value without Revit: planning and coverage ("which rooms follow which blueprint").*

**Stage 7 — Revit write, thin slice. Done, run in Revit.** The task model and its states, the `roomtasks` ask and report
channel, the `/tasks/` page, the viewer's colouring by last task state, and the Tasks button (`room_m/apply_*.py`, with the
checks in the pure planner `room_m/task_plan.py`).

**Stage 8 — Revit write, full content. Partly built** (the status table says what runs). Left: wall-face items and those on
another family, a roof or stairs; doors (by host wall and offset); removals of previously placed items (**built 2026-12-10; run in Revit 2026-12-13, House A WC 01.11**); mapping a missing
type to another.

**Stage 9 — Elevation and 3D preview in the browser (optional).** Boxes from item
properties; only if track B wants to show a sheet before generating it.

## Track B: room layout sheets (separate task, own plan)

Not part of stages 0 to 9 and not blocking them. Blueprints are useful without it
(catalogue, planning, Revit placement). It joins the main track at one point: a blueprint
has sheets bound to it in the library (decision 27), which is stage 2's reserved slot (B3b).

**Scope for now, decided 2026-10-19:** review the duHast code with a view to using the
sheet export code in RoomMate, and make it a **one-way proof of concept, Revit to
RoomMate**, into a **sheet library with its own endpoint** (decision 18). Creating sheets in
Revit (B4) stays in the plan but is not scheduled.

**B0 — Review the duHast sheet exports.** Read the existing IronPython sheet code and record
exactly what it returns: sheets, views and view types, viewport positions and extents, view
templates, tags and their positions, schedules. Output: a note of what is real, what is a
stub and what is missing, in the style of the door and ceiling probes (run against a House A
sheet set; "which duHast" means the one loaded in memory, see `CLAUDE.md`, Traps). *Everything
else in this track depends on it.*

**B0 findings so far (read 2026-10-19, SampleCodeRevitBatchProcessor `370038c6`, code only,
nothing run in Revit):**

- **Real:** `sheets_to_data.get_all_sheet_data` exports per sheet its instance properties,
  its viewports and its schedule instances. A viewport carries its **sheet position**
  (`GetBoxOutline` min/max and `GetBoxCenter`, as 2D points), a type (floor plan,
  elevation, 3D or schedule; other view types are dropped), and per view: plan, elevation
  and 3D crop box; elevation marker index and view direction; 3D eye, forward and up.
  A schedule instance carries its position, row count and segment heights. A title-block
  size name exists (`get_title_block_size`), matched against supported sizes.
- **Stub:** `Data/Objects/BluePrints/room_layout_sheets.py` (`RoomLayoutSheet`: room size,
  proportions, item count, sheets) parses nothing and its `__eq__` compares attributes it
  does not have. It is a sketch of matching a blueprint to a room by size and proportions.
- **Missing:** tags and their positions (nothing exists; a comment in the plan-view
  export marks the place); view scale; view template; view name and view type name;
  viewport type name; the schedule's bounding box (`# TODO`); the viewport's `view_id`
  is never set by the converter, so it stays `-1`. Units of the 2D points are not yet
  confirmed (feet from the API unless converted).
- **Implication:** enough for a one-way proof of concept that records where each view sits
  on a room layout sheet. Creating sheets (B4) additionally needs view type, scale and
  template names, and tag capture.

**B1 — Export buttons (extractor).** In Revit the user picks rooms and, per room, its sheets
(decision 19). **Blueprint button:** pushes the room and its sheets into a blueprint (the sheets are bound to it in the
library) with the tags it read; both are required (B3b). **Sheets button:** pushes the sheets to the library as generic
sheets, with the rooms they cover chosen in its window.
Each chosen sheet goes through duHast's `convert_revit_sheet`, and tags are dropped before pushing
(decision 24). It can be pushed in the same run as FF&E, since a run already exports several
entities at once. The export carries the sheet's identity (Revit element id and sheet number), its
properties, viewports with sheet positions, crop boxes and schedules. Not carried, because duHast
does not export it: tags and their positions, view scale, view template, view names.

**B2 — Sheet library (server).** A `sheets` collection on its own endpoint, one record per
sheet, scoped to a project. Each record holds the sheet as exported, the figures of the room(s) it covers, its measured
paper size, and either the blueprint it is bound to or (generic) a `room_key`. **A sheet is identified by its Revit sheet id plus the document's title** (decided
2026-10-19). A sheet pushed again that matches on both is the same sheet and is updated; **if it
matches but its sheet number has changed, the push is stashed as pending and the user is asked
to confirm** (accept or reject, as a pushed blueprint is, decision 10), so a renumbering cannot
silently rewrite a sheet someone relies on. A sheet that matches on neither is a new sheet, even if its number matches an existing one.
Both readings confirmed 2026-10-19.
Reads: list, one sheet, and **suggest**. Each record also holds a summary of its room as at
push (B3c).

**B3 — Suggest, in sheet creation mode only.** `GET .../sheets/suggest?room=` ranks library
sheets by the closeness of their room to the target room: area, proportions and number of
items, **weighed equally**, each compared with the target room's current figures against the
sheet's stored summary (B3c): area as the stored X times Y, proportions as long over short side. It returns the ranking with the figures, so a person sees why a sheet was offered.
Nothing applies it.

**B3b — A blueprint's sheets (replaces "associate sheets", 2026-10-20). Built.** The
blueprint push carries the room's sheets and is refused without them; they are bound to the blueprint in the library and
export and import carry them as a bundle. Layout only, without tags, and without the sheet's name, number or id being used
on assignment (decisions 18, 24 and 27).

**B3c — Library room summary. Built.** Store the room's bounding box X and Y and item count with
each library sheet at push (decision 25), and have suggest use them.

**B4 — Revit creation. Built since (the `create_rls` and `create_rls_set` tasks; one room's sheets run in Revit, a set
does not). As first planned:** A task kind on the stage-7 channel: views from the
project's own templates and title block (named in the spec, never invented), viewports,
tags, schedule. Reuses the validation, marker and per-task status rules (decisions 22 and 23).

**B5 — Tag rules. Built.** A store of tag placement by type code and viewport type (decisions 24 and 27), applied by
the Tasks button's sheet handler.

**Open for this track:** whether title block, view templates and sheet naming are common
across projects; whether the duHast exports are a base to extend or a prototype to
replace. (The platform is pyRevit; sheet creation weighs on it more than placement
does, so B4 is where that choice would be tested.)

## Critique

**What is most likely to go wrong, in order:**

1. **Shape variation is the main matching risk, not rectangles.** Stage 0 showed the recipe
   model works on the angled 5 to 9-edge rooms that actually repeat, so non-rectangular is not
   the problem. What is: same-named rooms differ in small jogs (edge count differs on 14 to
   54% of patient-room pairs), a third to a half of ensuite pairs are mirror images, and
   same-shape rooms of non-standard types (toilets, consult rooms) do not share a layout at
   all. Mitigation: shape matching on the coarse outline (decisions 14, 15), the resolver's
   mirror-image finding (the other hand is its own blueprint), and findings for every case that does not fit.

2. **The data is thick, with known gaps.** Footprints and the common elevation
   parameters are there; sizes and heights are in the properties by decision. The family name
   and the hosting kind are read from Revit by the extractor, and
   the units of parameter values are display strings. Tags, view scale and view templates are
   not in the sheet export. Any exporter change must come from duHast or the API (`CLAUDE.md`: do
   not re-derive in `room_m`); give stage 1 its own probe on House A. (An earlier draft said
   the export lacked footprints and properties; that claim was wrong and is corrected.)

3. **The Revit write side is a different kind of software.** Everything so far reads. Writing
   means transactions, worksharing (elements checked out by others), families not loaded,
   hosted families needing a host, and a mistake changes a real model. Mitigations are in
   the design (whole-list validation before any write, markers, one transaction per room, per-task results). The
   cost of moving the viewer ahead of it (stages 5 and 6 before 7) is that this risk is found
   later. Staying on pyRevit (decision 17) keeps the Revit side in the extension already
   shipped, which is the cheaper way to find out.

4. **Handed items and rotation.** With mirroring removed, the remaining hazard is a blueprint
   applied to a room whose geometry only fits it rotated by something other than a right
   angle. Rotation is supported; the resolver must report items that land outside or on
   another after rotation, never silently clip them.

5. **Platform is pyRevit, by decision.** pyRevit (IronPython) is what the repo ships and where the
   buttons live; the cost is weaker support for transactions at scale and for sheet
   automation than a C# add-in. Accepted for now (2026-10-19). Reopen if a viewport or tag
   cannot be created reliably, which is B4's question, not a prerequisite.

6. **Scope.** Several months and three audiences (planner, designer, documenter). The
   staging gives value at 3 (catalogue), 5 (viewer and revisions), 6 (planning) and 7/8
   (Revit automation) independently, so it can stop at any of them. Sheets are split into
   track B for the same reason: a second product with its own unknowns.

7. **Authored data is unreproducible.** Blueprints are exactly the kind of thing
   `STRATEGY-AUTHORED.md` warns about. Revisions are immutable once assigned or pushed,
   backups use the existing mechanism, and the connections store is already flagged as
   provisional. Blueprints get their own endpoint (decision 8), which makes the storage
   question sharper, not smaller: decide it once for both, rather than adding a second
   provisional store. Raise it at stage 2.

8. **Pushes and revisions are a small version-control system.** Pending revisions, current
   marker, per-revision constraint settings and cross-revision import is more state than
   it looks. Keep revisions append-only, never edit one in place, and make the timeline the
   only way to change which is current.

9. **Security.** The server tells a Revit user's machine to change a model. Tasks come from
   authored data, so the plugin must validate everything it is told (types, ids, ranges),
   never execute free-form content, and validate the whole list and report aborts before writing. Cross-check with
   `STRATEGY-SECURITY.md` before stage 7 ships.

10. **Testing.** Revit cannot run in CI. The executor is split into a pure planner (task +
    current model facts to operations) and a thin Revit adapter; the planner is tested
    against JSON fixtures, the adapter by hand against a sample model. Without this split
    stages 7 to 9 are untestable.

11. **Naming and expectations.** "Follow to some degree" is a promise a solver must keep
    predictably. Prefer explicit rules a person can read ("2 m from corner A") over
    inference; show every resolved placement with the rule that produced it.

**Things deliberately left out of v1:** mirroring when assigning, item-to-item relationships
other than runs, automatic
fitting of a blueprint to a room (suggesting which blueprint suits which room),
cross-server and cross-project libraries beyond same-server import/export, nested
components, and editing Revit items already in the model that were not placed by a
blueprint.

## Questions for review

1. ~~**"Scaling" in the assign UI.**~~ **Closed 2026-10-19:** room size and proportions
   only; items keep their size (decision 6).
2. ~~**Rooms in scope for v1.**~~ **Closed 2026-10-19 by stage 0:** general polygons. The
   rooms that repeat on Sample Project are angled 5 to 9-edge rooms, not rectangles (decision 14).
3. **Scope of a blueprint**: same-server import/export is planned. Reusable across
   projects as a shared library, or only copied between them?
4. ~~**Revit platform.**~~ **Closed 2026-10-19:** pyRevit (decision 17).
5. **Who may write to Revit**: anyone using the button, or does a person approve tasks in the
   viewer first (a task state of *approved*)? (parked; the tasks tab has the person who runs the
   button seeing every warning, and tasks come from what a person created on the server)
6. **Sheets (track B)**: are the title block, view templates and sheet naming standard across
   your projects, or per project? (parked; B0 has read the duHast exports, see above)
7. ~~**Percentage constraints on rotated boxes.**~~ **Closed 2026-10-19:** a percentage
   constraint follows the edge it is anchored to, not the box's axes (decision 6).
8. ~~**Sheet library, three details.**~~ **Closed 2026-10-19:** a re-pushed sheet matches on Revit
   sheet id plus document title, and a changed sheet number is stashed for confirmation; the
   room is chosen at export (through the Sheets button, for library sheets) and afterwards in the
   viewer; "closest" weighs size, proportions and item count equally.
9. **Room identity in a task.** *Built as proposed:* the task carries the id and the room's `Number`
   property (a room has no number field of its own). Still to confirm: the number is unique within a model, or say what to do when it is not. The tab finds the room *by number*, the assignment holds model
   plus room id. A task should carry both (id for the server, number for Revit's check), and
   the check "does the room still exist" should compare the number *and* warn if the id
   moved. Confirm the number is unique within a model, or say what to do when it is not.
10. **Frame of the placements.** *Built:* placements leave the server in the target model's own frame
    (the inverse of its placement, unit-tested; not yet checked against a linked model with an offset
    origin). The resolver answers in the project's plan frame; Revit needs
    the target model's own frame. The server should put it back through the model's placement
    (the inverse of `service::placement`) when it makes the task. To confirm against a linked
    model with an offset origin before stage 7.
11. **`overwrite_layout` deletes.** What counts as the room's content in the phase: all FF&E
    whose room (or space) is this one, or only items carrying a RoomMate marker? Deleting
    unmarked items is the destructive reading. Proposed: only marked items are deleted
    without a warning; unmarked ones are listed and need the person's go-ahead.
12. **Tag and viewport data is not exported yet** (track B "missing"), so the RLS half of a
    populate task has nothing to read until the sheet export carries tags, view scale and
    view templates. The populate task can ship without RLS.
13. ~~**How a blueprint and its sheets are stored.**~~ **Closed 2026-10-20:** two methods. A blueprint
    revision holds its sheets (always pushed with the room data); the library holds sheets that
    belong to no blueprint; no sheet holds tags (decisions 18, 24 to 26).
