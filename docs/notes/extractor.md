# The Revit extractor and reaching the server

Working notes: what is expensive to get wrong and impossible to infer from the code. Indexed from [`CLAUDE.md`](../../CLAUDE.md).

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
**Run in Revit** (a level-scoped push, 2027-01-01 and 02).

**Every line of a run's log is marked `[Model #4f2a]`** (`task_log.name_run`, set by `_finishing` and the unattended run): several Revit
sessions write the one file at once. **The Sheets button reads and sends ten sheets at a time** (`room_m.sheet_run`): reading is minutes, so a
cancel or a dead Revit loses only the group in hand, and a cancelled export has SENT the earlier groups. A blueprint is already one push per
room. **Unattended pushes** (`room_m.unattended`: export, sheets, blueprints; Tasks keeps `room_mate.tasks_unattended`) call the buttons' own `_run_export`, `_push_sheets` and `_push_blueprint` with `unattended_choices.QuietForms` where those wanted pyRevit's `forms`, so there is one push, not two. The window's rules live in `unattended_choices` (testable on CPython) and refuse a wrong argument before anything is read. The blueprint push skips the FFE freshness check (it asks a person). **Run in Revit 2026 on 2026-12-28 through a live session and as the three RBP task blocks (a workshared model, opened detached).** The unattended default entities are what `Check all` ticks: FF&E by space is left out and both FF&E keys are refused, as in the window; the first task run pushed FF&E twice. **Two things only a run in Revit showed (2026-12-28):** `Result.message_as_list` is a PROPERTY in the pinned duHast (`report.messages_of` reads either; `report.finish` had been printing no lines for any run), and a batch session's IronPython has no `socket`, so `urllib` cannot be imported (`room_m.quoting` encodes with .NET). **`_finishing` wraps button entries only** (`test_entries.py`): it once sat on the one-blueprint push, which closed every blueprint "with
no problems".

**The windows share their rules** (`match_rule`: filter words, the `{Parameter}` sheet-to-room rule, duplicate names; `prefs`: `%APPDATA%\RoomMate\prefs.json`; `phase_hint`: the phase the server holds, which arrives with the project list as `model_phases`, so a project change makes no request). "Check all matched" checks only what HAS a match. Every entry says one readable line per result and one Finished line (`report`, `_finishing`). **IronPython 2.7 cannot store `print`**; `test_py2_syntax.py` guards what CPython 3 accepts and Revit does not. Each button is described in [`docs/REVIT-BUTTONS.md`](../REVIT-BUTTONS.md). **Not run in Revit** except as noted there.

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

**Revit's room for a face or line based item is not taken as it is.** For a line on a wall face or a floor,
`get_Room(phase)` answers the room on the other side of the host (the floor line got the room below), and for a line on a
ceiling above the room's upper limit it answers none (House A, 2027-01-02). So such an item with no room calculation point
is asked again 100 mm off its face (`GetRoomAtPoint` along the instance's Z; 300 mm when it had no room), and that room
wins when there is one. A ceiling fitting whose Z points up finds none and keeps Revit's answer. The push
(`utils.items.item_facts`) and what acts on a room's contents (`utils.items.instances_by_room`) share the reading:
with two readings an update reported a line as "no longer in the room" that had not left it. Spaces are not corrected.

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

## The model id is the central model's name, never a local file's

`doc.Title` of a workshared local file is `<central>_<Revit user name>`, so each person pushing one model made a model of their own (House A's
sample still holds `Building_BF_Framing_jan.r.christel`). Every id the plug-in sends (the push envelope, a sheet's `document_title` and room link,
a blueprint push, a task claim) is `room_m.model_name.model_id(doc)`: the central file's name from `GetWorksharingCentralModelPath`, without
`.rvt`, falling back to the title with `_<Application.Username>` removed. Not workshared, cloud and detached models keep their title: a cloud title
carries no user name (checked in Revit), and a detached copy must not replace the central model's data. **Never send `doc.Title` as an id again.** Data pushed under a local file's name
stays under it until `scripts/rename_models.py` is run on the store (server stopped; `docs/REVIT-BUTTONS.md`, "Renaming models already
pushed"). **A new place that stores a model's name must be one that script rewrites** (a `model_id` or `document_title` key in an authored
JSON file is; anything else is not). **Run in Revit for a detached model** (2027-01-02); not for a workshared local file.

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
  (`provenance`); an unreachable one names the URL and the usual causes. An address kept in the model was run in Revit 2027-01-02; the Server button was not
