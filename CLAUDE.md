# RoomMate — working notes

Revit → Rust → browser room data pipeline. The **reasoning** lives in
[`docs/`](docs/README.md) — this file holds only what is expensive to get wrong
and impossible to infer from the code. Don't duplicate the docs here; link them.

## Doors are built — the rules that outlive the build

Doors ship end to end (contract, ingest, storage, `/doors`, QA, milestone
comparison, pyRevit exporter). What is expensive to rediscover:

- **Property lookup is tiered, and a tier wins only when it is `Present`.**
  `lookup_property`/`property_presence` take `&impl PropertyTiers`; a door
  yields instance-then-type. A *blank* instance parameter does not shadow a real
  type value — `Door Leaf Thickness` is blank on 22 of 26 sample doors while the
  type says `40.0`. A name in both tiers is **not** a finding: `Workset` and
  `Edited by` collide on all 26.
- **The store takes bytes plus a `SnapshotMeta`, never a payload type.** Serde
  lives in a thin layer on `AppState`. Don't add a typed `put_doors` beside it —
  that is the exact parallel-method-set failure R1 was written to prevent.
  `AppState` holds `Box<dyn SnapshotStore>`, so the trait must stay
  **object-safe**: a generic `put<T>` is out.
- **Ingest streams to disk; the JSON framing lives in `state/` (`stream.rs`), not the
  store.** `put_streaming` hands back an append-only byte sink that publishes
  atomically, and `StreamingSnapshot` is what knows a snapshot is an object with
  an element array in it. A store that parsed the payload in order to write it
  would be the first crack in the bytes-at-the-boundary rule. The streamed file
  is **one element per line, then the property dictionary as the last line**;
  the buffered path (`encode_snapshot`) writes the same layout on fewer lines.
- **A stored snapshot names its properties by index, and the dictionary is its
  LAST line** (`contract::property_codec`, 2026-09-17). Each element's
  `properties` are `[key, storage_type, value]` triples and its
  `type_properties` an index into a table of distinct bags, keyed by *content*
  (never `type_id` — nothing enforces one bag per type). Last because ingest
  streams; a reader looks only at the last line, so a legacy snapshot costs
  nothing to detect and still reads. **The push wire is unchanged**: the field
  codecs write plain maps unless a thread-local `Encoder` is active, so never
  serialize a stored snapshot any way but `encode_snapshot`/`StreamingSnapshot`
  — `to_vec_pretty` would write maps with no trailer, which still reads, but
  silently gives up the format. In memory, keys are `Arc<str>` and type bags
  `Arc<PropertyMap>`; that sharing, not the file, is most of the speed (a large real project
  FF&E parse + clone: 29 s owned strings, 9 s dictionary expanded back to
  `String`, 4.3 s shared).
- **Element responses send each type bag once, too** (`service::type_table`,
  2026-09-17): `/doors`, `/windows`, `/ffe`, `/ceilings` and `/floors` carry a
  top-level `type_property_sets` and each element a `type_properties_ref` row,
  never an inline `type_properties`. **Built last** — when the wire result is
  made from `Assembled` for openings and surfaces, at the very end of
  `assemble_items` for FF&E — and the bag is *moved* out of the element, so anything
  that reads the type tier (the property filter, milestone comparison) must run
  on `Assembled`, before that step. A row indexes its own response only; the
  viewer resolves it with `typePropertiesOf(payload, element)`.
- **A writer dropped without committing must leave no trace**, and dropping is
  the *ordinary* path, not an error one: a rooms push is only known to be empty
  once its rooms have been counted, which is after writing has started. That is
  why `finish_rooms` checks every model before committing any — a stray temp
  file, a manifest entry, or half a run going live would turn a correct refusal
  into corrupt data.
- **A room id is unique only within a model, and a door's `from_room`/`to_room`
  are room ids.** So the door→room join is model-scoped *everywhere*: QA resolves
  references per model, and every `/doors` row carries `model_id`. A
  project-scoped shortcut anywhere here turns a dangling reference into a false
  clean bill.
- **Ingest does NOT require a model to have rooms before its doors** — and the
  gate that used to is deliberately gone, not missing. Doors may be pushed first.
  The question moved to `door_report`, which separates **pending** (no rooms yet
  — expected, not a finding) from **dangling** (the named room is not among the
  ones the model has — a finding). Re-adding an ingest-time gate would refuse
  data that becomes resolvable the moment the rooms land, and would put the one
  "signal, not error" exception back into the server.
- **Doors never re-phase a lineage.** A rooms push that disagrees on phase is
  quarantined and promotable; a doors push is **refused**. Promoting it would
  move the lineage while the rooms stayed behind. An *unphased* lineage is the
  exception and is phased by whichever push reaches it first — which, now that
  doors may arrive before rooms, is sometimes the doors.
- **Reference sources are entity-scoped (R4, 2026-08-05).** Each declares
  `entity`, defaulting to `rooms`. A source scoped to one entity never joins the
  other, even when the key would match. The join namespace stays **flat** —
  `schedule.FireRating`, never `doors.schedule.FireRating` — because the entity
  is already known from the endpoint, so source names are unique across
  entities. That uniqueness is free: the sources map is keyed by name.
- **Door ownership: a door belongs to the room it opens *into*, else the room it
  opens *from*, else it is homeless.** `[doors] room_attribution`, default
  `to_room_then_from_room`. Derived at read time, never stored, so changing the
  policy changes every answer and rewrites nothing. `owner_rooms` on `/doors` is
  a **list** (the `both` policy attributes twice) and **empty means homeless** —
  a reported state, which is also why a homeless door matches no `?building=`.
  Trust it exactly as far as the model is consistent: Revit's `to_room` follows
  the door's *orientation*, not the leaf swing, so flipping a door swaps it.
  That is why it is policy with an override, never a rule in code.
- **A door's room is what it *serves*, not what it opens into** — and the two
  differ on purpose. A cupboard off a long corridor swings into the corridor and
  belongs to the cupboard; 2 of the 26 House A doors are deliberately that shape
  (element ids `2618110`, `2626240`). So `to_room` is a **modeller's
  assignment**, not a geometric consequence, and a door whose
  `through_wall_normal` points away from its own `to_room` is correct data, not
  a finding. Do not add a check that "reconciles" the two — they answer
  different questions, which is also why both are on the wire.
- **The geometric resolver does not violate that, and the distinction is easy to
  lose.** `service::room_locator` answers "which room is this door physically
  beside", which is *not* "does this door open into that room". The cupboard
  door's insertion point is still on the cupboard/corridor boundary, so it
  passes; what fails is a room that has **moved away** from its door. Authored
  references always win — geometry fills an absent side and reports a
  disagreement, never overwrites one (`[doors] room_resolution`, default off).
- **`room_reference_property` reconciles the modeller against the geometry**,
  and finds real disagreements: 4 of the 26 House A doors, mostly where the
  geometry picks an exterior or circulation space over the served room. Absent
  means the check is **off**, not clean — the QA response says which.

## Level-scoped pushes and the single Export window

A streamed push (`/<entity>/stream`, all seven) may name `"scope": {"levels": ["<level id>", ...]}` on a model block: what it sends REPLACES
that model's elements on those levels and every other level is kept (`scoped_push`, a middleware in front of the stream routes). It appends
the latest snapshot's elements on the OTHER levels to the request body as ordinary lines (`AppState::carried_elements`: decoded, so the
property triples expand and re-encode), so the handler is unchanged and cannot store what an unscoped push would refuse, and the stored result
is a complete snapshot: reads, milestones and the dictionary never learn it was partial. **Level ids, not names** (per document, stable between
pushes of one model). A scoped model may send elements only on its scoped levels (else 400: it would duplicate a carried one). A model's first
push carries nothing. Two scoped pushes to one model race (the last stored wins whole); not guarded.

**The extractor's side**: the **Export** button (`RoomMate` panel, `export_all_entry`, `export.xaml` / `export_window.py`, every rule in
`export_form.py`) asks once for what to push (a check box per entity; FF&E by room or by space, not both), the project, the phase, and the
whole model or ticked levels. A level choice is by NAME across the selected models and becomes, per model, a `scope` of that model's own ids
(`export_form.scope_for_doc`); a model with none of the chosen levels is left out and said so, never pushed unscoped (that would replace its
whole snapshot with nothing). Each `post_*` stream drops an element on any other level (`phase_filter.in_scope`), and a scoped run does not
refuse an empty push (a level with no doors is a legitimate clear; `is_scoped`). The single-entity buttons are unchanged and share
`_run_export`. **The level choice also narrows what Revit reads**: each exporter hands `level_ids` to duHast's `get_all_*_data` (`duHast.Revit.Common.level_filter`),
which converts only elements on those levels, before the slow per-element conversion; the count guards in the spaces and surfaces exporters compare
against the same filtered set. An UNSCOPED push passes duHast no new argument (`export_form.level_kwargs`), so an older duHast still works for
every push that does not choose levels; a scoped one needs the duHast with the filter, which the lock has carried since it was bumped to `b5767658`, duHast release `v1.0.5+net8` (2026-11-08).
FF&E is filtered on the level the modeller assigned before conversion and on the geometric fallback level after it, so the level an item reports is
unchanged. Levels are the per-document ids, which each element's own `LevelId` reports (a room's level, a door's host level, a ceiling's host level).
**Not run in Revit.**

**Every line of a run's log is marked `[Model #4f2a]`** (`task_log.name_run`, set by `_finishing` and the unattended run): several Revit
sessions write the one file at once. **The Sheets button reads and sends ten sheets at a time** (`room_m.sheet_run`): reading is minutes, so a
cancel or a dead Revit loses only the group in hand, and a cancelled export has SENT the earlier groups. A blueprint is already one push per
room. **`_finishing` wraps button entries only** (`test_entries.py`): it once sat on the one-blueprint push, which closed every blueprint "with
no problems".

**The windows share their rules** (`match_rule`: filter words, the `{Parameter}` sheet-to-room rule, duplicate names; `prefs`: `%APPDATA%\RoomMate\prefs.json`; `phase_hint`: the phase the server holds, which arrives with the project list as `model_phases`, so a project change makes no request). "Check all matched" checks only what HAS a match. Every entry says one readable line per result and one Finished line (`report`, `_finishing`). **IronPython 2.7 cannot store `print`**; `test_py2_syntax.py` guards what CPython 3 accepts and Revit does not. Each button is described in [`docs/REVIT-BUTTONS.md`](docs/REVIT-BUTTONS.md). **Not run in Revit** except as noted there.

