# Tag rules and the sheet library

Working notes: what is expensive to get wrong and impossible to infer from the code. Indexed from [`CLAUDE.md`](../../CLAUDE.md).

## Tag rules: where a tag goes, learned from tags in Revit views

Built: the observations endpoint, the rules store (`tag_rules`, `tag_rules_api`), MCP reads (`list_tag_rules`,
`get_tag_rule`), tag rules carried in a task, and the pyRevit side (the sheet read takes tags out of the sheet,
`room_m/sheet_tags.py`, and `post_tags.py` sends them). The tag classes and their reading from Revit are in duHast
(`Data/Objects/Collectors/data_tag*.py`, `Revit/Annotation/Export/to_data_tag.py`). **Tags were read in Revit from a sheet push (2027-01-02), and
the Tasks button's sheet handler places tags** from the server's tag plan (`rls.tags`), not from these rules directly. Plan decision 24.

- **An item's rule is keyed by the item's TYPE CODE** (plan decision 27): the value of the one type parameter the project
  names in its settings (`tag_type_code`, under "Tag type code" on the settings page), with the tag's category, family and
  type and the viewport type. Every instance of a type shares the code, so a tag learned beside one bed is found for that
  type in any room, whatever the family and type are called; **never Revit ids** (a blueprint places new elements with new
  ids) **and never family and type names, with no fall-back to them**. An item whose type has no value is skipped with a
  reason and left untagged (`items_without_tags` says "no value for the type-code parameter"); a project that names no
  parameter keeps no item tags at all, and the extractor says so. The parameter rides the key (`code_parameter`), so codes
  read from two parameters never meet and changing the setting leaves the old rules unused (`rules_for` carries only those
  of the current parameter). A rule file of the name-keyed schema (version 1) is not loaded, only logged. A linked model's
  element is not read (its type is in another document) and is skipped. **A room, space or area tag is a rule too**
  (`tag_rules::is_spatial`): the tagged element has no code or facing, so its key is the category alone
  (`Rooms`, code and parameter empty), its offsets are in the plan's own axes, and a task carries it for every viewport of its
  type whatever items it places. Revit 2026's `RoomTag` names its room by `Room`; it has no `TaggedLocalElementId`. The ids in an observation say where a sample was
  read and are how a re-push replaces its own samples.
- **One rule per key**: the median of its samples, recomputed on every push, so a blueprint always tags the same
  way. The samples are kept; the answer is `placement`.
