# Viewer: passages, reach, linked models, frontend gates

Working notes: what is expensive to get wrong and impossible to infer from the code. Indexed from [`CLAUDE.md`](../../CLAUDE.md).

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

## Field of view: a fan of rays against the walls that span the eye

`POST /projects/{id}/field-of-view` / `get_field_of_view` answers what an eye at a point can see at a height (`service::field_of_view`).

- **A wall blocks only where its solid spans the eye's height.** The exporter measures `Surface::z_base`, `z_top_min` and `z_top_max` (feet
  above the wall's level, from the geometry: 74 of House A's 190 walls have their top attached, so the parameters cannot say). The server puts
  them on the eye's axis by the level elevations, so a balustrade does not hide a 1.7 m eye and a tall wall on the storey below can.
- **The eye between a wall's lowest and highest top is answered as blocking and reported `uncertain`.** A wall pushed before the heights were
  measured has none: it blocks on the eye's own storey and is counted in `walls_without_heights` (re-export walls).
- **Doors and windows are gaps, because `assemble_surfaces` cuts their footprints out of every wall** (so the plan shows the opening). A ray
  passes through a doorway and through a window: glass is seen through, right at standing height for an ordinary window and wrong for a high or
  low one (opening heights are not on the wire). `doors_open: false` (the viewer's "doors" check box, `Look::doors_open`) puts the door
  footprints back as blockers, named `door <id>` in `blockers`. Windows stay see-through either way.
  *Correction, 2026-12-30:* an earlier note here said interior doors leave no gap in the footprint. That was measured on a store that had walls
  and rooms but no doors pushed, so there was nothing to cut; the door code written for it was redundant and was removed.
- **Not modelled:** furniture, columns that are not walls, glass that blocks, anything above or below the eye. The method is a fan of rays,
  so its error is the angle between them (720 by default).
- **Measured on House A (2026-12-30), run in Revit:** `wall_extents` gives all 190 walls their heights, 61 with a sloped top. Geometry is in
  project coordinates and `Level.Elevation` is the shared one (361.7 ft against 1.5), so heights are taken from `Level.ProjectElevation`.
  Per-vertex tops are not stored (scalars only).
- **The viewer's View tool** (`src-js/viewer/view.ts`, `ViewPanel`, `ViewOverlay`): click a room (a plan click puts the eye at the click, a second click
  moves it), eye height and range in metres, and the visible region is a tinted polygon on the eye's storey. It asks by itself 350 ms after a change:
  one fan of rays is cheap, unlike reach. The bar also has a "doors open" check box, the rooms in view as chips with their percent, and a "?" holding the standing limits (`limits` in the answer); `note` is shown only when it says something about THIS answer. Route, Reach and View share one **Distance** toolbar menu (`DropMenu closeOnPick`), one tool at a time like
  before; the button names the tool that is on. Driven headless on House A 2026-12-30: eye in RAMPUS 00.01 shows the room and a sliver through its door.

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
  floors / walls; toggled per zone in the Layers menu, default OFF). Text is resolved by the page
  (`viewer/elementTags.ts`: `$id`, `$name`, `$type_name`, else a property, instance then type),
  and placed by `placeLabel` on the footprint: a space's rings, the LARGEST piece of a
  ceiling or floor, an item's footprint or else the marker it is drawn as (so such a tag is
  tiny, because the object is). GL and SVG share `placeElementTags`. A large real project's ceilings and
  floors carry no `type_name`, so the default `$type_name` prints nothing there until a
  property is named.
