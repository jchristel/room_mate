"""The buttons' pushes for a run with nobody to ask: a batch flow (Revit Batch Processor), or any script that has a
document open. The Tasks button's own is `room_m.room_mate.tasks_unattended`.

ASCII only, and no em-dashes: IronPython 2.7 will not parse a file containing one.

**Each is the button's run with its questions turned into arguments, not a second copy of it.** The window's choices
(project, phase, entities, sheets, rooms) arrive as parameters and are checked by `room_m.unattended_choices` with the
rules the windows apply, before anything is read or pushed; then the SAME functions the buttons call do the reading and
the pushing (`_run_export`, `_push_sheets`, `_push_blueprint`), given `QuietForms` where they wanted pyRevit's `forms`.
A change to what a push does is made once.

What a flow must know:

- **They read and push; they never change the model.** Nothing needs saving afterwards (Tasks is the one that writes).
- **The server address comes from `doc`'s own settings**, then `ROOMMATE_SERVER` and `server.json` (`room_m.server_config`),
  pointed at `doc` for the run and put back after, as `tasks_unattended` does.
- **A question the button asks a person is answered "no" and said.** The blueprint push's FF&E freshness check (it
  compares the model with the last FFE push and lets a person stop) is not made: push the FFE in the same flow first.
- Each returns duHast's `Result`: `.status` is False if anything went wrong, `.result[0]` is a dict of what was done.
  Never raises. `say(line)` receives every line (plain `print` when absent).

**Run in Revit 2026 on 2026-12-28**, through an RBP live session on the House model (a viewer-mode session: nothing is
saved): walls (190 stored), rooms, doors, windows and FF&E (32, 26, 46, 822) in one run, three sheets, and two blueprints
(one a pending revision of an existing name, one new), each pushed to a scratch server; and the refusals (an unknown sheet,
room, phase or project; a room with no sheet; one sheet for two rooms; several shared phases and none named). Then as the
three RBP task blocks of the SampleCode repository (`roommate-export`, `roommate-sheets`, `roommate-blueprints`) on the
same model, which is workshared and was opened detached from central by the batch processor.
"""

from duHast.Utilities.Objects.result import Result

from room_m import model_name, project_settings, server_config, task_log
from room_m import report as run_report
from room_m.post_common import fetch_projects
from room_m.unattended_choices import (
    QuietForms,
    blueprint_plan,
    choose_entities,
    choose_phase,
    choose_sheets,
    sheet_assignments,
)
from room_m.utils.provenance import report_build


def _refuse(return_value, problems):
    """Say each problem as a failure. Returns True when there were any, so a caller can `if _refuse(...): return`."""
    for problem in problems:
        return_value.update_sep(False, run_report.say(problem, run_report.FAILED))
    return bool(problems)


def _project(project_id, return_value):
    """The server's project `project_id`, or None with the failure said (the server's own, or the ids it has)."""
    ok, status, payload = fetch_projects()
    if not ok:
        run_report.server_failure("Reading the server's projects", status, payload, return_value)
        return None
    project = next((p for p in payload or [] if p.get("id") == project_id), None)
    if project is None:
        _refuse(return_value, ["The server has no project '{}' (it has: {}).".format(
            project_id, ", ".join(p.get("id") or "?" for p in payload or []) or "none")])
    return project


def _unattended(doc, title, what, say, body):
    """The frame every run here shares: the run's log, the address read from `doc`, the closing line, and an
    exception turned into a red result. `body(return_value, quiet)` does the work and appends its answer to
    `return_value.result`."""
    return_value = Result()
    sink = say or run_report._print
    quiet = QuietForms(sink)
    try:
        task_log.name_run(getattr(doc, "Title", None))
        report_build(return_value)
        for line in run_report.messages_of(return_value):
            sink(line)
        run_report.begin(return_value, sink=sink, title=title)
        server_config.set_project_reader(lambda: project_settings.server_of(project_settings.read_text(doc)))
        run_report.say("Server: {}".format(server_config.describe()))
        body(return_value, quiet)
    except Exception as e:
        task_log.exception("{} failed".format(what))
        return_value.update_sep(False, "{} failed with exception: {} (the log has the steps)".format(what, e))
    finally:
        server_config.set_project_reader(project_settings.server_of_active_document)
        task_log.info("run ended")
        try:
            run_report.finish(return_value, what)
        except Exception:
            pass
    return return_value