- **A rule is generic or bound to a room blueprint** (`key.blueprint`, `key.instance`, plan decision 27). A push that names a
  blueprint (the blueprint push applies its tags with `observe_for`, naming the blueprint) binds the room tag to it, and an item's tag to the blueprint
  ITEM (`instance` = the item id, the Revit element id the blueprint kept) when the item is one of the blueprint's (its current
  revision: a revision waiting to be accepted brings its tags with it); a tag on any other item stays generic. A bound item rule holds exactly one sample. **A
  sample lives in exactly one rule**: identified by its source (sheet, tag, element), pushing it again under another key moves it
  and a rule left empty is deleted (`tag_rule_binding::take_moved_samples_out`). **A sheet's binding decides its tags' scope**: a push that
  names no blueprint (the Sheets button) keeps the tags of a sheet already bound to one bound to it (`ObserveContext::sheet_blueprints`), so
  re-sending a bound sheet never leaves it bound with generic tags; a named blueprint wins. `rules_for` carries the generic rules and those bound to the
  sheet's blueprint, never another's. For an item, a **create-RLS task** applies ONE effective rule per type code, viewport type and view side (`tag_rules::rls_item_rules`, reworked 2026-11-05): the **generic pool's** rule when it has the key, and only for a key it lacks the rules learned in room blueprints, **pooled by sample across every blueprint** (`reduce` over all their samples, never a median of medians) and available to EVERY instance of the type code, assigned room or not. Rules learned with different tags (category, family, type) are pooled too, and **a task's rules name no tag** (`tag_rules::TaskRule`, 2026-11-07): the model's RLS settings choose the room tag and the independent tag, so the tag a rule was learned with is the store's key and goes no further. `rule_id` is the pool's most recently updated rule. The assignment matching (`match_instances`, `blueprint_placements`) is gone: which blueprint item a room's item stands for no longer decides anything for an RLS. Room, space and area rules are unchanged (generic, or bound to the sheet's blueprint).
- **Room tags: two kinds by scope, and one fallback that is neither.** A rule bound to a blueprint is written against the wall of the room the
  sheet was made for; a generic rule against the sides of the room's rectangle. A rule whose room was not on the server when it was learned
  has no boundary at all and keeps only the old offset in the plan's axes: that is not a third kind of rule, it is what is left when the room
  cannot be read, and the plug-in applies it as it always did.
- **A room tag is written against the room's BOUNDARY, not its middle** (`service::room_tag_place`, `Boundary`). A bound rule uses
  the wall recipe against the COARSE outline of the room the sheet was made for (`record.room`): the nearest edge, the fraction
  along it, paper mm into the room, carried to another room by `wall_pairing` (the elevations' and the plan turn's pairing) and refusing a different coarse edge count as the
  elevations do. A generic rule uses the smallest rectangle round the room (four sides in a fixed order, long axis towards +x),
  which works for any shape. The server turns the recipe into a place in THIS room when the task is made (`rls.room_tag.head`, model
  frame, mm) and the sheet handler uses it; a rule learned while its room was not on the server has no boundary and keeps the
  old offset in the plan's axes, applied by the plug-in. Distances are paper mm so the rule holds at any view scale.
- **A sample is paper millimetres in the element's own frame** (x along its facing, y to its left), the model
  offset divided by the view scale. A rule therefore holds at any scale and turns with the item; the rotation is
  relative to the facing. An element with no point location or no plan facing gives no sample, said in `skipped`.
- **Tags never ride in a sheet.** The extractor takes them out of the viewports before a sheet goes to the library
  or a blueprint (a blueprint's tags travel beside its sheets in the bundle), and a task carries the rules for its sheets' viewport types (for a populate task only those for
  the type codes it places) as they were when it was made.

## Room layout sheets: a library kept by identity, and two buttons that choose

Built: the sheet library on the server (`sheets`, `sheets_api`, `service::sheet_suggest`),
two pyRevit buttons, MCP reads, and a page for the library and the tag rules at `/library/` (`src-js/library`: each
sheet's paper size, preview, rooms covered and blueprint or generic key, accept or reject a renumbered push, suggest, browse
and delete rules). A sheet's room link comes only with a blueprint push; no endpoint sets it afterwards. **Not built: view template in the export (tags and view
scale are read: see Tag rules).** Rules that are expensive to get wrong:

- **Their own endpoint (`/projects/{id}/sheets`), apart from blueprints, and not a snapshot
  push.** Rooms, doors and the rest replace a model's state; the library is authored data
  kept by sheet identity, one file per sheet. A sheet is **generic or bound to one room blueprint**
  (`blueprint`, plan decision 27): the blueprint holds no copy.
- **Identity is the Revit sheet id plus the document title.** A match with the same sheet
  number updates the sheet; a match whose number changed is **stashed pending** for a person
  to accept or reject; a match on neither is a new sheet *even if its number is taken*.
- **The sheet body is duHast's export, as exported, and opaque to the server.** Tags, view
  scale, view template and view names are not in it. Typing it server-side would pin the
  server to an export that is still changing.
- **A sheet needs no room.** The Sheets button opens a window (`room_m/sheet_export_window.py`, rules in `sheet_export_form.py`):
  the model's sheets in one column and, beside each, the rooms it covers (none, one or several). The rooms are **not linked**: the
  extractor works out one figure from them (`room_figures`: smallest rectangle round all their outlines, summed area and items)
  and sends it as `room_summary`, with the labels in `rooms` and the paper size measured from the title block's bounding box in
  `size_mm` (mm as measured, never snapped to A0..A3). A sheet from a blueprint may still carry a `room` link; the library page no
  longer sets one. **Run in Revit 2027-01-02** (20 sheets, without the window).
- **A sheet stores the outline of the ONE room it was made for** (`room_outline`, 2026-11-19: mm, the sheet's model frame), and every
  transfer reads that, not the room: the elevations, the plan crop and its turn, a bound room tag (`elevation_facing::template_ring`,
  stored outline first, else the `room` link read live). Without it a Sheets-button sheet (no link) and any sheet in another project
  than its room's (an import) placed no elevations and turned nothing. The Sheets button sends it when one room is ticked
  (`room_figures.single_outline`; several rooms send none); a linked push without one gets it from the server's rooms, and a blueprint
  bundle carries it (and the room summary), so an exported blueprint's sheets transfer in the project they are imported into. A
  re-push that measures the rooms again replaces it, so a sheet that now covers several rooms loses it. Sheets pushed before keep none
  until pushed again.
- **`suggest` offers and never applies, and only for sheet creation mode.** Area, proportions
  and item count are weighed equally, each as a log-ratio, worked out from today's rooms and
  FF&E and never stored. Proportions is the smallest enclosing rectangle's long over short
  side, so a rotated room reads the same.
- **A blueprint's sheets are in the library, bound to it** (`blueprints_api::bind_to_library`, made for the
  blueprint's room), so a room layout sheet can be made from one with no items: the main viewer's
  **RLS tool** (zone toolbar, `viewer/rlsTool.ts`, `app/RlsPanel.tsx`: choose a library sheet with its preview, click rooms on the plan,
  Make) queues a `create_rls` task per room, **with tags worked out only for a sheet bound to a blueprint** (`with_tags`). The library and tasks pages no longer make RLS tasks. Matched by sheet identity: a re-push updates the sheet and a renumbered one waits for a
  person. **A generic sheet carries `room_key`**, an identifier from its room's bounding rectangle and item count (`4000x3000-12`,
  sides to the nearest 10 mm; none for a bound sheet or one without room figures). **A bare re-push (the Sheets button) never unbinds a sheet**; only a push naming a blueprint sets it. A library that cannot take the sheets fails the blueprint push (the blueprint is stored and flagged as having none). The library page shows each sheet's blueprint.
- **A room outline sent by the extractor has its collinear vertices dropped** (`room_m/ring_tidy.py`, rooms only).
  Revit puts a vertex wherever the boundary changes wall: most rooms on a large real project have one and over a quarter of all
  boundary vertices are one, nearly all within 0.5 mm of the line. Lossless, so the tolerance is
  0.5 mm and a real jog is never cut (that question is the server's coarse and fine outlines). A spike that doubles back
  stays. Spaces, ceilings and floors are not tidied. Snapshots already stored keep theirs until re-pushed.
- **Which wall an elevation looks at is derived at read time, never stored** (`service::elevation_facing`,
  `GET /projects/{id}/sheets/{sheet}/elevations`, MCP `get_sheet_elevations`). The sheet carries, per elevation viewport,
  its marker (`marker_id`, `marker_location`), the view's `marker_index`, the elevation line (`line_start`/`line_end`),
  `view_direction`, `view_depth` and the far clip (duHast PR #96; all absent on a sheet exported before it, which is a
  finding). An edge is faced when its inward normal points back at the viewer (`square_on` >= 0.1) and part of it lies
  between the line's ends and within the depth; the sheet's model-frame numbers are compared with the room put back
  through the inverse placement. **Occlusion is not judged.** Front-on versus side-on is the same `square_on`
  (1 front, near 0 side); tag rules do not yet key on it. **The depth and far clip are exported by Revit (2027-01-02); which walls an elevation faces has not been checked there**: the depth is read as minus the crop
  box's `Min.Z`. (The marker's own point is read from its view pointers: see Create-RLS.)
- **The Blueprint button pushes a room and its sheets to `.../blueprints/from-revit`; the Sheets button
  pushes sheets alone to the library.** The Blueprint button sends NO room contents: a rooms or FF&E push
  replaces a model's whole snapshot, so the blueprint's room is captured on the server from what is
  already pushed, and the button only says which room, which sheets and what name. A room with no sheet
  is skipped, and a blueprint is not pushed unless every chosen sheet could be read.
- **A library sheet stores a summary of the room(s) it covers** (`RoomSummary`: the enclosing rectangle's long and
  short sides, area, item count), sent by the extractor (the server reads one itself only for a sheet that names a linked room and
  sent none). Suggest ranks on it, so a sheet still ranks when its room has
  been redrawn or is not on the server; a sheet without one is read from its room as before.
- **RLS auto matches many rooms to library sheets** (`POST /projects/{id}/sheets/solve` with `room_ids`; `sheet_suggest::solve`, which reads the rooms
  and FF&E once and ranks each room as `suggest` does). The answer per room is its three closest sheets with a **fit**, `100 * exp(-distance)`
  (a scale to read, not a probability; the ranking is the distance), or a `reason` (no such room, the id is in several models, no sheet can be ranked):
  a verdict, never an error. The viewer's RLS tool has a mode: manual (the old flow) and auto, which solves this storey's rooms **that have no task**
  (queued, in progress, completed or with warnings; those are faded, a double click on one or "Include all" puts it back), draws them green (80+), yellow
  (60-80) or red, lets a person override the sheet per room (an override, or "no sheet", is its own category) and queues, per sheet, the rooms of the
  ticked categories through the ordinary make request. The bands are constants in `rlsTool.ts`. **Not driven in a browser against Revit data.**
- **The library page exports and imports sheets as a file, and the file is room-agnostic** (`library/exchange.ts`, 2026-11-22). An export
  (the ticked sheets in multi-selection, else the filtered list) leaves out `room` and `blueprint` -- the two references the server never
  validates -- and keeps the outline, figures and labels a sheet uses, plus no pending or rejected pushes. **An import is the extractor's own
  push (`POST /sheets`), so it needs no endpoint**: identity, an update, and a renumbered sheet waiting for a decision are the server's, and
  a bare push never unbinds a sheet the library already has bound. The page sends it in batches (`batches`: 50 sheets or about 1 MB).
  **Sheets and tag observations are batched by the plug-in** (`room_m.batches`, about 1 MB; they are kept one by one, unlike a snapshot, which
  streams), so a push does not grow with what is ticked; a failed batch leaves the earlier ones in and the run says how many. The sheet route
  takes `SHEETS_BODY_LIMIT_BYTES` (16 MB, for one large sheet: axum's 2 MB default refused a real push), what must arrive whole (blueprint
  create, push and pending, tag rule import) `BUNDLE_BODY_LIMIT_BYTES` (64 MB), and tag observations keep the default. **Everything of size is sent through `post_common.post_gzip`** (model snapshots as
  NDJSON, sheets, tag observations and blueprints as one JSON document each): one compression, one log line with the size, one beside a failure.
  Limits count the inflated bytes. How a thing is cut up follows what the server does with it: replacing state streams, things kept one by one
  are batched, things applied together go as one body. A blueprint's own sheets travel with its Export, not this.
  **Tag rules export and import the same way, and the import DOES have an endpoint** (`POST /projects/{id}/tagrules/import`,
  `tag_rule_binding::import_generic`; `library/rulesExchange.ts`), because the extractor's `observations` route takes tags read from
  Revit and works rules out from them, never a stored rule. A file holds each rule's key, kind and samples only; one bound to a
  blueprint is filed as the generic rule it would become (references cleared, samples' boundary recipes dropped -- the server does the
  same, so a hand-made file cannot bring either back). **Samples MERGE into a rule of the same key by where they were read** (never
  replacing the rule), and a sample already held by another rule moves, so it lives in one. The answer says how many rules read a
  type-code parameter other than the project's (`unused`: `rules_for` carries only the current parameter's).
