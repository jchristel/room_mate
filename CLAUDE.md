# RoomMate — working notes

Revit → Rust → browser room data pipeline. The **reasoning** lives in
[`docs/`](docs/README.md) — this file holds only what is expensive to get wrong
and impossible to infer from the code. Don't duplicate the docs here; link them.

## Read the notes for the area before changing it

This file is the short form. The full rules, with their measurements and what has not been run in Revit, are in `docs/notes/`.
**Read the matching file before editing that area**, and add new detail there, not here. A line belongs here only if breaking it
from outside its area is likely.

| Touching | Read |
|---|---|
| Blueprints: capture, resolver, assignments, overrides, audit, diff, bundles, the blueprints page, the viewer's Blueprint tool | [`blueprints.md`](docs/notes/blueprints.md) |
| Room tasks, the Tasks button, create-RLS and room sets, RLS settings, applying in Revit | [`tasks-and-rls.md`](docs/notes/tasks-and-rls.md) |
| Sheet library, tag rules, elevation facing, which rooms have a sheet or blueprint | [`sheets-and-tags.md`](docs/notes/sheets-and-tags.md) |
| Doors, windows, ingest and storage format, empty pushes, phase filtering | [`openings.md`](docs/notes/openings.md) |
| Ceilings, floors, spaces, FF&E levels, open performance items | [`entities.md`](docs/notes/entities.md) |
| `extractor/`, the Export window, level-scoped pushes, model ids, the server address and LAN binding | [`extractor.md`](docs/notes/extractor.md) |
| Passages, reach, linked-model frame and storeys, labels and tags on the plan, `src-js/` and settings-page gates | [`viewer.md`](docs/notes/viewer.md) |

## Rules that apply across areas

**Data and storage**
- The store takes bytes plus a `SnapshotMeta`, never a payload type, and `SnapshotStore` stays object-safe. Ingest streams to disk; JSON
  framing lives in `state/`. A writer dropped without committing leaves no trace.
- Serialize a stored snapshot only with `encode_snapshot`/`StreamingSnapshot`; the property dictionary is its last line. Element responses
  send each type bag once (`service::type_table`), built after anything that reads the type tier.
- A room id is unique only within a model: every join to a room is model-scoped.
- Property lookup is tiered (instance, then type) and a tier wins only when `Present`.
- Derived answers (attribution, ownership, elevation facing, blueprint placements, audits) are worked out at read time and never stored.
- Authored room references always win over geometry. Ceilings and floors are the exception that has only geometry.

**Geometry and frames**
- Geometry is placed into a project-local frame at read time (`service::placement`), never shared space. What Revit is told goes back into
  the target model's own frame, mm.
- An element joins a storey by level NAME + ELEVATION, never level id (`src-js/renderer/storey.ts`).
- Do not re-derive in `room_m` what duHast measures (door footprint, FF&E level, floor storey). Check which duHast is loaded in Revit first.
- `Level.Elevation` is a shared coordinate; Revit-side z comes from the room.

**Blueprints and tasks**
- A blueprint stores recipes against room edges, never coordinates, and is never mirrored. It comes only from Revit and is never deleted.
- Revisions are append-only; a push is pending until a person accepts it. An assignment is a request, never a result.
- The server resolves and compares; the viewer draws its answers and the plug-in validates and writes. No second placement rule in either.
- A task is a record of what was decided when it was made. Its `x_mm`/`y_mm` is the family's origin, not the footprint's middle.
- Never send `doc.Title` as a model id: use `room_m.model_name.model_id(doc)`.

**Elsewhere**
- `crates/drofus-mcp` is standalone (see below).
- "Not run in Revit" in the notes means exactly that: don't report Revit-side behaviour as verified.

## Verify before claiming done

```
cargo test
cargo fmt --check
cargo clippy --all-targets -- -D warnings
```

All three are CI gates. Touched `src-js/`? Then also:

```
npm run typecheck && npm test && npm run build
```

- `npm run build` is not optional: the bundles and pages under `static/` are generated and committed, and CI fails on a stale copy. Only
  `static/common.js` and `static/tokens.css` are hand-written. Keep the viewer's `emptyOutDir` false.
- Verify frontend changes by driving the page, not by reading the diff.
- Changed a type in `crates/roommate-shared`? `cargo test` rewrites `src-js/settings/generated/`; commit it. Defaults for the settings page
  live once, in `src-js/settings/defaults.ts`.
- The UI framework is React, measured against Rust+WASM: read STRATEGY-BROWSER.md "UI growth" before proposing otherwise.
- **The sample project is `samples/house-a/`**, kept current by `src/sample_data.rs`. Edit nothing in it by hand: after a stored format
  change, run `scripts/make_sample.py` and commit what it writes.
- **Stop every server you start**, and only yours. Measure against a second instance on its own `--port` and a copied store.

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