def export_unattended(doc, project_id, entities=None, phase_name=None, levels=None, nested=None, docs=None, say=None):
    """The Export button's push (`export_all_entry`) without its window.

    - `entities`: the keys to push (`rooms`, `doors`, `windows`, `ffe`, `ffe_by_space`, `spaces`, `ceilings`, `floors`,
      `walls`), or None for what `Check all` ticks (every one but `ffe_by_space`; both FF&E keys is refused). The rooms push goes first and a failed one holds the rest back, as in the window.
    - `phase_name`: one phase the models share. Left out, the one shared phase is taken; several is refused and named.
    - `levels`: None for whole models, or level NAMES to send level-scoped pushes of (the window's Levels choice).
    - `nested`: the entity keys whose shared nested families are pushed (None: what the single-entity buttons do).
    - `docs`: the documents to read, default `[doc]`; pass linked documents to push several models as one run.

    `.result[0]` is `{"project", "phase", "entities", "models"}`."""
    def body(return_value, quiet):
        from room_m import room_mate
        from room_m.utils.generic import common_phase_names

        chosen, problems = choose_entities(entities, room_mate.ENTITY_EXPORTERS.keys())
        if _refuse(return_value, problems):
            return
        selected = list(docs) if docs else [doc]
        phase, problems = choose_phase(phase_name, common_phase_names(selected))
        if _refuse(return_value, problems):
            return
        project = _project(project_id, return_value)
        if project is None:
            return
        models = [model_name.model_id(d) for d in selected]
        run_report.say("Project '{}', phase '{}', {} from {}".format(
            project_id, phase, ", ".join(chosen), ", ".join(models)))
        room_mate._run_export(selected, project, phase, chosen, return_value, quiet, levels=levels, nested=nested)
        return_value.result.append({"project": project_id, "phase": phase, "entities": chosen, "models": models})

    return _unattended(doc, "Export (unattended)", "unattended export", say, body)


def sheets_unattended(doc, project_id, sheets=None, rooms_by_sheet=None, say=None):
    """The Sheets button's push (`sheets_export_entry`) without its window: sheets to the project's sheet library.

    - `sheets`: sheet NUMBERS to push, or None for every sheet of the model. A number that names no sheet is refused.
    - `rooms_by_sheet`: `{sheet number: [room ids]}`, the rooms each sheet covers (default none). The rooms only
      supply the figures the library ranks a sheet on; no room is linked to a sheet.

    A project with no tag type code is pushed anyway, saying so: item tags are not kept, room tags are.
    `.result[0]` is `{"project", "sheets"}` (the numbers asked for; the lines say what the server did with each)."""
    def body(return_value, quiet):
        from room_m import room_mate
        from room_m.utils.sheets import all_placed_rooms, sheets_of

        chosen, problems = choose_sheets(sheets, sheets_of(doc))
        if _refuse(return_value, problems):
            return
        assignments, problems = sheet_assignments(chosen, rooms_by_sheet, all_placed_rooms(doc))
        if _refuse(return_value, problems):
            return
        project = _project(project_id, return_value)
        if project is None:
            return
        room_mate._warn_no_type_code(project, return_value)
        room_mate._push_sheets(project, assignments, doc, None, return_value, quiet)
        return_value.result.append({"project": project_id, "sheets": [s.get("number") for s in chosen]})

    return _unattended(doc, "Sheets export (unattended)", "unattended sheet export", say, body)


def blueprints_unattended(doc, project_id, phase_name, blueprints, say=None):
    """The Blueprint button's push (`blueprint_export_entry`) without its window: a blueprint is a room and its sheets.

    - `phase_name`: the phase whose placed rooms are offered.
    - `blueprints`: `[{"room": room id, "sheets": [sheet numbers], "name": optional}]`. The name defaults to the
      room's name; a name the project already has becomes a pending revision to accept in the viewer. As in the
      window, a room with no sheet is refused, a sheet goes to one room only and two blueprints may not share a name.

    Push the Rooms and FFE first: the server builds the blueprint from them, and this does not compare the model
    with the last FFE push (see the module's note). `.result[0]` is `{"project", "phase", "blueprints"}` (names)."""
    def body(return_value, quiet):
        from room_m import blueprint_export_form, room_mate
        from room_m.utils.generic import document_phases
        from room_m.utils.sheets import placed_rooms, sheets_of

        phases = [p["name"] for p in document_phases(doc)]
        if phase_name not in phases:
            _refuse(return_value, ["No phase '{}' in the model. The phases are: {}.".format(phase_name, ", ".join(phases))])
            return
        plan, problems = blueprint_plan(
            blueprints, placed_rooms(doc, phase_name), sheets_of(doc), blueprint_export_form.default_name)
        if _refuse(return_value, problems):
            return
        project = _project(project_id, return_value)
        if project is None:
            return
        room_mate._warn_no_type_code(project, return_value)
        return_value.append_message("Phase '{}'".format(phase_name))
        for room, name, chosen in plan:
            room_mate._push_blueprint(project, doc, room, name, chosen, return_value)
        return_value.result.append({"project": project_id, "phase": phase_name, "blueprints": [p[1] for p in plan]})

    return _unattended(doc, "Blueprint export (unattended)", "unattended blueprint export", say, body)
