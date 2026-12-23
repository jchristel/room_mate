# Plan: what a room already holds, and what a blueprint change does to it

Status (2026-12-07): **partly built.** The audit, overrides, the revision diff and impact reads, the approve flow and
`update_room` (add and move, run in Revit) are built, and so is the first part of the ledger (section 3, run in Revit 2026-12-09). Section 9 has the build order and where it stands. It answers three
questions the blueprint stack (`PLAN-blueprints.md`) leaves open: which FF&E in a room belongs to the blueprint assigned to
it, what happens in every assigned room when the blueprint is pushed again, and where a room's own differences (overrides)
fit in. Symbols are named, never lines.

**Decided by the author (2026-11-23):** identity is a **server-side ledger keyed by Revit `UniqueId`**, with no marker in the
Revit model; the type-code parameter is the content identity; tolerances are settings (5 mm place, 600 mm near, 5 degrees
turn); only elements the ledger proves are ours are ever removed; an update is chosen room by room with "all not overridden"
as a quick choice; a host whose kit differs is never `in_place`; **a nested family can only be changed through its host**, and
**a kit change is reported and never acted on, and reloading a family is refused** (section 5.4); **the first iteration supports level-based and work-plane
(level) placement only**, a face hosted item is judged only on a ceiling, floor, level or wall face and a wall hosted one is flagged and left alone (section 5.6); **an item with no type
code is flagged and nothing else** (section 5.1).

## 1. What this builds on

Facts the design rests on:

- The resolver is **blueprint + room -> placements**; it never reads what the room holds. The audit does.
- An assignment **pins a revision** and is a request, never a result.
- **Shared nested families are instances Revit will not let anyone move, delete or retype on their own**; they follow the
  host. The unit of placement is the host; what comes with it is the host's family definition.
- **The type code is the identity for content**, as it is for tags (`tag_type_code`).

## 2. Vocabulary

- **Layout**: the blueprint's items at the pinned revision, as the resolver places them in this room now.
- **Effective layout**: layout, minus items this room excludes, with this room's nudges and turns applied, plus this
  room's additions (section 6). **This, never the bare layout, is what a room's content is compared with.**
- **Content**: the FF&E **hosts** the server already attributes to the room in the phase (`/ffe`,
  `owner_rooms_qualified`). A nested component is read as part of its host (section 5.3), never as content of its own.
- **Host / component**: a host is a placeable element; a component is a shared nested instance inside it
  (`super_component_id`, any depth). A component can be *read* and *tagged* but never *acted on* alone.
- **Kit**: a host's component set as its family and type define it (`sub_components`: family + type per component, with depth).
- **Ledger**: the server's record of which element each task placed (section 3).
- **Type code**: the value of the one type parameter the project names (`tag_type_code`), read instance-then-type.

## 3. Provenance: the ledger, keyed by `UniqueId`

**Why a marker in Revit is the wrong tool.** A shared parameter can be edited, and any marker can be lost by a copy, a
reload or a person moving the item. It is also one more thing written into the model. Everything a marker would say is already
knowable from the server's own data, if it keeps one record at the moment of placing.

**Why code, family, type and element id are not enough alone.** Family, type and code describe a *type*: every identical item
in a room shares them, so they cannot tell two corner guards apart. The element id can, but is per document and changes when an
element is re-created. **`UniqueId`** is Revit's stable identity for an element instance (the GUID of the document episode it
was created in, plus the element id): it survives save, reopen, Save As, worksharing and upgrade, and changes only when the
element is re-created (delete and place again, copy and paste, copy into another document) -- which is exactly when it should
no longer count as "ours".

**The ledger: first part built (2026-12-07).** A completed attempt keeps the elements it wrote (`Attempt::placed`), and
`tasks::ledger` reads a room's rows from the task records. **No separate file** (a change from the first design): a second
account of the same event could disagree with the first. The audit pairs by it before matching by code and place
(`PairedBy::Ledger`), and says `tracked` or `mixed`. **Run in Revit (2026-12-09, House A WC 01.11):** a populate reported its 15 adds, the next push read `tracked` with 14 `in_place` by
`ledger`, and an item moved by hand read `moved`, still by `ledger`.

Left to build:

- **Adoption: DROPPED (2026-12-10).** Built and then removed. Re-pushing the blueprint answers a changed template, and a deviation in one room is answered by an override (*Keep this position*, *Leave this item out*, both built), so a store of a person's confirmations added a concept nothing needed. Every mention of adoption below is history, not a plan.
- **`retyped_by_hand`: DROPPED (2026-12-23)** (a hand retype reads `substituted` or `foreign`, which is enough). **`model_changed`: BUILT as a reading (2026-12-23)**: an assignment whose model has no data in the project, while others do, is `model_changed` in the impact read (nothing is judged; the reason names the models that hold data), and `scripts/rename_models.py` re-keys the store. There is no in-app confirm-and-re-key. **`retired`: BUILT (2026-12-10, next bullet).** **Built (2026-12-09): `removed_by_hand`, `moved_out`, `not_yet_seen`** (`Gone`
  on a layout item, set in `blueprint_audit::reads`): an item a task placed an element for that no element of the room is. The model
  still holding it in another room is `moved_out`; absent, it is `removed_by_hand` only when the latest FF&E push was taken after the
  task placed it, else `not_yet_seen`. None is `missing`, so an update adds nothing for it; each is reported only, and the way to stop
  the blueprint asking for the item is to leave it out of the room (an exclude override, a person's choice). Not run in Revit.
- **Removal: built (2026-12-10; server driven on a copy of the real House A store, the plug-in step tested with Revit replaced by a dict, then run in Revit 2026-12-13, House A WC 01.11: dry run, real run, next push, and an add back after undoing the leave-out).** An element the ledger says a task placed, for an item the layout no longer has (the revision dropped it, or the room leaves it out), reads `retired`; an Items-mode update asks the session to delete it (`ItemAction::Remove`, `PlacedOp::Remove`, which ends the ledger row). The session checks it harder than a move: in the room, the same `UniqueId`, still within 50 mm of where the server read it, and **no `seen` point means no removal**. Dry run is the default and lists each deletion. Locations mode never removes; a room the blueprint does not fit retires nothing. **Replace is not a separate action**: a type that changed is a removal of the old element and an add of the new, and both already exist. Left: pairing the two in one step if a person needs to see them as one, and `replaced_from`.
- **A recaptured blueprint with new item ids**: a row names an item by id, so those pair by code and place.

**The key is `(model_id, unique_id)`**, with `(model_id, element_id)` as the fallback for snapshots exported before the field
existed. Reading it back is the ordinary FF&E push: every later push contains the element, so the audit finds it by key, reads
its *current* type code, position and owner room, and nothing is written into Revit.

**What a person does in Revit, and what the audit says:**

| Person's action | What the next push shows | State of the ledger row |
|---|---|---|
| Nothing | element at the placed position | `in_place` |
| Moved it a little | same key, new position | `drifted` |
| Moved it to another room | same key, owner room differs | `moved_out`: reported, never touched |
| Changed its type | same key, code differs | `retyped_by_hand`: reported, not reverted unless the update says so |
| Deleted it | key absent from a snapshot **newer than `placed_at`** | `removed_by_hand` |
| Deleted it, snapshot not refreshed yet | key absent from a snapshot older than `placed_at` | `not_yet_seen`: no verdict until the next push |
| Copied it | the copy is a new key | the copy is an unproven element (`foreign` or an adoption candidate); the original is unaffected |
| Renamed the model (the model id is the document title) | every key under the old id is absent | `model_changed`: nothing is judged; the person confirms the new model and the rows are re-keyed |

**Adoption: DROPPED (2026-12-10), kept here as the record of what was considered.** A room furnished by hand (UNTRACKED) is audited by code and location (section 5). When a person confirms a
match, the server writes a ledger row marked `adopted`. This is a record, not a Revit write, and it is the *only* way an
unproven element becomes removable (section 5.2).

## 4. The room's state against its assigned blueprint

```mermaid
flowchart TD
  A[Assignment exists for the room] --> B{Room outline usable?<br/>fit is plain or framed or manual}
  B -- no: edge_count_differs / mirror_image / no_fit --> U1[State CANNOT-JUDGE<br/>presence by code only, no location verdicts<br/>person maps edges or draws the box]
  B -- yes --> C[Resolve effective layout<br/>in the project plan frame]
  C --> D[Read content: FF&E hosts owned by the room in the phase]
  D --> E{Content empty<br/>and no ledger row for the room?}
  E -- yes --> S1[State EMPTY<br/>every layout item is MISSING<br/>populate task, happy path]
  E -- no --> F{Which elements have a ledger row?}
  F -- none --> S2[State UNTRACKED<br/>furnished by hand or by another process<br/>match by code and location, a person adopts]
  F -- all --> S3[State TRACKED<br/>match by ledger, location measures drift]
  F -- some --> S4[State MIXED<br/>ledgered ones by key, the rest as UNTRACKED]
```

| State | Meaning | What the server may do alone | Needs a person |
|---|---|---|---|
| EMPTY | No content in the phase. | Offer populate. | Nothing. |
| UNTRACKED | Content, none in the ledger. | Report the audit. | Adopt matches, or leave. |
| TRACKED | Content placed by this blueprint, found by `UniqueId`. | Report drift and what a new revision changes. | Approve the update task. |
| MIXED | Some of each (a person added items, or a room was part-adopted). | As UNTRACKED for the unledgered part. | As above. |
| CANNOT-JUDGE | No usable fit, so no expected positions. | Presence by code only. | A mapping or box before location is judged. |

"No ffe" is EMPTY, "some ffe" is any of the other four. What matters to a person is whether the server can **prove** an
element is the blueprint's (ledger) or can only **infer** it (code and place).

## 5. Which element belongs to the blueprint: the match

Two axes, judged separately because they fail separately. Code answers "is this the right thing", location answers "is it in
the right place".

### 5.1 The algorithm

1. **Candidates**: the room's content only (owner room, phase), **hosts only** (`is_component` false). An element another
   room owns is not a candidate even if it stands in this room's outline; that is the owner attribution's question. A
   component is looked at in step 7, through its host. **An element whose hosting is not level-based or work-plane
   (level) is not a candidate either**: it is `unsupported_host` (section 5.6).
2. **Ledger first.** An element whose key is in this assignment's ledger is matched to its item by that row. Code and location
   then only *measure* it (drift, retyped). A row whose item is gone from the pinned revision is `retired`. A key owned by
   another assignment is reported, never matched by guesswork.
3. **Code second, for the rest.** Group the remaining elements and the remaining effective-layout items by **type code**
   (instance-then-type, a blank instance value not shadowing a type value). **An element or item with no code is flagged
   `no_code` and nothing else: no match, no name suggestion, no adoption, no add, move, retype or removal.** It is a
   modelling issue the author resolves in Revit first (give the type a code, push again). The assignment's audit counts
   them and names them, so the gap is visible. There is no family + type name fallback, as for tags, because a wrong match
   here moves or removes real elements.
4. **Pair within a code by location**, in the project plan frame (the resolver's frame, so rotation and the edge shift are
   already applied), by smallest total distance (Hungarian; groups are small), not greedy nearest, so two same-code items swap
   correctly. Distance is centre to centre; facing is judged separately.
   **Built (2026-11-29): the only item and the only element of a code pair at any distance** (`PairedBy::Count`, said in the verdict):
   with one on each side nothing else either could be, so a bed moved 4 m is `moved`, not `missing` plus `extra`. With several of a
   code the near tolerance stays, because a far element there may be a different one placed on purpose. Such a move carries **no reach limit** (`reach_mm`
   absent): the count named the element and distance only decides among several, and the session still checks it is the element
   the server read (`UniqueId`) and is still in the room.
   **A pair's distance is middle to middle, and the move is origin to origin**: the verdict carries the element's origin (`seen_mm`) and its
   offset from the middle (`origin_mm`), and the task moves the origin by the vector between the two origins, so the middle lands on the item's.
   **Built (2026-12-23): pairing by element id** (`PairedBy::SourceId`). A blueprint item's id is the Revit element id in the room it
   was captured from, so in that room (the blueprint's `source` room, same model, never any other) an element with the item's id is the
   item at any distance and with any number of its code. It is applied to that source room only: in another room the ids mean nothing.
5. **Tolerances are project settings** (`[blueprint_audit]` in `roommate-shared`, ts-rs, a control on the settings page, a
   default in `defaults.ts`; changeable by the user):

   | Setting | Default | Meaning |
   |---|---|---|
   | `place_tolerance_mm` | **5** | within this, `in_place` |
   | `near_tolerance_mm` | **600** | within this, `moved`; beyond, not a match |
   | `turn_tolerance_deg` | **5** | facing within this agrees |

   Beyond `near_tolerance_mm` the element is `extra` and the item `missing`: pairing them would call a different bed the
   same bed.
   Level-based items are placed at the recipe's point and facing with no snapping, so 5 mm is a fair first value. A Revit run
   (2026-11-28, `scripts/probe_room_state.py`) placed nine elements, several turned and one 1 km out, and the export read every one
   back at 0.000 mm and 0.000 degrees, so Revit adds no error of its own; what is left is the server's frame conversion in both directions
   and hand drift.
6. Height: compare `Elevation from Level` when both sides carry it, as a separate verdict (`height_differs`) that never
   affects the plan match. A level-based family may be lifted by a parameter, so this is the one vertical check there is.
   Items hosted on a wall or face never reach this step (section 5.6).
7. **Kit check, for every matched host** (section 5.3). A host that matches on code and place but whose kit differs is never
   `in_place`; it is `kit_differs`.

### 5.2 Verdicts

| Code | Location | Verdict | Meaning | Default action (update task) |
|---|---|---|---|---|
| matches an item | within `place_tolerance_mm` | `in_place` | Right thing, right place. | none |
| matches an item | within `near_tolerance_mm` | `moved` (unledgered) / `drifted` (ledgered) | Right thing, wrong place. | `Locations` mode moves it; ledgered drift: default leave, offer "keep as nudge" or "reset" |
| matches an item | beyond | `extra` + `missing` | Same type elsewhere in the room, not this item. | report both |
| matches, more elements than items | any | `surplus` | Two guards where the layout has one. | report; never delete an unledgered element |
| in layout, nothing matches | n/a | `missing` | Layout item not in the room. | `Items` mode adds it |
| nothing in layout has this code | n/a | `foreign` | In the room, **not in code**: not the blueprint's. | **leave alone**, report |
| code differs, location within `place_tolerance_mm` of an item | in tolerance | `substituted` | Something else stands where the item should. | `Items` mode retypes or replaces only if ledgered; else report |
| ledgered element, item gone from the pinned revision | n/a | `retired` | The blueprint no longer has it. | `Items` mode removes it |
| ledger row, element gone from a newer snapshot | n/a | `removed_by_hand` | A person took it out. | report; offer "make this an exclude override"; never silently re-add |
| ledger row, owner room differs | n/a | `moved_out` | A person moved it to another room. | report; never touched |
| matches on code and place | in tolerance | `kit_differs` (not `in_place`) | Right host, different parts inside. | **report only** (section 5.4): the author reloads the family in Revit; no action of any kind |
| element or item with no type code | n/a | `no_code` | A modelling issue: the type has no code, so nothing can be matched. | **flag only**; no action of any kind |
| element or item hosted on a wall or a face | n/a | `unsupported_host` | Out of scope in this iteration (section 5.6). | **flag only**; not compared, added, moved, retyped or removed |

**`foreign` is not in code; `moved`/`extra` are right in code and wrong in location.** Nothing the server cannot prove is
deleted: **only ledgered elements are ever removed** (decided). `foreign` and `surplus` unledgered elements are only reported.

### 5.3 Shared nested families: a host carries its kit

A component has no independent existence for this process. Everything is decided at the **host** and the components are the
consequences. **A nested instance cannot be moved, deleted or edited in Revit on its own, so the update never tries.**

**What the audit reads.** For each matched host: the element's `sub_components` (always present, pushed or not) and, when
pushed, the component instances with their own properties. The blueprint item carries the same `sub_components` as captured.
Kits are compared by family + type and depth, never by element id.

**Why code is not enough.** The host's type code says the *type*; the kit is part of the *family definition*, so a family
reloaded with other parts, or a nested family changed inside, can leave two hosts agreeing on code and place and differing in
what they contain, which a person cannot see on the plan.

| Verdict on a matched host | Meaning |
|---|---|
| `kit_same` | Same components by family + type and depth. |
| `kit_differs` | A component in the blueprint's kit and not the element's (or reverse, or another type of it). Reported with the list. |
| `kit_unknown` | The element exported no `sub_components` (older snapshot) or the blueprint item has none. No evidence, never agreement (the `door_gap_mm` rule). |
| `component_edited` | A nested instance has an instance property different from the blueprint's. Reported; **it can only be fixed through its host**. |

**Detecting a change in a nested family means finding its host.** The finding is attributed to the host through
`super_component_id` / `parent_id` (any depth: the top host is acted on). From that point it is a *host finding*, and it is
**reported only** (section 5.4): a nested instance is part of its host's family, so the family is what changed, and a family
is not reloaded from here.

**Consequences for the other sections.**

- **Override targets are hosts.** Exclude, nudge, turn and addition name a host item; there is no override on a component.
  An exclude on a host excludes its kit.
- **Counting is of hosts.** A guard with a nested bracket is one guard. The audit reads components with `with_components` (as
  `rls_reads` does) whatever `[ffe] nested_components` says, and counts only hosts, so that setting never changes a verdict.
- **A component has no ledger row**; its host's covers it. A component whose host was deleted is gone with it.
- **A pushed component whose host is not in the room** (host in a linked model, or another room's) is not this room's content.
- **A component whose family is not loaded** is the host family missing: one warning at the host.

### 5.4 One action per host, and a reload is refused

A change found on a host is acted on with a *host* action (move, retype, set properties, replace). A *family* action
(reload) is not offered: see the end of this section.

**Host actions, strongest first. The strongest on a host wins and absorbs the weaker ones.**

**Built status (2026-12-10): of these, `move`, `add` and `remove` are built; `retype` and `set_properties` are DROPPED as actions (2026-12-23), and `replace` is a `remove` plus an `add`, never its own step; the impact plan SHOWS a removal and the add standing in its place (within the place tolerance) as one "replace" line (built 2026-12-23).**

| Action | When | What the new state is |
|---|---|---|
| `replace` | the host's **family differs** from the layout's (a type cannot be changed across families) | New element from the effective layout: position and facing from the recipe, nudge and turn applied, the layout's type and instance properties. New `UniqueId`. |
| `retype` | same family, another type | Same element, new type. The kit follows the type. |
| `move` | position or facing outside tolerance | Same element, new position. Components move rigidly with it. |
| `set_properties` | host instance properties differ and are settable | Same element, parameters set. |
| `none` | in place | nothing |

A `replace` already puts the element where the effective layout says, with the layout's properties, so a `move` or
`set_properties` found on the same host is not run separately: the plan lists the host once, as `replace`, with the absorbed
findings shown under it.

**What a replace loses, and must say before approval (never silent):** hand changes on the old element (a drifted position, a
hand retype, a hand-edited parameter, an edit to a nested instance); tags on the old element **and on its nested components**,
and dimensions or anything else attached to it; any other change recorded on that host in the same update (absorbed). If the
person wants a hand change to survive, the plan offers to record it first as an override (a drift becomes a nudge, a hand
retype becomes a substitution) so the layout reproduces it. A replace writes a new ledger row for the new element with
`replaced_from` the old key and keeps the old row as history; otherwise the next audit would read the old key as
`removed_by_hand`.

**A family reload is refused (decided 2026-11-23).** A kit change, or a changed nested family, is reported as `kit_differs`
with the family, the host and the parts that differ, and the plan does nothing about it. The author reloads the family in
Revit and the next audit reads the result. Why:

- A reload is per family per model: it changes every instance, including hosts in rooms this update does not cover.
- It may update parameters and move tags on those instances. Undoing that would mean storing the tag positions of the whole
  family across the model before the reload and putting them back after it, a mechanism larger than everything else in this
  plan, with no way for the plan to check it restored them.
- It breaks the rule that the host is the only unit of action; a reload acts on hosts the person never selected.

A host with a kit that differs still gets its host actions (move, retype, set properties); a `replace` is for a different
family only.

**Where the decision is made.** The server plans every action it can prove (family differs, position differs, type differs)
and the plug-in reports what it did; nothing in the plan depends on the plug-in choosing between actions.

### 5.5 Requirements the match puts on the data

All of the data is in place: `unique_id`, the placement type and host of every item, the kit on both sides, the type
code and the tolerances. What is not: **height** is only in the properties, so comparing it means reading display strings
(the unit trap the ceiling offset taught).

### 5.6 Scope of the first iteration: level-based and work-plane (level) placement only

Wall-hosted and face-hosted families (switches, sockets, rails, anything on a wall face or an element face) are **not
supported**. *Widened 2026-12-06 and 07 (`blueprint_audit::supported`): a work-plane family on a ceiling, a floor, a wall's face (2026-12-20) or a
level's plane, and a line based family on one of those, are judged and placed. The rest of this section is as first
decided.* They need a host wall or face, which this plan's plan-point comparison cannot judge, and the host may itself be
changed by the same update.

- An element or blueprint item whose hosting is not level-based or work-plane (level) is `unsupported_host`: **flagged, listed
  by room, and otherwise left alone.** It is not compared, not counted as `missing` or `surplus`, and never added, moved,
  retyped or removed by an update.
- Such an item in the blueprint is flagged on the audit (`unsupported_host` on the item) so the author sees what the layout
  cannot cover; it is neither dropped from the blueprint nor placed by an update task.
- **The rule, measured on a real model (2026-11-28, 822 FF&E instances, 642 hosts).** Placement type alone would wrongly accept 90
  face-hosted work-plane items (on ceilings, roofs, stairs, floors and other families' faces); `host` alone would wrongly accept 3
  line-based and 2 wall-hosted items whose `Host` is empty. Both together, with a work-plane family required to name a Level, supported 530 of 642 and flagged 112: 30 on a ceiling
  face, 24 on another family's face, 20 on a roof, 16 on stairs, 13 on a floor, 5 wall-hosted, 3 line-based, 1 work plane with no host. A work-plane family
  hosted on a level reports `Host` as that Level with no face, so it is supported. About one item in six is out of scope, which
  is the cost of this iteration, and the audit reports it by room so the author sees what is not covered.
- **A line-based item (placement type `CurveBased`: a rail, a linear fitting) is the same.** duHast exports it at the midpoint
  of its location curve (2026-11-28) with the start and end in the export, and the server stores the midpoint only, so it
  looks like a point item with no length. A point comparison would call it `moved` or `missing` wrongly, so it is
  `unsupported_host` too, found by the family's placement type (the host rule alone cannot see it: `Host` is empty).
- This does not change populate: how a populate treats a host based item (reported, not placed, since 2026-12-20; it was the nearest wall within 450 mm) and a face based one is as built and is outside this plan.
- Lifting wall devices into scope later means a hosting kind on the blueprint item and a comparison along the host; that is a
  separate plan, not an option here.

## 6. Overrides: what is left

Exclude, nudge, turn, additions, `override_stale` and item-frame nudges are built (`docs/notes/blueprints.md`). What remains:

- **Not driven in a browser:** adding, editing and previewing additions, item-frame nudges and resolving a held nudge.
- **Substitution**: a room that takes another type of the same item. It must report its kit effect before it is saved
  (section 5.3).

## 7. Blueprint update: from a new push to every assigned room

```mermaid
flowchart TD
  P[Revit push of a blueprint] --> Q[Pending revision, nothing changes]
  Q --> R{Person accepts?}
  R -- reject --> X[Kept, marked rejected. End]
  R -- accept --> S[current_revision moves.<br/>Assignments pinned to older revisions<br/>report newer_revision. Nothing else changes]
  S --> T[Revision diff: rev N vs rev N+1]
  T --> V[For each assignment the person ticks<br/>or all not overridden]
  V --> W[Re-resolve with the NEW revision:<br/>fit, effective layout, findings]
  W --> Y{Fit usable?}
  Y -- no --> Z1[Row: cannot judge, reason, nothing planned]
  Y -- yes --> AA[Apply this room's overrides and additions,<br/>flag stale or unused ones]
  AA --> AB[Audit the room's content against the effective layout: section 5]
  AB --> AC[Reduce to ONE action per host: section 5.4<br/>replace / retype / move / set_properties / add / remove / none]
  AC --> AD[Dry-run report per room and in total,<br/>listing what each replace loses]
  AD --> AE{Approve per room or whole batch}
  AE -- yes --> AF[update_room tasks, queued;<br/>ledger updated from the report]
  AE -- no --> AG[Assignment stays pinned to the old revision. Nothing is lost]
```

### 7.1 The revision diff: built

`service::blueprint_diff` and the impact read (`service::blueprint_impact`) are built and described in `docs/notes/blueprints.md`. What the diff does
not do: `kit_changed` is silent when either revision recorded no kit, and `properties_changed` compares instance properties as
exported, so it names a change without saying whether the plug-in could set it.

### 7.2 What happens in one room, by outcome

| Case | Room state | Outcome |
|---|---|---|
| Item unchanged | TRACKED | no action; the ledger row's revision advances |
| Item moved in the blueprint, no override | TRACKED | `move`; if it had `drifted` by hand first, listed and left unless the person resets |
| Item moved, room has a nudge on it | TRACKED | `override_stale`: **held until the person confirms** (keep the nudge on the new recipe, or drop it) |
| Item type changed | TRACKED | **`retype` DROPPED, `replace` shown as one step (2026-12-23) but run as two**: the old element is `substituted`/`retired` and the item `missing`, so Items mode removes one and adds the other; `Locations` mode reports it |
| Nested family changed, or kit changed, type code did not | TRACKED | host finding `kit_differs`, **report only**; a move or retype on the same host still runs |
| Item added in the blueprint | any | `missing`; added; in an UNTRACKED room matched first, so an existing equivalent is adopted, not duplicated |
| Item retired in the blueprint | TRACKED | **built (2026-12-10; run in Revit 2026-12-13, House A WC 01.11):** ledgered element removed in `Items` mode; unledgered match reported only |
| Item retired, room has an addition cloned from it | TRACKED | `clone_of` dangling: addition kept as a free-standing item and flagged; never deleted silently |
| Item excluded in this room | any | not in the effective layout; a ledgered element for it is `retired`, an unledgered one `foreign` |
| Room redrawn since assignment | any | re-resolved against today's outline; items that fall `outside` or `overlap` are findings, nothing blocks |
| Room's edge count now differs | CANNOT-JUDGE | no positions; person maps or boxes; presence report only |
| Room is now a mirror image | CANNOT-JUDGE | says so; the other hand is its own blueprint (decision 7) |
| Room moved or rotated in the model | any | follows (nothing positional is stored); elements that did not move with it show as `moved` |

**Rotation and slightly different shapes** are the resolver's job and stay there: the cyclic shift (door agreement breaking
ties) maps blueprint edges to room edges, recipes are read against the room's own edges (fixed mm, or percentage along the
anchored edge), and the audit compares in the project plan frame *after* that. The audit adds no rotation logic. Where the
resolver cannot map the edges, the audit says so rather than inventing a mapping. Different coarse edge count and the box
(`Frame`) are the two escape hatches that exist today; under a box the audit measures against the box's positions.

## 8. Happy and unhappy paths

| # | Scenario | Happy path | Unhappy paths and their outcome | Needs |
|---|---|---|---|---|
| 1 | Assign to an empty room | resolve, populate task, ledger written from the report | phase missing, room gone: abort in the plug-in (existing checks); family missing: warning | ledger |
| 2 | Assign to a room with matching furniture by hand | audit lists `in_place`/`moved`/`missing`; the room is read as it stands; no duplicates; a kept position is an override | wrong code (`substituted`), extra of the same type (`surplus`), unrelated items (`foreign`): reported, nothing touched. No code (`no_code`) and wall- or face-hosted (`unsupported_host`): **flagged only**, the author fixes the model | audit read, adopt step |
| 3 | Assign to a room whose shape is off | best fit, findings on the few items that fall `outside` | `edge_count_differs`: no positions, person maps edges or draws the box; mirror: other-hand blueprint | existing fit kinds |
| 4 | Assign to a rotated room | cyclic shift maps edges, items turn with the room | two equally good shifts: doors break the tie; none: `doors_disagree` reported, the person pins a shift | existing |
| 5 | Room needs one more guard (column) | addition cloned from CG-2 | anchor outside the fine outline: `outside` finding | `ItemAddition` |
| 6 | Blueprint pushed again, accepted, room untouched | diff, re-resolve, plan shows the real changes, approve, update task | content drifted: report, not overwrite | diff, audit, plug-in update kind |
| 7 | Update touches an item the room overrode | override applies if its base recipe is unchanged | recipe moved: `override_stale`, held for the person | `base` on overrides |
| 8 | Update retires an item | **BUILT (2026-12-10; run in Revit 2026-12-13, House A WC 01.11):** ledgered element removed in Items mode; override or addition on it flagged | unledgered lookalike: reported only | ledger |
| 9 | A person deleted a placed item in Revit | audit shows `removed_by_hand` (built) | re-adding silently would undo a decision; person chooses: **Leave this item out (built)**, or **add it again (built 2026-12-13: *Add it back* in the compare page's item panel queues a one-item update; run in Revit 2026-12-13 on House A WC 01.11)** | ledger, snapshot newer than `placed_at` |
| 10 | A person moved a placed item by hand | audit shows `moved` (by ledger) | update would pull it back: default leaves it; **Keep this position (built, 2026-12-10)** writes it as a nudge; "reset" is the update itself | ledger + footprint read |
| 11 | A person moved a placed item to another room | audit shows `moved_out` | never touched, never re-added in this room until the person decides | owner room per push |
| 12 | Plug-in cannot run the update kind | update stays queued | built (step 5): the plug-in runs `add` and `move`; `move` and `add` run in Revit | plug-in `update_room` handler |
| 13 | Revit session dies mid-task | task `in_progress` | resend (existing); a re-run finds placed elements by ledger and does not duplicate | ledger |
| 14 | A nested family changed in the model, or a family was reloaded with other parts | host finding `kit_differs`, **report only**: family, host and differing parts named; the author reloads in Revit | the next audit reads the result; the plan never reloads | section 5.4 |
| 15 | A nested part was edited by hand, update moves its host | the part moves with the host | `component_edited` is reported before approval; a `replace` of the host would lose it | section 5.4 |
| 19 | Family differs from the layout's (not a kit change) | **`replace` is NOT a separate action (decided 2026-12-10): it is a removal of the old element (built) plus an add of the new (built).** `replaced_from` is NOT NEEDED (decided 2026-12-23): the ledger already forgets a removed element and records the add, so the old key can never read `removed_by_hand`; the pairing is shown in the plan only | hand edits, tags and absorbed changes on the old element are lost: listed before approval | section 5.4, ledger |
| 20 | An item or element has no type code | **flagged, nothing else** | the author gives the type a code in Revit and pushes again | none |
| 21 | A switch or any wall- or face-hosted item is in the blueprint or the room | **flagged `unsupported_host`, left alone** | outside the first iteration | section 5.6 |
| 16 | Room holds a nested part whose host is another room's or a link's | not this room's content | would read as `foreign` if components were candidates; hosts-only candidacy prevents it | host ownership |
| 17 | The model was renamed | nothing is judged | `model_changed` **BUILT as a reading (2026-12-23)**; the store is re-keyed offline with `scripts/rename_models.py` | ledger |
| 18 | The snapshot is older than the placement | `not_yet_seen` | no `removed_by_hand` verdict until the next push | `placed_at` vs `taken_at` |

## 9. What gets built, in order (each step is useful alone)

| Step | State |
|---|---|
| 0 `placement_type` and `unique_id` on every item, `BlueprintItem::hosting` | Built, run in Revit |
| 1 Audit read | Built. `height_differs` is DROPPED (2026-12-23) |
| 1b Kit on a blueprint item, `kit_differs` | Built. `component_edited` is not: a blueprint stores no nested instances |
| 2 Overrides | Built (section 6 for what is left) |
| 3 Revision diff and impact read | Built. They plan `add`, `move`, `remove` (a replace shown as one step) and `report` |
| 4 Ledger | **Partly built** (section 3): recorded from task reports and used by the audit. Run in Revit. Built since: `removed_by_hand` and `moved_out` (both run in Revit 2026-12-13), `not_yet_seen` (read on the compare page after a task add and before a push, 2026-12-13), and **settling a deviation** from the compare page (`service::blueprint_deviation`: *Keep this position* on a moved item and *Leave this item out* on one the room does not hold, both written as the room's own item overrides; driven in headless Chromium on a House A copy only). **Adoption was considered and dropped (2026-12-10)**: re-pushing the blueprint answers a changed template, and a deviation in one room is answered by an override, so a store of a person's confirmations added a concept nothing needed. Removal built (section 3, bullet on removal); left: `retyped_by_hand` and replace as one step |
| 4b Pairing by element id in the blueprint's own source room (section 5.1) | **Built 2026-12-23** (`PairedBy::SourceId`, only in a room the blueprint was captured from, after the ledger and before place) |
| 5 `update_room` in the plug-in | Built; add and move run in Revit (2026-11-29, 2026-12-05). Moving or adding a line has not. **Remove built 2026-12-10 and run in Revit 2026-12-13** |
| 6 The approve flow ("Update assigned rooms") | Built, driven in headless Chromium |

Steps 1 to 3 are server and viewer only and testable on House A (`samples/house-a/`: assignments, the blueprint and a task
already exist). 4 and 5 depend on Revit.

## 10. Decisions and what is still open

- **Instance parameters are applied by choice, per family (agreed and built 2026-12-06; the write runs in Revit, a Yes/No too (2026-12-14)).** A person ticks, in the project's
  settings, which instance parameters blueprint tasks write, on **both populate and update**; nothing else is copied. Needed because
  a family's size can be an instance parameter (a wall finish's width). The list is expected to be **per family**, an exception for
  the families that need it, with nothing ticked by default.
  **Decided 2026-12-06: a ticked parameter is copied as it was captured, in every room, and compared in the audit as such.** A
  value that should follow the room (a finish's width) is then right only in a room the size of the source, and a person fits it
  after the task; that is accepted, because the ways a value can depend on a room are too many to name. Considered and not built:
  a "stretches along the wall" kind of parameter. On House A's WC the finish width is the wall's length less the two end gaps
  captured (1294 - 112 = 1182, 2101 - 99 = 2002), with the family origin at one end, so the width would have to be set before the
  item is positioned. Not measured: that writing `WIDTH_BVN` resizes the family; the values match, nothing was written.

Decided (2026-11-23): identity by ledger and `UniqueId`, no Revit marker; type code is the content identity; tolerances 5 mm /
600 mm / 5 degrees as user settings; remove only ledgered elements; update scope is ticked rooms with "all not overridden"; a
kit mismatch is never `in_place`; nested families are acted on only through their host; **a kit change is reported only and a family reload is refused**;
**level-based and work-plane (level) placement only in the first iteration**; **no-code items are flagged and nothing else**.

Still open:

1. **The server's frame conversion**, in both directions, on elements Revit placed from a task: the probe shows Revit itself adds no
   error, so any offset on a ledgered element would come from the plan frame, which is the first thing to check when one reads
   `drifted` after a real update.

## To do

- **Decided 2026-12-23: populate and update tasks are made on the blueprints page** (inside "Update / populate assigned rooms", `blueprints/Impact.tsx`), for the rooms the open blueprint is assigned to. The Tasks page lists and reads them and no longer makes any.
