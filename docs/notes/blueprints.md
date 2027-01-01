# Blueprints

Working notes: what is expensive to get wrong and impossible to infer from the code. Indexed from [`CLAUDE.md`](../../CLAUDE.md).

## Blueprints: a room's layout as recipes against its edges

Built: the store, capture, the resolver (blueprint + another room -> placements and findings)
the blueprint viewer (`/blueprints/`), the assign view (the same page, "Assign to rooms"), the
assignment store and the HTTP/MCP reads and writes, a Blueprint tool in the main viewer (below) and per-item overrides
(below). **No mirrored copy, on purpose: handed families make a reflection wrong in ways that look right, so a person
authors the other hand as its own blueprint.**
The reasoning and the measurements behind every rule below are in
[`PLAN-blueprints.md`](../PLAN-blueprints.md) and its stage 0 note; what is expensive to
get wrong:

- **A recipe, never coordinates**, and both halves ride the record: the distance *as
  captured* (`along_mm`, `off_mm`) and the *mode* that says how a room of another size reads
  it (`fixed_from_start`, `fixed_from_end`, `percent`). Switching a dimension between fixed
  and percentage is a change of mode, so nothing is recomputed that could drift.
- **Two outlines, two jobs.** Placements index the **coarse** outline's edges (jogs under
  350 mm removed), because same-named patient rooms differ in column nibs and an edge
  count that includes them matched half of them; "is it inside the room" is checked against
  the **fine** one (30 mm), because the items that sit in those nibs are outside the coarse.
  Mixing them up reports findings that are not there. **The coarse outline is the fine one with the jogs taken out of
  it** (`blueprint_geometry::coarse_outline`), never `simplify(raw, 350)`: that removes the first vertex within 350 mm
  of its neighbours' line, so a boundary point 60 mm from a corner cost the room the corner and tilted three edges
  of House A's `WC 00.03` by 1.2 degrees. Measured on a large real project: it changes over a third of the rooms' coarse outlines, none of the
  fine, and the share of rooms with an edge off every fine direction roughly halves. The price is sibling
  edge-count agreement: pairs of some room types that differ rise a few points (the old result agreed partly by cutting
  corners). A stored blueprint keeps the outline it was captured with until it is pushed again. **Every coarse edge lies on a wall** (2026-12-02): the dropped corners only say which
  stretch of boundary an edge replaces, and the edge is that stretch's main wall's own line (`blueprint_geometry::wall_of_stretch`), neighbours
  meeting where the corner now is. Joining the survivors with chords tilted a rectangle 7.6 degrees for a 618 x 409 mm notch, which turned a
  real set's plan 0.96 degrees and that room's elevations 2. Measured on 2,882 rooms: rooms with an edge no wall has fall from 695 to 81 and
  no room changes edge count. What remains is where no wall stands for the stretch, and keeps its chord: 31 of the 81 have
  walls at another angle (the building's shape), 50 are square rooms whose chord cuts a corner (mostly under 1 m).
- **A blueprint's reference outline (the BOX) starts as a rectangle, and a person reshapes it.** Capture from Revit
  (`Reference::Box`) turns the room so its walls run along the axes (`dominant_angle_deg`: the length-weighted mean of
  the edge angles modulo a quarter turn, so a room on an angled part of the building is squared up) and writes the
  recipes against the rectangle round it; the real outline rides beside it as `fine`. Turning changes no recipe, because
  an item is a distance along an edge and its facing is measured from the edge. **Editing the box never moves an item**:
  `service::blueprint_reshape` reads each item's centre and facing out of the OLD outline and writes them again against
  the NEW one (`POST .../blueprints/reshape`, a read of a draft, stores nothing), and an item on a wall that did not
  change keeps its recipe whole, modes included. A box has 4 to 64 nodes, no side under 10 mm, and no crossing
  (a clockwise one is turned round). The page's gestures live in `blueprints/boxEdit.ts` (drag a node and it snaps its
  two lines horizontal or vertical, Alt off; double-click the line adds a node, double-click a node removes it; align a
  side with a room wall; Square up). **The price, accepted**: the best-fit path compares the blueprint's edges with a
  target room's, so a rectangle blueprint fits only 4-edge rooms and anything else is `edge_count_differs`, **except
  a room that is the blueprint's own fine outline, moved and turned** (the room it was made from, or a copy of it): the
  second way to a fit, `congruent` (`fit::congruent_box`, 2026-12-21; run on House A GARAGE 00.04, 9 of 9 `in_place` at
  0 mm). It is tried only for an automatic mapping and only when the edges do not fit by shape, within
  `CONGRUENT_TOL_MM` (10 mm) on every vertex, never by reflection, and it lays the blueprint's coarse box over the room
  so the one placement rule resolves every recipe as captured (a symmetric room takes the rotation whose doors agree);
  a room whose wall has since moved is not congruent and gets the edge answer as before; driven in a browser 2026-12-22 on GARAGE 00.04 (compare page: 100% of 9, the L drawn, every row `in place · 0 mm`; the Assign page says "the same outline as the blueprint's room", and its "room edges" line shows the room's own count, taken from `outline.fine` for a congruent fit, because `outline.coarse` is the box laid over the room); the box
  tool in the main viewer does not care, and "Room outline" in the viewer gives back the old shape in one click.
  Existing blueprints keep the outline they were made with. The box draws in `[appearance] blueprint_box` (a blue).
  **A re-push keeps the reshape (2026-12-23).** A push from Revit of a blueprint that already exists is captured against the newest revision's own reference outline (`Reference::Given`, `capture_room_like`), laid over the room by `fit::congruent_box` and turned back into the blueprint's own orientation, when the room's fine outline is still that revision's moved and turned (10 mm). A room whose wall has moved, or a blueprint with no outline, starts from the rectangle as a new blueprint does. Before this, revisions 5 and 6 of ENS lost the six-edge outline a person had made in revision 4, so a differently proportioned six-edge room (Test Room 1.Test) was refused (`edge_count_differs`). Driven on a copied House A store: the re-push came out six edges, every item on the reshaped revision's edge, recipes equal to 0.0 mm. Unit tests in `blueprint_capture` (moved and turned room, changed room). **A push never reads Revit's elements**: the items come from the last FF&E push. So the Export button checks first (`room_m.ffe_freshness`, called by `_ffe_out_of_date` in `room_mate.py` once the rooms are chosen): for each chosen room it compares the element ids Revit holds in the room (`item_facts`, one walk of the model, the slow half of an FFE push) with the ids of the server's own capture of it (`GET .../blueprints/capture`). An item the server holds and Revit no longer has in the room is named with its type; items Revit has and the server does not are counted, less the nested and no-footprint ones the capture reports skipping. On a difference it shows `ffe_stale_window` (`ffe_stale.xaml`): two scrolling lists, room / code / type / family / id, one of what the server holds and the room no longer has (the code is the project's `tag_type_code` read from the stored type properties) and one of what the room has and the server does not (read from Revit for just those ids, `utils/ffe_rows.py`, nested components left out because Revit knows them; some of these may be items with no footprint, which a blueprint never holds, and the window says how many), with Cancel as the default button and "Export anyway" beside it; the same facts go to the run output as lines; a check that cannot be made (server unreachable, Revit unreadable) says so and never blocks. After the push the answer carries `items` and `ffe_taken_at` and the run prints them (`describe_items`). The comparison is tested in plain Python (`test_ffe_freshness.py`); **none of the plug-in side has run in Revit**, so the cost of the walk on a large model and the dialog are unmeasured. The walk reports its progress through duHast's callback convention (`progress_callback.update(count, total, message=None)`, as its family swap functions do): `get_item_facts` gained an optional `progress_callback` (duHast PR #143, merged, pinned in `extractor/duhast.lock` since 2026-12-23), `utils.items.item_facts` passes it on, and `ffe_freshness.BarProgress` moves a pyRevit bar by it (every 25 instances, `PROGRESS_STEP`). Against a duHast without the argument (before the pin above) the check catches the TypeError (`is_missing_progress`), says so in the run output, and reads the walk without progress, the bar staying at 0. Not run in Revit, and the bar shares Revit's thread with the walk, so **it may redraw only when updated, which is what the callback does**.
