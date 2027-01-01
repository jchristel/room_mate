# Room tasks and room layout sheet (RLS) creation

Working notes: what is expensive to get wrong and impossible to infer from the code. Indexed from [`CLAUDE.md`](../../CLAUDE.md).

## Room tasks: what a Revit session is told, kept as a record

Built (server side): the task store (`tasks`), making tasks (`service::task_build`), the HTTP and MCP
surface (`tasks_api`; MCP reads `list_tasks`, `get_task`, `preview_rls`, `preview_rls_set`) and the task list page at `/tasks/` (`src-js/tasks`:
filters, a task's items, sheets, findings and attempts, dismiss, resend, and a panel that makes populate and update
tasks; it reads the list again every few seconds to show what a session did; a task's sheets are previewed with the library's
`SheetPreview`, a set's from its own layout and a create-RLS task's as the template on the asked paper, `tasks/sheetPreviews.ts`). the main viewer's
"Room tasks" colouring (`viewer/taskStatus.ts`, a choice in the zone's colour picker: a room draws in the state
of its newest task that is not dismissed; a task's number must agree with the room's, because a viewer room names no
model; read only while a zone uses it, every 8 s; not in the SVG export). The Revit side has its checking
(`room_m/task_plan.py`: every task checked before any is written, aborts reported first, one question for the
warnings; pure, tested on CPython in `extractor/tests`) and its transport (`post_tasks.py`). The **Tasks** button
is written (`tasks_entry`, below): `apply_run` is the sequence (claim, check, ask once, report aborts before any work,
write and report each task, report any stranded one failed; tested with fakes), `apply_facts` answers the planner from
Revit, `apply_write` writes one task per `TransactionGroup` so a failed task leaves no trace, `apply_geometry` is the
pure arithmetic. **Of the item-placing half (`apply_*`), `update_room` (move and add, below) and a populate task into an empty room have run in Revit** (the populate run, and what it got wrong, under "Applying a task"). The sheet handler has run (below). The `update_room` kind is built on the server, the tasks page and the plug-in (items or
locations only, a dry run unless turned off, made from an assignment, no sheets or tags). **The SERVER compares and the session checks**:
`update_from_assignment` audits the room (`blueprint_audit`) and the task holds only what it found to do, per item (`TaskItem::action`): `add` a `missing` item,
or `move` the element a `moved` verdict names (`element_id`, `unique_id`, `reach_mm` = the audit's near tolerance). Nothing else is acted on without a ledger
(extra, surplus, foreign, retype, kit) and a finding says how many. It is refused for a room the blueprint does not fit, a held nudge, and a room that already
looks like the blueprint. The plug-in (`room_m/apply_update.py`, pure and tested on CPython; written by `apply_write._update`) re-checks each move against the
LIVE element before touching it (still in the room, the same `UniqueId`, within reach of its place), because the server's snapshot may be older than the open
model, and a failed check is a note, never a guess at another element. A dry run does every check and writes nothing. **Run in Revit on House A** (2026-11-29): dry runs, and a real run whose two moved items landed correctly (confirmed 2026-12-05). **An `add` run for real (2026-12-05) put a bedside table 113 m above its level**: position, facing, type and level were right. The height was fixed and **an `add` is confirmed in Revit** (2026-12-05, `9eca18ae`, House A BED 01: two items back in place, facing and room, audit `in_place`). The server
leaves an empty list out of a task, so the page reads a task back with its lists filled in. Plan decisions 21 to 26.

- **A populate or update task's phase is its room's model's, never typed** (`tasks_api::model_phase_of`, `AppState::model_phase`): a phase that disagrees with the project would make the session read and write another phase's content, and an overwrite deletes it. A request that still sends one is accepted and ignored; a model with no phase on the server is a row saying so.
- **Overwrite the room's layout (`overwrite_layout`) is run in Revit (2026-12-14, House A WC 01.11).** Off, a populate task aborts on a room that has content in the phase and changes nothing. On, it deletes the room's FF&E content in the phase (`_clear_room`, no dry run: the delete happens as the task runs), then places the blueprint's items; the push after read 15 of 15 `in_place`.
- **A task item's `x_mm`/`y_mm` is where the family's ORIGIN goes, never the middle of its footprint** (2026-11-29, found when a dry run measured a bed 427 mm from its place where the audit said 1,246). The resolver and the audit work in the MIDDLE of the footprint (what a recipe was captured from); Revit places and moves the ORIGIN, and for a bed or a desk they are a metre apart, so placing the origin on the middle put the item off by that offset (a socket, whose origin is its middle, hid it). `BlueprintItem::origin_mm` (captured: origin minus middle, in the item's own frame, along its facing then to its left) turns the middle into the origin (`task_build::origin_point`); a blueprint captured before it has none, so its items are placed by the middle and the task says `origin_unknown` (push the blueprint again). A MOVE prefers the audited element's own measured offset (`Verdict::origin_mm`) and carries where the server read its origin (`seen_x_mm`, `seen_y_mm`): the session moves it only if it is still within `SEEN_TOLERANCE_MM` of that, which replaces the old distance reach. The session moves the origin and turns about the new origin, so the footprint's middle ends on the item's middle. **A move is confirmed in Revit** (2026-11-29, House A); a NEW item placed by its origin landed exactly in plan (2026-12-05).
- **A task is a record, unlike an assignment.** It holds the resolver's placements, the sheet layouts
  and the findings as they were when it was made, so what Revit writes cannot change underneath it. The
  plugin validates and writes; it never resolves.
- **Placements leave in the target MODEL's own frame, mm.** The resolver answers in the project's plan
  frame, so `task_build` puts each position back through the inverse of that model's placement
  (`ModelToShared::inverse`) and each direction through its linear part. A model with no placement (the
  anchor) is left as it is. Do not hand Revit project-frame coordinates.
- **States and who moves them.** `queued` on creation or resend; `POST .../roomtasks {model_id}` hands a
  session that model's queued tasks in full and marks them `in_progress` (a POST, because asking changes
  them); `POST .../roomtasks/report` records `completed`, `completed_with_warnings`, `failed` or
  `aborted`, and only for a task that is `in_progress`. A person can `dismiss` (any state) or `resend`
  (any but queued, which is also the way out of a session that died holding tasks). Attempts are kept.
- **One live task per kind per room.** A second queued or in-progress task of the same kind for a room is
  refused at creation and at resend: both would be handed out together.
- **Each room of a request stands alone**: a blueprint whose file has gone, a room that has gone, a layout
  that would place nothing, or `create_rls` on a blueprint with no bound sheet is a row saying why.
- **The room is found by its `Number` property** (a room has no number field of its own) and the task
  carries the id as well; absent means the room has none.
- **`create_rls` compares the sheet's stored room summary with the target's** and warns (never refuses)
  when they differ by more than `RLS_ROOM_WARN_DISTANCE`.

## Applying a task: what the button does and leaves out

- **A family not in the model is loaded from `ROOMMATE_FAMILY_LIBRARY`** (a folder of `<family>.rfa`), else it is a
  warning. Items are placed on the room's level with the facing's rotation; (this line is the first version: since 2026-12-05 face based items are placed, and since 2026-12-20 a HOST based family, one that needs a wall or ceiling, is
  reported and not placed: only face based families are supported, whatever their face belongs to). Instance and type parameters are not applied.
- **The first populate run** (2026-12-06, House A WC 01.11, 15 items): 13 placed, each at the original's point and facing, 2 work-plane
  families refused. Only 6 hosts were read back in the room. (a) Seven were put by Revit in the hall, the pantry or no room: the
  washbasin's nested trap came out on the other side of its origin, so that original is taken to be mirrored or flipped, which nothing
  exports; for the others that is unconfirmed. (b) The wall finishes came in at the family's default width (1140 for 1182 and 2002 mm),
  one reading as `moved` by half the difference. Do not run an update on a room in that state: the strays are `missing` to the audit
  and would be added again, and an overwrite would not clear them.
- **After writing, the room of every instance placed or moved is asked** (`apply_write._check_rooms`, words in `room_m/placed_check.py`,
  duHast `get_room_or_space_id`, as the FF&E push asks it); one not in the task's room is a warning with its element id. Run in Revit only with nothing to
  report (2026-12-06): the warning itself has not been seen.
- **A mirrored original is reproduced by mirroring the copy, and nothing else is needed** (measured 2026-12-06, Revit 2026,
  `scripts/probe_mirroring.py`, result in `scripts/fixtures/room-mirroring-probe.json`). In WC 01.11 the 7 originals with
  `Mirrored` set are the 7 the populate run lost; each came back to its room, position, height, flags, nested parts and
  calculation point with `MirrorElements` in place (plane through its point, normal the copy's `BasisY`) and the family X axis
  turned back to the original's. The 6 unmirrored ones were right as placed, and mirroring some of them moved them out. Flips
  do not do it: most of these families cannot flip. The transform's axes do not show a mirror, so only `FamilyInstance.Mirrored`
  can. 54 of 642 FF&E hosts in the model are mirrored. Not tried: a mirrored instance with `HandFlipped` instead of
  `FacingFlipped` (2 in the model), and one flipped both ways without being mirrored (1). **Built since**: the push sends `mirrored`, the blueprint and the
  task item keep it, `apply_write._set_mirrored` mirrors a level-based instance, and the audit reports a difference
  (`blueprints.md`). It needs a new FF&E push and a new blueprint capture; until then it is unknown, and a task says so
  (`mirror_unknown`).
- **The second populate run** (2026-12-06, same room, `WC` revision 3, 7 of 15 items mirrored): 13 placed, 2 work-plane
  refused, none outside the room. The audit of the next push: 9 `in_place`, 4 `moved` (the wall finishes, 21 and 431 mm,
  default width again), 2 `unsupported_host`, none missing or `mirror_differs`. The switch is `in_place` at exactly the 5 mm
  tolerance: its origin is where the task asked and its outline's centre sits 5 mm off the captured one; cause not looked into.
  Instance parameters ticked per family are copied onto each new instance (`apply_write._set_parameters`, through duHast
  `set_parameter_without_transaction_wrapper_by_name`, which reads a length in the project's display units as the export wrote it;
  a Yes/No is set as 1 or 0): run in Revit 2026-12-06 (a width parameter); **a Yes/No run in Revit 2026-12-14** (House A WC 01.11, the FIJO-129.13 cupboard: the blueprint stores the values as the text `0`/`1`, not `Yes`/`No`, so the write goes through duHast's integer setter, `int("1")`; a task asking Right Hinge 1 and Handle 0 gave a new instance with Right checked and Handle unchecked, both opposite to the family's defaults; a formula-driven parameter, Left Hinge, is read only and warns, so do not tick one; the first add-back left Right Hinge at its default with no warning, unexplained and not reproduced in two further runs), see `blueprints.md`.
  A run with warned tasks now ends "completed WITH WARNINGS" (`report.warned`), not "no problems"; that line was seen in Revit 2027-01-02.
- **An item task reports the elements it wrote** (2026-12-07; **run in Revit 2026-12-09**, a populate of House A WC 01.11 reported 15 adds): `apply_write._record` collects `{item_id,
  element_id, unique_id, op}` and `TaskWriter` puts them on the verdict only after the transaction group is assimilated, so a rolled
  back or dry run task reports none. The server keeps them on the attempt and reads its ledger from there (`tasks::ledger`).
- **Work plane based items (face hosted), not built** (looked at 2026-12-06). House A has 106 of 642 hosts: 30 on a ceiling face, 20 roof,
  about 24 another family's face (mixers on a wall finish), 16 stair, 12 floor, 2 level; **none on a wall and none on a reference plane**,
  and no `duHast` function places one in a project (its face based creator uses `FamilyCreate`, family documents only). Decided with the
  owner: a horizontal face at the SAME reduced level as a model level is meant to be on that level, so it is placed on the level's plane and
  no floor or ceiling element is looked for; only a face at another height looks for the element's face. Wall faces were covered by adding a face based family to a wall of WC 01.11 for the probe (House A had no family on one; the ENS mixer
  `HYTP_120` is one since 2026-12-20). `scripts/probe_hosted_faces.py`
  reads every work plane based instance and tries five ways to put a copy on a face, rolled back. **First run** (2026-12-06, Revit 2026,
  `scripts/fixtures/room-hosted-faces-probe.json`, 198 instances, 31 loaded work plane families): `NewFamilyInstance(reference, point,
  direction, symbol)` with the ORIGINAL'S OWN face reproduces a copy exactly (0 mm, X axis dot 1.0, same host, right room) on a face of a
  wall finish family and on a WALL; searching the same wall's geometry for the matching face also reproduced it exactly. Floors: 8 of 12
  are at a level's height to the millimetre and 4 are not (-325, -500, +1300 mm), so the level rule covers two thirds; no ceiling is at a
  level (102). Walls hold 5 instances in this model (3 wall lights, a linear light, a basin mixer). **Not measured**: the drain and the
  diffuser (not in WC 01.11, a populate refused them), so the level plane and floor and ceiling face ways have no trial; the search of a
  wall FINISH's geometry found no face; and the wall side search found nothing because it filtered on the instance's level (fixed).
  **Second run** (same day, 29 hosts: the room's and one per family and host kind): (1) the original's own face and a search of the same
  host's geometry reproduce a copy exactly on ceilings (6 of 6), walls (3 of 3), a wall finish (1 of 3), casework and roofs. (2) **The
  level plane reproduces a floor hosted item exactly** (the drain, an amplifier: host becomes the Level, 0 mm, right room), while a
  search of floor elements for the same item found a face 70 and 85 mm LOWER, which supports the level rule. (3) **A search by nearest
  height alone is wrong**: it put a ceiling item on a floor 2967 mm below, a roof item 3663 mm below, a hatch 1100 mm and a skimmer
  1300 mm below, a floor-underside light on the floor's top face (wrong room); a search must be limited to the host's own kind, the
  face's direction (top or bottom) and a height tolerance, and place nothing where none holds. (4) The nearest WALL side face reproduces
  a wall hosted item exactly (3 of 3); for an item on a wall FINISH it finds the wall 15 mm behind it, which moves it 15 mm and changes
  its host. (5) Of 3 mixers on a finish only 1 found the finish's face again (the others' only face with the right normal is 15 mm from
  the point); not explained. (6) Items hosted on a Level (2) have no face and were not tried on the level plane; a ruled (curved) face
  reproduces with its X axis reversed.
  **Server side built (not yet placed by the plug-in)**: `service::hosted_face` derives, at read time and from what every blueprint with
  hosting already records (WorkPlaneBased, face hosted, host category Ceilings or Floors, and `Elevation from Level`), the face an item
  hangs on; `TaskItem.host_face` carries it. A ceiling item follows an EXACT height (1 mm): the populate task's finding
  `no_ceiling_at_height` names the items the room has no ceiling at the height of (the room's own ceilings, `height_offset`, covering at
  least 5% of the room: House A's grazes are 0.1 to 0.3%, its smallest real one 11%), and `ceiling_unchecked` says the project has no
  ceilings pushed. The plug-in places them (`TaskWriter._place_on_face`, duHast `family_instance_place_on_face`): a ceiling item on a
  ceiling at exactly its height, a floor item on a level's plane when its height is a level's, else on a floor's top face at that
  height, and says why when there is none; heights are above the room's level (`level_z_ft`), the direction is the item's facing.
  **Run in Revit 2026-12-06** (WC 01.11 on House A, populate task, 15 of 15 placed): the floor drain went on the level plane (the
  next FF&E push says host `Levels`, in room 01.11) and the diffuser on the 2700 mm ceiling over the room (host `Ceilings` 2570597), each
  at the task's x and y to the millimetre and its facing. The heights were not read back (the audit does not judge height). **Not
  run**: a ceiling item with no ceiling at its height (the plug-in's refusal and the task's `no_ceiling_at_height` finding), a floor
  item off a level, the audit of these (both still read `unsupported_host`, `face_hosted`). Mirroring a face based item is not done (said).
  **The audit judges them** (`blueprint_audit::supported`): a work plane family on a ceiling's underside, a floor's top or a level's
  plane is judged by plan point like a level based one (a level's plane reads face hosted, which is how a floor item placed on one is
  matched with its original on a floor). On House A's WC the drain went from `unsupported_host` to `in_place`; the diffuser reads
  `no_code` because its TYPE has no `ItemCode`, a modelling matter. Any other face (roof, stairs, another family) is still
  `unsupported_host`; a wall's is judged since 2026-12-20. Height is not judged.
  **A work plane family on a WALL's face** (a shower head; decided with the owner 2026-12-20: face based families are supported, whatever the
  face belongs to, but not another family's face, and wall based or ceiling based host methods are a different thing). **Run in Revit 2026-12-20**: a populate task added the shower mixer `HYTP_120` (blueprint ENS, item 4855672) to ENS 01.04 on a wall face, and the user confirmed the placement exact; the next push read it `in_place`, 0 mm and 0 degrees, paired by ledger.
  Built as `FaceKind::Wall` (host `Walls`, face hosted, a height as for any face), and the plug-in's `wall_face.find_wall_face_into_room`
  takes, of the wall side faces within 100 mm of the item's point, the nearest vertical one that looks into the room
  (`Room.IsPointInRoom` 150 mm in front of it), because the SIDE is not captured; the family's X axis is turned to run along that face
  (`direction_in_plane`). The earlier probe (2026-12-06) had reproduced a wall face exactly with the original's own face. The audit judges
  such an item since 2026-12-20 (`blueprint_audit::supported`, wall added). **Run in Revit 2026-12-23 into another room**: an `update_room` task (not a dry run, blueprint ENS revision 4) into a new room, `Test Room 1.Test`, made 21 items and Revit reported "21 of 21 step(s) done", all `add`, no failures; one item is hosted on a wall (`Basic Wall : L12d - 105mm WALL LINING FC`) and the room has no ceiling, so the ceiling diffuser was left out and the task said so (`no_ceiling_at_height`). The re-pushed FF&E audited, on the live server, 21 `in_place` (all 21 elements, the wall mixer `HYTP_120` and both floor drains `HYDR-002` among them, 0 mm and 0 degrees, `paired_by: ledger`), 1 `no_code` (the diffuser grille) and 1 `unsupported_host`: the layout item `HYTP-007`, hosted on a face of a Generic Models family, which is correctly not judged. The first audit of this run, through the MCP tool, called the three hosted elements `unsupported_host` / `face_hosted`; that was a STALE `mcp` process (started 2026-12-05, before wall and level faces were judged), not a gap in the rule: `supported` accepts a `WorkPlaneBased` item on `Walls`, `Ceilings`, `Floors` or `Levels` faces. The MCP binary is a separate process, so restart it (`/mcp`) after any change to the audit before trusting it.
  **A work plane family on a Level** (a tap, a floor box) is derived as `level` and placed on that level's plane at its height; no
  floor is searched for. Not run in Revit. **What a task does not place**, with the reason, is worked out in one place
  (`hosted_face::unplaced`) and rides on `TaskItem.unplaced` (the plug-in reports the words and places nothing) and on the resolver's
  `Placed.unplaced` (the viewer's Blueprint tool marks them, a checkbox that shows only when a room has any): two level based, line
  based, a family on another family's face, a roof, stairs, any host based family (`OneLevelBasedHosted`: needs a wall or ceiling to host it, `NotPlaced::HostBased`; **not supported, decided 2026-12-22**, so the refusal is the end state and no nearest-wall or nearest-ceiling path is planned; the audit flags it `unsupported_host` and the plug-in refuses it in `_place_item`. House A holds 5 of 641 FF&E items, three ceiling fans, a bulkhead and a generic model. Doors and windows are their own entities and not placed by a task), a ceiling or floor item with no readable height, and no host. A blueprint that recorded no hosting
  is never flagged (cannot be told). On House A only BED 01's ceiling fan is flagged. **Of interest next**: line based families (3 on
  House A; a blueprint stores recipes against edges and a line has two ends, so it needs a design first) and (done 2026-12-20, below) a wall's face. The highlight is in the viewer's tool only, not the blueprints page; it was driven headless 2026-12-06 (BED 01 in 01.06: 38 items
  drawn, none marked until ticked, the fan marked after, its reason in the tooltip). The viewer starts on LEVEL 02, which has no rooms:
  the overlay draws only on the room's storey. **Line based, the plan**: the export already has the curve's two ends
  (`location_curve`) but the server's `Item` keeps only the midpoint; each end can be a `Placement` against the room's edges, as a point
  item is, so the resolver places two points and the plug-in places by curve. Not built; House A's 3 are exterior shade flashings, so
  it wants a test family (a rail) in a room first.
  **Step 1 built (2026-12-06):** the extractor sends `curve {start, end}` (feet, plan; both ends or none) on a line based item and the server's
  `Item.curve` keeps it, beside the midpoint `insertion_point`; nothing reads it yet. Next: capture each end as a `Placement`, resolve two points,
  place by curve in the plug-in (`NewFamilyInstance(Curve, symbol, level, structuralType)`). A snapshot pushed before this has no curve.
  **Steps 1 and 2 built (2026-12-06):** capture lays a line based item along its line (a thin footprint, facing along it, origin at the middle,
  so it is a wall device if thin) and writes `BlueprintItem.line {start, end}`, each a `Placement` with no extent; `placement` stays the middle.
  The resolver puts each end by its own recipe and carries it by what moved the item from its own recipe (a follower, a nudge, a turn), and
  `Placed.ends` carries the two points. The viewer's ghost already draws the thin box along the line. Not built: `TaskItem` carrying the ends
  and the plug-in placing by curve, which needs a rail in a room in Revit; `LineBased` is still refused until then. Not run against a real line item.
  **The line's height and face (2026-12-07).** A line on a floor's face (House A's test family in WC 01.11) has no `Elevation from Level` and
  level id -1, so the extractor sends `curve.height_mm`: the curve's z above its ROOM's `Level.ProjectElevation` (None for a sloping line or no
  room). It is captured on `LineEnds::height_mm` and `hosted_face::line_host_face_of` gives the line the same face rule as a point item: a floor
  face at a level's height is that level's plane (decided by the user). Not run in Revit. A server or extension older than this drops the
  curve silently: the first two test pushes had none, for one reason each.
  **Placement by line built (2026-12-07):** `TaskItem.line` carries the two ends in the model's frame; a `CurveBased` item on a floor,
  ceiling or level with a height is no longer `unplaced`, and `apply_write._place_line` finds the face as `_place_on_face` does and calls
  `NewFamilyInstance(reference, Line, symbol)` (in the plug-in, not duHast). Populate only: an update task and the audit do not handle a
  line (no point location). A line is not mirrored. The ends scale by their own recipes, so a line stretches with the room. **Not run in
  Revit.** The 2026-12-07 push of House A had both ends and capture took the line (196 mm, matching its `Length`).
  **First run (2026-12-07): 15 of 16, the line refused** on the level's plane: `NewFamilyInstance(level.GetPlaneReference(), line, symbol)`
  raised "does not coincide with the input face", though that reference takes a point item. `scripts/probe_line_placement.py` tries the
  candidate calls (rolled back); the plug-in is to be changed to whichever it shows works.
  **Probe result** (`scripts/fixtures/room-line-placement-probe.json`): the level's plane and a sketch plane on the level are both refused with
  the line at the plane's own height; `NewFamilyInstance(curve, symbol, level, NonStructural)` makes it with `Work Plane = Level : LEVEL 01`
  and exact ends, and the floor top face works too. `_place_line` now uses the curve and level call on a level.
  **Run in Revit (2026-12-07): 16 of 16 into WC 01.11**, and the re-pushed line's ends are the task's to under 0.1 mm, the same length and
  facing as the original, `Work Plane = Level : LEVEL 01`. A line made this way reports `face_hosted: false` with host Levels, which
  `face_kind` reads as a level either way. Not run: a line off a level (floor or ceiling face through the task), into another room.
  **Audit and update (built 2026-12-07, not run in Revit).** The audit judges a `CurveBased` item on a floor, ceiling or level, pairs by the
  middle and judges in place by the WORSE END (`Layout::ends`, `Element::ends`), so a line of the wrong length is `moved`. An update adds a
  missing line as a populate does and moves one by setting `Location.Curve` (same element, its own height); `live_items` gives a line its
  ends and middle. `assemble_items` now places `Item.curve` into the project frame: it did not, so a line in a model with a frame offset
  was captured in the wrong place. A line with no type code is `no_code` like any item.
  **A face item's height is measured, not read (2026-12-07).** A family placed on a face through the API reads `Elevation from Level` 0.0
  while standing at the face's height (the hosted faces probe showed it: copies at the original's z with 0.0 where it read 2720), so a
  blueprint captured from a task's own copy put the House A grille on no ceiling. The extractor sends `height_mm` (the item's point above its
  room's level) for face and line based items; it wins over the property, which stays the fallback for older captures. Anything else that
  reads `Elevation from Level` of a task placed face item still sees 0.0.
  **Run in Revit (2026-12-07):** the task placed grille pushed `height_mm` 2700 with the parameter still 0.0, and blueprint revision 6
  carries it. Testing stopped there by decision. **Never run in Revit:** an update task moving or adding a line (a dry run was queued, not
  run), a line on a floor or ceiling face off a level, and a line into a room other than its own. House A's WC revision 6 was captured with
  the line still moved (280 mm), not as first drawn (196 mm).
  **Why a face copy read 0, and the fix (2026-12-07).** `scripts/probe_face_elevation.py`: all 15 hand placed grilles have `Level` and
  `Schedule Level`, every API made one had neither. Setting `Schedule Level` (writable) after `NewFamilyInstance(reference, point,
  direction, symbol)` gives `Elevation from Level` 2700 and `Level` LEVEL 01, same point and face. Not it: setting the elevation (read only),
  a nudge, a copy; the host element overloads put it at z 0, unhosted and upside down. `apply_write._set_schedule_level` does it for
  `WorkPlaneBased` and `CurveBased` with the room's level, through duHast's `set_schedule_level_without_transaction_wrapper` (PR #141,
  `extractor/duhast.lock` at `83be0b93`). **Run through a task (2026-12-13, House A WC 01.11, a ceiling grille put back by an update):** the pushed element had `Schedule Level` LEVEL 01, `Elevation from Level` 2700.0 and its room straight away, before any save or reopen. Floor, level and line cases still not measured. The
  measured `height_mm` stays: copies made before this still read 0.
  The MCP server is its own process: one started before this change drops `host_face` when it reads a task, so `get_task` through it
  does not show the field the stored task has. Walls are not derived: a side cannot be read from the category, and capture would have to record the normal.
- **Sheets, viewports and tags are not made by this button.** A `create_rls` task goes to the sheet handler of the Tasks button
  (below), which numbers, names and sizes everything from the model's RLS settings and the task's `rls` plan. A populate task
  that still asks for sheets (`create_rls` on it) is warned about (`task_plan.SHEETS_ELSEWHERE`) and places its items only. The
  earlier sheet-making code in this module (number template, title block by size token, learned tag rules placed from the
  model) was removed with the settings window, because two sheet makers disagreed on every rule.

## Create-RLS: what the task says beyond "copy this sheet"

A `create_rls` task carries `rls` (`service::rls_plan`, built in `task_build::rls_from_sheet`): the `sheet_size` asked for
(`a0`..`a3`, absent = the template's) and, per elevation marker, where it and each of its views go **in this room**, in the
target model's frame, mm. The Tasks button's sheet handler reads it (`room_m/rls_task.py`, below).

- **Transfer is by the walls, and the wall is chosen by DIRECTION** (`elevation_facing::wall_of`, 2026-11-07): the wall the view looks at most
  squarely, in front of its line and across its width, the overlap breaking a tie between parallel walls. The depth never decides it: a far clip
  dragged to about the wall stopped 28.5 mm short on House A's WC 00.03 and the footprint rule (`faces`, still what `/elevations` lists) found
  no wall. Template and target are read at the COARSE outline, the wall each elevation is of is mapped by the cyclic shift that fits the shapes (`rls_turn::wall_pairing`: no reflection, a tie of shape to the smaller turn), and then the marker
  keeps its fraction along the wall and its distance from it, each view's line ends and direction keep their offsets from the
  marker in the frame of the wall that view faces, and the **depth keeps its length** (a view shows a stretch of wall, not a
  share of the room). `depth_to_wall_mm` is how far the faced wall is, for a person who wants "to the room boundary".
- **A marker's position is read from its view pointers, not from `Location`.** Revit gives an `ElevationMarker` no point: its `Location` is the bare `Location` class and it has no bounding box outside a plan view, so `marker_location` was always null. duHast (`elevation.get_marker_centre_from_pointers`) takes each view's pointer (a dependent element of category `OST_Viewers`, which Revit names "Views"; the one with the largest id below the view's), its bounding box in a plan view, and fits the lines through those centres along the view directions: the circle's centre, measured in Revit. The elevation lines' own middles are NOT the marker (a line can be cropped off-centre: 280 mm out on the Rumpus sheet). A marker with one view answers none. **A sheet exported without it** (an old push, or a one-view marker) falls back on the server (`rls_plan::marker_from_view_axes`): where the views' axes cross through the middles of their lines, which is approximate, and for one view the middle of that line.
- **A marker is placed once, from its lowest-numbered view**, so its views share one point; placing it from each view's own
  wall would give four different markers in a room that scaled unevenly.
- **Populate and update tasks are made on the blueprints page, in "Update / populate assigned rooms"** (2026-12-23: `blueprints/Impact.tsx`; a short-lived separate "Populate / update rooms" button was folded into it the same day, because populating is a form of updating). The ticked rooms are re-pinned to the viewed revision, then "What to do" decides the task: update (mode, dry run, as before) or populate (overwrite layout, create sheets, overwrite sheets), posted to `POST /projects/{id}/tasks`. The Tasks page has no make panel: it lists, reads, resends, dismisses and lays out sheet viewports. Driven headless on a copied store (a populate queued for Test Room; a room with a task already queued was refused with its reason). Room layout sheet tasks are made in the viewer's RLS tool.
- **A person can move a viewport on a queued task's sheet** (`POST .../tasks/{id}/viewports`, `tasks::move_viewports`, the tasks page's drag): a
  create-RLS task keeps `rls.viewport_moves`, the TEMPLATE viewport's id and its centre in paper mm from the bottom left, y up (a set's own frame), which
  REPLACES the list (`[]` puts every viewport back); a set task's views are edited in place (`set_moves`: sheet and view index), since the layout IS the
  task. Queued only (409 otherwise). A move changes where a viewport goes and never its size. The plug-in asks each item for `centre_mm` (`rls_task._moves`,
  `RlsWriter._place_on`; the schedule's is turned back into the upper left corner from the template box's size). The page's preview is the same
  arithmetic (`sheetPreviews.ts`), and a viewport past the paper marks the task with a warning (`sheetStatus`, judged in the page from each queued sheet
  task, never stored). The preview sizes the plan, elevations and 3D views for the room (`fitToRoom`); a schedule keeps the template's size. **A moved viewport
  was run in Revit 2027-01-02; the drag is not driven in a browser.**
- **A person can aim a queued task's 3D views on the plan** (`POST .../tasks/{id}/cameras`, `task_build::aim_three_ds`, `tasks::replace_three_ds`): the body
  is EVERY heading the task keeps, `{cameras: [{index, direction: [x, y]}]}` (index from 1, a plan heading in the target model's frame; `[]` puts every view back
  to the template's). The server stores `direction` on the `rls.three_ds` entry and works the camera, the walls to hide and the items to see through out AGAIN
  (`rls_three_d::three_ds` takes the aims), from the room's outline the task keeps (`rls.room_outline`, with `rls.doors`: the footprints of the doors that open
  onto or out of the room, read once per request by `RlsReads::doors`; a task made before them cannot be aimed, 400). The template's PITCH is kept and the
  view turned about the vertical; the plug-in does the same (`apply_geometry.aim_xy`, in `rls_task` after the plan's turn: forward and up). The page draws the
  room, its doors and each camera as an arrow with a grip at each end (`SheetPreview`'s `room` and `onAim`; either grip sets the heading, the arrow is then
  drawn from what the camera looks at, a fixed length back), sizes the 3D viewport for the new heading, and zooms (buttons, or Ctrl/Cmd with the wheel; drag
  the paper to pan). A server's 3D index is 1-BASED: the preview once matched cameras from 0 and drew none. **A turned camera was run in Revit 2027-01-02; the grips
  are not driven in a browser.**
- **Different coarse edge counts are placed by SIDE of the room** (`rls_plan::by_side`), with a finding asking a person to check them. Both rooms
  are taken as the rectangle round them (the target's turned as its plan is), each template view goes to the side it looks at, its marker keeps its
  share of the two sides (moved inside the room when the rectangle's corner is not the room), it spans the side plus the template's overhang and
  looks 100 mm past it. The room gets the template's number of views, so a recessed wall has none of its own, and in an irregular room a line can
  cross a notch. Measured on House A: 18 room and template pairs that had no elevations got them; some lines were only 33 to 56% inside the room.
  Whether wide elevations overlap on the sheet was not checked.
- `POST /projects/{id}/tasks/rls-preview` is the same read for one room and stores nothing, so a preview is the task. A request
  may override a view's depth (`depths`: `depth_mm`, or `to_wall`).
- **Tags are a PROTOTYPE** (`service::rls_tags`, `rls.tags` in the task and in the preview). Every item attributed to the room
  (a nested component only when the library has a rule for its type code, below) is looked up in the library's tag rules by its type code for the plan viewport type (the rule bound to the
  blueprint item it stands for first, else the generic one) and tagged in the plan at the rule's
  offset (paper mm x the view scale, turned with the item). What no rule tags is **offered, per view** (`candidates`) and overall
  (`items_without_tags`, with the views that show it and why no rule did); a person answers per item in `tags.choices`: `tag` it in a
  named view (a default head beside it, a rectangle round its footprint, the text of `tags.tag_property`: `$id`, `$type_name`,
  `$family_name` or a property name, a setting of its own and not the viewer's FF&E tag) or `dismiss` it. **Elevations have rules of their own** (2026-11-02): a tag read in an elevation is measured along the view's right and up (paper mm, `tag_rules::to_view_offset`; the observation
carries the view's `view_direction`, and an elevation without it gives no sample) and the rule is keyed by `view_side`, the item seen `front` on (its plan facing within about 25 degrees
of parallel to the view direction, `FRONT_ON` = 0.9) or from the `side` (anything else), besides the viewport type `elevation`. `view_side` is left out of a rule's id while empty, so
plan rules keep theirs. The server (`rls_tags`) finds the rule for the way each item is seen in each elevation and sends `view_offset_mm` (model mm, right then up, from the item's point);
the plug-in adds it to the item's own point along the NEW view's `RightDirection`/`UpDirection` (`apply_geometry.elevation_head_ft`, `rls_write._elevation_tags`), because the item's height is
Revit's to read. **Measured from the item's bounding-box CENTRE, not its insertion point** (2026-11-07): the extractor sends each tagged item's `centre` (`sheet_tags.attach_centres`, `tag_codes.centre_reader`), an elevation sample from it is `from_centre`, and so is a rule and the task's tag, which the plug-in adds to the middle of the item's box (`apply_geometry.elevation_reference_ft`). A family that lifts itself by a parameter keeps one insertion point at the level for every height: House A's WC has three towel rails at 900, 1200 and 1500 mm on one point, and the pooled rule stacked all three tags. Old samples are from the point and cannot be converted, so `reduce` uses only the centred samples when there are any; a rule stays from the point until its sheets are pushed again. A plan sample keeps the point (its offsets turn with the facing). The rule's leader (elbow and end, the same offsets) and its orientation (`Horizontal`/`Vertical`, which is how an elevation tag turns; an arbitrary angle is not settable) are applied too. An item an elevation shows and no rule covers stays a candidate, and `items_without_tags` says which: no elevation tag for the
type code, or one for an item seen the other way. A chosen tag there is still placed along the line only. The tag export carries z (read in duHast `to_data_tag`: `TagHeadPosition` and the element's `Location.Point`, both 3D in mm), for **floor plan and elevation views only**
(`view_ports_to_data` calls `get_tags_in_view` for those two; a section or 3D view's tags are not exported). **Run in Revit 2027-01-02**: every elevation tag checked sat at its rule's offset from the item's box centre. **A nested component is tagged only when the library has a rule for its type code** (2026-11-07, `rls_tags::plan_tags`, `RoomItem::nested`): the task reads the room's items with `ItemScope::with_components`, whatever `[ffe] nested_components` says, because a person may tag a part (House A's WC: the shower rail `HYTP-100` nested in the shower), and that tag is the evidence the part is worth tagging; a part nobody tagged (a handle) is left out entirely, never a candidate nor listed untagged. Tagging a nested element from the plug-in **works in Revit** (2026-11-08). Computing it reads the project's FF&E (seconds on a large real project), so a request
  without `with_tags` skips it. **A create request reads the rooms and FF&E ONCE for all its rooms** (`service::rls_reads`, 2026-11-13): each
  room used to read the rooms about six times and the FF&E twice; measured on a large real project, 200 rooms went from 215 s to 2.4 s with every
  task identical. A new per-room read in `rls_from_sheet_with` goes through `RlsReads`, or that comes back. The tasks page does not show it yet; the plug-in places the plan and elevation tags from it (`rls_task._plan_tags`,
  `_elevation_tags`).

## The RLS creation script: settings, task, duHast

**One Tasks button runs every kind of task** (`tasks_entry`). A window (`room_m/tasks_window.py`, rules in `tasks_form.py`, `tasks.xaml`) lists the open model's QUEUED tasks (read without claiming,
`post_tasks.list_queued`) with a check box each, filterable by room or name, kind (create RLS vs other) and level (worked out from the open model's rooms: a task carries none); it works on the open model only, never a link. Only the ticked tasks are claimed (`task_ids` on the claim), in one request (`task_dispatch.claim_kinds`), and handed each
kind to its handler through `task_dispatch.HANDLER_OF`: populate and update tasks place the items (`_apply_group`, `apply_write`), then
`create_rls` tasks make the sheets (`_rls_group`, below). **A new kind of task is a line in that table and a function, not another button.**
A kind nobody handles, a handler that raises and any task never reached are reported failed (`_free_tasks`), so the server never holds a
claimed task `in_progress` for a run that ended. That claim-dispatch-free sequence is `room_m/task_session.py` (pure, tested), shared with
**`room_mate.tasks_unattended(doc, project_id, proceed_with_warnings, say, model_id)`**, the same run for a batch flow (Revit Batch Processor): every queued
task of `model_id` (default `room_m.model_name.model_id(doc)`; a batch run's detached or renamed copy has another name) is claimed, nobody is asked (`task_session.Unattended`: warned tasks abort unless told to proceed, RLS settings that need
attention abort the create-RLS tasks and are never edited), the server address is read from `doc` for the run, and saving is the caller's.
The handlers take a prompts object (`_Asking` for the button), never `forms`. **Run in Revit 2027-01-02.** **A run with a failed or aborted task is not clean** (`task_session.not_done`): each is said as a [FAILED] line and the Result goes red,
unattended too. **A push the plug-in never sent is not an unreachable server**: both have no status, so a refusal and `ServerNotSet` carry
`report.NotSent` text and `server_failure` says the reason. **Every step is logged** (`room_m/task_log.py`: `RoomMate\RoomMate.log` in the application data,
written line by line so the last one says where a run that died silently stopped; one open-append-close per line with no `logging` module or duHast logger (both left a run's log empty on a machine; it says why when it cannot start); it never raises, and does nothing until `tasks_entry` starts it). The sheet handler (`room_m/rls_task.py`
plans, `room_m/rls_write.py` writes) makes room layout sheets from `create_rls` tasks, **and has run in Revit end to end (2026-11-01)**; the item-placing handler (`apply_write`) has not. Order: the model's RLS settings first (extensible
storage, `rls` key; missing or incomplete ones open the settings window, still incomplete = stop), then the claim, then the WHOLE list is
checked before anything is made, then one transaction group per task (`duHast...in_transaction_group`), reported as it finishes.

- **RoomMate decides, Revit applies.** The task carries the size and where each elevation marker and its views go (`rls`); the settings
  supply the title block per size, the view types, the base schedule, the tags, the sheet number and name templates and a view name template per kind of view
  (`{Room Parameter}` tokens, filled from the room). Abort (nothing written, reported): sheet exists, a view name is taken, no title block
  for the size, a view type or the base schedule not in the model, a template the room cannot fill, room/phase missing, settings
  incomplete. Warn (written, "completed with warnings"): no room tag, no independent tag, elevations the server could not place. A writer's note of what was DONE ("sheet made", "N tag(s) placed", walls hidden, items made transparent) is a `task_plan.Info`: sent, but no warning (2026-11-08; before, every sheet made said so and every task reported warnings). Any other note is one: a tag or an elevation not placed, a crop box off.
- **The phase is the room's own, never typed.** A `create_rls` task carries `ROOM_OWN_PHASE` as its phase (a label); the planner aborts if the room has
  none (`PHASE_MISSING`) and `rls_write` makes every view in `get_room_phase(doc, room)`. The request's `phase` is accepted and ignored.
- **A viewport's size and centre EXCLUDE its title** (Revit: `GetBoxOutline`/`GetBoxCenter` leave the label out; `GetLabelOutline` is separate and read-only). So the exported
  `bounding_box` and `centre_point` are the view's box alone. The title is exported as `label_offset` (from the box's bottom left corner to the left end of the title line, mm)
  and `label_line_length` (mm), and a new viewport gets both from its template viewport (`Viewport.LabelOffset`/`LabelLineLength`, after its type). A sheet exported before
  that carries neither and the viewport keeps Revit's default title place. The sheet preview does not draw the title.
  **A viewport is placed by its box centre**: duHast's `create_viewport` calls `SetBoxCenter` after `Viewport.Create`, because Autodesk documents Create's point only as "a location" (a plan view came out left of the original sheet's when it was passed the exported centre alone).
- **A 3D view's section box height follows the template's, above the room's level** (`room_m/section_box.py`). duHast exports the box (`section_box_active`, `section_box_min`/`max`, mm,
  the model's own frame, the extent of its corners with the box transform applied). When the extractor reads a sheet it turns the box's z range into heights ABOVE THE LEVEL of the
  room the sheet was made for (`section_z_above_floor_mm`, on the 3D view: the first ticked room on the Sheets button, the blueprint's room on the Blueprint button), the level's z being
  the room's own (`utils.rooms.level_z_ft`), never `Level.Elevation`. A new 3D view's box then runs those heights above THIS room's level; its x and y stay the room's bounding box plus
  `SECTION_MARGIN_MM` (x and y are the plan crop's when the task carries `plan_crop`). A sheet with no room, or exported before, gets the room's box plus the margin all round, as before. **Run in Revit 2027-01-02**: the new boxes' heights matched their templates on three rooms.
- **A new 3D view hides the room's own walls that stand between its camera and the middle of the room** (`room_m/view_walls.py`, `rls_write._hide_walls_in_the_way`).
  The camera is where duHast's `view_3d_create` puts it (back along the view direction from the section box's centre); a wall is in the way when the line from it to the
  room's bounding-box centre, **in plan**, crosses one of the room's boundary pieces whose element is a wall (`Room.GetBoundarySegments`). Heights are ignored on purpose (a wall the
  line of sight passes over goes too). **Every wall of the room's outer loop that faces the camera goes too** (`view_walls.walls_to_hide`, 2026-11-07): from a corner
  the line crosses one wall and the other still stands across the view, so a wall whose outside the camera is on (by about 3 degrees) is hidden; a column's walls only when crossed, a view looking straight down hides nothing, and a failure is a note: the view is made either way. The walls are hidden with
  `View.HideElements`, in that view only. **The server decides which walls go and what is seen through** (2026-11-08, `service::rls_three_d`, `rls.three_ds` by the
  template's 3D viewport order): it works out the camera as the plug-in makes it (the template's direction, back from the plan crop's centre)
  and runs the same rule on the room's outline, so a task names EDGES, never wall ids (the server's outline names none); the plug-in hides every
  straight wall in the section box with a FACE within `HIDE_BAND_MM` (200) of an edge and parallel to it (`view_walls.walls_along`: the face, because
  a thick wall's centre line is past the band; parallel with an overlap, so the side wall meeting it at the corner stays), and sets the items
  within 600 mm of a hidden edge (`see_through`) to 70% surface transparency (`SEE_THROUGH`) in that view. A task without `three_ds` falls back on
  the plug-in's own rule from Revit's boundary and sees through nothing. Only the outer loop is judged on the server, so a column's walls stay.
  The library preview draws each 3D view's camera on the plan as an arrow (`cameraArrows`). **Run in Revit** (2026-11-08).
- **The annotation crop is exported and applied** (plan and elevation views): `annotation_crop_active` and `annotation_crop_offsets` (`left`/`right`/`top`/`bottom` from the
  view crop, **mm on paper**, because Revit keeps them in view units so they hold at any scale) ride each view of the sheet export (duHast `view_ports_to_data._get_annotation_crop`, via
  the parameter `VIEWER_ANNOTATION_CROP_ACTIVE` and `ViewCropRegionShapeManager`). A new plan or elevation view gets the same after its own crop is final
  (`rls_write._annotation_crop`, duHast `annotation_crop.set_annotation_crop_without_transaction_wrapper`). A template exported before carries neither and the view keeps Revit's
  default. The annotation crop cannot be smaller than the view crop (least offset 1/8 inch on paper). The preview does not draw it. **Run in Revit 2027-01-02**: new views had their templates' offsets.
- **The viewport type is a setting** (`viewport_type`, "Viewport type": the model's viewport element types, e.g. "Title w Line"), optional, applied to the plan, elevation and 3D
  viewports (the schedule is a different kind of sheet item); not set means Revit's default type. **A viewport type has no category** (a collector by category finds none, measured in Revit): they are listed by asking existing viewports for their valid types (`rls_settings.viewport_types`: the union over the first viewport of each kind of view, since what is offered can depend on the view), so a model with no viewport at all lists none. A chosen one the model lacks aborts a task and is flagged by `validate`.
- **`Level.Elevation` is a SHARED coordinate, not the model's own** (confirmed in Revit on the Rumpus model: `Elevation` 110250 mm, `ProjectElevation` 450 mm, the shared elevation
  at the internal origin 109800 mm). Views, crop boxes (origin z 0, so a crop's y is a height in the model) and geometry are in the internal frame: the room's floor and the template
  elevations' crops are at 450 mm. An elevation bottom built from `level.Elevation` came out 109.8 m too high. `rls_write` therefore takes the level's z from the room
  (`_level_z_of`: its bounding box bottom minus its Base Offset, which is the internal frame whatever the survey point) for every z it writes; `Level.ProjectElevation` is the
  documented alternative ("relative to project origin"), not used because that origin is not defined as the internal one. `apply_write` (item placement) passes
  a level-based instance z 0, because Revit reads it as an offset FROM the level (`apply_geometry.placement_z_ft`; `level.Elevation`
  there put a table 113 m up), and passes a wall-hosted one the room's `level_z_ft`. **Its height is then set from the item's own
  `Offset from Host` / `Elevation from Level`** (read as mm), on whichever of the two the new instance has and may write (they differ
  by family: of 514 House A blueprint items 459 record both, 53 only the elevation, 2 neither; 57 are off their level), with a warning
  where it ends up elsewhere. A blueprint records no height of its own and the audit judges none. **Run in Revit** (2026-12-05) for a
  table set to 300 through `Offset from Host` and a chair at 0 with only `Elevation from Level`; **a non-zero height on a family with only
  the elevation, **; the wall-hosted path no longer exists. The level elevation duHast puts in the rooms export has not been checked against this.
- **An elevation's crop box is bottom-aligned with THIS room's floor** (the room's level elevation plus its Base Offset, `ROOM_LOWER_OFFSET`),
  **unless the task says to ignore the offset** (`ignore_base_offset`, then the level; `apply_geometry.elevation_bottom_ft`). A person chooses
  per room when the task is made: the viewer's RLS tool flags every picked room with a "Base Offset" and honours it unless told otherwise, and
  every such task carries a `room_base_offset` finding saying which was done. Neither is guessed: a real model has 97 rooms at -300 (a habit)
  and others at -1200 that may be real floors, and its top is that plus the template
  view's crop height. The writer reads the crop box back and says in the notes when the bottom or the height is not what was asked. A new 3D view's crop box is fitted tightly
  round the section box as the camera sees it (the extent of its eight corners on the view's right and up axes).
- **The 3D view type is a setting** (`three_d_view_type`, "3D view type" in the settings window). It is not part of "complete settings" (a project with no 3D views never needs one), but a task whose template has a 3D viewport aborts if none is chosen or the model lacks it.
- **A template's 3D viewport gives a NEW 3D view** (`rls_task._three_ds`, `rls_write._three_ds`, duHast `view_3d_create`): named `<view name> 3D`, looking
  along the template view's `forward_direction`/`up_direction` at THIS room, cut to the room's bounding box plus `SECTION_MARGIN_MM` (600 mm) on every
  side, in the room's phase, and its viewport goes where the template's was. **The template's eye is not copied** (the export reads zero for a default
  3D view, and a height measured in another room is wrong in this one): the camera sits back along the direction, so the pitch above the room is the
  template's. A 3D viewport with no usable direction is a warning. The view has Crop View on and is made with the chosen 3D view type. **Run in Revit.**
- **Detail numbers** (`room_m/detail_numbers.py`, settings `elevation_/plan_/three_d_detail_numbering`, `numeric` or `alphabetic`, default numeric):
  kinds with the same style share one run, numbered elevations, then the plan, then 3D; a kind with its own style starts again at 1 or A. Revit
  numbers a new viewport itself and allows each number once per sheet, so after every viewport exists the writer parks them all on
  `place holder n` and only then sets the real numbers (`rls_write._number_details`). **Run in Revit** as part of the first RLS.
- **Each kind of view has its own view name logic** (`view_name_plan` / `_elevation` / `_three_d` / `_schedule`, `rls_settings.VIEW_NAMES`, 2026-11-08), in that kind's group of the window: fixed text, `{Room Parameter}` and `{Seq_Counter}` (the view's place among its kind, elevations marker by marker, as for the titles). The elevation one must name `{Seq_Counter}` (`validate`), two kinds with the same logic are an error there (a warning for the 3D one and a set's own, which not every sheet reads),, the 3D one is asked for only by a template with a 3D viewport, and two views of one sheet given one name abort (`VIEW_EXISTS`). **A model saved with the old single `view_name`** reads it per kind with the old endings (`with_view_names`: ` PLAN`, ` ELEV {Seq_Counter}`, ` 3D`, ` SCHEDULE`; an elevation was ` ELEV m-n` before) until the window saves it per kind, which drops `view_name`. The viewport type stays one setting for every kind. The schedule's FIRST filter is set to the room number. **Not run in Revit.**
- **Each view's Title on Sheet comes from a template per kind** (`title_on_sheet_plan` / `_elevation` / `_three_d` / `_schedule`, in the model's `rls` settings, a "Title on sheet" section of the window): fixed text, `{Room Parameter}` and `{Seq_Counter}`, the viewport's place among the viewports of its kind on the sheet from 1 (elevations in the order they are named, marker by marker; the plan and the schedule are 1). `rls_task._title_renderer` fills it (a room parameter the room lacks aborts, as the naming logic does), `rls_write._title_on_sheet` writes it to `BuiltInParameter.VIEW_DESCRIPTION` (the API's `ParameterTypeId.ViewDescription`, "Title on Sheet") before the viewport is placed. Optional: empty keeps Revit's title (the view name); a view without the parameter or one that refuses it is a note, never an abort. `{Seq_Counter}` means nothing in the sheet number and name, and `validate` flags it there. Plug-in only; the server knows nothing of it. **Run in Revit** (2026-11-08); whether the schedule's was among those checked is not recorded.
  The plan view type is assumed to carry its view template; none is applied. Free-text sheet content, a number of sheets other than one per
  task, FF&E placement and the rectangle round a chosen item are **not done** (elevation tags are: `rls_write._elevation_tags`, from `rls.tags`).
- **A plan view's crop keeps the template crop's offset from its room's bounding box on each side** (`rls_plan::plan_crop`, `rls.plan_crop`,
  2026-11-07): left, right, bottom, top, in mm, from the template room's box to this room's, so the room a sheet was made from gets its own crop back
  exactly (centring a crop of the template's size, never smaller than the room plus 600 mm, made it larger than the original). The first floor plan
  viewport is read, the one `rls_task` makes the plan from. Both boxes are axis-aligned in their model's frame, which is the crop's own frame only
  while the crop is not rotated (duHast exports its Min and Max, not its transform). A task without it crops round the room as before. **A new 3D view's section box takes the same footprint** in plan (its heights still follow the template's, below), so the plan and the 3D frame the same piece of the model. **Run in Revit** (2026-11-08).
- **A room at an angle to its template gets a TURNED plan** (`rls_turn`, `rls.plan_crop.turn`, 2026-11-12): `angle_deg` (counter-clockwise, the view's
  right direction from the model's x axis) and `by`. **The template's walls choose the turn, not the room's angle**: each wall is paired with this
  room's (`wall_pairing`) and the turn is the pairs' mean difference in direction over the whole circle, because the room's angle names only the turn
  within 45 degrees and at 45 rounding picked it (measured: -45 by the angle rule, +45 by the longest wall, a quarter turn apart). **A tie of shape goes
  to the smaller turn** (a rectangle fits two ways a half turn apart; `best_shift` alone turned one at 30 degrees by -150, upside down), and the
  elevations and a bound room tag are paired by the SAME `wall_pairing`, so plan, elevations and tag agree on which wall is which. A different coarse
  edge count is squared up by the smallest turn (`by: room_angle`). Under `MIN_TURN_DEG` there is no turn, so square rooms are unchanged. The crop is
  measured in the turned view's axes, and with a turn `min`/`max` are its corners BEFORE the turn (centre and size), so a plug-in that ignores `turn`
  still crops the right size in the right place. The 3D views turn with it: the section box by the angle about its centre and the template's direction
  by the same angle, and `rls_three_d` stands the eye where that camera is. **How Revit turns a plan, measured** (the rotated room probe, Revit 2026):
  a plan IGNORES a turned `CropBox.Transform`; the element that draws the crop is the view's id + 2, carries the view's name and has **no category**
  (so every `OST_Viewers` lookup finds nothing), and rotating it about the crop's centre turns the view (duHast `views_crop.rotate_view_crop`); a 3D
  section box keeps a turned Transform. Rooms at 30 and -45 degrees came out square on the sheet. **The template's own plan is taken to be unturned**
  (duHast exports no crop transform). **The plug-in** (`rls_task._plan_crop` reads `turn_deg`): `rls_write._turn_plan` crops round the
  centre as before and then turns the view (a failure is a note, the crop stays right but unturned); each 3D view gets the turned direction
  and up (`apply_geometry.turn_xy`, in the planner) and `rotation` for its section box, and its wall search covers the turned box
  (`turned_extent`); a room tag placed by the plan-axes fallback offset turns that offset with the view. A task with no turn passes
  duHast nothing new. **The turn has been run in Revit from a task** (House A, 2027-01-01: a single room and a set, -31 degrees).
- **A turn's EXACT angle is read off the walls, never an average or the simplified outline** (2026-12-02, `rls_turn::judge`; it supersedes
  "the pairs' mean difference" above): each room's main direction is the wall direction (modulo a quarter turn, fine segments grouped within
  0.5 degrees) with the most length, counting from a quarter of the boundary. The paired coarse walls still say which quarter and roughly how
  far; the main directions' difference nearest that is the turn, the target's directions tried longest first and accepted within 10 degrees
  (`AGREE_DEG`), else the coarse turn with a `plan_turn_uncertain` finding. A set pools its rooms' walls; a set's elevations are squared to
  each room's main direction (`room_angle`). Measured on 2,882 rooms: 16 have two directions of about equal length, none has none, and
  between same-named rooms the coarse turn is needed in 0.4% of pairs (before, 28% left the main walls more than 0.05 degrees apart). Single-room
  elevations still follow coarse edges.
- **A room square to the grid is never turned** (2026-12-02, `rls_turn::is_square`: its main wall direction is a multiple of a quarter turn in
  its model's frame, within 1 degree, `SQUARE_TOLERANCE_DEG`: walls drawn a little off), whatever its template's angle or which quarter it is drawn in; a set likewise, by its rooms' walls
  together. Only a room off the grid is turned. A set reads its template's outline as every transfer does (`template_ring`: stored on the sheet first, so a Sheets-button sheet frames a set too). Its walls are then paired by the way they FACE (`wall_pairing` with `target_square`), not by
  shape, so the elevations and a bound room tag agree with the unturned plan; a portrait template on a landscape room therefore pairs a short
  template wall with a long one.
- **A SET of adjacent rooms (multi-room RLS) is previewed on the server, laid out in the viewer and made by the plug-in** (`service::rls_set`,
  `POST .../tasks/rls-set-preview`, 2026-11-13; the plan is the "Road map plan" tab of the blueprints plan). The rooms must be ONE group by the
  server's own adjacency (`service::adjacency`: a shared wall, same level, the default wall tolerance) in one model; otherwise a finding names the
  groups and there are no views. **The set is matched to library sheets as ONE room**: the smallest rectangle round the convex hull of all its
  rooms' points, their summed area and items, which is how the extractor measures a sheet covering several rooms (`room_figures`), so
  `sheet_suggest::Context::rank_sheets` ranks it with no new rule. The chosen sheet gives the scales and the plan's framing
  (`rls_plan::plan_crop_turned` round every room, turned by `rls_turn::set_turn`: the walls of all the rooms together, smallest turn). Each room
  gets four elevations square to ITS OWN walls, marker at its box's centre on slots 0/2/4/6 (west, north, east, south, as House A's markers),
  as deep as the wall plus 300 mm and as tall as its clear height (`connectivity::clear_heights`, the route checks' rule; else 2700 mm and a
  finding); a schedule per room and one 3D view at the template's paper size, marked `estimate` (rows and projection are Revit's). The lead room,
  whose parameters will fill the set's own names on the plug-in side, is the LARGEST. **The composer is the RLS tool's `set` mode**
  (`viewer/rlsSet.ts` rules, `app/RlsSetPanel.tsx`): rooms clicked on the plan, a first layout in rows, then a person drags views between
  sheets and the list, adds and removes (empty) sheets and leaves views out. **Plan** folds the zone's plan away
  (`RlsToolState.planCollapsed`, `planHidden`: set mode with rooms only, so a save brings the plan back) and each sheet takes the
  composer's height. That needed `#root` at the viewport height: at `100%` it sized to its content, which only filled the screen
  while the plan canvas held its size. One view, one sheet, EXCEPT a schedule, which may be
  placed whole on several sheets, once on each ("Place again"; decided 2026-11-14: repeated, never split). **The sheets are ONE drawing, and the same code on both pages** (`ui/sheet/SheetsCanvas.tsx` with `canvas.ts` and `canvas.css`, 2026-12-20; the viewer's set composer (`rlsCanvas.ts` translates the layout) and the tasks page's sheet previews (`SheetsPreview`) are both it, each saying what its boxes are and what a move means; before, each sheet was its own SVG and a drag across two lost the pointer in Safari). The sheets stand side by side as fixed outlines, never selected or moved; a view is on the sheet its middle ends up on, and a drop whose middle is off every sheet changes nothing. A pointer is converted from the element's screen box and its `viewBox` (`align.pointInViewBox`), never `getScreenCTM`, which Safari answers wrongly for an outer SVG. Click selects (shift or Ctrl/Cmd adds, a box drawn round some selects them), a drag moves the whole selection, a drop on the list takes it off; the drag is followed on the window, text selection is off while it lasts, and a copy of the grabbed view follows the pointer once it leaves the drawing. **A dropped view is pulled inside the border** (`insideBorder`, a group by its bounding box) unless it is too big for it. **Align** (left, centre, right, top, middle, bottom: `ui/sheet/align.ts`) works on positions ON EACH VIEW'S OWN SHEET, so views of different sheets line up on the same distance from their paper's corner; **Grid** (off, 5, 10, 25, 50 mm, from the paper's corner) snaps the grabbed view and the rest keep their distance. **The tools are one column to the right of the sheets, which does not scroll with them** (align, grid, **zoom**: +, −, Fit, or Ctrl/Cmd + wheel; the scroll area pans). **The tasks page has the same selection, align, grid and zoom on every queued `create_rls` and `create_rls_set` task**, **and a set's viewport can be dragged onto another sheet there** (`crossSheet: "nearest"`: it goes to the sheet its centre is nearest to; the "past the sheet's edge" warning then says whether it is whole on that one; saved as `set_moves[].to_sheet`, `tasks::edits`, which refuses to leave a sheet empty UNLESS the same request names it in `remove_sheets` (the tasks page's "Remove sheet N" chip appears once a sheet has no views, "Keep sheet N" undoes it, and Save positions takes it off; a sheet with views, a missing one or the last is refused); **the set task as a whole has run in Revit (2026-12-20, confirmed in its entirety: sheets, views, content and locations, views saved onto a second sheet included)**. A view SAVED with a centre past its sheet's edge (the old composer's) is drawn on the nearest sheet but Revit reads what is stored, so `strandedViews` offers those to Save positions (the banner says so) and the task page does not count them as saved until then; a schedule box in the PREVIEW shows its room number under its label, which is only a drawing in room_mate, not something sent to Revit); a template's (`create_rls`) viewports stay on their own sheet. **The viewer's sheet preview is a thumbnail** (2026-12-20: `SheetPreview compact`, about 15rem wide, no tools or caption, so the plan keeps its room; the full drawing with its tools is the tasks page's). A press is NOT `preventDefault`ed on `pointerdown` (that suppresses the `mousedown` whose cancel stops Safari starting a text selection, which cancels the pointer stream), and the page's text selection is switched off while a gesture lasts. Browser-driven in Chromium and WebKit, and the drag checked by hand in Safari itself (2026-12-20). A paper
  **The viewer's set composer has no alignment tools** (2026-12-20, it is a preview; the Tasks page lays a task out): its align buttons and snap grid are off (`SheetsCanvas` `alignTools={false}`; the Tasks page keeps them); a box still moves by drag and a view still comes from the list (driven in a browser 2026-12-22 on House A: no align buttons and no grid, a drag to a second sheet, a drop from the list, and "Remove sheet" on an empty one all work, no page errors; the elevation boxes there carry the room name and number in their label, and the second-line room number is the Tasks page's). **A schedule's and an elevation's box carries its room's number** as a second line under its label (`PreviewBox.sub`, from `view.room_number`, set by `sheetPreviews.setViewport` for a task's set; the preview only, Revit is not told). Driven on the Tasks page in headless WebKit.
  change moves nothing; what no longer fits is a finding. **A view too big for the paper at all** (the plan of a large set at
  1:50) is its own finding (`too_big`), red and first, whether placed or waiting, naming the smallest A size that holds it or saying none does. The usable area is the one the project's sheet layout settings give the paper size (below); the whole sheet when none is set.
  **How many slots a marker has is its elevation mark family's** (eight on House A, four on a real project, whose set failed at slot 4). A task's
  slot numbers count the marker they came from, so the plug-in maps them onto the new marker's `MaximumViewCount`
  (`apply_geometry.marker_slots`): a set's are the server's, of eight; a single room's are the template marker's, whose size no export
  carries, so it is read from how far apart the views look (both directions, four to eight and eight to four). A view facing the wrong way
  is a note. **Run in Revit** for a single room (2027-01-02) and a set (2027-01-01).
  **Save queues ONE `create_rls_set` task** (`service::rls_set_task`, 2026-11-14): the request sends only WHERE (view ids at their top
  left corner); the server re-runs the preview from the same rooms and sheet, so every crop, line and size in the task is its own. A view
  unknown, placed twice (a schedule: twice on one sheet), or neither placed nor left out, and an empty sheet, refuse the task (the layout IS the task); past the paper is
  a finding. The task's `room` is the lead and `rls_set.rooms` all of them, lead first; each viewport is its CENTRE in mm from the
  paper's bottom left, y up. One live set per room: two live set tasks may not share ANY room (`tasks::overlaps`), not only the lead.
  **The plug-in makes it** (2026-11-14): the Tasks button's RLS handler plans a set with `rls_set_plan` (routed by kind from
  `rls_task.check`) and writes it with `rls_set_write.RlsSetWriter`, an `RlsWriter` whose `_place_on` answers each viewport's own sheet
  and centre; every other step (plan crop and turn, markers, 3D, titles, annotation crop, detail numbers per sheet, 2D grids) is the
  single-room code. The whole set is ONE transaction group. **The paper's bottom left is taken to be the sheet's origin.** Naming:
  the six SET templates (`rls_settings.SET_TEMPLATES`, a "Sets of rooms" group in the window, empty = the single-room one) read the
  lead room, `{Rooms:P}` (every room's distinct values, ", ", lead first) and `{Sheet_Counter}` (required in the number when the
  set has more than one sheet, else an abort); elevations and schedules keep the single-room templates from their own room,
  `{Seq_Counter}` 1-4 within it. The rooms are tagged in the plan where Revit puts a tag; no item tags, and the 3D view hides no
  walls (the single-room rule would hide the walls between the set's rooms). The set's plan left out means no elevations (a
  marker needs a plan view): a planner warning. **A set task ran in Revit 2027-01-01**, not with its plan left out.
- **Each new elevation can get a 2D grid along its bottom** (`elevation_grid`, "Place 2D grid" in the window's Elevation group: a line based detail family, `FamilyPlacementType.CurveBasedDetail`, listed as "Family : Type" by `rls_settings.line_detail_family_names`). It runs from the crop's bottom left corner to its bottom right, so it is as long as the elevation is wide (`rls_write._bottom_edge`), and is placed by duHast's `place_a_line_based_detail_family_instance_in_view`. **It is the sheet's LAST step**, after every tag, and **never stops the sheet**: the whole step and each elevation are their own try, and a failure, a family the model lacks or a duHast too old to have the function is a note (`rls_write._elevation_grids`). A family the model lacks is also a planner warning (`NO_ELEVATION_GRID`) and a settings warning. Not set: no grid. **Run in Revit** (2026-11-08).
- **An elevation is cropped to the template view's height** (`height_mm`, from the view's crop box, measured up from where the new crop's bottom already is), so a tall neighbouring room does not make it tall; a new 3D view has Crop View on.
- **What Revit does with an elevation marker, measured (2026-11-01, all of it matters to `rls_write` and duHast).** The marker has NO point (`Location` is the
  bare class, a bounding box exists only in a plan view). Each view has a **pointer** (a dependent element of `OST_Viewers`, shown as "Views"; the one with the
  largest id below the view's). **The elevation line is a different place from the marker** and is moved by **moving the pointer** (`ElementTransformUtils.MoveElement` or
  `Location.Move`) along the view direction, which moves that view's plane and nothing else; setting the crop box `Transform` is ignored (only Min and Max are
  honoured), `View.Origin` is read-only and `MoveElement` on the view does nothing. A freshly made view's line passes through the marker, so
  `elevation_marker.set_elevation_extent` moves the pointer by the distance from that plane to the middle of the task's line, then sets the width, height (the
  template view's crop height) and far clip. A marker has 8 index slots (a view on 0, 2, 4, 6, or all 8 at 45 degrees).
- **The Revit-side assumptions are checked at run time, not trusted**: after the markers' views are made the marker is turned by how far the
  first view's `ViewDirection` is from the plan, and every view whose direction differs from the plan afterwards is a note. Also unverified:
  the crop box's far extent sits at negative z, and an elevation line is placed by the crop box's width and the far clip, not by an offset from
  the marker.
- **The Revit calls live in duHast** (PR in the duHast repo): `Family/family_symbol_lookup`, `Views/views_names`, `viewports_create`,
  `schedules_create`, `elevation_marker`, `Annotation/independent_tags_create`, `Rooms/room_tags_create` and `Common/transaction.in_transaction_group`,
  plus fixes to `sheets_create` (unicode text, activate the title block), `plan_view_create` and `elevation_view_create` (optional phase, the crop went to
  the plan view). **`extractor/duhast.lock` is at `9fbde999`** (2026-12-06, PR #139: `get_item_facts` returns `mirrored`, and `mirror_instance_without_transaction_wrapper`; before it `b8abb062`, 2026-11-28: duHast release `v1.0.7+net8` plus PR #137, line-based instances exported as items at their curve's midpoint with `location_curve`, and PR #138, `get_item_facts` returning the family's `FamilyPlacementType` and the instance's `UniqueId`; it carries PR #116, `views_crop.rotate_view_crop` and a turned 3D section box), which has all of these and `Family/family_instance_create.place_a_line_based_detail_family_instance_in_view` for the 2D grid; `-DuHastPath` is for a duHast newer still.
- **Sheet layout settings** (`[sheet_layout]` per project, 2027-01-01, `SheetLayoutPolicy`, the settings page's "Sheet layout"): for each paper
  size how far the usable area is in from each edge, and for elevations how far out from each edge of the crop to keep clear for a 2D overlay,
  mm on paper. **Not set and no offset are kept apart** (an absent entry; an entry with `none`). Every sheet drawing draws the area dashed and
  marks a viewport past it; the set composer lays out and drops inside it; a set task past it carries a finding. Pages read it from
  `GET /projects/{id}/sheet-layout`.
- **What a set's view takes on paper**: the crop plus, on each side, the elevation offset or Revit's smallest edge (3.175 mm), whichever is more.
  Measured on House A: a new view's box is its crop pushed out by what is drawn round it, clipped to the annotation crop copied from the
  template, so a 2D grid can take it to 12, 3, 35 and 5 mm (left, right, top, bottom) on one template and nothing on another; the server cannot
  know, which is what the setting is for. A 3D view is its section box seen along the template's camera (`three_d_paper`), within 1 mm of Revit on
  seven sets. A schedule is still the template's size.
- **Sheet drawings, after a UX review** (2027-01-02): a sheet within 10 mm of an A size is that size, on both sides of the app (A3 title
  blocks are drawn 426 x 297); a set composer keeps an arranged layout when rooms change, undoes, and asks before it is left; nothing judges a
  task against the usable areas before they are read (`useReadSheetLayout`); the arrow keys move views, and neither they nor a drag take one
  off its paper; set elevations are named by side (N, E, S, W) on both pages.

## RLS settings: kept in the model, edited in a window

The settings of how an RLS is made in one model (title block per sheet size, view types, schedule base, tags, sheet number/name and per-kind view-name
templates) live in the **Revit model's extensible storage** under the key `rls` of `room_m/project_settings.py` (one JSON text field with a
`version`, so a new setting is a new key). They are edited in a **XAML window** (`rls_settings.xaml`, drawn by `rls_settings_window.py`
through pyRevit's `forms.WPFWindow`; every field and rule that is not drawing is `rls_settings_form.py`, tested on CPython). The **RLS
settings** button opens it; the Tasks button opens it when a `create_rls` task finds the settings incomplete. It needs no server and no browser, and
returns its answer straight to the calling function. A status line says what is still to be chosen and which template words are not room
parameters. `rls_settings.collect_options` reads what the model offers (title blocks, view types, schedules, tags, room parameters); a list
it cannot read is left out, and the window says so.

- **What crashed the first WPF attempt is kept out on purpose, and tests enforce it**: no `x:Class` and no `DataGrid` or `ListView` (only a
  ScrollViewer, TextBlocks, ComboBoxes and TextBoxes), handlers are plain methods named in the XAML (a test checks each exists), and a
  field that changes reports to `on_change`. Do not add a grid of rows to it; a long list belongs in a ComboBox.
- **Only one title block is required.** A project may use one sheet size throughout, so settings are complete with a title block for any one size; a task for a size with none aborts (`NO_TITLE_BLOCK`).
- **Stored settings are validated against the model** (`rls_settings.validate`, a pure function over what `collect_options` read): a title block,
  view type or schedule the model lacks, a template word that is not a room parameter or a bad numbering style is an ERROR; a stale tag only a
  warning (a task without tags only warns). A list Revit did not offer is not checked ("cannot tell"). It runs when the settings window opens and
  on every change (status line), after the RLS settings button saves, and **before the Tasks button's sheet handler does anything**: errors or
  unset settings open the window, still wrong = every `create_rls` task is reported aborted. The planner's per-task existence checks stay as the last line.
- **A stored value the model no longer has stays visible, marked "(not in this model)"**, and saving keeps it; keys the form does not know are
  kept, so a setting a later version wrote survives this one saving. The model id is `room_m.model_name`'s (below), as for every push.
- **The window needs the `.xaml` file next to the module**: `build-extension.ps1` copies `room_m` whole, so it travels. An earlier web-page
  version of this (a server draft endpoint and a React page) was tried and removed in favour of this.