- **Walls are a Layers-menu overlay, default OFF and polled only when on** (`/walls`, the surfaces read; 2026-12-28, drawn in Chromium against House A:
  the walls fill the gaps between the rooms' outlines). The GL painter fills every footprint piece with an OPAQUE mix of ink and paper
  (`WALL_FILL_INK_SHARE`) and outlines every ring, UNDER the room fills: a wall's pieces overlap (one per layer or opening), so a translucent fill
  would be darker wherever two cross. **A wall's footprint is worked out at read time** (`service::surfaces::footprint_without`): its pieces are unioned (they overlap and abut, which drew a seam across every opening) and the door and window footprints on its storey are subtracted, since the plan shows the opening and not the wall. The stored pieces are untouched. The `/walls` ETag follows the walls only, so a door pushed alone is not seen by a client that already holds the walls. The SVG export draws a `walls` group. **Walls are selectable** (Select menu, default OFF; `wall` in `pickStack`, last, because a wall lies beside a room; the inspector is `SurfaceInspector`, which lists the rooms Revit says the wall bounds, with no overlap numbers, and has no hover-property setting yet, so hover shows the type name). Driven in Chromium 2026-12-28: click selects, orange mark, inspector. **Walls have the floors' settings** (`[hover] walls`, `[tags.walls]`, `[appearance.walls] line`/`selection`; the wall fill is not settable, since it is derived from the ink). A wall's tag is sized to its footprint, so on a thin wall it is tiny, like a floor's on a large project; and `type_name` is absent on House A walls, so the default `$type_name` prints nothing until a property is named. **Not done yet**:
  the room's "In this room" list (`bounds_rooms` is served, nothing reads it). The checkbox exists in the Layers menu, which is where the tests drive it.
- **Plan filters** (`viewer/filters.ts` engine, `app/FilterMenu.tsx` editor, 2026-12-28): rules made in the viewer, not in settings, so the
  effect is seen at once. A rule TESTS one layer (or the rooms) with ANDed property conditions (tiered lookup plus `$id`, `$name`, `$type_name`,
  `$category`; operators is, is not, contains, empty, not empty, >, <) and then COLOURS, HIDES, or SHOWS ONLY the matches, or colours the
  ROOMS holding any match (or none). Several apply at once in list order: later wins between colours, hide beats colour, a room rule beats the
  colour plan. They are PAGE state (every zone applies them), kept **in this browser, per project, in the saved view** (`viewMemory`, `filters`),
  not shared **unless saved to the project**: the menu's "Saved for this project" keeps a named set on the server (`/api/filters/projects/{project}[/{set}]`, `src/filters_api.rs`, one JSON file per set beside the saved reports, rules stored verbatim and repaired on load by `restoreFilters`), where anyone on the project can Load (replace) or Add it; saving under an existing name replaces that set, and there is no per-person ownership or history. A layer a rule names is fetched even when not drawn (`layerWanted`); evaluation is per storey, over what that storey loaded, on screen
  (`Zone`) and in the SVG export (`buildLevelSvg`) alike, so the two agree. An element reaches its rooms through `owner_rooms` (its own model) or a
  surface's `rooms`, never across models. **Not done**: spaces as a ROOM-style target (a space carries no room link), a legend on
  the plan, OR within one filter (add another filter).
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

**The view is remembered per project (2026-12-13).** `app/viewMemory.ts` (pure, tested) and `app/remember.ts` keep, in `localStorage` under `viewer-view:<project>`, how many zones there are and for each its level, colour plan, layers, rooms/labels/tags, what a click can reach (`pickable`), the areas overlay, the spaces model and the FF&E models switched off, plus what the room panel lists. A tool (route, reach, zone editor, blueprint, RLS), the selection and the pan and zoom are not kept. Restore runs after `loadAppearance` (which gives every zone the project's default colour plan) so the remembered plan wins, ignores anything it cannot read, and a colour plan the project no longer offers falls back to the default. A zone does not write its level back while there are no levels yet (`Zone.tsx`), which would otherwise erase the restored one. Driven in headless Chromium on a House A copy (two zones on two levels and a colour plan survived a trip to the blueprints page and back); layers and pickable are covered by the unit test only.
- **The viewer's narrow and keyboard behaviour** (2026-12-30, driven in Chromium with touch emulation, not on a touch device): a zone toolbar under
  `COMPACT_BELOW_PX` folds Areas, Distance, Blueprint, RLS and Connections into one **Tools** menu (`ZoneTools`). The plan takes arrows, `+`, `-` and
  `0`, and two fingers zoom it (`wirePlanGestures`). The rooms table leaves out columns that are empty for every room or repeat the level or name, and
  rounds long decimals on screen only (`redundantColumns`, `displayValue`). A failed poll shows a banner above the zones with the time of the last data.