**Nested families: two choices, one fact** (2026-11-07). "Include Shared Nested Families" beside doors, windows and each FF&E row (`export_form.NESTED`,
`apply_nested`, `is_left_out_nested`) decides whether an instance nested in another is pushed as an element: off by default for doors and windows (the
old producer-side drop, `nested_opening_ids`: a leaf is not a door), on for FF&E, where the server's `[ffe] nested_components` (FF&E only; no opening
reads it) then decides at read time. Unticked FF&E is not sent at all, so a create-RLS task cannot tag a nested part. **Whatever is chosen, every door,
window and FF&E item carries `sub_components`** (`contract::SubComponent`, `room_m/utils/nesting.py`: one pass over the document's `FamilyInstance`s by
`SuperComponent`, every depth, flat, each with its `parent_id`, category, family and type), because a blueprint that swaps a family must know which
nested families come with the host even when they were never pushed. Only shared nested families are instances; a non-shared one is invisible to an
export. Empty is left out of the JSON, so older snapshots read the same. **Run in Revit for FF&E** (2026-11-08: a nested part was pushed and tagged by a create-RLS task); doors and windows not checked.

**The panel**: the `RoomMate` panel on the duHast tab holds Export, Blueprint, Sheets, Tasks, RLS settings and Server. The older `Export` panel (Rooms + Doors, By category)
was removed: the Export window covers every entity.

## Ceilings: the entity where geometry is the only answer

Ceilings ship end to end: contract, ingest, storage, `/ceilings`, MCP,
exporter, pyRevit button and the plan layer. No QA report yet.

**Probed on a large real project 2026-09-12** (thousands of ceilings across several documents, against House
A's 30). Everything below is measured on both unless it says otherwise.

- **A ceiling has no room parameter and a room has no ceiling parameter.** So
  the join is geometric or it does not exist. **Model-scoped is correct, and
  a large real project confirms it**: every document holding ceilings also holds rooms, so
  ceilings are NOT a second exception to the model-scoped rule. A document
  holding rooms and no ceilings (a base-build package, a site model) is ordinary
  and says nothing about scope; what would break it is ceilings with no rooms in
  their own document, and there are none. The cross-document overlaps a large real project's
  geometry shows are what a project-scoped join would wrongly attribute — a
  ceiling over the one enormous site room another model declares. That inverts the precedence rule
  every other entity follows — doors, windows and FF&E each carry an authored
  reference and `room_resolution` is opt-in *because* there is something
  authored to disagree with. `service::surfaces` therefore passes
  `RoomResolution::SameModel` unconditionally and never reads the project's
  setting: reading it would let a project switch the entity off and report every
  ceiling as homeless, which is a wrong answer dressed as a disabled feature.
- **Attribution is many-to-many, area-weighted, and derived at read time.**
  `rooms` on a `/ceilings` row is a list ordered largest-overlap-first, so
  `rooms[0]` is a usable single owner. **Empty means unattributed, which is a
  reported state** — 8 of House A's 30, being external soffits, a level with no
  rooms, and two degenerate exports; a handful on a large real project. **Many-to-many is real,
  not defensive**: hundreds of a large real project's ceilings genuinely cover more than one room at a
  sliver-filtering threshold, where House A's single apparent case was an
  artefact. Nothing is stored, so changing the rule
  changes every answer and rewrites nothing.
- **One tolerance, and it is for imprecision, not for slivers** (decided
  2026-09-16). An overlap counts when its mean width (`2A/P`) is at least
  `MIN_OVERLAP_MEAN_WIDTH_FT`, **10 mm**, for ceilings and floors alike. It
  exists for the case duHast guards in shapely -- `intersects()` is true for
  polygons that only touch, and the boolean op returns rounding -- plus a
  finish edge a few mm past a room boundary. **A width, because an area
  cannot**: that strip grows with the wall's length and its width does not.
  Measured on a large real project with a 0.001 sqm area tolerance instead, hundreds of admitted pairs
  were 0.001-0.01 sqm at a median 3-4 mm wide.
- **The sliver rules are gone, and re-adding one is re-opening a closed
  question.** Ceilings dropped overlaps under 0.5% of the ceiling and floors
  had a 1.5 ft width rule with two escapes, over a 1 sqft minimum. Every one
  drew a line through a population with no gap in it, and each needed another
  escape for the case the last one missed; on a large real project the ceiling rule dropped
  rooms at least half covered by a ceiling they were under 0.5% of. Which real
  overlaps matter is the consumer's policy: `fraction_of_element`,
  `fraction_of_room` and `mean_width` ride every row. Removing them added hundreds of
  ceiling and floor pairs on a large real project, **lost none, and changed `rooms[0]`
  for no element**. Two costs, accepted: a strip under a wall IS listed (behind
  the room it serves), and a degenerate export (House A's 0.33 and 0.18 sqft
  ceilings) attributes -- surfacing that is QA's job. duHast's own test divides
  by the ROOM, so a sliver into a SMALL room passes it and a small real
  overlap in a LARGE room fails it.
- **A ceiling is a LIST of polygons and the consumer unions them. Never take
  one piece, and never sum.** This rule was wrong once and the wrong version
  shipped, so the numbers are here rather than in a commit message. duHast
  exports one polygon per *horizontal face* and a slab has two, which on House A
  was the whole story: its 7 multi-polygon ceilings were the same face twice
  (IoU above 0.98) and the largest piece — which happened to be `polygon[0]` —
  was the entire ceiling. **a large real project's multi-polygon ceilings are genuinely
  DISJOINT.** Measured against the union: taking `polygon[0]` loses over **40%** of
  ceiling area on average and nearly all of it at worst (a large ceiling whose
  first piece is a tiny one); taking the LARGEST piece still loses about **a quarter**, with
  most of them over 5%. The union is the one operation correct on both — it
  collapses House A's duplicates (`A ∪ A = A`) and keeps a large real project's pieces.
- **A ratio of summed area to largest area cannot tell a duplicated face from
  two equal disjoint pieces** — both give `sum ≈ 2 × largest`. Only a real
  overlap test separates them. That heuristic is exactly what made the House A
  reading look general, and it is why `analyse_ceilings_probe.py` now classifies
  on the union and says so when shapely is absent rather than guessing.
- **Holes are subtracted from a ceiling, unlike a room.** `room_locator::
  outline_of` drops a room's holes so a probe landing on a column still
  resolves; a room's hole is a column or a shaft. A ceiling's hole is a light
  well or a void over an atrium and is routinely large — a large real project exports hundreds of holed
  polygons — so it comes out of both the overlap and the `fraction_of_element`
  denominator.
- **Phase is the DOORS range test**, `PHASE_CREATED` / `PHASE_DEMOLISHED`, never
  the rooms equality test on `ROOM_PHASE`. No ceiling on House A is demolished,
  so the two agree there by accident — which is why this is written down rather
  than inferred from a passing run.
- **A disagreeing phase is quarantined, not refused.** The openings refusal
  exists because promoting would strand `from_room`/`to_room`; a ceiling carries
  no room reference for a promotion to strand. An empty push is accepted by the
  server and refused by the producer, per run — the doors asymmetry verbatim.
- **The height offset is read from Revit; the level id is duHast's.** duHast
  carries the offset as the display STRING `"2700"` (rounded millimetres) where
  the contract wants decimal feet, so `utils/surfaces.host_offsets` reads the
  parameter itself. That is not the re-derivation this file forbids — there is
  no measurement to disagree about, only a rendering not to parse. The *level*
  is duHast's and must stay so; that one is the FF&E trap.
- **The plan layer is a DASHED INK ring, and the contrast with spaces is the
  point.** A space draws solid in the accent because it is a *services*
  boundary being held up against the architecture; a ceiling IS the
  architecture, so it draws in the room ink and is told apart from the room
  outline directly beneath it by the dash rather than by colour. Ceilings sit
  BELOW the spaces overlay in paint order: where both are on, the reader turned
  spaces on to compare them, so the services line is the one that must stay
  legible where the two coincide. Like spaces it defaults OFF and its poll is
  gated on the toggle, because it overlays the rooms it sits on and polling a
  hidden overlay would cost every viewer a read for a question most are not
  asking. Unlike spaces it has no model picker -- that exists because a large real project keeps
  one services file per service, and `/ceilings` takes no `?model=` at all.
- **The SVG export draws the zone's layers, and fetches them itself**
  (2026-09-21). The polls hold only the storeys on screen, so `svgExport`
  re-reads each chosen level's layers and runs them through the same
  `storeyElements` join; an export built from the polls would silently drop
  every overlay on every level nobody is looking at. How a layer LOOKS --
  dashes, footprint alpha, theme fallback, the override test -- is
  `renderer/style.ts`, read by both painters: change a ceiling's dash anywhere
  else and the file and the screen disagree. **Saved routes are the one layer that
  is NOT fetched at export**: a route's path already covers every level it passes
  through and sits in the page store (`savedRoutes`), so the export reads it from
  there. What a route draws on a level is `routeDrawingsOnLevel` in `route.ts`,
  read by the screen overlay and by `routeExport.ts` alike -- change it there, not
  in either painter. Open zones are deliberately not exported.
- **`/ceilings`' ETag cursor covers ROOMS as well as ceilings**, which no other
  entity read needs. Attribution derives from the rooms in scope, so a rooms
  push alone changes every answer and a ceilings-only cursor would serve a stale
  304.

## Floors: the second slab, built before it was probed

Floors ship end to end on the ceilings stack (2026-09-13): contract, ingest,
storage, `/floors`, MCP, exporter, pyRevit button and the plan layer. No QA
report. **Probed on House A** (85 floors, building and site documents) **and
measured on a large real project's first export** (2026-09-14: well over a thousand floors in
several interior models, against thousands of rooms; the server attributed it under
the sliver rules since removed, and again after).

