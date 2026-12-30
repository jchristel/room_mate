# Doors, windows and phases

Working notes: what is expensive to get wrong and impossible to infer from the code. Indexed from [`CLAUDE.md`](../../CLAUDE.md).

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

## Phase filtering: rooms and doors are not alike

Verified against Revit 2026-08-03, and it cost five empty pushes to find.
**A room BELONGS to one phase** (`ROOM_PHASE`); a door is built in one and may
be demolished in a later one. So rooms use an equality test
(`room_mate.rooms_in_phase`) and doors use the range test
(`elements_in_phase` / `exists_in_phase`). Running rooms through the range test
returns *nothing* — silently. Both paths raise on an unknown phase name, and
that guard is the only thing standing between a typo and another five empty
snapshots.

## Curtain panels as windows (2026-12-30)

Curtain glazing is `OST_CurtainWallPanels`, not `OST_Windows`, so no export saw it. The Export window now has a **Curtain panels**
check box and a **Select panels** button: a tree of every panel family and type the selected models hold, a check box on each node
(`room_m.curtain_panels`, `curtain_tree_window`).

- **A person chooses; nothing is guessed.** Most panels are infill, spandrels or doors, and no parameter says which are glazing.
  Nothing is ticked by default, `Check all` leaves the box alone, and ticking it with no type chosen is a problem the window names.
- **A choice is a (family name, type name) pair, never an id**, so one choice covers every selected model, linked or not. Ticking a family
  ticks the types it has now; a type added later is not included until ticked.
- **They ride in the windows push.** The server replaces a model's windows on every windows push, so a push of their own would delete
  the other. Hence Windows must be ticked too (`export_form.problems`), and the panels are told apart on the server by their type's
  family and name. `ENTITY_EXPORTERS` has no entry for them (`room_mate.CURTAIN_PANELS`).
- **Stored in each selected model's own settings** (`project_settings`, key `curtain_panels`, extensible storage) and in `prefs.json` as the
  per-computer fallback for a model that cannot be written. Only the Export window reads it: unattended runs do not push curtain panels.
- **duHast's window reader needs to be told to measure a panel.** Its solid collector skips every solid whose `Id` is the invalid id, and
  a panel's solids all carry it, so all 17 of House A's panels measured as "no geometry". duHast now takes `include_solids_without_id`
  (default False, so nothing else changes) through `get_solids_from_geometry`, `get_oriented_bounding_box_from_family_instance` and
  `populate_data_window_object`; `curtain_panels.to_window_data` passes True. It is merged into duHast's `net8DuHast` (PR #158, the branch this project pins), **not** the experimental `net10DuHast`, which does not have it; `duhast.lock` is at the merge commit.
- Measured 2026-12-30 on House A (`Building_BF_Framing`, a live session on the Windows VM): 17 panels of two glazed types, windows
  46 -> 63 on the wire, the settings written, read back and cleared; with the duHast argument the doors (26), windows (48 read, 46 on the wire) and walls (190) came out as they were stored. **Not run in Revit:** the tree window and the Export window's new
  button (the code behind them is the tested part; WPF cannot be clicked from a batch session), a linked model that is read only, and
  how the server draws and attributes a panel (a panel has no room reference; `[windows] room_resolution = "project"` resolves it).