- **An item belongs to the edge it lies beside** (nearest edge whose span contains its
  centre), not the nearest segment: nearest-segment clamped six items in House A's notched
  rooms to an edge's end, where the position cannot be reproduced.
- **No mirroring, anywhere.** Outlines are counter-clockwise and a room fits a blueprint by
  a cyclic shift of edges only. A mirror image is a different blueprint (handed families).
- **Revisions are append-only** and an assignment will pin one: an edit is a new revision,
  and `current_revision` moving is the only way to change which one new assignments use.
  Writes name the `taken_at` they read (`base`); a mismatch is a 409.
- **The blueprint viewer is its own page, `/blueprints/` (`src-js/blueprints`), drawn in SVG.** One
  room and a few hundred rectangles do not need the GL renderer, and an editor needs the
  hit-testing and labels SVG gives for free. It edits a blueprint in its OWN room; placing one in
  ANOTHER room is the server's resolver and belongs to the assign view, because two copies of
  "where does the bed go" is how a preview and a result disagree (`geometry.ts` ports only `edges`,
  `point` and `depth_at`).
  - **Edit a DRAFT, save a NEW revision.** The items of the revision being viewed are copied into a
    draft; Save appends them as the next revision. Nothing edits a revision that exists.
  - **A dimension is a captured distance plus a mode.** Switching fixed/percentage moves nothing in
    its own room; it decides what the item does when the room is another size. The number typed is
    in the mode's unit (mm from the start, mm from the END, or a percentage).
  - **A pending revision is read-only** and sits on the timeline until accepted or rejected.
  - **An import never overwrites.** From another project on the same server or from a file: a name
    the project already has goes in as a pending revision of that blueprint; a new name is created.
    It uses the existing endpoints, so it added no server surface.
  - **Room rows name no model**, so `model_id` is optional on capture, resolve and suggest: it is
    looked up among the project's rooms and refused, naming the models, if more than one has the id.