- **One stack, not two copies.** duHast's `to_data_floor` is `to_data_ceiling`
  with the category and offset parameter swapped, so everything the ceilings
  bullets above say about the footprint (a list, unioned, holes subtracted,
  empty is a reported state), the phase test, quarantine and the offset read
  holds for floors verbatim. The code is shared to match: `contract::Surface`
  is both records, `service::surfaces` both reads, one ingest path in
  `handlers.rs`, `post_surfaces` / `exporters.surfaces` on the producer.
  What differs is a lookup on `SurfaceKind` or a thin per-entity module --
  list key, schema version, milestone pins. **Adding a third slab
  is a variant, not a copy**; writing `service::floors` beside it is the R1
  failure. `fraction_of_ceiling` was renamed `fraction_of_element` on the wire
  when floors made it a lie; it was never stored, so nothing migrated.
- **Why floors never had a working threshold of their own** -- the history
  behind the single tolerance above. A slab can be a whole plate, where a
  fraction of the element drops every small room: a large real project has rooms 80-100%
  covered by a floor they are well under 1% of (small cupboards and bays under corridor finishes). The 1.5 ft width rule that replaced it needed
  an escape for a narrow floor wholly in one room (House A's hob, stair
  surround, step), and still dropped much of a small water-fountain niche; a large real project's overlaps ran continuously through
  the line. `analyse_floors_probe.py` still re-runs those retired rules, for the
  comparison it was written to make.
- **The storey is the host `Level`, never elevation plus offset** (decided
  2026-09-13). The export carries it -- `level.id` equals the host Level on all
  85 -- and the join uses it. That has a visible cost, accepted: House A hosts
  its roof build-ups (`RafterZone_200mm`, `INS-104`, `INS-106`) on LEVEL 01 at
  +11.3 to +12.5 ft, so BED 01 01.06 "lies on" 7 floors and 3 are its roof; 18 of
  93 attributions come from them. Re-deriving the storey would fix those and
  break ordinary ones -- 20 floors, joist zones and build-ups among them, sit
  up to 2 ft below their level -- and it is the FF&E trap in another field. `height_offset`
  rides every row; filter on it, do not reassign.
- **`OST_Floors` is a room's whole build-up, not its floor.** Joist zone,
  timber build-up, finish, insulation, lawn, paving, driveway, kerb, hob and
  roof layers are all floors on House A, and `Structural` does not separate
  them (the rafter zone and `INS-106` are structural). Which one is "the
  floor" is the consumer's question; nothing here answers it.
- **Model-scoped holds on House A and on a large real project's fit-out models.** House A's
  site document holds 16 landscaping floors and no rooms, which report no room
  correctly. Its export put every floor in an interior model beside its
  rooms, and nearly all attribute; the few roomless ones are one floor type. None
  is `Structural` -- these are finishes. **The base-build question is still
  open**: the export did not include the base-build model, so whether its slabs live
  there, beside no rooms, is unmeasured.
