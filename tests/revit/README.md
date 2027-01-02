# Revit tests

What must still work in Revit after a change that touches it. The Gherkin files are the list: a scenario is a test and
its `Then` lines are the expected outcome.

Run them when a change touches the add-in (`extractor/`), a task, a blueprint, a room layout sheet, or anything the
add-in sends or reads. `cargo test` and the extension's unit tests do not replace them: they have no Revit.

## Running

```
python3 tests/revit/run.py --list           # what there is
python3 tests/revit/run.py --check          # every step is defined (no Revit)
python3 tests/revit/run.py                  # everything
python3 tests/revit/run.py --tag faces      # scenarios carrying a tag
```

Each run writes `results/<time>/report.md` (pass or fail per scenario, the step that failed and why, the model, add-in
and duHast used), `results.json`, and the Revit console of each feature.

## What it needs

- The Windows machine running RevitBatchProcessor's task server, and `vm.py <host> up` done so the tunnel is open.
- The models named in `config.local.json` (copy `config.example.json`) in that server's projects.
- The RoomMate extension installed in that Revit: duHast comes from it, unless a model's `duhast_src` names a duHast
  package to use instead. The add-in library under test is copied from this checkout on every feature.
- A large model names `export_levels` on its config entry: one script may run for 1200 s, and a whole-model push can
  take longer.
- For a model with its own project settings, `fixtures` on that model in the config names the folder holding
  `<server_project>.toml`.
- A free port (5161): the run starts its own server, with empty storage and the project settings in `fixtures/`, and
  throws it away.

The model is never saved. The runner refuses to start while the task server has a session open.

## Which tags

| Tag | Covers |
|---|---|
| `@rls` | room layout sheets, overwrite |
| `@populate` | populate tasks |
| `@update` | update tasks |
| `@faces` | items on wall, floor and ceiling faces |
| `@blueprint` | capture, assign, audit, revisions |
| `@library` | what the blueprint library refuses |
| `@export` | what a push leaves on the server |
| `@bulk` | many rooms in one run (local) |
| `@aushfg` | the local AusHFG tests |

## Writing one

- A feature file gets a Revit session and a server of its own. **`Background` runs once per file**, not before every
  scenario (Gherkin proper runs it each time; here that would be minutes of export per scenario). Scenarios run in
  order and share the model, so a scenario says what it needs with `Given` and does not lean on an earlier one.
- Only `Feature`, `Background`, `Scenario`, `Given/When/Then/And/But`, tags and comments are read. Anything else is an
  error.
- `@model:<name>` on a feature picks a model from the config; `house` otherwise.
- A step is a function in `steps/` (on this machine: asserts on the server) that may call a function in
  `revit_side/lib.py` (inside Revit, IronPython). A Revit function opens transactions with `txn` only: a script that
  dies inside one leaves the session unable to start another.
- One step is one script to the session, which ends after 1200 s.
- Tags and counts such as "18 tags" are what House A gives. A changed model means checking them again.

## Local tests

`local/` is ignored by git: features, steps and project settings for models that must not be published (the AusHFG
rooms). The runner picks them up when they are there.

## Not covered

The Revit buttons and their windows (the unattended entry points are what runs), the viewer's own pages, saving a
model, spaces, and rooms other than the ones the scenarios name.