- **Doors orient a blueprint; they never create one.** The doors are already in the model.
  Capture reads the doors either side of which names the room (`room_doors`, NOT the attributed
  ones: a door to the corridor is still a door in this room's wall) and stores each as an edge, a
  distance along it and a width (`BlueprintDoor`, `door_on_edges`: nearest edge by segment
  distance, because a door is IN the wall). The resolver compares them with the target room's
  doors (`door_gap`: mean mm to the nearest door on the edge the blueprint's lands on, 3,000 where
  that edge has none) to break a **tie of shape**: rotations whose cost is within `SHAPE_TIE` of
  the best, which is every rectangle's two half-turn fits. A rotation that fits clearly worse is
  never promoted because a door lines up. No door on either side is no evidence (`door_gap_mm`
  absent), not agreement. A pinned shift or a hand mapping is never overridden, only reported
  (`doors_disagree`). `candidates` and `mapped_doors` ride the resolve answer so the view needs no
  rule of its own.
- **A blueprint made from a room is assigned to it when the room has no assignment** (2026-12-20, `assignments::assign_source_room_if_free`, called by the push from Revit when it CREATES a blueprint and by the blueprint create route): the current revision, the best-fit mapping, no overrides. A room holds one assignment and assigning replaces it, so a room that already has one keeps it and nothing is said to replace it; a pending revision (a second push of a name) assigns nothing; a failure is logged and never refuses the blueprint. The Revit push answer carries `assigned_to_source_room`. Not run in Revit.
- **An assignment is a request, never a result** (`assignments`, one JSON per assignment under
  `assignments/<project>/`, NOT under `blueprints/`, whose listing reads every `*.json`). It names the
  blueprint, the revision it pins, the room (with its model, qualified server-side) and the mapping
  (`shift` or `edge_map` or neither = best fit, worked out again on every read). Placements are
  never stored, so a room that moves is followed. One per room: assigning again replaces it and
  keeps its id. `newer_revision` and `blueprint_missing` are reported states on the list.
- **The assign view is a mode of the blueprints page, not a drawing over the main plan.** It draws
  the resolver's answer (`AssignCanvas`) and chooses what to ask; it has no placement rule of its
  own. Solid bar = a door the room has, dashed = where the blueprint's lands.
- **Assigning several rooms is the same resolver, asked once per room** (`service::blueprint_solve`,
  `POST .../blueprints/{id}/solve`, `POST .../assignments/many`). The rooms and doors are read once for the
  batch; each row is a verdict (`clear`, `check`, `cannot`) that is advice and never a gate. The batch assigns
  the best fit only: a mapping by hand is a decision about one room and stays in the single-room view.
- **A blueprint comes only from Revit** (`POST .../blueprints/from-revit`). The server captures the room from the
  rooms and FF&E already pushed; a new name creates, an existing name becomes a pending revision. **A blueprint holds
  no sheets and no tags** (plan decision 27): they live in the sheet library and the tag rules **bound to the blueprint** by
  id (`SheetRecord::blueprint`, `TagRule.key.blueprint`), so there is one copy of each. A bound sheet is layout only (no
  tags) and its number, name and id are never used on assignment. `BlueprintSummary.sheets` is the count of bound sheets,
  filled from the library (`list_with_sheet_counts`). A blueprint with none is flagged and a populate task with
  `create_rls` refuses it. The viewer has no "new from a room".
- **Sheets and tags travel with a push as a `Bundle` and are applied on ACCEPTANCE** (`blueprint_bundle`). The Revit push
  carries the sheets, the tags it read and the type-code parameter; a new blueprint applies them at once, a re-push stores them
  in the pending revision (`PendingRevision.bundle`, opaque JSON) and changes nothing until it is accepted, and a rejected
  revision drops them. **Applying reconciles**: the sheets pushed are bound; a sheet bound to the blueprint and not pushed
  is **unbound** (`sheets::unbind_missing`: generic now, with its `room_key`); the tags pushed are bound and a rule bound to the
  blueprint and not written by the push is **unlinked** (`tag_rule_binding::unlink_blueprint`): its samples merge into the generic rule
  with the same key (boundary recipes dropped, they were against the blueprint's room) and the bound rule goes. Tags are only
  reconciled when the push says it read them (`observations` present), so a push that read none never turns a blueprint's
  tags generic. Accepting applies after the revision is accepted; if that fails the answer says the revision was accepted and
  the sheets and tags were not. **Export and Import carry the same bundle** (`GET .../blueprints/{id}/bundle`: the bound
  sheets and rules with their samples; an import re-binds the rules to the new blueprint, and into an existing name it
  waits as a pending revision like any other). **A sheet belongs to one blueprint, so an import is refused (409, before anything is stored) when
  its sheets are bound to another blueprint of the project** (`blueprint_bundle::refuse_conflicts`); the page offers "Move the sheets here and
  import" (`take_over_sheets`). The Revit push sets it itself: choosing a sheet for a room in Revit is the decision. A blueprint made before this keeps its old embedded `sheets` in the file,
  which are ignored: push it again to bind its sheets.
- **The audit sets a room's layout against what the room holds, and reads only** (`service::blueprint_audit`, `GET
  /projects/{id}/assignments/{assignment}/audit`, MCP `audit_assignment`; plan: [`PLAN-blueprint-room-state.md`](../PLAN-blueprint-room-state.md)).
  Hosts only (a nested component is its host's), matched by the project's `tag_type_code` and then by place (Hungarian, never greedy
  nearest), judged by `[blueprint_audit]` (5 mm in place, 600 mm same item, 5 degrees). **What a task placed is paired first**, to the
  item it was placed for, at any distance (`tasks::ledger`, read from `Attempt::placed`; `paired_by` = `ledger`; the room is then
  `tracked` or `mixed`). A recorded element whose code changed, or whose item id the layout no longer has, falls back to the match.
  Only an add makes a row; a populate ends the room's earlier rows. An item a task placed an element for that the room no longer holds is `removed_by_hand`, `moved_out` or `not_yet_seen`, never `missing`
  (`Gone`; an update adds nothing for it; **`removed_by_hand` and `moved_out` run in Revit 2026-12-13 on House A WC 01.11** (a grille deleted by hand, then moved into 01.10: the ledger followed the element, which Revit re-created under a new element id, by its `UniqueId`; the compare page read `moved out` and the update listed it as report only); **`not_yet_seen` run in Revit 2026-12-13** (the grille put back by a task and not yet pushed read `not yet seen` on the compare page; the dry-run update step and the push that clears it were not reported)). **`retired`** is the other side: an element a task placed for an item the layout no longer has; an Items update removes it (`service::task_build::populate::removal_of`, plug-in `apply_update._plan_remove`; **run in Revit 2026-12-13, House A WC 01.11: the dry run listed the removal, the real run deleted the element, the next FF&E push no longer showed it, and undoing the leave-out and updating added it back at a 100% match**; the session needs `UniqueId` and the `seen` point to agree). Not counted against the score, like an extra. Everything else is an inference, never a proof; `retyped_by_hand`, a nested instance's own properties (`component_edited`) and height are not built. **Run in Revit on House A WC 01.11 (2026-12-09):**
  a populate reported 15 added elements, the next FF&E push read `tracked` with 14 `in_place` by `ledger` (the 15th, a diffuser with no type code,
  is `no_code`), and an item moved by hand read `moved`, still `ledger`. What is expensive to get wrong:
  - **The only item and the only element of a code pair at any distance** (`Verdict::paired_by` = `count`), so a bed moved across the room is `moved`, not `missing` plus `extra`; with several of a code the near tolerance stays. It is an inference and the panel says so. **An element id does not survive what a person does in Revit** (measured 2026-11-29: Rotate with *Disjoin* or *Copy* ticked makes a new element, new id and `UniqueId`, and deletes the old one's tags; with both off the id holds, and the plug-in's `MoveElement`/`RotateElement` keep it), so the type code plus place is the pairing and an id is only ever a hint. **Pairing by element id is built (2026-12-23, `PairedBy::SourceId`, `source_id` in the answer)** and applies to the blueprint's own source room only (`blueprint.source` and `pushed_from`; an item's id is the element id in the room it was captured from): an element with the item's id is the item at any distance and with any number of its code. A task's ledger record outranks it, it outranks place and count, and it never makes an element `retired` (only the ledger does). Unit tested; not driven against a real source room.
  - **"Level-based or work-plane on a level" needs BOTH facts, measured on a real model (822 instances): the family's `FamilyPlacementType`
    (`Item::placement_type`) AND the host (`Item::host`).** The placement type alone accepts about 90 face-hosted work-plane items; `host`
    alone accepts wall-hosted and line-based ones, whose `Host` is empty; a work-plane family must name a `Levels` host. `blueprint_audit::supported` is
    the one rule, applied to a layout item and a room's element alike. The `Host` DISPLAY parameter is not used (it says "Floor" on 136
    level-based items). **Absent means cannot tell, and cannot tell is `unsupported_host`**, so a snapshot pushed before the field existed audits
    as "nothing judged" (the House A sample used to, before its 2026-11-29 push, and `sample_data` now pins the judged case).
  - **A face hosted work-plane item is judged when its face is a ceiling, a floor, a level or a wall** (wall added 2026-12-20, to match the wall face placement of a populate task): by its plan point, never its height. A roof, stairs or another family's face stays `unsupported_host`, and the flag says `face hosted: <what the face belongs to>` (`Verdict::host_kind`). Before this a wall face item such as HYTP-120 could be placed by a task but never read as missing, so a populate never offered it. Run on the page for ENS 01.04: HYTP-120 read missing, a populate task placed it in Revit (confirmed exact by the user, 2026-12-20) and the next push read it in place.
  - **A blueprint item with no recorded hosting** (`BlueprintItem::hosting`, filled at capture since 2026-11-28) is judged by its class: a wall device is
    unsupported, a free item is ASSUMED level-based and counted in `placement_assumed`.
  - **The kit check compares what a host's family brings with it, by depth, family and type, never by element id** (`KitPart`,
    `blueprint_capture::kit_of`). A right-place host whose parts differ is `kit_differs`, never `in_place`, and is reported only: a nested
    instance changes through its host alone and a family reload is refused (reloading changes every instance in the model and may move
    tags). **`None` is "not recorded", never "no parts"**: an empty `sub_components` is left out of the JSON, so an item with no placement type
    (exported before nesting was read) reads `None`, and an unknown kit is `kit: unknown`, never agreement.
  - **An item's own handedness is `mirrored`** (2026-12-06): `contract::Item` from the push, kept on `BlueprintItem` and `TaskItem`,
    `None` meaning not known, never "not mirrored". This is the item mirrored in its source room; a blueprint is still never
    mirrored into a room of the other hand. A right-place pair that differs is `mirror_differs`, never `in_place`; a `moved` pair
    carries the flag and the update moves it without changing it (`mirror_not_fixed`). The revision diff says `mirror_changed`
    when both revisions recorded it.
  - **Instance parameters are copied by choice, per family, as captured** (2026-12-06; **run in Revit the same day**, see the end of this bullet):
    `Settings::blueprint_parameters` (`[[blueprint_parameters]]`: `family`, `parameters`; nothing ticked by default; a name is matched exactly
    and only for its own family) is ticked on the settings page, which lists each family's instance parameters from the blueprints
    (`GET /projects/{id}/blueprint-parameters`, MCP `list_blueprint_parameters`, `service::blueprint_parameters::list`). A task item carries
    the ticked ones it had a readable value for (`TaskItem.parameters`), the plug-in writes them onto each NEW instance (populate, and an
    update's adds; **a move never writes them**) and warns for one it cannot set, and the audit reports a ticked value that differs as
    `parameters_differ` (reported only; on a `moved` pair it is a flag). **No value is worked out**: one that follows a room's shape (a wall
    finish's `WIDTH_BVN`) is right only in a room the size of the source, and the audit then says so. A value the export could not read
    (`None`, `no Value`, `Exception: ...`) is not a value: not written, not compared. An element whose push carried no properties at all is
    never called different. Numbers within 0.01 are equal (`1182.0` and `1182.00000000`). Measured on House A WC (2026-12-06, a copy of the
    store): the four wall finishes carry `WIDTH_BVN` 1182 and 2002 on the task, and the audit of the first populate run flags all four. **In Revit** (House A WC 01.11, 8 parameters of the wall finish family ticked): the finishes came in at the blueprint width, the audit read 13 `in_place`, none `moved`, none `parameters_differ`; two ticked parameters were read only (computed from another ticked one) and each placed finish warned about them, so tick only the writable source.
  - **`no_code` and `unsupported_host` are flags and nothing else**: no match, no suggestion, no action. A project with no `tag_type_code` is refused,
    because flagging every item `no_code` would be a wrong answer dressed as a finding.
  - **The viewer's Blueprint tool has an **Audit** chip for a room that has an assignment (`AuditPanel`, rows and wording in `viewer/auditRows.ts`): the verdicts grouped, each group saying what an update does about it (only `moved` and `missing` are acted on). It reads on open and on Refresh, never on a timer. A row with an element id selects that element (the plan marks it, the inspector names it, the zone goes to the room's storey and pans to it); a missing item is not in the room, so its row does nothing. **Driven in headless Chromium on House A (2026-11-29), and by a person on 2026-12-23** (Test Room 1.Test from revision 8: "has changes, 1 to add, 1 to move, 2 to remove", each line naming the item and its verdict, matching the audit exactly; a towel rail deleted in the source room showed as one `retired` removal).
  - `placement_type` and `unique_id` come from duHast's `get_item_facts`** (an older duHast returns neither and the extractor sends neither). Run in Revit.
- **The revision diff and the impact read are dry runs, derived on every read and stored nowhere** (`service::blueprint_diff`, `service::blueprint_impact`; `GET
  /projects/{id}/blueprints/{blueprint}/diff` and `.../impact` with `revision` or `pending` (a pushed revision BEFORE it is accepted), MCP `diff_blueprint`, `impact_blueprint`).
  The diff pairs items by id and then, for what is left, by family, type and nearness in the blueprint's frame (`matched: by_position`, a guess, counted); `kit_changed` is
  said only when BOTH revisions recorded a kit. The impact read resolves the target with each assignment's own mapping, overrides and additions, audits the room against it
  (`audit_content`, the audit read's own comparison) and plans only what needs no ledger: `add` (a missing item), `move` (the right element near its place) and `report`.
  **An element is planned for removal only when a task placed it for an item the layout no longer has (`retired`); nothing is planned for retype or replacement** (a changed type is a removal plus an add), and a held nudge (`override_stale`) makes the room `needs_decision`, never a silent carry.
  **Update and populate share one view (2026-12-23).** The blueprints page's button is "Update / populate assigned rooms"; "What to do" in its Approve section chooses an update (mode, dry run) or a populate (overwrite layout, create and overwrite sheets), both for the ticked rooms after the re-pin. A removal and the add standing in its place read as one **replace** line in the plan (`replaced_by`/`replaces`, built from `Verdict::at_mm`; run as a remove then an add; no `replaced_from` is kept, since the ledger already forgets the old element). A room whose model has no data in the project reads **`model_changed`** and is not ticked. Height (`height_differs`), `retyped_by_hand` and retype/set-properties actions are dropped (2026-12-23). The Tasks page makes no tasks.
  The blueprints page's **"Update assigned rooms"** (`Impact.tsx`, rules in `approve.ts`) is the approve flow: it lists the impact, ticks rooms (never one with a held nudge), then accepts a pending revision, re-pins each ticked room keeping its own mapping, nudges and additions, and queues an `update_room` task per room (a dry run unless turned off). **Driven in headless Chromium on House A (2026-11-29), and by a person on 2026-12-23** (Test Room 1.Test from revision 8: "has changes, 1 to add, 1 to move, 2 to remove", each line naming the item and its verdict, matching the audit exactly; a towel rail deleted in the source room showed as one `retired` removal). The plug-in runs the task it queues (`update_room`, below).
  **"Re-pin rooms"** (right end of the release row, outside the strip that scrolls) re-pins every room of the blueprint
  that is on another revision and could be ticked above, and queues nothing; a held nudge, a poor fit, a gone room or an error
  stays put and is named (`approve.movePlan`). It reads the impact, so it needs `tag_type_code` too.
- **Compliance: every assigned room against its blueprint, as a table and as a plan colour** (2026-12-09; **driven in headless Chromium on House A, not by a
  person, and not run on a room a task furnished**). `service::blueprint_compliance` reduces each room's audit to a `score`: in place counts 1, `moved` and the
  in-place-but-different kinds (`kit_differs`, `mirror_differs`, `parameters_differ`) count **half**, a missing, removed, moved-out, not-yet-seen or substituted item
  0, over the items the blueprint has; extras do not lower it and `no_code`/`unsupported_host` are not in it. No score for a room the blueprint does not fit or one
  that cannot be read; an empty room scores 0 and says `empty`. `GET /projects/{id}/blueprint-compliance[?blueprint=]`, MCP `blueprint_compliance`. **The FF&E is read once
  for all the rooms** (`blueprint_audit::read_ffe`, handed to `audit_content`; the impact read does the same). The blueprints page's **Compare rooms** is the table
  (`Compliance.tsx`); the viewer's colour picker has **Blueprint compliance** (`viewer/compliance.ts`, read every minute while a zone shows it). **Bands, colours and
  column grouping are `ui/compliance.ts`, shared**, so the two cannot disagree; green is a score of exactly 1.
  **The table shows ten rows and scrolls, each column has a filter box (`ui/match.ts`), and one row is selected at a time**: its room is drawn below
  (`RoomView.tsx`, from `GET /projects/{id}/assignments/{assignment}/audit-view`, MCP `audit_assignment_view`, `blueprint_audit::audit_view`: the audit plus the room's
  outline, the resolver's places and every element with its footprint and properties, read once for that room). Colours (`roomLooks.ts`): an element that matches is
  green, a moved one yellow with a dashed outline where the blueprint has it, any mismatch (kit, mirror or parameter differs, substituted, extra, surplus, foreign) red, an
  item with nothing in the room (missing, removed by hand, moved out, not yet seen) a red outline at its place, `no_code` and `unsupported_host` grey (a blueprint item of those kinds is also drawn as a grey outline at its place and listed in the FF&E table, 2026-12-20, so every item of the blueprint can be found). Clicking an item on
  the plan fills the panel on the right with its verdict and its instance and type properties. **Driven in headless Chromium on House A with 14 rooms assigned (2026-12-09), not by a
  person. No viewer opens a room by link yet, so a row does not open the main viewer.** **The panel settles a deviation for that room only** (`POST /projects/{id}/assignments/{assignment}/deviation`, `service::blueprint_deviation`; HTTP only, the MCP server stays read-only): *Keep this position* on a `moved` item adds the difference between the resolver's place and the element's (plan-frame `dx_mm`/`dy_mm` and `rotate_deg`, what a drag writes) to the room's override for it, and *Leave this item out* on a missing, removed-by-hand, moved-out or not-yet-seen item writes an `exclude`. The server works the numbers out from its own audit, never from a page's; the blueprint is untouched and nothing goes to Revit. **Undo** is a third action on the same route (`action: undo`): it removes the item's override. The audit view lists the room's overrides (`changes`, with the blueprint item's type name) above the drawing, each with an Undo button, because an item left out is not drawn and could not be clicked. Driven in headless Chromium on a House A copy (2026-12-10), and since by a person on a real model (the user's report, 2026-12-23; the deviation panel, Keep this position, Leave this item out and Undo). **Adoption (a person confirming a hand-placed element is the item) was built and dropped:** it solved nothing an override does not. Do not name a module `roomView.ts` beside `RoomView.tsx`: macOS reads them as one file.
- **A blueprint is never deleted, only marked not in use** (`Blueprint::in_use`, `PUT` with `in_use`; the page's "Mark not in use"). Not in
  use: `assignments::assign` refuses it, `suggest` leaves out the sheets bound to it, and the page stops nagging about it. What is bound to it
  and every assignment already made stay as they are, and it can be marked in use again. There is no delete route; `blueprint_missing` on an
  assignment remains a reported state for a file removed by hand.
- **Per-item overrides belong to ONE assignment and are applied by the resolver, never by the page.** An
  `ItemOverride` (leave out, or nudge in whole mm and turn in whole degrees, in the plan frame) is applied to the poses
  the recipes gave, *before* the `outside` and `overlap` findings, so those are judged where the item now is. One per
  item, no-ops dropped, an unknown item is the `override_unused` finding and not an error. **It affects its own item
  only**: a follower keeps the place the resolver gave it. The assign view previews through the resolve read's
  `overrides` parameter (so the drawing is the server's answer), and assigning again WITHOUT `overrides` keeps the
  room's (a client written before them must not clear them); `[]` clears. Changing the mapping after nudging can leave a
  nudge that no longer fits, and that is the person's to look at.
  - **A nudge has two spellings, and the item-frame one (`along_mm`, `off_mm`: along the edge the item stands against, and into the room) is the one
    to write**: it follows the room when it is turned. `dx_mm`/`dy_mm` are the plan frame (what a drag on the plan gives, and everything stored before),
    and do not turn. Both apply.
  - **`base` is the recipe an override was made against** (`BlueprintItem::recipe_hash`: edge, along and off with their modes, facing; NOT type or size).
    The server stamps it on save when absent and NEVER overwrites one a client sends, so assigning again without overrides keeps it and a newer
    revision's moved recipe shows. A nudge or turn whose base differs from the item's hash is HELD and reported (`override_stale`); an exclude applies
    regardless; an override with no base (stored before it existed) is not checked.
  - **An addition (`ItemAddition`, `assignments.additions`, ids begin `add-`) is a room-local copy of a blueprint item** (`clone_of`) on the ROOM's own coarse
    edge, in fixed mm: the third corner guard for a column corner. Never written back to the blueprint; it follows the blueprint if the item's type changes.
    The resolver places it after the overrides and judges it like any item (`outside`, `overlap`); a `Placed` carries `clone_of`, and the task and the audit
    read its family, properties, code and kit from that item, never from `item_id`. One whose item or edge is gone is `addition_unused`, not an error.
    The assign view adds, edits and previews them (`blueprints/additions.ts`), writes nudges in the item frame, and answers a held nudge with "keep it on the new recipe" (forget `base`; the server stamps afresh) or "drop it". **Driven in a browser 2026-12-23** (headless WebKit on a copied House A store, Test Room 1.Test with ENS): adding a copy draws it and lists it; its edge, along, in-from and facing each move it; an item-frame nudge (along, into the room, turn 90) moves exactly that item and "Put back as the blueprint has it" returns it; "Leave out of this room" drops it and "put back" restores it; saving stored the nudge with its `base` and the addition, and a reopened room had both back; against a newer revision that moved the nudged item's recipe the nudge was HELD and reported, "keep the nudge on the new recipe" cleared it and survived a save and reopen, and "drop it" cleared it and removed the nudge. **Found and fixed**: after a save the page went on offering "Replace this room's assignment", because it held its own copy of the nudges without the `base` the server stamps; it now takes the stored copy back. Not by a person.
- **The Blueprint tool in the main viewer lays a blueprint into a room two ways, and the BOX is the point.** Rooms are
  never perfectly the blueprint's shape, so a person moves, turns and stretches the blueprint's own outline over the room
  (`assignments::Frame`: `world = centre + R(turn) * S(sx, sy) * (p - pivot)`, stretch along the BLUEPRINT's axes so it
  follows the box round, `centre` = the room's vertex mean + `(dx, dy)` so a room that moves is followed, both scales
  positive and between 0.2 and 5 because a mirror is a different blueprint). **The box is the room reference the
  recipes resolve against (plan decision 6): items keep their size, a fixed distance keeps its mm, a percentage
  stretches with the box**, and the room's real outline only judges the findings (`outside`); the box has no doors, so
  none are compared. It is `EdgeMap::Frame` in the resolver (`FitKind::Framed`, identity edge mapping, no
  simplification so the box keeps the blueprint's edge count), `mapping.frame` on an assignment (one of shift, edge map
  or box), and the `frame` parameter of the resolve read. The client's `boxPoint` is the same arithmetic and is used
  ONLY to draw the box while it is dragged (the placements are always the server's answer, a moment behind); a test on
  each side pins the same numbers. The other way is the best fit (click a room, Rotate through the fitting rotations).
  A click on a room moves the tool there (the choke point is `store.select`, exclusive with route, reach and
  connections); the handles are dots, six, with the turn handle on a corner because one that stands off a side by a
  fixed WORLD distance lands on that side's handle when the plan is small. **The viewer's world is feet and the
  resolver's numbers are millimetres; `BlueprintOverlay` converts at its edge** (it once drew them unconverted and the
  ghost was 300 times too large). Not in the SVG export.
- **Resolving is partly manual, by design.** `edge_map` on resolve is the person's own mapping of
  blueprint edges to room edges (the way to place in a room with a different edge count); the fit
  kind is then `manual` and nothing about the mapping is judged.
- **A push is PENDING, never current** (`blueprints::push`, plan decision 10). A revision that
  arrives from elsewhere is stored beside the blueprint, changes nothing about the history,
  what is current or what an assignment pins, and waits for a person to accept it (it becomes
  the next revision and the current one) or reject it (kept, marked rejected, never deleted).
  `.backups/` is the safety copy made when a file is rewritten, a different thing from review.
  Only `add_revision` (a person's own edit in the editor) can make a revision current directly.
- **The resolver (`service::blueprint_resolve`) always returns what it could place** and says the
  rest as findings. Measured on a large real project's sibling rooms (every ordered pair): the simplest room types
  place 90% of pairs within 150 mm, the more irregular ones 58-68%. Rules that are easy to break:
  - **Scaling is the room's.** A fixed distance keeps its mm, a percentage keeps its fraction of
    the edge it is anchored to (or of the room's depth in front of it), items keep their size.
  - **A follower is placed rigidly relative to the item it follows**, in that item's own frame,
    so a run is never squashed and a shelf stays in its wardrobe. A follower of an excluded item,
    or in a loop, is placed by its own recipe and reported (`validate_content` refuses a loop).
  - **A finding is about what the room CHANGES.** `outside` and `overlap` are reported only
    where the blueprint did not already have them (a few items of a typical bedroom are outside their
    own source room, and would otherwise be reported on every resolve). Wall devices are left out.
  - **Mirror image is said only when no rotation fits.** A rectangle's reflection is a rotation,
    so a badly pinned shift on a symmetric room is `no_fit`, not `mirror_image`. The resolver
    never mirrors; the answer is a mirrored copy of the blueprint.
  - **A rectangle fits in two mappings a half turn apart**, and shape cannot choose: pass `shift`
    (the blueprint's doors are what will, in the assign UI).
  - **A different coarse edge count places nothing** (`edge_count_differs`): a third to well over half of
    the pairs of irregular room types on a large real project. Mapping across differing edge counts is not built.
  - **Results are in the project's plan frame**, so they draw straight onto the plan.
- **`family_name` and `host` on an FF&E item are read from Revit by `item_facts`**, not from
  duHast: the export carries neither (probed on a large real export). Same footing as the
  category; absent means unread, never guessed. **Run in Revit 2027-01-02**: both arrive in a pushed item.
- **Capture reads the whole project's FF&E** (`assemble_items`, unscoped by storey) and keeps
  the room's items, so on a large real project it costs a few seconds. Narrowing it with a storey scope is the
  obvious fix and has not been needed yet.

**Side panels (2026-12-13).** The blueprints page's two side columns are dragged by `ui/Resizer.tsx` (`usePanelWidth`: kept per browser in `localStorage`, clamped, arrow keys work) and so is the compare view's item panel; the compare table and the update list take the right column themselves. The compare view's item panel looks like the viewer's inspector because both carry `insp-panel` (`ui/inspector.css`, moved out of `viewer.css`). Driven in headless Chromium on a House A copy (drag, reload keeps the width); not driven in the viewer after the CSS move beyond one screenshot.

**Add it back (2026-12-13).** A `removed_by_hand` item is only reported, because putting it back silently would undo what looks like a person's decision. The compare page's item panel offers **Add it back** beside *Leave this item out of this room*: it queues an `update_room` task (Items mode, not a dry run) limited to that one item (`only_items` on the request and on `UpdateParams`; naming an item is what turns its `removed_by_hand` into an add, `update_action` in `task_build::populate`). Nothing is stored: if the element is taken out again it reads as removed by hand again. The update page has no box for it, and the impact read is unchanged. An add of an item also drops any earlier ledger row for the same item (`tasks::ledger`), so a row naming an element that is gone, such as one placed in a session that was never saved, no longer sits beside the new one. **Run in Revit 2026-12-13 (House A WC 01.11, through an all-items update that named the grille; the grille came back `in_place` with its room, `Schedule Level` and height)**; **the one-item button was then run in Revit too (2026-12-13, the grille: queued from the compare page, run with the Tasks button, back as expected)**.

**Item table (2026-12-20).** Under the plan on the blueprints page, `ItemTable.tsx` lists the viewed revision's items (family, type, category, kind, edge, along, from wall, size, host, height, note: `itemRows.ts`). It is the viewer's rooms grid in look and rules (`ui/data-table.css`, `ui/sortFilter.ts`: click a heading to sort, numbers as numbers; the row of boxes filters a column by what its cells contain; Clear filters) and shares the plan's selection, so a row picked marks the item on the plan and the inspector, and an item picked on the plan marks its row and scrolls to it (shift or Ctrl/Cmd adds). Driven in headless WebKit on House A; selection survives a sort or filter. Not windowed (a blueprint has tens of items, the grid thousands of rooms).

**Compare room table (2026-12-20).** Under the compare view's plan and element panel, `RoomTable.tsx` lists the room's FF&E full width: every element of the room with how it compares (From = Room), then each blueprint item the room lacks or has moved (From = Blueprint), with family, type, tag type code, the verdict, its detail and how far off it is. It shares the plan's single selection both ways, and it and the item table are `ui/DataTable.tsx` (sort, column filters, selected row, scrolled into view). Driven in headless WebKit on House A (ENS 01.04: 26 rows, row to plan and plan to row, sort).