- **The footprint is wrong on some floors, upstream, measured.** Check which
  duHast the extension runs before touching `room_m`:
  - **Holes exported as islands** on 2 floors, which the union fills back in
    (a travertine pool surround at 558.6 against Revit's 289.1 sqft). Cause
    confirmed by re-running duHast's own classifier on the exported rings:
    `geometry.adjust_delta` returns `+2` without the x-intercept test The
    Building Coder applies to `+2` and `-2`; corrected, it gives Revit's area to
    0.1 sqft. **Fixed upstream 2026-09-13 and confirmed in Revit**: re-probed
    with the self-check passing, those two floors export one piece with holes at
    exactly Revit's area and no other floor's geometry changed. The surround had
    been attributed to POOL EX.03 at 99.8% of the pool; the pool is in its hole.
    Snapshots exported before the fix keep the filled holes until re-exported.
    The same code classifies CEILING loops: no House A ceiling changed, and on
    a large real project's re-export (2026-09-14) **a few ceilings reclassified an island as a
    hole**, the rest identical to float noise. Owners barely moved, but coverage did:
    one ceiling's overlap with its only room fell sharply, because the old export had filled its void.
  - **Sloped and shape-edited floors lose area**: 20 floors export under 90% of
    Revit's area, 7 of them nothing -- mostly site lawn, road and driveway.
    `get_unique_horizontal_faces` skips non-planar faces and admits
    near-vertical ones (51 sliver rings), and `pair_faces_by_area` pairs any two
    faces of equal area wherever they are.
  - Edge orientation (arcs tessellated against the loop) is NOT a measured
    problem: one crossing ring, on one floor.
- **The plan layer is a DOTTED ink ring below the ceilings.** Room outline,
  ceiling and floor can share a line, so they are told apart by stroke pattern
  (solid, dash, dot) and dot duty cycle rather than colour. Off by default, poll
  gated, no model picker, `/floors`' ETag covers rooms -- the ceilings reasons.

## Blueprints: a room's layout as recipes against its edges

Built: the store, capture, the resolver (blueprint + another room -> placements and findings)
the blueprint viewer (`/blueprints/`), the assign view (the same page, "Assign to rooms"), the
assignment store and the HTTP/MCP reads and writes, a Blueprint tool in the main viewer (below) and per-item overrides
(below). **No mirrored copy, on purpose: handed families make a reflection wrong in ways that look right, so a person
authors the other hand as its own blueprint.**
The reasoning and the measurements behind every rule below are in
[`PLAN-blueprints.md`](docs/PLAN-blueprints.md) and its stage 0 note; what is expensive to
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
  target room's, so a rectangle blueprint fits only 4-edge rooms and anything else is `edge_count_differs`; the box
  tool in the main viewer does not care, and "Room outline" in the viewer gives back the old shape in one click.
  Existing blueprints keep the outline they were made with. The box draws in `[appearance] blueprint_box` (a blue).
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
  /projects/{id}/assignments/{assignment}/audit`, MCP `audit_assignment`; plan: [`PLAN-blueprint-room-state.md`](docs/PLAN-blueprint-room-state.md)).
  Hosts only (a nested component is its host's), matched by the project's `tag_type_code` and then by place (Hungarian, never greedy
  nearest), judged by `[blueprint_audit]` (5 mm in place, 600 mm same item, 5 degrees). **Nothing records what Revit placed**, so every room
  is `empty`, `untracked` or `cannot_judge` and a verdict is an inference, never a proof; the ledger-only verdicts, a nested instance's
  own properties (`component_edited`) and height are not built. What is expensive to get wrong:
  - **The only item and the only element of a code pair at any distance** (`Verdict::paired_by` = `count`), so a bed moved across the room is `moved`, not `missing` plus `extra`; with several of a code the near tolerance stays. It is an inference and the panel says so. **An element id does not survive what a person does in Revit** (measured 2026-11-29: Rotate with *Disjoin* or *Copy* ticked makes a new element, new id and `UniqueId`, and deletes the old one's tags; with both off the id holds, and the plug-in's `MoveElement`/`RotateElement` keep it), so the type code plus place is the pairing and an id is only ever a hint. **Pairing by element id is NOT built** and waits for the ledger: when it is, it applies to the blueprint's own source room only (an item's id is the element id in the room it was captured from).
  - **"Level-based or work-plane on a level" needs BOTH facts, measured on a real model (822 instances): the family's `FamilyPlacementType`
    (`Item::placement_type`) AND the host (`Item::host`).** The placement type alone accepts about 90 face-hosted work-plane items; `host`
    alone accepts wall-hosted and line-based ones, whose `Host` is empty; a work-plane family must name a `Levels` host. `blueprint_audit::supported` is
    the one rule, applied to a layout item and a room's element alike. The `Host` DISPLAY parameter is not used (it says "Floor" on 136
    level-based items). **Absent means cannot tell, and cannot tell is `unsupported_host`**, so a snapshot pushed before the field existed audits
    as "nothing judged" (the House A sample used to, before its 2026-11-29 push, and `sample_data` now pins the judged case).
  - **A blueprint item with no recorded hosting** (`BlueprintItem::hosting`, filled at capture since 2026-11-28) is judged by its class: a wall device is
    unsupported, a free item is ASSUMED level-based and counted in `placement_assumed`.
  - **The kit check compares what a host's family brings with it, by depth, family and type, never by element id** (`KitPart`,
    `blueprint_capture::kit_of`). A right-place host whose parts differ is `kit_differs`, never `in_place`, and is reported only: a nested
    instance changes through its host alone and a family reload is refused (reloading changes every instance in the model and may move
    tags). **`None` is "not recorded", never "no parts"**: an empty `sub_components` is left out of the JSON, so an item with no placement type
    (exported before nesting was read) reads `None`, and an unknown kit is `kit: unknown`, never agreement.
  - **`no_code` and `unsupported_host` are flags and nothing else**: no match, no suggestion, no action. A project with no `tag_type_code` is refused,
    because flagging every item `no_code` would be a wrong answer dressed as a finding.
  - **The viewer's Blueprint tool has an **Audit** chip for a room that has an assignment (`AuditPanel`, rows and wording in `viewer/auditRows.ts`): the verdicts grouped, each group saying what an update does about it (only `moved` and `missing` are acted on). It reads on open and on Refresh, never on a timer. A row with an element id selects that element (the plan marks it, the inspector names it, the zone goes to the room's storey and pans to it); a missing item is not in the room, so its row does nothing. **Driven in headless Chromium on House A (2026-11-29; not by a person).**
  - `placement_type` and `unique_id` come from duHast's `get_item_facts`** (an older duHast returns neither and the extractor sends neither). **Not run in Revit.**
- **The revision diff and the impact read are dry runs, derived on every read and stored nowhere** (`service::blueprint_diff`, `service::blueprint_impact`; `GET
  /projects/{id}/blueprints/{blueprint}/diff` and `.../impact` with `revision` or `pending` (a pushed revision BEFORE it is accepted), MCP `diff_blueprint`, `impact_blueprint`).
  The diff pairs items by id and then, for what is left, by family, type and nearness in the blueprint's frame (`matched: by_position`, a guess, counted); `kit_changed` is
  said only when BOTH revisions recorded a kit. The impact read resolves the target with each assignment's own mapping, overrides and additions, audits the room against it
  (`audit_content`, the audit read's own comparison) and plans only what needs no ledger: `add` (a missing item), `move` (the right element near its place) and `report`.
  **No element is planned for removal, retype or replacement until the ledger exists**, and a held nudge (`override_stale`) makes the room `needs_decision`, never a silent carry.
  The blueprints page's **"Update assigned rooms"** (`Impact.tsx`, rules in `approve.ts`) is the approve flow: it lists the impact, ticks rooms (never one with a held nudge), then accepts a pending revision, re-pins each ticked room keeping its own mapping, nudges and additions, and queues an `update_room` task per room (a dry run unless turned off). **Driven in headless Chromium on House A (2026-11-29; not by a person).** The plug-in runs the task it queues (`update_room`, below).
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
    The assign view adds, edits and previews them (`blueprints/additions.ts`), writes nudges in the item frame, and answers a held nudge with "keep it on the new recipe" (forget `base`; the server stamps afresh) or "drop it". **Not driven in a browser.**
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
  category; absent means unread, never guessed. **Not yet run in Revit.**
- **Capture reads the whole project's FF&E** (`assemble_items`, unscoped by storey) and keeps
  the room's items, so on a large real project it costs a few seconds. Narrowing it with a storey scope is the
  obvious fix and has not been needed yet.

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
pure arithmetic. **The item-placing half (`apply_*`) has not been run in Revit**; the sheet handler has (below). The `update_room` kind is built on the server, the tasks page and the plug-in (items or
locations only, a dry run unless turned off, made from an assignment, no sheets or tags). **The SERVER compares and the session checks**:
`update_from_assignment` audits the room (`blueprint_audit`) and the task holds only what it found to do, per item (`TaskItem::action`): `add` a `missing` item,
or `move` the element a `moved` verdict names (`element_id`, `unique_id`, `reach_mm` = the audit's near tolerance). Nothing else is acted on without a ledger
(extra, surplus, foreign, retype, kit) and a finding says how many. It is refused for a room the blueprint does not fit, a held nudge, and a room that already
looks like the blueprint. The plug-in (`room_m/apply_update.py`, pure and tested on CPython; written by `apply_write._update`) re-checks each move against the
LIVE element before touching it (still in the room, the same `UniqueId`, within reach of its place), because the server's snapshot may be older than the open
model, and a failed check is a note, never a guess at another element. A dry run does every check and writes nothing. **Not run in Revit.** The server
leaves an empty list out of a task, so the page reads a task back with its lists filled in. Plan decisions 21 to 26.

- **A populate or update task's phase is its room's model's, never typed** (`tasks_api::model_phase_of`, `AppState::model_phase`): a phase that disagrees with the project would make the session read and write another phase's content, and an overwrite deletes it. A request that still sends one is accepted and ignored; a model with no phase on the server is a row saying so.
- **A task item's `x_mm`/`y_mm` is where the family's ORIGIN goes, never the middle of its footprint** (2026-11-29, found when a dry run measured a bed 427 mm from its place where the audit said 1,246). The resolver and the audit work in the MIDDLE of the footprint (what a recipe was captured from); Revit places and moves the ORIGIN, and for a bed or a desk they are a metre apart, so placing the origin on the middle put the item off by that offset (a socket, whose origin is its middle, hid it). `BlueprintItem::origin_mm` (captured: origin minus middle, in the item's own frame, along its facing then to its left) turns the middle into the origin (`task_build::origin_point`); a blueprint captured before it has none, so its items are placed by the middle and the task says `origin_unknown` (push the blueprint again). A MOVE prefers the audited element's own measured offset (`Verdict::origin_mm`) and carries where the server read its origin (`seen_x_mm`, `seen_y_mm`): the session moves it only if it is still within `SEEN_TOLERANCE_MM` of that, which replaces the old distance reach. The session moves the origin and turns about the new origin, so the footprint's middle ends on the item's middle. **Not run in Revit.**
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
  warning. Items are placed on the room's level with the facing's rotation; wall-hosted ones go on the nearest wall
  within 450 mm; face and work plane based ones are reported, not placed. Instance and type parameters are not applied.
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
- **A person can move a viewport on a queued task's sheet** (`POST .../tasks/{id}/viewports`, `tasks::move_viewports`, the tasks page's drag): a
  create-RLS task keeps `rls.viewport_moves`, the TEMPLATE viewport's id and its centre in paper mm from the bottom left, y up (a set's own frame), which
  REPLACES the list (`[]` puts every viewport back); a set task's views are edited in place (`set_moves`: sheet and view index), since the layout IS the
  task. Queued only (409 otherwise). A move changes where a viewport goes and never its size. The plug-in asks each item for `centre_mm` (`rls_task._moves`,
  `RlsWriter._place_on`; the schedule's is turned back into the upper left corner from the template box's size). The page's preview is the same
  arithmetic (`sheetPreviews.ts`), and a viewport past the paper marks the task with a warning (`sheetStatus`, judged in the page from each queued sheet
  task, never stored). The preview sizes the plan, elevations and 3D views for the room (`fitToRoom`); a schedule keeps the template's size. **The plug-in
  side is not run in Revit, and the drag is not driven in a browser.**
- **A person can aim a queued task's 3D views on the plan** (`POST .../tasks/{id}/cameras`, `task_build::aim_three_ds`, `tasks::replace_three_ds`): the body
  is EVERY heading the task keeps, `{cameras: [{index, direction: [x, y]}]}` (index from 1, a plan heading in the target model's frame; `[]` puts every view back
  to the template's). The server stores `direction` on the `rls.three_ds` entry and works the camera, the walls to hide and the items to see through out AGAIN
  (`rls_three_d::three_ds` takes the aims), from the room's outline the task keeps (`rls.room_outline`, with `rls.doors`: the footprints of the doors that open
  onto or out of the room, read once per request by `RlsReads::doors`; a task made before them cannot be aimed, 400). The template's PITCH is kept and the
  view turned about the vertical; the plug-in does the same (`apply_geometry.aim_xy`, in `rls_task` after the plan's turn: forward and up). The page draws the
  room, its doors and each camera as an arrow with a grip at each end (`SheetPreview`'s `room` and `onAim`; either grip sets the heading, the arrow is then
  drawn from what the camera looks at, a fixed length back), sizes the 3D viewport for the new heading, and zooms (buttons, or Ctrl/Cmd with the wheel; drag
  the paper to pan). A server's 3D index is 1-BASED: the preview once matched cameras from 0 and drew none. **The plug-in side is not run in Revit and the grips
  are not driven in a browser.**
- **Different coarse edge counts place nothing** (the blueprint rule) and say so as a finding; the sheet is still made.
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
(`view_ports_to_data` calls `get_tags_in_view` for those two; a section or 3D view's tags are not exported). **Not run in Revit.** **A nested component is tagged only when the library has a rule for its type code** (2026-11-07, `rls_tags::plan_tags`, `RoomItem::nested`): the task reads the room's items with `ItemScope::with_components`, whatever `[ffe] nested_components` says, because a person may tag a part (House A's WC: the shower rail `HYTP-100` nested in the shower), and that tag is the evidence the part is worth tagging; a part nobody tagged (a handle) is left out entirely, never a candidate nor listed untagged. Tagging a nested element from the plug-in **works in Revit** (2026-11-08). Computing it reads the project's FF&E (seconds on a large real project), so a request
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
The handlers take a prompts object (`_Asking` for the button), never `forms`. **Not run in Revit.** **A run with a failed or aborted task is not clean** (`task_session.not_done`): each is said as a [FAILED] line and the Result goes red,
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
  `SECTION_MARGIN_MM` (x and y are the plan crop's when the task carries `plan_crop`). A sheet with no room, or exported before, gets the room's box plus the margin all round, as before. **Not run in Revit.**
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
  default. The annotation crop cannot be smaller than the view crop (least offset 1/8 inch on paper). The preview does not draw it. **Not run in Revit.**
- **The viewport type is a setting** (`viewport_type`, "Viewport type": the model's viewport element types, e.g. "Title w Line"), optional, applied to the plan, elevation and 3D
  viewports (the schedule is a different kind of sheet item); not set means Revit's default type. **A viewport type has no category** (a collector by category finds none, measured in Revit): they are listed by asking existing viewports for their valid types (`rls_settings.viewport_types`: the union over the first viewport of each kind of view, since what is offered can depend on the view), so a model with no viewport at all lists none. A chosen one the model lacks aborts a task and is flagged by `validate`.
- **`Level.Elevation` is a SHARED coordinate, not the model's own** (confirmed in Revit on the Rumpus model: `Elevation` 110250 mm, `ProjectElevation` 450 mm, the shared elevation
  at the internal origin 109800 mm). Views, crop boxes (origin z 0, so a crop's y is a height in the model) and geometry are in the internal frame: the room's floor and the template
  elevations' crops are at 450 mm. An elevation bottom built from `level.Elevation` came out 109.8 m too high. `rls_write` therefore takes the level's z from the room
  (`_level_z_of`: its bounding box bottom minus its Base Offset, which is the internal frame whatever the survey point) for every z it writes; `Level.ProjectElevation` is the
  documented alternative ("relative to project origin"), not used because that origin is not defined as the internal one. `apply_write` (item placement) still uses
  `level.Elevation` and has not been checked against this; neither has the level elevation duHast puts in the rooms export.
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
  duHast nothing new. **The turn has not been run in Revit from a task**, only the duHast functions.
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
  placed whole on several sheets, once on each ("Place again"; decided 2026-11-14: repeated, never split). A paper
  change moves nothing; what no longer fits is a finding. **A view too big for the paper at all** (the plan of a large set at
  1:50) is its own finding (`too_big`), red and first, whether placed or waiting, naming the smallest A size that holds it or saying none does. The drawable area is the sheet less `MARGIN_MM` until the title block's is known.
  **How many slots a marker has is its elevation mark family's** (eight on House A, four on a real project, whose set failed at slot 4). A task's
  slot numbers count the marker they came from, so the plug-in maps them onto the new marker's `MaximumViewCount`
  (`apply_geometry.marker_slots`): a set's are the server's, of eight; a single room's are the template marker's, whose size no export
  carries, so it is read from how far apart the views look (both directions, four to eight and eight to four). A view facing the wrong way
  is a note. **Not run in Revit.**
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
  marker needs a plan view): a planner warning. **Not run in Revit.**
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
  the plan view). **`extractor/duhast.lock` is at `b8abb062`** (2026-11-28: duHast release `v1.0.7+net8` plus PR #137, line-based instances exported as items at their curve's midpoint with `location_curve`, and PR #138, `get_item_facts` returning the family's `FamilyPlacementType` and the instance's `UniqueId`; it carries PR #116, `views_crop.rotate_view_crop` and a turned 3D section box), which has all of these and `Family/family_instance_create.place_a_line_based_detail_family_instance_in_view` for the 2D grid; `-DuHastPath` is for a duHast newer still.

## Tag rules: where a tag goes, learned from tags in Revit views

Built: the observations endpoint, the rules store (`tag_rules`, `tag_rules_api`), MCP reads (`list_tag_rules`,
`get_tag_rule`), tag rules carried in a task, and the pyRevit side (the sheet read takes tags out of the sheet,
`room_m/sheet_tags.py`, and `post_tags.py` sends them). The tag classes and their reading from Revit are in duHast
(`Data/Objects/Collectors/data_tag*.py`, `Revit/Annotation/Export/to_data_tag.py`). **Not run in Revit, and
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
  longer sets one. **Not run in Revit.**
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
  (1 front, near 0 side); tag rules do not yet key on it. **Not run in Revit**: the depth is read as minus the crop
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
  generic run driver has no per-entity choosing step. **Not yet run in Revit**: the pyRevit
  side was checked for syntax, ASCII and duHast-import closure only.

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
again.** A set task colours every room of its set under "Room tasks". **The plug-in side is not run in Revit.**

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

## Serving a closed network: how Revit on another computer reaches the server

- **Loopback is the default and leaving it is an explicit opt-in**: `--bind 0.0.0.0` (or `ROOMMATE_BIND`; an
  address, never a name; IPv6 works). The server has **no authentication** and `/api/settings` writes project files, so
  this is for a network the operator trusts, never the internet. A non-loopback start prints the addresses to type
  (this machine's primary IPv4 and `<name>.local`) and a one-line warning. `src/network.rs` is the module.
- **The `Host` guard stays on off loopback, and that is the part that is easy to break.** A request from the Revit
  machine says `Host: 192.168.x.x:5151`, which the loopback-only guard refused. A network bind allows IP literals
  (a DNS-rebinding page cannot present one), this machine's own names (`mac`, `mac.local`) and `--allow-host` names
  (repeatable or comma separated, `ROOMMATE_ALLOW_HOSTS`); a Host naming any other domain is still a 403, on reads and
  on the settings writes. Do not widen it to "any Host" because a LAN client was refused: list the name.
- **CORS is irrelevant to the pyRevit side** (it is not a browser); a browser on the other machine loads the viewer
  same-origin from the server's address.
- **The macOS or Windows firewall is the usual reason a correct setup does not connect**: allow incoming connections
  for the binary, and use a fixed address or the `.local` name. A tunnel (`ssh -N -L 5151:127.0.0.1:5151 user@host`)
  needs none of this and keeps the server on loopback.
- **The pyRevit side takes the server from `room_m/server_config.py`, resolved when a request is made**, first match
  wins: the `ROOMMATE_SERVER` environment variable, the **open model's own settings** (extensible storage in the project
  file, one JSON text field with a `version` and a `server` key: `room_m/project_settings.py`), `server.json` in
  `%APPDATA%\RoomMate`, and then **nothing**: no silent loopback default any more. A computer that has never been told
  gets `ServerNotSet`, whose message points at the **Server** button (`local` there chooses this computer on purpose;
  `reset` forgets). The button checks the address answers, then writes the model AND the file, so a model carries its
  server to whoever opens it and a model without one still works from the file. The model's copy is shared by everyone
  and travels with a copy of the file, which is why it is only the second source. A typed address gets the default port
  5151 when it has none. **Every `post_*` module holds a PATH** (`/rooms`), joined to the base URL only in `post_common`
  (the project fetch and `_post_content`, which report `ServerNotSet` as a failed push, never raise): a module constant
  would freeze the address for a pyRevit session that stays open for hours, and `scripts/check_extension.py` fails on a
  literal loopback address anywhere but `server_config.py`. Every run prints which server it used and why
  (`provenance`); an unreachable one names the URL and the usual causes. Not run in Revit (the extensible-storage
  read and write are the untested part)

## The model id is the central model's name, never a local file's

`doc.Title` of a workshared local file is `<central>_<Revit user name>`, so each person pushing one model made a model of their own (House A's
sample still holds `Building_BF_Framing_jan.r.christel`). Every id the plug-in sends (the push envelope, a sheet's `document_title` and room link,
a blueprint push, a task claim) is `room_m.model_name.model_id(doc)`: the central file's name from `GetWorksharingCentralModelPath`, without
`.rvt`, falling back to the title with `_<Application.Username>` removed. Not workshared, cloud and detached models keep their title: a cloud title
carries no user name (checked in Revit), and a detached copy must not replace the central model's data. **Never send `doc.Title` as an id again.** Data pushed under a local file's name
stays under it until `scripts/rename_models.py` is run on the store (server stopped; `docs/REVIT-BUTTONS.md`, "Renaming models already
pushed"). **A new place that stores a model's name must be one that script rewrites** (a `model_id` or `document_title` key in an authored
JSON file is; anything else is not). **Not run in Revit.**

## Traps in the door export

- **`±1e30` is not geometry.** duHast used to return Revit's *uninitialized*
  `BoundingBoxXYZ` for a door it could not measure, and its own guards passed,
  so it arrived looking plausible. The producer drops it and sends empty
  `loops`; the door is still pushed, because it has real room references.
  **Keep the guard, but do not trust the story that came with it.** It was read
  as "these two families have no 3D geometry" — and that was never true. With
  duHast's geometry walk fixed (2026-08-07) both `2040x620x40` doors measure
  5.10 × 0.13 ft like any other. The sentinel was a *symptom of the bug*, not a
  property of the families, and every current House A door has a footprint.
  Old snapshots on disk still carry empty `loops`, which is why the guard and
  the empty-`loops` handling stay.
- **Never read `from_room`/`to_room` from the export.** They are per-phase
  arrays tagged with a `phase_id` that resolves against nothing on the wire. The
  extractor reads `FamilyInstance.FromRoom[phase]` from the Revit API instead.
- **The door's footprint IS trustworthy now, and the extractor must not
  re-derive it** (fixed upstream in duHast, 2026-08-07). It used to arrive as a
  world **axis-aligned** box — right on an orthogonal wall, an upright rectangle
  lying across a slanted one otherwise. Two attempts to fix it *here* both
  failed, and both are worth knowing so nobody writes them a third time:
  - `GetOriginalGeometry` + `GeometryElement.GetBoundingBox()` gets the angle
    right and the size **badly** wrong — measured ×1.97 along the wall and
    **×9.87 through it**, every door of one type reporting an identical box.
    That is the family *symbol*: uncut by its host, and `GetBoundingBox()`
    counts curve objects, so the plan swing arc is in the measurement.
  - Reconstructing the rectangle from the axis-aligned box is impossible, not
    merely hard: two extents plus an unknown angle is three unknowns against
    two measurements, degenerate at exactly 45°.

  The real fix was in duHast (`get_oriented_bounding_box_from_family_instance`):
  measure the *instance's* solids in the *instance's own frame*, and carry the
  placement on the box `Transform`. **If a door footprint ever looks wrong
  again, check which duHast the extension is running before touching
  `room_m/`** — an extractor that computes its own footprint silently discards
  whatever duHast sends, which is exactly how a correct duHast fix produced a
  byte-identical bad export.

## Passages: a drawn line is the record, the crossings are derived

A passage joins two rooms on ONE storey by a straight line a person drew
(2026-10-12), for a way through that no door and no shared wall shows.

- **Stored: the two clicks and the two rooms. Never the crossing points.** The
  points where the line leaves the first room and enters the second come from the
  outlines at read time (`connectivity::passage_fact`), so a passage follows its
  rooms when they move, and a click that no longer lies inside its room is a
  reported `reason`, not a stale edge.
- **A save that leaves out `passages` KEEPS them**, as `routes` does and for the
  same reason: a client written before the list existed sends none, and reading
  that as "empty" would delete them all. Only an explicit `[]` clears. Every body
  builder in `viewer/connections.ts` carries the list for the same reason.
- **It is not deduplicated against a door.** A zone or link is skipped when a door
  already joins the pair; a passage is drawn on purpose, and the stated width
  beside a door's estimated one is exactly when both should stay. Width and height
  are the author's; absent is unknown, so a size check lets it through and counts it.
- **Two ports, not one.** An `Edge` has `point` (on room `a`) and `far_point` (on
  `b`); anything that walks an edge in either direction goes through
  `Edge::length_between` / `crossing_from`, never `e.point` alone.

## Reach: a distance field, not a route

`POST /projects/{id}/reach` / `get_reach` lays a grid over the plan and gives each
cell the walk from the nearest of several start points (a hose reel's coverage is one use, an exit's travel distance another).
The viewer draws it as a heat map (below).

- **It is the router's own graph and walk, never a second one.**
  `connectivity::build_graph` is shared with the route read and `routing::field` is
  the same port network run from every source at once, so a cell's distance and a
  route's length agree. Don't give reach its own adjacency or its own in-room walk.
- **Three cell states, and they are different facts.** `-1` no room, `-2` a room
  beyond the limit or one nothing reaches, else whole mm. "Beyond" is deliberately
  not a number: the search stops at the limit, so a longer distance was never
  measured. A room no door, zone or passage reaches is `reached: false`, a finding
  about what is connected (a large real project's ground floor can have over a thousand rooms in no multi-room component,
  so a source there covers little until zones and passages are authored).
- **`ignore_cuts` is a scope switch on the graph, not a filter on the answer.** It
  empties each open zone's `disconnects` and `hub` before the zone edges are made
  (`ConnectivityScope::ignore_cuts`). A cut says where a person routes; a coverage question is not
  bound by it. The routes read never sets it.
- **Two methods, `exact` (default) and `grid`.** `grid` is Dijkstra over each room's
  cells seeded from the same port distances: the lattice approximation (a large real ground floor: median a fraction of a percent, worst +14%
  long; changes with spacing), offered to compare against. Only `exact` agrees with a route.
- **The heat map is a GL mesh between the element layers and the labels.** One
  translucent quad per COVERED cell (`renderer/reach.ts`; `-1` and `-2` are left
  bare so the plan shows), painted above doors/windows/FF&E and directly below the
  labels, with the reader's opacity in the vertex alpha. It is not pickable. The
  tool is per zone (`ZoneRow.reach`), exclusive with route and open-zone editing
  because all three claim a room pick; it is measured on a button, never on a
  keystroke, and any change to what is asked clears the answer so a stale map never
  shows.
- **The SVG export draws it too, from the answer already in hand.** `renderer/svg/reach.ts`
  paints it between the element layers and the labels, as the screen does, and the
  export reads `zone.reach.result` rather than asking again: the answer holds every
  storey the walk touched, so each exported level takes its own grid and a level the
  walk missed draws none. The walk is cut into 24 bands, one path each (a file with
  one element per cell would be tens of thousands), and a legend states the scale.
- **Tags: route hops and reach cells, each its own zone toggle, both default OFF**
  (`ZoneRow.showRouteTags` / `showReachTags`, in the Layers menu; the SVG export reads
  them like every other toggle). A route tag is a hop's length and, in brackets, the
  walk from the start to the END of that hop (`routeHops`): the lengths are the
  server's (`step.length`, and what is left of `distance_ft` for the last leg), never
  re-measured from the polyline, which only says where on the plan a hop lies. A
  reach tag is the cell's walk in metres (`reachTags`), thinned by whole rows and
  columns only past a budget (4,000 on screen, 20,000 in a file) so a fine grid cannot
  build an unbounded number of text objects. The GL tag container is NOT moved by the
  scene: like the labels it needs the view transform set in `#pushView`, and without
  it the tags exist, report in `debugState().order` and draw nowhere.
- **A saved reach is the request, never the grid** (`connections::SavedReach`, in the
  connections document beside routes). Start rooms with their clicked points, the
  walk and grid in mm, method, `ignore_cuts`; the map is measured again when shown,
  so it follows the doors, zones and passages. A save that leaves out `reaches`
  KEEPS them (the routes rule), so only the reach panel sends the list. The numbers
  are checked by the same `reach::params` and `Method::parse` the read uses, so a
  saved reach cannot hold a request the read would refuse. In the viewer, "show" in
  the left panel loads it into the reach tool of the zone a pick last went to and
  measures it (`reachMeasure.ts`, shared with the bar's Measure): the map is a zone's
  state, not a second overlay, which is why two zones can compare two saved reaches.
- **One storey at a time.** Vertical edges are skipped: a walk on one plate does not continue by lift.
- **A room too small for a cell is judged on its inside point**, so a cupboard
  still gets a verdict. The grid's origin is a whole multiple of the spacing, so
  two reads at one spacing share cell edges.

## Linked models: one frame, one storey rule

Both were reported as five separate viewer bugs on a large real project and are one cause each.

- **Geometry is placed into a PROJECT-LOCAL frame at read time, never into
  shared space.** `model_to_shared` rode the envelope for a long time with
  nothing applying it, which is invisible while a project's models share an
  origin (a real project's architectural models can agree to six decimals) and glaring
  when they do not (its services models sat hundreds of feet away, so the spaces
  layer drew beside the plan). `service::placement` composes `anchor⁻¹ ∘ model`
  in f64; the survey translations cancel and what is applied is a small local
  delta. **Do not "simplify" this to placing everything into shared space.**
  Shared space is the survey grid — a real one's is a national grid such as MGA, 2.06e7 ft — and the GL
  renderer uploads world coordinates as `Float32Array`, where that magnitude has
  a ULP of 324 mm. Measured, not feared. The anchor is `[project]
  anchor_model`, else the lexicographically smallest model id per project, and
  it must stay request-independent: it comes from `model_index()` because that
  is the only source all five entity reads share, and five reads disagreeing
  about the frame means doors that do not sit on rooms. The anchor's own
  geometry is untransformed, which is why House A and the golden SVGs did not
  move.
- **Which model is the anchor cannot make the geometry wrong.** Every model is
  mapped through the same rigid `anchor⁻¹`, so the choice moves the whole plan
  as one piece and never changes how models sit relative to each other — even
  if the anchor's own `model_to_shared` is misregistered. `anchor_model` exists
  for the two things that *do* leak out: exported coordinates (SVG, `/areas`)
  come out in the anchor's frame, and the derived anchor shifts if a
  lower-sorting model id is ever pushed.
- **`ModelEntry::placement` is an index fact, filled at push time and
  backfilled once at startup.** `bootstrap::backfill_placements` exists because
  every snapshot already on disk predates the field; without it the fix would
  only reach data pushed after the upgrade. It skips a model that already has
  one, so it costs a manifest read per project after the first run.
- **An element joins a storey by NAME + ELEVATION, never by level id.** A
  `Level.id` is per document; the level picker is built from `/rooms`, which has
  already deduped ids across linked models. Comparing the two directly fails
  silently in two directions — a model that lost the dedup race has every
  element dropped, and a model with no rooms (a facade package) contributes no
  canonical id at all, which is why a facade package's external doors were invisible on
  every level. The rule is `src-js/renderer/storey.ts`, shared by all four
  element layers, and it deliberately mirrors `rooms::dedup_levels`. Elevation
  alone is not enough: a car park stacks "C 00" at the hospital GROUND's
  elevation. Every element read carries `levels_by_model` for it.
- **Element reads fetch only the storeys on screen, and the server's filter
  must stay a SUPERSET of `storey.ts`** (2026-09-17). The viewer sends
  `storey_elevations` + `storey_level_ids` for every zone's storey;
  `entity_scope::StoreyScope` keeps an element within `LEVEL_EPS_MM` of any
  requested elevation, keeps by id for a model declaring no levels, and
  narrows nothing when no model declares any. It never re-implements
  `onStorey`'s name-and-elevation rule, because that rule's fallbacks are
  decided over the whole payload: **change the rule in `storey.ts` and
  re-check the superset**, or a "(by elevation)" layer silently loses
  elements. On a large real project `/ffe` is over a hundred MB for every storey and a small fraction of that for one.
- **An `EntityPoll` revision only vouches for the URL that produced it.** A
  storey switch or `?building=` changes the body and not the contributing
  snapshots, so the revision stays equal; the poll treats a changed URL as a
  new scope and drops an answer whose URL moved in flight. A null URL (storeys
  not knowable before the first rooms payload) skips, so nothing asks for
  every storey on first load. The room contents panel says "storey not on
  screen" for a room whose storey no zone shows, rather than "none".
- **A room's label is placed from its REAL outline, by `renderer/labelPlacement.ts`
  (`placeLabel`), in both painters.** It went at the area centroid, sized by the
  bounding box: for a T or L the centroid can fall in the notch and the box is far
  wider than the arm the text sits in. Now: the pole of inaccessibility (holes
  excluded), the text centred on the open stretch around it, the font shrunk until
  the block is inside the outline. On a large real project's busiest level many labels spilled
  before and none do. Never drops a label (a circle of radius `d` always fits), and
  caches per room so a repaint does not search again. The SVG goldens moved with it;
  change the rule there and nowhere else, or the file and the screen disagree.
- **FF&E's model choice is a set of checkboxes, as exclusions** (`ZoneRow.ffeModelsOff`,
  under the FF&E entry of the Layers menu once there is more than one model). Spaces
  pick one model; FF&E comes from several fit-out packages at once, so a zone draws
  every model unless it is unticked, a model pushed later is drawn by default, and
  unticking all draws none. Like spaces it is presentation: the read stays unscoped
  and the filter is applied at paint and in the SVG export (which names what is left out).
- **Element tags are the room label's placement on the element's own outline**
  (`renderer/elementTags.ts`, `[tags]` in settings, one entry per FF&E / spaces / ceilings /
  floors; toggled per zone in the Layers menu, default OFF). Text is resolved by the page
  (`viewer/elementTags.ts`: `$id`, `$name`, `$type_name`, else a property, instance then type),
  and placed by `placeLabel` on the footprint: a space's rings, the LARGEST piece of a
  ceiling or floor, an item's footprint or else the marker it is drawn as (so such a tag is
  tiny, because the object is). GL and SVG share `placeElementTags`. A large real project's ceilings and
  floors carry no `type_name`, so the default `$type_name` prints nothing there until a
  property is named.
- **Settings that name a property are checked against the data** (`settings_check`, logged
  once at startup and returned as `findings` on `GET /api/settings/projects/{id}`; the
  page puts a red triangle on the setting and its section). Room label, colour plans,
  hover and element tags are covered. A name counts as present if it is in the dictionary
  (last line) of the latest snapshot of that entity in any model; **"cannot tell" is never
  a finding**: nothing stored for the entity, a pre-dictionary snapshot of anything but
  rooms (rooms are parsed), `$` tokens. A finding never refuses a load.
- **A layer that could not resolve exactly says so on its own toggle.** The
  "(all levels)" / "(by elevation)" suffixes are the point: a fallback nobody
  can see is the failure mode this area keeps producing.
- **The building picker has an "All buildings" option and defaults to it.**
  `?building=` scopes an opening or item *through the room it is attributed to*,
  so a homeless element — every window and external door in a facade package —
  matches no building. With every option naming a building there was no way to
  ask the unscoped question, and half of "I can't see any external doors" was
  that.

## The FF&E level came from geometry, and that was the bug

Same shape as the door footprint above, same lesson, different field.
`duHast.Revit.Family.Export.to_data_item` derived an item's level by walking to
the nearest level at or below its bounding box, and **ignored the level the
modeller assigned** — which the same export was already sending in
`instance_properties`. That is right only for a model whose levels are exactly
its storeys. A large real project's interior models carry reference levels mis-elevated onto
other storeys' heights (a spare level at another level's height), and most of the
items in one model exported onto a floor they were not on.