- **Neither sheet entry point is in `ENTITY_EXPORTERS`.** They are selection-driven, and the
  generic run driver has no per-entity choosing step. **Run in Revit without their windows** (2027-01-02): the pyRevit
  side of the windows themselves was checked for syntax, ASCII and duHast-import closure only.

## Which rooms have a sheet or a blueprint

One rule, on the server (`service::room_documents`, `GET /projects/{id}/room-documents`, MCP `list_room_documents`): a room has a sheet or
blueprint **From Revit** (pushed: a library sheet's `covered_rooms`, being the ticked `covers` and the linked `room`; a blueprint's `source` and
`pushed_from`, the rooms of accepted pushes) or **From Task** (a session reported a task of the room done, with or without warnings: counted by
the ATTEMPTS, so a resend or dismiss keeps it; a dry run never counts), and often both. **An assignment counts for neither**: it is a request.
Sheet numbers of a task come from the report's `sheets` (`task_plan.made_sheets`); an older plug-in sends none and the sheet reads "(number not
reported)". The viewer colours has / has not ("Room sheets", "Room blueprints", `viewer/roomDocuments.ts`) and lists both in the room panel; a
rooms schedule and the room side of a by-room report have `$sheets`, `$sheets_from`, `$blueprints`, `$blueprints_from` (a `_from` cell is one value
when all arrived alike, else one per name in order). `/rooms` rows carry `model_id` for this join. A sheets push naming no rooms keeps `covers`
(an imported file, a bundle, an older plug-in), and a library export leaves it out. **Sheets pushed before `covers` count for no room until pushed
again.** A set task colours every room of its set under "Room tasks". **The plug-in side (`create_rls_set`) has run in Revit (2026-12-20).**
