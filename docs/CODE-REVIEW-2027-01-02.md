# Weekly review, 2027-01-02

Range: `8b231c9..00c4859` (108 commits, 333 files).

## Pass 1 (scripts/weekly_review.py, python3.13)
- Symbols, `.md` paths, section references: nothing new.
- Routes without a tool (1): `/projects/{id}/sheet-layout`. Added the tool `get_sheet_layout`. Now 53 read routes, 84 tools.
- Modules past ~500 real lines (6, UNJUDGED): `assignments.rs` 598, `blueprints_api.rs` 583, `sample_data.rs` 681, `blueprint_capture/mod.rs` 508, `rls_plan.rs` 584, `task_build/populate.rs` 570.

## Pass 2
cargo test --workspace 1379 passed, fmt and clippy clean; extractor tests 555 OK, `check_extension.py` and `check_drofus_standalone.py` clean; typecheck, vitest 912, build (no change to `static/`).

## Docs brought up to the code
- `SETTINGS.md`: `[blueprint_audit]`, `[[blueprint_parameters]]` and `[sheet_layout]` were all missing.
- `API.md`: sheet layout, blueprint compliance and blueprint parameter routes added.
- `README.md`, `REPO-LAYOUT.md`: sheet layout; `scripts/AusHFG/`.
- `STRATEGY-MCP.md`: said settings tools are read-only; there are write tools behind `--allow-writes`.
- `module-plan.html`: 77 modules' figures regenerated. Blurbs and import edges not reviewed.

## Pass 3
1. Stale rationale (all fixed): `EXTRACTOR.md`, `REVIT-BUTTONS.md`, `PLAN-blueprints.md` and `notes/tasks-and-rls.md` still said placing items, `overwrite_layout`, sets of rooms and the turn of an angled room had not run in Revit. `PLAN-blueprints.md` still listed the title block's drawable area as not built (now the typed `[sheet_layout]`).
2. Module state outside the store, new in range: `arranged` (`viewer/app/rlsArranged.ts`), `stop` (`documentData.ts`), `acceptedScope` (`poll.ts`). The last two are polling bookkeeping. `arranged` is UI state the RLS tool's leave guard reads; its header says why it exists, not why it is not in the store.
3. Long modules: the six Rust ones above. TS, none with a recorded reason (the script checks Rust only): `renderer.ts` 825 (777 at last review), `connections.ts` 633 (unchanged), `Zone.tsx` 566 (448), `Assign.tsx` 512 (497), `settings/App.tsx` 508 (405).
4. Docs disagreeing: the Revit-run status above (`EXTRACTOR.md` against the tests since). None other found in the pairs touched; not every pair was read.
5. Shipped but described as unbuilt in a strategy doc: the MCP line above; none other found by searching for this range's features.

## Revit runs, 2027-01-02 (live session on the VM, House A, add-in 00c4859, a throwaway server)

Nothing was saved. Run and checked:
- Every unattended push: export (all entities, whole and level-scoped), 20 sheets with their rooms, a blueprint.
- Sheets carry the room outline, view depth and far clip, annotation crop, section heights and paper size; tag rules were read.
- `tasks_unattended`: warned tasks held back without `proceed_with_warnings`; "completed WITH PROBLEMS" and "WITH WARNINGS".
- Sheet tasks: view name per kind, a moved viewport, a turned 3D camera, annotation crops equal to the template's, section
  box heights equal to the template's on three rooms, every elevation tag checked at its rule's offset from the item's centre.
- A mirrored `update_room` add: same point, facing and hand as the item deleted. Audit 14 of 14 judged items in place.
- A server address kept in the model; `family_name` and `host` on pushed items.

Still not run:
- **Line items** (an update moving or adding a line, a line on a floor or ceiling face off a level, into another room).
  Blocked in setting up the test: a line put on the floor or a wall face of WC 01.11 was counted in the next room, and one on
  the ceiling in none, so no blueprint picked it up. A face placement then left Revit on an error dialog and the session was ended.
- **Every window and button** (a batch session cannot click them), the Server button, a workshared local file's model id,
  a tag on a linked element.

## Found by the runs (not fixed)
- `overwrite_rls` does nothing. The RLS tool's "overwrite" box and the blueprints page's "Overwrite sheets that already
  exist" send it, the server stores it, and no file in `extractor/` reads it: a sheet task for a room that has its sheet
  aborts with "already exists" either way.
- A line item lying on a floor or wall face may be given the neighbouring room (seen once each, with a window shade
  flashing family; not investigated further).

## By priority, and what was done

| Priority | Finding | Outcome |
|---|---|---|
| Urgent | `overwrite_rls` does nothing | Fixed in its own pull request, with sheets from a populate task |
| Major | A face or line based item counted in the room behind its face | Fixed: `utils.items` asks again off the face; line moves and re-adds run in Revit |
| Major | FF&E push grows to many minutes | Cause found in duHast: the levels were collected once for every item without one (114 ms a time on a large model). Fixed on the sample code repo's `item-export-levels-once`; `duhast.lock` needs bumping once it is merged |
| Minor | Six modules past the split trigger | Five split; `sample_data.rs` is test only and the check now says so |
| Minor | Diff lists a wall finish as "moved" by 0.0 mm | Open |
| Minor | One corner guard cannot be flipped | Open |
| Minor | A set's schedules are planned at the template's size | Open |
| Minor | Sets have no item tags or hidden walls | Open, not built |
| Minor | `renderer.ts`, `Zone.tsx`, `settings/App.tsx` have grown | Open |
| To decide | A line based family on a wall face is `unsupported_host`, while face based families are supported on any face | Open |