Fixed upstream 2026-09-07 (`get_item_level_data`: authored first, the walk only
for an item that states no level — which is what it was written for, a
face-hosted family). **The extractor must not re-derive it**, for the reason it
must not re-derive the door footprint: computing a level in `room_m` would
silently discard a correct duHast and produce a byte-identical bad export. If an
item draws on the wrong level, check which duHast the extension is running
first. **Snapshots exported before that date still carry the geometric level**
and will keep drawing on the wrong storey until they are re-exported.

## `crates/drofus-mcp`: a standalone MCP server for dRofus

A workspace member so CI builds and tests it, and **the installer ships its `drofus-mcp.exe`** beside `mcp.exe` (`installer/build.ps1`,
`roommate.iss`, `README-INSTALL.txt`). Shipping it is the only coupling: it depends on nothing else here (no path dependency, no
`workspace = true`, its own lint table, no import of `roommate` or `roommate-shared`), so the folder can be copied out and become its own
repository. `scripts/check_drofus_standalone.py` (a CI step) fails if that stops being true. It has 89 read tools over the dRofus Project API,
API-key authentication and a write-approval gate that no tool uses; **untested against the live service**. Like `mcp.exe` the installer
does not register it with a host, and the API key is the user's, supplied in the host's env. A session working on it follows
`crates/drofus-mcp/CLAUDE.md` and touches nothing outside the crate. It is separate from `src/bin/mcp/` (the roommate data server) and from
the `reference` module (dRofus as uploaded CSV).

