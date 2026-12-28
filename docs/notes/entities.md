# Ceilings, floors, walls, spaces and FF&E

Working notes: what is expensive to get wrong and impossible to infer from the code. Indexed from [`CLAUDE.md`](../../CLAUDE.md).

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

## Walls: the third surface variant, and the first whose room link is authored

Walls ship from Revit to `/walls` (contract, ingest, storage, MCP `get_walls`, extractor, Export window, and the reports: a schedule or by room, the room being Revit's, so a wall offers no
measures and one a report asks for is refused). **The viewer draws them** (a Layers-menu overlay, off by default; see `viewer.md`). Ceilings, floors and walls export no `type_name` (`$type_id` and the type's properties are there).
Measured 2026-12-28 on House A's `Building_BF_Framing` (190 walls, 31 placed rooms), driven through an RBP live session on a Windows
VM against a second server on a copied store.

- **A variant of `Surface`, not a copy** (the floors rule). Same record, ingest and read, its own list key `walls`, its own storage
  kind and milestone pin (`wall_attachments`). The one field only a wall fills is `Surface::bounds_rooms`.
- **The room link is Revit's, so the server does not measure it.** A room computes its boundary and names the wall under each stretch
  (`Room.GetBoundarySegments`, finish location); duHast turns that into `bounding_room_ids` per wall and `service::surfaces` serves
  it as `rooms` (overlap numbers 0.0: nothing was measured). A wall lies ALONGSIDE a room, so the overlap rule floors use finds
  nothing. House A: 100 of 190 walls bound a room (151 wall-room pairs); of the 302 boundary segments of the 31 rooms, 208 name a wall,
  69 are room separation lines and 25 name nothing. **Only walls of the same document**: a room bounded by a wall in a link is not
  joined (the segment names the link instance), and an in-place family in the Walls category (6 on House A: sky light enclosure, pool
  steps, a void gutter, panels) is not exported at all, so `exporters.surfaces` says "196 of 190 walls exist in phase" (it counts
  the category).
- **The footprint is the wall's UNDERSIDE: every downward facing planar face of its solids (normal Z below -0.9), unioned by the reader.**
  A wall has one to five such faces at the same Z (layers, openings, joins; 64 of 178 have several, and they overlap or abut, so
  taking one loses area: the ceilings rule again). Of the 64, 49 host a door or window and 15 host neither, so doors alone do
  not explain it. The union's area equals length times width at a median of 1.000.
- **Do not reuse the slab reader (`solids.get_2d_points_from_solid`).** It pairs horizontal faces by area, a wall's biggest faces
  are vertical, and the first export through it served 43 of 178 footprints as a flattened vertical face with no area. Caught by
  comparing the served footprints with an independent probe, which is why that comparison is the test: after the fix 175 of 178
  match the probe to 1% and the other three are tilted-base concrete walls the probe's own -0.99 cutoff missed.
- **A wall with no solid gets its location line widened by half its width** (11 curtain-wall-kind elements on House A: glass
  balustrades and shower screens, 25 mm; 4 of them bound a room). It is exact for a straight line and tessellated for an arc.
- **Revit 2026 has no `ElementId.IntegerValue`** (use `.Value`, or duHast's `get_el_id_int`), and `Element.Name` on a type fails in
  IronPython: use `Element.Name.GetValue(element)`.
- **Run in Revit (2026-12-29): the Export window's Walls check box**, which is the only way to push walls: there is no
  stand-alone Walls button, and `walls_export_entry` in `room_mate.py` is called from nowhere. Not measured: a linked-model wall bounding a room, a stacked wall, a wall
  in a file with no rooms, a large project's time (House A's 190 walls read in 3-4 s).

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