## Which document wins

[`docs/README.md`](docs/README.md) indexes everything. **The strategy docs hold
only what is *not* built; the code documents what is.** Shipping a feature
includes deleting its description from the strategy doc — and does *not* mean
growing the doc comment to compensate. The rule and its failure modes are in
[`CODING-CONVENTIONS.md`](docs/CODING-CONVENTIONS.md) under "Code documents what
is built"; read it before adding prose to a `STRATEGY-*.md`.

Docs that cite code name the *symbol*, never a `file.rs:NNN` line, because lines drift.
Search for the symbol.

## Verify before claiming done

```
cargo test
cargo fmt --check
cargo clippy --all-targets -- -D warnings
```

All three are CI gates; clippy runs with `-D warnings`, so a warning is a
failure. Frontend changes are verified by driving the page, not by reading the
diff — a bug shipped this week was only visible after expanding a panel.

**The sample project is `samples/house-a/`, and a test keeps it current** (`src/sample_data.rs` boots the server on a copy and reads
every entity, both milestones, the blueprint and the task its assignment makes). Nothing in it is edited by hand: the snapshots are what Revit
pushed and the authored data is made by calling the server (`scripts/make_sample.py`). If that test fails after you changed a stored format,
re-run the script and commit what it writes. `data/` and the authored folders under `settings/projects/` are local runtime data and ignored.

**Stop every server you start, as soon as you no longer need it.** That covers
`preview_start`, a background `roommate.exe`, and `npm run dev`. Nobody else
starts them: a server still running on :5151 was started by *some* session,
and it keeps serving whatever it loaded at startup (settings are not
file-watched). So before you stop one, check it is yours; another session may
be driving it. Measure against a second instance on its own `--port` and a
copied store rather than restarting a shared one.

**Touched `src-js/`?** Then also:

```
npm run typecheck && npm test && npm run build
```

`npm run build` is not optional. `static/vendor/renderer.bundle.js` is a
**generated file that is committed** (so a fresh clone plus `cargo run` works
with no node installed), and `.github/workflows/frontend.yml` rebuilds it and
fails if the committed copy disagrees. Forgetting it means a red PR, or worse a
green one serving a stale renderer. The same build, and the same gate, cover
`static/settings/`, `static/reports/` and — since the viewer moved to React on
2026-09-20 — `static/index.html` with `static/viewer.js` and `static/viewer.css`.
**Every page is generated now**: `static/` holds no hand-written HTML, and the
only hand-written files left in it are `common.js` and `tokens.css`.
The viewer's own Vite config writes into `static/` itself, which is why its
`emptyOutDir` is false and must stay false — emptying that directory would
delete the other three pages and the shared scripts. The settings page was the
first of these, on 2026-09-12. Two things that page did are worth remembering, because they are what
the replacement is shaped to prevent — it rebuilt the settings JSON field by
field on save (so it silently emptied every milestone's door, window, FF&E,
space and ceiling pins), and it had no controls for seven settings, which is why
`merge_over_stored` exists.

**Changed a settings type in `crates/roommate-shared`?** `cargo test` rewrites
the TypeScript the settings page reads (`src-js/settings/generated/`,
ts-rs), those files are committed, and `rust.yml` fails if the committed copy is
stale. So a Rust field added without re-running the tests is a red PR — and a
field added without a control on the page is a type error there, which is the
point: the page could not silently stop exposing a setting.

**The settings page's defaults are `src-js/settings/defaults.ts`, once.** A new project
starts from every setting at its Rust default, and the sections import the same
constants as their fallback; a second copy in a section is how page and server drift.
A save WRITES every section, defaults included (`Settings::fill_defaults`, in
`save_project`), so a file lists what the project runs on; the cost is that a later
change to a default does not reach a project already written. Only a setting whose
default is *none* stays absent, since TOML has no null. Each section is a `<details>`
expander (`Block`), closed except Identity, and stays mounted while closed.

**The UI framework is React, and that was measured, not preferred.** Rust+WASM
(Leptos) was built against the same slice and lost, chiefly because a committed
wasm cannot be reproduced across Windows and Linux. The numbers and what would
reopen it are in STRATEGY-BROWSER.md's "UI growth" — read that before proposing
Leptos or Dioxus again.

## House rules the code won't tell you

The rules in short form, so nothing here is violated mid-task by not having read
another file. Each is stated in full, with its reasoning, in
[`CODING-CONVENTIONS.md`](docs/CODING-CONVENTIONS.md) — go there before arguing
with one, not here.

- **Tests are inline**, never a `tests/` tree; a shared helper is duplicated per
  module rather than hoisted.
- **The frontend's shared code is `src-js/ui/`** (2026-11-22; the old "two small copies" rule is retired): the server-call helpers, the
  one filter rule (`match.ts`: every word typed must be found), `ListPane` and `useSelection` for the list pages, the sheet drawing
  (`ui/sheet`) and `base.css` / `list-page.css`. A page keeps only its own layout and rules; a rule in a page's CSS that `ui/` already
  has is a bug. See CODING-CONVENTIONS.md, "Frontend: what the pages share".
- **Doc comments carry the *rationale***, not a restatement of the what. This is
  the single most visible house style; matching ordinary Rust terseness reads as
  foreign.
- **`service/` is transport-agnostic** — never imports `axum` or `rmcp`.
  `handlers.rs` and `bin/mcp/` are thin adapters over it, and `bin/mcp/`
  keeps one tool per HTTP *read* route (each `tools_*.rs` declares its own `#[tool_router]`, joined by `RoommateMcp::all_tools`;
  update the count when you add one).
- **A store's error becomes an HTTP answer in one place** (`http_error`): a store implements `StoreError` (what its error IS: not file
  backed, invalid, not found, conflict, internal) and its adapter calls `to_http` and `projects_dir`; do not write a per-adapter `match`.
  `settings_api` keeps its own mapping on purpose (404/422 and an internal error that shows its text).
- **"Signal, not error"** — an unresolved cross-reference is usually a reported
  state, not a failure.
- **Line endings are LF**; see Traps below for the one way that goes wrong here.
- **A module past ~500 real lines is a split candidate**, not a violation — but
  if it stays whole, say why in its header.

## Empty pushes, and the two guards that were wrong

- **A rooms push with no rooms is a 422**, on both ingest paths. A push exists
  because someone exported a document that has rooms in it; an empty one is a
  producer fault, never an empty model. Not the same as an empty *level*, which
  is ordinary. The message names the phase, because a filter matching nothing is
  what it nearly always is.
- **Doors get no equivalent rule *server-side*** — a model with rooms and no
  doors is legitimate, and the server cannot tell that from a broken export. The
  extractor does refuse one; see the last bullet, and note the two are answering
  different questions rather than disagreeing.
- **`has_room_snapshot` is gone with the gate it served.** Worth knowing why it
  existed: it used to ask whether a rooms snapshot *file* existed, which an empty
  one does — so it waved through 26 doors referencing 22 room ids, none
  resolvable. That regression is now guarded from both ends instead:
  `reject_empty_rooms` stops the empty snapshot being written, and `door_report`
  reports every unresolvable reference on every read rather than once, at the
  push.
- **The extractor refuses empty pushes too, and for doors it is deliberately
  stricter than the server** (`post_rooms.empty_push_refusal`, 2026-08-06). The
  server must accept zero doors — it cannot tell a shell from a broken export.
  The producer is answering a different question ("someone asked for a doors
  push and there are none"), and it knows what the server never sees: how many
  the export held and where each one went, so its message names the phase filter
  instead of reporting a bare zero. The refusal rides the normal
  `(ok, status, text)` tuple with `status = None`, so callers need no second
  failure channel.
- **That refusal is scoped to the RUN, not to one model**, and the difference
  mattered. Asked per model, a rooms-only document in a multiselect run made the
  doors push fail and reddened an otherwise clean run — routine, and wrong. The
  residual cost is unchanged: **a run whose documents genuinely hold no doors at
  all cannot record that fact through this producer.**

## Traps

- **Shipped binaries are x64, and they come from CI, not a dev machine.**
  `release.yml` builds on `windows-latest` (x64), and that is the only source of
  an installer anyone is given. The Mac/Linux tarball (`installer/unix`, servers only) is likewise built by
  `release-unix.yml`, never by hand. A dev VM may be Windows on arm64 (this one has
  been since 2026-10-05), where `cargo build --release` yields arm64 exes that
  will not run on Intel. That is fine for `cargo test`/`clippy`/running the
  viewer locally, and the reason **not** to hand out a local
  `installer\build.ps1` output. Decided deliberately: do not add
  `--target`/arch switching to `build.ps1` or `roommate.iss`.

- **A fixed duHast file is not a fixed duHast run.** A script exec'd into a
  Revit console keeps `duHast` in `sys.modules` for the life of the session,
  so an upstream fix on disk does nothing until Revit restarts. Measured
  2026-09-13: a House A floors probe run an hour after the `adjust_delta` fix
  had landed in every copy pyRevit loads still exported both holes as islands.
  The probes (v2) now ask the LOADED module a question the old code gets wrong
  and record the answer; the analysers warn on a stale run. "Check which duHast
  the extension is running" means the one in memory, not the one on disk.
- **Line endings are LF**, enforced by `.gitattributes`. Writing files through a
  Python heredoc on Windows silently converts them to CRLF — check with
  `git diff --stat` (it warns) after any scripted file write.
- **Contract is rooms v7 / doors v2, `phase` is required, and one push carries
  MANY models.** The envelope has a `models` list, not a `model` block, and every
  room or door line names the model it belongs to. A hand-rolled push in the old
  single-model shape gets a 422 naming a stale extractor.
- **The bucket is a transport shape, never a storage one.** Ingest decomposes a
  push into one snapshot per model, so `RoomPayload`/`DoorPayload`, `ModelKey`,
  milestone pins and every per-model read are untouched by it. What the run
  gains is one shared `taken_at` across its models — which is what makes "these
  documents were read together" expressible at all. Storing the bucket whole
  would flatten exactly the identity the rest of the codebase is built on.

## Open, as of 2026-09-07

- **`/ffe` on a large real project: the read is fixed, the response is not.** Storage and memory
  now hold each property key and type bag once (`property_codec`, 2026-09-17):
  release assembly 17.3 s → 3.4 s, `/validation` 14.5 s → 4.5 s, the whole
  local store 1,459 MB → 279 MB. **Only for snapshots written since** — a legacy
  snapshot still reads (9.1 s) but keeps its old layout until re-pushed, and
  nothing rewrites the store for you. The *body* sends each type bag once since
  `service::type_table`: 279.6 MB → 133.2 MB, and only the storeys on screen
  since `StoreyScope` (one storey: a small fraction). What is left: every snapshot is
  still parsed whole before the storey filter, instance property keys repeat
  per item on the wire, and `assemble_items` still clones each item it serves.
- **A large real project's windows are pushed (2026-09-07, 2026-09-12) and draw — but "no
  external windows" is still what a reader will report.** Checked end to end
  2026-09-21: a hundred-odd facade windows, nearly all resolving to
  a picker storey (a few at `level_id` `-1`) and drawn. No facade window names
  a room, so they are attributed only by `[windows] room_resolution =
  "project"` (set in that project's local settings the same day): most of them, once a
  room-less model's opening stepped a wall thickness rather than the 15 mm
  centreline floor (`entity_scope::Candidates::cross_model_gap`). The few left
  homeless have no room within 8 ft of that facade, are ambiguous, or are unhosted. Still true: the facade exports only punched
  windows and louvres (none on some levels) — curtain-wall glazing is not
  `OST_Windows` and no entry point exports it.
- **A large real project's FF&E is on the wrong storeys until it is re-exported** — see the FF&E
  level trap above. The fix is upstream and lands on the next export.
- **`/ceilings` was 9.25 MB and 33 s on a large real project** (thousands of ceilings against thousands of
  rooms). Unlike `/ffe`, the cost is not payload size but the attribution
  itself: every read intersects every ceiling with every room on its storey,
  because nothing is stored. With the bounding-box reject added alongside
  floors, a DEBUG build answers `/ceilings` in 7.8 s and
  `/floors` in 8.5 s (about 10 MB), 2026-09-16. The 33 s figure did
  not record its build profile, so the two are not a like-for-like speed-up.
  An index over room bounding boxes per storey is the next shape if it matters.
  Both layers default off so neither is on the first-paint path.

Both older items stay closed: the extractor's phase filter is verified against
Revit, and R4 landed.

## The extractor's export entry points, and one of them is a trap

`rooms_export_entry` still pushes **rooms and doors**, despite the name, so
narrowing it to rooms would not fail — it would keep succeeding while quietly no
longer pushing doors. Its button is gone (the Export window replaced it); the function name still reads wrong. The split is in
the siblings instead: `rooms_only_export_entry`, `doors_export_entry`,
`windows_export_entry`, `ffe_export_entry`, `ffe_by_space_export_entry`,
`spaces_export_entry`, `ceilings_export_entry` and `floors_export_entry`. Each
is one line over `export_entry(..., entities)`; document selection, the
one project and the one phase never differ. The Export window
(`export_all_entry`) is the same driver with the entities chosen by check boxes.

**FF&E identifies an item against a Room or a Space, never both, and that is
two entry points rather than a flag that probes the document.** A fit-out
services model usually holds no Room elements at all, so `ffe_export_entry`'s
`get_Room(phase)` resolves nothing for every instance in it.
`room_m.utils.items.item_facts` takes `identify_by` and reads `get_Space(phase)`
instead when asked; `ffe_by_space_export_entry` is the button that asks. Reading
both references per instance was rejected for the same reason
`rooms_only_export_entry` exists — it is the slow half of a push, doubled, for a
value the run was not asked for. **The result rides the same "ffe" server bucket
and the same
schema either way** — `Item.owner_spaces` is a list alongside `room`, populated
by whichever reference the run read, following `owner_rooms`'s list shape on
the wire though the extractor only ever fills zero or one. It is
extractor-authored, not server-derived: unlike `owner_rooms`, nothing
server-side joins it to anything, there is no `RoomResolution` equivalent, and
no `?building=` filter can see it — it is exactly what `get_Space(phase)`
answered in the push that sent it, carried straight through.

**The buttons live in this repository now** (2026-09-23), in
`extractor/pyRevit/RoomMate.extension`, and the installer ships them. That ends
the copy-under-the-duHast-tab arrangement and the `diff -rq` that was the only
thing keeping the two in step — but **the NET8 copy is only gone once it is
deleted there**, which is the last step of the move and is verified in Revit
first. Until then a dev machine loads both, and the panel appears twice.

- **A checkout is not a loadable extension.** `lib/` is empty on purpose:
  `room_m` has one source and duHast has its own repository.
  `installer\build-extension.ps1 -Deploy` assembles one and writes it to
  `%APPDATA%\pyRevit\Extensions`, which is the development loop;
  `-DuHastPath` builds against a local duHast instead of the pinned one.
- **duHast is pinned in `extractor/duhast.lock` and shipped**, python only —
  nothing `room_m` imports loads one of its DLLs, and
  `scripts/check_duhast_closure.py` is what keeps that true. Shipped rather
  than found because duHast decides what an export MEANS, and a copy of
  unknown age answers differently while still looking successful.
- **The check that decides runs in Revit, not in the installer.**
  `room_m.utils.provenance` prints the RoomMate build, the duHast build and
  the path it loaded from at the top of every run, and warns when that is not
  the shipped copy. The installer's scan of other duHast copies is a warning
  about a snapshot; `sys.path` order and an already-imported module decide the
  real answer. The buttons declare a clean engine for the same reason.
- **The TAB is `duHast`, the EXTENSION is `RoomMate`, and neither name is
  cosmetic.** pyRevit merges ribbon tabs by tab name
  (`create_ribbon_tab(..., update_if_exists=True)`), so the panel joins the
  duHast tab where that extension is installed. It keys its parse cache on the
  EXTENSION name (`cache_<name>`) and builds command ids from the folder names
  inside it, so a second `duHast-2025.extension` would collide with the real
  one in both.

**A run exports every selected model first, then pushes one bucket per entity.**
So `entities` no longer carries a push *order*, and
`ENTITY_EXPORTERS` lost its `blocking` flag with the server gate that justified
it. A cancelled run pushes nothing at all rather than sending the models read so
far: a partial run stored under one snapshot id would read downstream as "these
are the documents that were exported together", which would be a lie.

**Rooms go first, and a rooms push that
does not succeed holds back every other push of the run** (`export_form.push_buckets`, 2026-12-02): a level-scoped run under the wrong phase had
its rooms refused and then stored 0 doors and FF&E, clearing those levels. The rooms bucket is the whole run's, so one model the server refuses
holds back all of them. **So a model with no rooms to send is left out of the rooms push and said so**
(`phase_filter.no_rooms_to_send`, `post_rooms.post_payload_stream`): a facade model does not cost the run. A level-scoped push leaves one out only
when it has no room in the phase anywhere, since sending none for a level clears it. With no model left the push is refused.

A doors-only push does **not** check that rooms are on the server first, and now
neither does the server. Doors may be pushed before their rooms; an unresolvable
reference is reported by `door_report` as *pending* rather than refused.

## Spaces: what the fifth entity does differently

Three rules are this entity's alone, and each was measured on a large real project rather than
reasoned into:

- **An empty spaces push is sent and stored**, where an empty rooms push is a
  422 on both ends. "This services model was audited and holds no spaces" is the
  finding the entity exists to report, and a different fact from "never pushed".
- **A disagreeing phase is quarantined, not refused.** The openings refusal
  exists because promoting would strand `from_room`/`to_room`; a space carries
  no room id. And a services model usually holds no rooms, so "re-phase it with
  a rooms push first" is advice it cannot take — refusing would fix its lineage
  on the first phase that reached it, permanently. `put_pending_raw` is keyed by
  `(model, kind)` for this.
- **Enclosure is stated by the extractor, from `Area` and the export's polygon —
  never from `GetBoundarySegments`.** nearly all of a large real project's spaces report zero boundary
  segments while exporting a perfectly good polygon, because their bounding
  elements are in the linked architectural model. `Perimeter` is `0.0` for the
  same reason and is no substitute. Unplaced spaces are dropped; unenclosed ones
  are pushed with empty `loops`, which is the difference `translate_room` cannot
  make and `translate_space` does.

**A spaces run is per phase, and the disciplines disagree on the name.** On a large real project the
mechanical model keeps nearly all its spaces in `Future` while its siblings
use `New Construction`, and the push phase is one per *run*. A run under the
common name pushes three models in full and one space from the fourth, correctly
and silently — which is why `exporters/spaces.py` reports "N of M spaces are in
phase X" for every model on every run. Read that line.

## Phase filtering: rooms and doors are not alike

Verified against Revit 2026-08-03, and it cost five empty pushes to find.
**A room BELONGS to one phase** (`ROOM_PHASE`); a door is built in one and may
be demolished in a later one. So rooms use an equality test
(`room_mate.rooms_in_phase`) and doors use the range test
(`elements_in_phase` / `exists_in_phase`). Running rooms through the range test
returns *nothing* — silently. Both paths raise on an unknown phase name, and
that guard is the only thing standing between a typo and another five empty
snapshots.
