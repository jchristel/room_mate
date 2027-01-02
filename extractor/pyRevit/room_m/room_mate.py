# License:
#
#
# Revit Batch Processor Sample Code
#
# BSD License
# Copyright 2026, Jan Christel
# All rights reserved.

# Redistribution and use in source and binary forms, with or without modification, are permitted provided that the following conditions are met:

# - Redistributions of source code must retain the above copyright notice, this list of conditions and the following disclaimer.
# - Redistributions in binary form must reproduce the above copyright notice, this list of conditions and the following disclaimer in the documentation and/or other materials provided with the distribution.
# - Neither the name of the copyright holder nor the names of its contributors may be used to endorse or promote products derived from this software without specific prior written permission.
#
# This software is provided by the copyright holder "as is" and any express or implied warranties, including, but not limited to, the implied warranties of merchantability and fitness for a particular purpose are disclaimed.
# In no event shall the copyright holder be liable for any direct, indirect, incidental, special, exemplary, or consequential damages (including, but not limited to, procurement of substitute goods or services; loss of use, data, or profits;
# or business interruption) however caused and on any theory of liability, whether in contract, strict liability, or tort (including negligence or otherwise) arising in any way out of the use of this software, even if advised of the possibility of such damage.
#
#
#

import copy
import functools

from collections import namedtuple

from duHast.Utilities.Objects.result import Result
from duHast.pyRevit.UI.doc_selector import pick_document

from room_m.utils.ui import (
    choose_project,
    choose_phase,
)

from room_m.utils.generic import (
    document_phases,
    element_id_str,
    entities_label,
)

from room_m.utils.provenance import (
    report_build,
)

from room_m.utils.sheets import (
    placed_rooms,
    sheets_of,
)
from room_m.exporters.sheets import read_sheets
from room_m.blueprint_export_form import describe_items
from room_m.post_blueprints import describe_outcome, explain_refusal, post_blueprint
from room_m.post_sheets import describe_outcomes, post_sheets
from room_m.post_tags import all_observations, post_observations
from room_m.post_tasks import claim_tasks, report_tasks
from room_m import project_settings, rls_settings, server_config, task_dispatch, task_log
from room_m import report as run_report
from room_m.post_common import SERVER_URL_PROJECTS, fetch_projects, fetch_text
from room_m import model_name, phase_hint, prefs
from room_m.sheet_tags import describe_outcome as describe_tag_outcome, describe_problems

from room_m.utils.post_envelope import (
    build_run_envelope,
    build_model_block,
)

from room_m.exporters import rooms as rooms_exporter
from room_m.exporters import doors as doors_exporter
from room_m.exporters import windows as windows_exporter
from room_m.exporters import ffe as ffe_exporter
from room_m.exporters import spaces as spaces_exporter
from room_m.exporters import ceilings as ceilings_exporter
from room_m.exporters import floors as floors_exporter
from room_m.exporters import walls as walls_exporter


def _finishing(what):
    """Close a button's run the same way for every button: whatever the entry returned, say `Finished: <what>`
    and whether anything went wrong (`room_m.report.finish`). A decorator, so an early `return` inside the
    entry cannot skip it."""
    def wrap(entry):
        @functools.wraps(entry)
        def run(doc, uiapp, output, forms, *args, **kwargs):
            # every line of this run's log says which model's run it is
            task_log.name_run(getattr(doc, "Title", None))
            result = entry(doc, uiapp, output, forms, *args, **kwargs)
            run_report.finish(result, what)
            return result
        return run
    return wrap


def _fail(return_value, message):
    """Say `message` as a failure and turn the run red."""
    return_value.update_sep(False, run_report.say(message, run_report.FAILED))


# The address kept in the open model is looked for when a request is made (room_m.server_config).
server_config.set_project_reader(project_settings.server_of_active_document)


ROOMS = "rooms"
DOORS = "doors"
WINDOWS = "windows"
FFE = "ffe"
FFE_BY_SPACE = "ffe_by_space"
SPACES = "spaces"
CEILINGS = "ceilings"
FLOORS = "floors"
WALLS = "walls"
# Not an exporter of its own: the chosen curtain panels ride in the windows bucket (`room_m.curtain_panels`)
CURTAIN_PANELS = "curtain_panels"


EntityExporter = namedtuple(
    "EntityExporter", ["export_model", "post_bucket", "stamp_envelope"])

# What each entity contributes to a run, and the ONLY place an entity is named
# in this module's machinery. `export_entry` dispatches over this table rather
# than branching per entity, so adding windows or FF&E is a new module in
# `room_m.exporters`, one row here, and one entry point -- not another `if` in
# the run driver.
#
# **Windows cost exactly one row**, which is what this table was written to make
# true and is now measured rather than claimed: no new branch in the run driver,
# no ordering, no new envelope field. The one thing that did NOT come for free
# was the pyRevit button, which used to live outside this repository -- the
# bundles are in `extractor/pyRevit/RoomMate.extension` now, so a new entity
# costs a row here and a button in the same commit.
#
# **FF&E cost one row too, and that is the stronger result.** Windows are a
# second OPENING and reuse the door record entirely, so a row was always going
# to be enough. An item is a different record with a different translation, a
# different extraction pass and no nested filter -- and the table still did not
# notice, because what it dispatches over is "how does this entity contribute to
# a run", which was never about what the entity is. What each row points at
# absorbed the difference: `room_m.post_entity` grew a `translate` field, and
# `room_m.exporters.ffe` supplies its own.
#
# **FF&E's second row costs nothing new either, and that is the table proving
# the same point from a third direction.** `FFE_BY_SPACE` pushes the identical
# record to the identical server bucket -- only `export_model` differs, by one
# keyword argument -- so it is a row whose `post_bucket` and `stamp_envelope`
# are literally the ones already in the table above it. See
# `room_m.exporters.ffe` for why this is two rows and two buttons rather than
# one row auto-detecting which reference a document has.
#
# **Spaces cost one row as well, and they are the case that tested the table
# from the other side.** Doors, windows and FF&E all push elements that reference
# rooms. A space references nothing -- it is matched to a room later, by value,
# on the server -- and it is the first entity whose push rules differ from every
# sibling's: an empty bucket is sent rather than refused, and a disagreeing phase
# is quarantined rather than refused. Neither difference reached this table,
# because both live in `room_m.exporters.spaces` and `room_m.post_spaces`, which
# is exactly the split the table exists to keep.
#
# **`blocking` is gone, and its absence is the change.** It used to say that a
# model's rooms had to land before its doors were attempted, because the server
# refused a doors push to a model with no rooms. The server no longer asks: it
# resolves a door's rooms itself, and "the rooms have not arrived yet" is a state
# it reports rather than refuses. So there is no ordering left for the table to
# encode. The one rule is the run's, not an entity's: a rooms push that does not
# succeed holds back the rest of that run (`export_form.push_buckets`).
ENTITY_EXPORTERS = {
    ROOMS: EntityExporter(
        export_model=rooms_exporter.export_model,
        post_bucket=rooms_exporter.post_bucket,
        stamp_envelope=rooms_exporter.stamp_envelope,
    ),
    DOORS: EntityExporter(
        export_model=doors_exporter.export_model,
        post_bucket=doors_exporter.post_bucket,
        stamp_envelope=doors_exporter.stamp_envelope,
    ),
    WINDOWS: EntityExporter(
        export_model=windows_exporter.export_model,
        post_bucket=windows_exporter.post_bucket,
        stamp_envelope=windows_exporter.stamp_envelope,
    ),
    SPACES: EntityExporter(
        export_model=spaces_exporter.export_model,
        post_bucket=spaces_exporter.post_bucket,
        stamp_envelope=spaces_exporter.stamp_envelope,
    ),
    FFE: EntityExporter(
        export_model=ffe_exporter.export_model,
        post_bucket=ffe_exporter.post_bucket,
        stamp_envelope=ffe_exporter.stamp_envelope,
    ),
    # Same server bucket as FFE -- `ffe_exporter.post_bucket` posts under the
    # one "ffe" entity regardless of which row called it. Only `export_model`
    # differs, and only by which spatial reference it reads; see
    # `room_m.exporters.ffe.export_model_by_space`.
    FFE_BY_SPACE: EntityExporter(
        export_model=ffe_exporter.export_model_by_space,
        post_bucket=ffe_exporter.post_bucket,
        stamp_envelope=ffe_exporter.stamp_envelope,
    ),
    CEILINGS: EntityExporter(
        export_model=ceilings_exporter.export_model,
        post_bucket=ceilings_exporter.post_bucket,
        stamp_envelope=ceilings_exporter.stamp_envelope,
    ),
    FLOORS: EntityExporter(
        export_model=floors_exporter.export_model,
        post_bucket=floors_exporter.post_bucket,
        stamp_envelope=floors_exporter.stamp_envelope,
    ),
    WALLS: EntityExporter(
        export_model=walls_exporter.export_model,
        post_bucket=walls_exporter.post_bucket,
        stamp_envelope=walls_exporter.stamp_envelope,
    ),
}


def rooms_export_entry(doc, uiapp, output, forms):
    """Push ROOMS AND THEN DOORS -- the full push, and the original entry point.

    Kept combined under its original name deliberately. Narrowing it to rooms
    would not fail -- it would keep succeeding while quietly no longer pushing
    doors, which is the worst shape a behaviour change can take. The split
    lives in the two siblings below instead, where wiring a new button is what
    opts into it.

    Its button has been retired in favour of the Export window.

    :return: Result object with status and message.
    :rtype: Result
    """
    return export_entry(doc, uiapp, output, forms, (ROOMS, DOORS))


def rooms_only_export_entry(doc, uiapp, output, forms):
    """Push ROOMS alone, leaving whatever doors the model already has on the
    server untouched.

    For re-pushing rooms after a plan change without paying for the door export
    and its per-door Revit room-reference reads, which are the slow half of a
    combined run.

    :return: Result object with status and message.
    :rtype: Result
    """
    return export_entry(doc, uiapp, output, forms, (ROOMS,))


def doors_export_entry(doc, uiapp, output, forms):
    """Push DOORS alone.

    A doors push carries no room data, only room *ids*, so it never needed the
    rooms re-sent. It used to need them to already be *there* -- the server
    refused otherwise -- and that is no longer true either: the server resolves a
    door's rooms itself and reports "not yet" rather than refusing. So this entry
    is now genuinely independent, and doors may be pushed before their rooms.

    :return: Result object with status and message.
    :rtype: Result
    """
    return export_entry(doc, uiapp, output, forms, (DOORS,))


def windows_export_entry(doc, uiapp, output, forms):
    """Push WINDOWS alone.

    A windows push carries no room data, only room *ids* -- and in a facade
    model, usually not even those, because Revit cannot resolve a room across a
    link. It needs nothing on the server first: an unresolvable or absent
    reference is reported rather than refused, so windows may be pushed before
    their rooms or without them entirely.

    **Its button is wired in this repository**, under
    `extractor/pyRevit/RoomMate.extension`, which is what stops an entity being
    added without one. Widening an existing entry point instead would be worse:
    `rooms_export_entry` still pushes rooms AND doors despite its name, and
    quietly adding windows to it would keep succeeding while changing what every
    existing button does.

    :return: Result object with status and message.
    :rtype: Result
    """
    return export_entry(doc, uiapp, output, forms, (WINDOWS,))


def ffe_export_entry(doc, uiapp, output, forms):
    """Push FF&E alone.

    An FF&E push carries no room data, only room *ids* -- and unlike a windows
    push in a facade model, it usually does carry them: FF&E lives in the same
    document as the rooms it serves, which is the premise of the entity. Revit
    cannot schedule FF&E against those rooms, and this is the push that lets
    RoomMate do it instead.

    It needs nothing on the server first: an unresolvable or absent reference is
    reported rather than refused, so FF&E may be pushed before its rooms.

    **Its button is wired in this repository**, under
    `extractor/pyRevit/RoomMate.extension`. Widening an existing entry instead
    would be worse: `rooms_export_entry` still pushes rooms AND doors despite
    its name, and quietly adding a third entity to it would keep succeeding
    while changing what every existing button does.

    **A combined rooms-and-FF&E entry would be genuinely useful** and is
    deliberately not added here. The two live in one document, so one run could
    read it once and push both -- but that is a new entry point and a new button,
    one line of `export_entry(..., (ROOMS, FFE))`, and adding it before anyone
    has asked would be a third unwired button rather than a saving.

    :return: Result object with status and message.
    :rtype: Result
    """
    return export_entry(doc, uiapp, output, forms, (FFE,))


def ffe_by_space_export_entry(doc, uiapp, output, forms):
    """Push FF&E alone, identified against SPACES rather than rooms.

    The entry a services model uses: `ffe_export_entry` reads
    `FamilyInstance.get_Room(phase)`, which resolves nothing for every
    instance in a document that holds no Room elements at all -- the ordinary
    shape of a fit-out services model, which holds Spaces instead. This entry
    reads `get_Space(phase)` in the same way and writes what it finds to
    `owner_spaces` rather than `room`.

    **A separate entry point rather than a flag that probes the document.**
    Which spatial element a model actually carries is a project fact this run
    does not detect; `ffe_export_entry` and this one are two explicit choices,
    on the same terms `rooms_export_entry` and `rooms_only_export_entry` are.
    Reading both references per instance was rejected for the same reason
    `rooms_only_export_entry` exists: it is the slow half of a push, doubled,
    for a value this run was not asked for.

    Still pushes to the same server bucket as `ffe_export_entry` -- FF&E is one
    entity on the wire regardless of which reference identified it, and
    `owner_spaces` rides every item alongside `room`, whichever one a given
    run populated. It needs nothing on the server first, for the same reason
    `ffe_export_entry` does not: nothing server-side joins `owner_spaces` to
    anything, so there is nothing for it to arrive too early for.

    **Its button is wired in this repository**, under
    `extractor/pyRevit/RoomMate.extension`.

    :return: Result object with status and message.
    :rtype: Result
    """
    return export_entry(doc, uiapp, output, forms, (FFE_BY_SPACE,))


def spaces_export_entry(doc, uiapp, output, forms):
    """Push SPACES alone.

    The entry a services model uses. A spaces push carries no room references at
    all -- not even ids -- because a space is matched to a room by a value
    somebody chose, on the server, across models. So it needs nothing on the
    server first and cannot be pushed too early.

    **Two things about a spaces run differ from every other entity's, and both
    are worth knowing before pressing the button.**

    A run pushes ONE phase, and the disciplines do not agree on what to call it.
    Measured on a real project: the mechanical model keeps nearly all its spaces in a
    phase called `Future` while the hydraulic, fire and electrical models use
    `New Construction`. `choose_phase` offers only names common to every selected
    document, so a run over all four under the common name pushes three models in
    full and one space from the fourth. That is a correct push of a phase that
    model barely uses, and nothing about it is an error -- which is why
    `exporters.spaces.export_model` reports "N of M spaces are in phase X" for
    every model, every run. **Read that line.** Two runs, one per phase, is the
    answer when it looks wrong.

    An empty bucket is sent rather than refused, unlike every other entity's.
    "This services model was audited and holds no spaces" is the finding, and a
    different fact from "it was never pushed".

    **Its button is wired in this repository**, under
    `extractor/pyRevit/RoomMate.extension`. Widening an existing entry instead
    would be worse: `rooms_export_entry` still pushes rooms AND doors despite
    its name, and quietly adding a fifth entity to it would keep succeeding
    while changing what every existing button does.

    :return: Result object with status and message.
    :rtype: Result
    """
    return export_entry(doc, uiapp, output, forms, (SPACES,))



def ceilings_export_entry(doc, uiapp, output, forms):
    """Push CEILINGS alone.

    **A ceilings push carries no room reference at all, so it can never be too
    early.** Doors and windows name their rooms by id and FFE names one; a
    Revit ceiling has no room parameter and a room has no ceiling parameter, so
    the association is derived from polygon overlap on the server, on every
    read. Push ceilings before their rooms and nothing dangles -- the ceilings
    simply attribute to nothing until the rooms land, and then they do.

    **The phase filter here is the DOORS range test, not the rooms equality
    test.** A ceiling is built in one phase and may be demolished in a later
    one. Running it through the rooms predicate would return nothing, silently.
    House A cannot catch that mistake -- no ceiling there is demolished, so the
    two tests agree on that document by accident -- which is why it is written
    down in `exporters.ceilings` rather than left to a passing run.

    **A ceiling whose geometry duHast cannot measure is still pushed**, with an
    empty polygon, so "no such ceiling" and "a ceiling nobody could measure"
    stay distinguishable. The exporter fails the model if the export comes back
    SHORT of the collector's count, which is what an older duHast does: check
    which duHast the extension is running before trusting such a push.

    :return: Result object with status and message.
    :rtype: Result
    """
    return export_entry(doc, uiapp, output, forms, entities=(CEILINGS,))


def floors_export_entry(doc, uiapp, output, forms):
    """Push FLOORS alone.

    Everything `ceilings_export_entry` says holds here, and for the same
    reasons: a floor carries no room reference, so it cannot be pushed too
    early; its phase filter is the range test; an unmeasurable floor is still
    pushed with an empty polygon; and a short export fails the model.

    **Two things are worth knowing before pressing the button on a real
    project.** The category is `OST_Floors`, so structural slabs are pushed
    alongside finish floors -- the `Structural` parameter tells them apart on
    the server. And the room association is MODEL-SCOPED: a floor is only ever
    attributed to rooms in its own document, so if a project keeps its slabs
    in a base-build model and its rooms in fit-out models, every slab reports
    no room. That is a reported state, not a failure, and it is the first
    thing a floors probe on such a project should look at.

    **Its button is wired in this repository**, like every entry point's since
    the bundles moved here.

    :return: Result object with status and message.
    :rtype: Result
    """
    return export_entry(doc, uiapp, output, forms, entities=(FLOORS,))


def walls_export_entry(doc, uiapp, output, forms):
    """Push WALLS alone.

    A wall carries its rooms already (the rooms whose boundary it is, read by duHast from the rooms' own
    boundary segments), and the server takes those ids as they come, so a walls push cannot be too early: it
    may arrive before its rooms. The phase filter is the range test (created at or before, not demolished
    before), a wall duHast cannot measure is still pushed with an empty polygon, and a curtain wall or glass
    balustrade (no solid) is pushed as its location line widened by half its width.

    **Not run in Revit as a button**; the exporter was driven through a live session on House A.

    :return: Result object with status and message.
    :rtype: Result
    """
    return export_entry(doc, uiapp, output, forms, entities=(WALLS,))

def _single_document(doc, forms, button_name):
    """The ONE document a sheet run works in, or None. `pick_document` is multiselect-capable;
    a sheet run names rooms and sheets of one document, so more than one is refused rather
    than guessed at."""
    picked = pick_document(doc, forms, button_name=button_name, multiselect=True)
    if not picked:
        return None
    if not isinstance(picked, (list, tuple)):
        picked = [picked]
    if len(picked) != 1:
        forms.alert(
            "Pick exactly one model: the rooms and the sheets you choose belong to one document.",
            title="Roommate - export aborted", warn_icon=True)
        return None
    return picked[0]


def _report_tag_problems(pushed, return_value):
    """The tags duHast could not read, per sheet: a warning and never a stop."""
    for p in pushed:
        for line in describe_problems(p.get("sheet_number", "?"), p.get("tag_problems")):
            return_value.append_message(line)


def _warn_no_type_code(project, return_value):
    """Item tags are keyed by the type code the project's settings name; say so when none is named."""
    if not project.get("tag_type_code"):
        return_value.append_message(
            "No tag type code is set in the project's settings, so tags on items are not kept "
            "(room tags are). Name the type parameter that identifies an item's kind under Tag type code.")


def _confirm_no_type_code(project, forms, return_value, what="blueprint"):
    """Before a blueprint or sheets push: when the project's settings name no tag type code, say so and let the person decide.
    Item tags (FF&E and the like) cannot be keyed without it, so the blueprint would be stored with its room tags
    only. Returns True to go on (a code is set, or the person chose to push anyway)."""
    if project.get("tag_type_code"):
        return True
    return_value.append_message(run_report.say(
        "Warning: project '{}' has no tag type code set, so tags on items would not be kept (room tags are).".format(
            project.get("name") or project.get("id")), run_report.HELD))
    go_on = forms.alert(
        "Project '{}' has no Tag type code in its settings.\n\n"
        "Tags on items (FF&E, furniture) cannot be keyed without it, so this {what} would keep its "
        "room tags only. Set it under Tag type code in the project's settings, then push again to keep item tags.\n\n"
        "Push anyway?".format(project.get("name") or project.get("id"), what=what),
        title="Roommate - no tag type code", yes=True, no=True, warn_icon=True)
    return bool(go_on)


def _report_tags(project, pushed, return_value):
    """Say which tags could not be read, then send the ones that were to the tag rules store.
    A failure here is reported and never stops the sheet push: the layout does not need its tags.
    Item tags are keyed by the type code the project's settings name (`tag_type_code`); without
    one only room tags are taken in, and the output says so.
    These are the Sheets button's tags, generic ones; a blueprint push carries its tags with it
    (`_report_blueprint_tags`)."""
    _report_tag_problems(pushed, return_value)
    observations = all_observations(pushed)
    if not observations:
        return
    parameter = project.get("tag_type_code")
    ok, status, text, outcome = post_observations(project["id"], observations, parameter)
    if not ok:
        return_value.append_message(
            "Tag rules not updated ({}): {}".format(status if status is not None else "no response", text))
        return
    for line in describe_tag_outcome(outcome):
        return_value.append_message(line)


def _report_blueprint_tags(project, pushed, outcome, return_value):
    """What happened to the tags of a blueprint push. They travel with the push, so the server's
    answer says it: taken in at once for a new blueprint, or waiting with a pending revision."""
    _report_tag_problems(pushed, return_value)
    if not all_observations(pushed):
        return
    _warn_no_type_code(project, return_value)
    if outcome.get("waiting"):
        return_value.append_message("Tags wait with the pending revision.")
    elif outcome.get("tags"):
        for line in describe_tag_outcome(outcome["tags"]):
            return_value.append_message(line)
    if outcome.get("unlinked_tag_rules"):
        return_value.append_message(
            "{} tag rule(s) of this blueprint are no longer written and are generic now".format(outcome["unlinked_tag_rules"]))


def _send_sheet_group(project, group, return_value):
    """Send one group of read sheets, say what the server did with each, then send their tags. Returns how many
    of the group, from the first, are on the server."""
    ok, status, text, outcomes, sent = post_sheets(project["id"], group)
    if not ok:
        hint = "{} of this group of {} had landed.".format(sent, len(group)) if sent else None
        run_report.server_failure("Sheet push", status, text, return_value, hint=hint)
    landed = group[:sent]
    if not landed:
        return 0
    names = dict((p.get("sheet_number"), p.get("sheet_name")) for p in landed)
    for outcome in outcomes:
        line = describe_outcomes([outcome], names)[0]
        state = run_report.HELD if outcome.get("outcome") == "pending" else run_report.OK
        return_value.append_message(run_report.say("exported sheet " + line, state))
    # after the sheets: tags are only worth keeping from sheets the server accepted
    _report_tags(project, landed, return_value)
    return sent


def _push_sheets(project, assignments, selected_doc, phase_name, return_value, forms):
    """Read the chosen sheets with duHast and push them to the sheet library a group at a time
    (`room_m.sheet_run`), saying what the server did with each. `assignments` is a list of
    `(sheet entry, room or None, rooms)`; see `read_sheets`.

    The slow part is reading (duHast converts every view of a sheet), so the progress bar steps once per sheet read,
    and every group read is sent before the next is begun. One line per sheet: `exported sheet 101 Ground Plan [ok]`."""
    from room_m import sheet_run

    total = len(assignments)
    warned = []

    with forms.ProgressBar(title="Reading sheet: {value} of {max_value}", cancellable=True) as pb:
        def read(index, assignment):
            pb.update_progress(index, max_value=total)
            got, failed = read_sheets(selected_doc, [assignment], phase_name, project.get("tag_type_code"))
            for label, reason in failed:
                _fail(return_value, "exported sheet {}: could not be read: {}".format(label, reason))
            return got, failed

        def send(group):
            if not warned and all_observations(group):
                warned.append(True)
                _warn_no_type_code(project, return_value)
            return _send_sheet_group(project, group, return_value)

        done = sheet_run.run(assignments, read, send, lambda: pb.cancelled)

    so_far = "{} of {} sheet(s) are in the library".format(done["sent"], total)
    if done["cancelled"]:
        _fail(return_value, "User cancelled: {}.".format(so_far))
    elif done["stopped"]:
        _fail(return_value, "The sheet export stopped: {}. The rest were not sent.".format(so_far))
    elif not done["read"]:
        _fail(return_value, "No sheet could be read, so nothing was pushed.")
    else:
        return_value.append_message(run_report.say("{} pushed".format(run_report.noun(done["sent"], "sheet"))))


@_finishing("sheet export")
def sheets_export_entry(doc, uiapp, output, forms):
    """Push SHEETS you choose to the sheet library, in one window.

    The window (`room_m.sheet_export_window`) lists the open model's sheets; check the ones to export and,
    beside each, tick the rooms it covers (none, one, or several). **No room is linked to a sheet**: the
    rooms only supply the figures the library ranks a sheet on -- the size and proportions of the
    smallest rectangle round them, their area and their item count (`room_m.room_figures`) -- which are
    sent with the sheet. The sheet's paper size is measured from its title block and sent too.

    Not a snapshot push and not an entry in `ENTITY_EXPORTERS`: the library is authored
    data the server keeps by sheet identity (Revit sheet id plus document title).

    **Not yet run in Revit.**

    :return: Result object with status and message.
    :rtype: Result
    """
    return_value = Result()
    try:
        report_build(return_value, output)
        run_report.begin(return_value, title="Sheets export")
        sheets = sheets_of(doc)
        if not sheets:
            forms.alert("This model has no sheets.", title="Roommate - nothing to export", warn_icon=True)
            return_value.update_sep(False, "Export aborted: the model has no sheets.")
            return return_value

        from room_m import sheet_export_form, sheet_export_window
        from room_m.post_common import fetch_projects
        from room_m.utils.sheets import all_placed_rooms

        ok, status, payload = fetch_projects()
        if not ok:
            forms.alert("Could not load projects from the server.\n\n{}".format(payload),
                        title="Roommate - export aborted", warn_icon=True)
            return_value.update_sep(False, "Export aborted: {}".format(payload))
            return return_value
        if not payload:
            return_value.update_sep(False, "Export aborted: the server has no registered projects.")
            return return_value

        choice = sheet_export_window.show(
            forms, model_name.model_id(doc), payload, sheets, all_placed_rooms(doc), saved=prefs.section("sheets"))
        if choice is None:
            return_value.append_message(run_report.say(
                "Cancelled: no sheet was exported.", run_report.CANCELLED))
            return return_value
        if not _confirm_no_type_code(choice["project"], forms, return_value, what="sheet push"):
            return_value.append_message(run_report.say(
                "Cancelled: nothing was pushed. Set Tag type code in the project's settings first.",
                run_report.CANCELLED))
            return return_value
        prefs.save_section("sheets", sheet_export_form.to_save(choice["project"], choice["filter"], choice["rule"]))
        _push_sheets(choice["project"], choice["assignments"], doc, None, return_value, forms)
    except Exception as e:
        return_value.update_sep(False, "Sheet export failed with exception: {}".format(e))
    return return_value


def _push_blueprint(project, selected_doc, room, name, chosen, return_value):
    """Read one room's chosen sheets and push them as the blueprint `name`, saying how it went."""
    pushed, failures = read_sheets(
        selected_doc, [(entry, None, None, room) for entry in chosen], None, project.get("tag_type_code"))
    for label, reason in failures:
        _fail(return_value, "exported sheet {}: could not be read: {}".format(label, reason))
    if failures or not pushed:
        # A blueprint with some of its sheets would read as the whole layout.
        _fail(return_value, "exported blueprint {}: not pushed, because not every chosen sheet could be read.".format(name))
        return
    ok, status, text, outcome = post_blueprint(
        project["id"], name, room["id"], model_name.model_id(selected_doc), model_name.model_id(selected_doc), pushed,
        type_code_parameter=project.get("tag_type_code"))
    if not ok:
        hint = None
        if status == 404:
            hint = "The server has no such room: push the Rooms and FFE first, and check the model name matches."
        run_report.server_failure("Blueprint '{}'".format(name), status, text, return_value, hint=hint)
        return
    state = run_report.HELD if outcome.get("outcome") == "pending" else run_report.OK
    return_value.append_message(run_report.say("exported blueprint " + describe_outcome(name, outcome), state))
    items_line = describe_items(outcome)
    if items_line:
        return_value.append_message(run_report.say(name + ": " + items_line, run_report.OK))
    _report_blueprint_tags(project, pushed, outcome, return_value)


def _ffe_out_of_date(project, selected_doc, phase, plan, return_value, forms):
    """Before a blueprint is pushed: compare what Revit holds in each chosen room with what the server's last FFE push
    holds (`room_m.ffe_freshness`), and when they differ say "push the FFE first" and let the person decide. A blueprint is
    built from that push, not from the model as it is now. Returns True to go on.

    Reads every FF&E instance's room once (the slow half of an FFE push, a few seconds on a house). A check that
    cannot be made (the server does not answer, or Revit cannot be read) says so and never stops the export."""
    from duHast.Revit.Family.Export.to_data_item import DEFAULT_ITEM_CATEGORIES
    from room_m import ffe_freshness
    from room_m.post_common import fetch_text
    from room_m.utils.items import item_facts

    return_value.append_message("Checking the FFE push against the model: reading every FF&E instance's room, which takes a while on a large model.")
    title = "Checking the FFE push against the model: {value} of {max_value} items"
    with forms.ProgressBar(title=title, cancellable=False) as bar:
        try:
            try:
                facts = item_facts(
                    selected_doc, phase, DEFAULT_ITEM_CATEGORIES, progress_callback=ffe_freshness.BarProgress(bar))
            except TypeError as e:
                if not ffe_freshness.is_missing_progress(e):
                    raise
                # an older duHast cannot report progress: the walk is read without it and the bar stays where it is
                return_value.append_message("This duHast cannot report progress; the check may take a moment.")
                facts = item_facts(selected_doc, phase, DEFAULT_ITEM_CATEGORIES)
            by_room = {}
            for item_id, fact in facts.items():
                if fact.get("room"):
                    by_room.setdefault(str(fact["room"]), set()).add(item_id)
        except Exception as e:
            return_value.append_message(run_report.say(
                "Could not compare the FFE with Revit ({}); the blueprint is built from the last FFE push.".format(e),
                run_report.HELD))
            return True
        from room_m.utils.ffe_rows import nested_among, rows_of

        model_id = model_name.model_id(selected_doc)
        code_name = project.get("tag_type_code")
        stale = []
        gone, added, unexplained = [], [], 0
        for room, name, chosen in plan:
            ids = by_room.get(str(room["id"]), ())
            state, found = ffe_freshness.check(
                fetch_text, project["id"], model_id, room["id"], ids,
                nested_of=lambda unheld: nested_among(selected_doc, unheld), code_name=code_name)
            label = room.get("label") or room.get("name") or str(room["id"])
            if state == "stale":
                stale.extend(ffe_freshness.describe(label, found))
                gone.extend((label, row) for row in found["gone"])
                if found["added"]:
                    added.extend((label, row) for row in rows_of(selected_doc, found["added_ids"], code_name))
                    unexplained += found["added"]
            elif state == "unknown":
                return_value.append_message(run_report.say("{}: not compared: {}".format(label, found), run_report.HELD))
    if not stale:
        return True
    for line in stale:
        return_value.append_message(run_report.say(line, run_report.HELD))
    from room_m import ffe_stale_window

    return bool(ffe_stale_window.show(forms, gone, added, unexplained))


@_finishing("blueprint export")
def blueprint_export_entry(doc, uiapp, output, forms):
    """The BLUEPRINT push, in one window (`room_m.blueprint_export_window`).

    1. **Project and phase.** The rooms listed are the placed rooms of the phase you pick.
    2. **Rooms.** Check the rooms you want a blueprint from.
    3. **Name and sheets, beside each room.** The blueprint's name defaults to the room's name; a name
       the project already has becomes a pending revision of that blueprint, to accept or reject in the
       viewer. **A room with no sheet is not pushed**: a blueprint is a room and its sheets together,
       and the server refuses one without. A sheet is offered once: one ticked for a room is greyed
       for the others.

    The room's contents are NOT sent: the server captures them from the rooms and FF&E it
    already holds, so push those first with the Rooms and FFE buttons. A sheets-only push to the
    library is the Sheets button (docs/PLAN-blueprints.md, decisions 18 and 19).

    **Not yet run in Revit.**

    :return: Result object with status and message.
    :rtype: Result
    """
    return_value = Result()
    try:
        report_build(return_value, output)
        run_report.begin(return_value, title="Blueprint export")
        selected_doc = _single_document(doc, forms, "Select the model holding the rooms and sheets")
        if selected_doc is None:
            return_value.append_message("No document selected")
            return return_value
        available = sheets_of(selected_doc)
        if not available:
            forms.alert("This model has no sheets, and a blueprint needs its room layout sheets.",
                        title="Roommate - nothing to export", warn_icon=True)
            return_value.update_sep(False, "Export aborted: the model has no sheets.")
            return return_value
        phases = [p["name"] for p in document_phases(selected_doc)]
        if not phases:
            forms.alert("No phases found in the model.", title="Roommate - nothing to export", warn_icon=True)
            return_value.update_sep(False, "Export aborted: the model has no phases.")
            return return_value

        from room_m import blueprint_export_window

        ok, status, payload = fetch_projects()
        if not ok:
            forms.alert("Could not load projects from the server.\n\n{}".format(payload),
                        title="Roommate - export aborted", warn_icon=True)
            return_value.update_sep(False, "Export aborted: {}".format(payload))
            return return_value
        if not payload:
            return_value.update_sep(False, "Export aborted: the server has no registered projects.")
            return return_value

        # one window: project, phase, then per room its blueprint name and sheets
        choice = blueprint_export_window.show(
            forms, model_name.model_id(selected_doc), payload, phases,
            lambda phase: placed_rooms(selected_doc, phase), available,
            saved=prefs.section("blueprints"),
            phase_lookup=lambda project_id: phase_hint.phases_held(payload, project_id, [model_name.model_id(selected_doc)]))
        if choice is None:
            return_value.append_message(run_report.say("Cancelled: nothing was exported.", run_report.CANCELLED))
            return return_value
        project = choice["project"]
        if not _confirm_no_type_code(project, forms, return_value):
            return_value.append_message(run_report.say(
                "Cancelled: nothing was pushed. Set Tag type code in the project's settings first.",
                run_report.CANCELLED))
            return return_value
        from room_m import blueprint_export_form
        prefs.save_section("blueprints", blueprint_export_form.to_save(project, choice["filter"], choice["rule"]))
        return_value.append_message("Phase '{}'".format(choice["phase"]))
        plan = choice["plan"]
        if not _ffe_out_of_date(project, selected_doc, choice["phase"], plan, return_value, forms):
            return_value.append_message(run_report.say(
                "Cancelled: push the FFE first, then export the blueprint again.", run_report.CANCELLED))
            return return_value

        total = len(plan)
        done = 0
        with forms.ProgressBar(title="Blueprint {value} of {max_value}", cancellable=True) as pb:
            for index, (room, name, chosen) in enumerate(plan, 1):
                pb.update_progress(index, max_value=total)
                _push_blueprint(project, selected_doc, room, name, chosen, return_value)
                done += 1
                if pb.cancelled:
                    _fail(return_value, "User cancelled: {} of {} blueprint(s) were sent.".format(done, total))
                    break
    except Exception as e:
        return_value.update_sep(False, "Blueprint export failed with exception: {}".format(e))
    return return_value


@_finishing("server setting")
def server_entry(doc, uiapp, output, forms):
    """Choose which RoomMate server this model and this computer's extractor talk to.

    The server runs on this computer unless it was started to serve a network (`--bind 0.0.0.0`);
    to push from Revit to a server on ANOTHER computer, type the address it printed at startup
    (`192.168.0.97`, or `192.168.0.97:5151`, or its `.local` name). The address is checked by asking
    that server for its projects BEFORE it is kept. It is kept in **two places**: in the open
    model's extensible storage (`room_m.project_settings`), so anyone opening the model finds it,
    and in `server.json` in the RoomMate folder of the user's application data, for a computer that
    opens a model that does not have it yet. Later runs read the model first, then the file, and a
    computer with neither is told to come here (`room_m.server_config`). Typing `local` chooses the
    server on this computer; `reset` forgets the kept address in both places. The `ROOMMATE_SERVER`
    environment variable, when set, wins over both and the run says so.

    **Not yet run in Revit.**

    :return: Result object with status and message.
    :rtype: Result
    """
    return_value = Result()
    try:
        report_build(return_value, output)
        run_report.begin(return_value, title="Server setting")
        current, source = server_config.resolve()
        typed = forms.ask_for_string(
            default=current or "",
            prompt="Address of the RoomMate server (for example 192.168.0.97 or mac.local:5151).\n"
                   "Type 'local' for the server on this computer, 'reset' to forget the kept address.",
            title="Roommate - server")
        if typed is None:
            return_value.append_message(run_report.say(
                "Cancelled: the server setting was not changed ({})".format(server_config.describe()), run_report.CANCELLED))
            return return_value
        typed = typed.strip()
        word = typed.lower()
        resetting = word in server_config.RESET_WORDS
        answer = None
        ok = False
        candidate = None
        if not resetting:
            candidate = server_config.LOCAL_URL
            if word not in server_config.LOCAL_WORDS:
                try:
                    candidate = server_config.normalise(typed)
                except ValueError as e:
                    forms.alert(str(e), title="Roommate - server address", warn_icon=True)
                    return_value.update_sep(False, "Server unchanged: {}".format(e))
                    return return_value
            ok, status, answer = fetch_projects(candidate + SERVER_URL_PROJECTS)
            if not ok:
                keep = forms.alert(
                    "{}\n\nKeep this address anyway?".format(answer),
                    title="Roommate - server not reachable", yes=True, no=True, warn_icon=True)
                if not keep:
                    return_value.update_sep(False, "Server unchanged: {}".format(answer))
                    return return_value
        kept = server_config.save(typed)
        # the same address in the model, so whoever opens it next needs no set-up
        stored, why = project_settings.write_server(doc, kept)
        if resetting:
            return_value.append_message(run_report.say(
                "Saved: the kept server address was removed from this computer", run_report.OK))
        else:
            return_value.append_message(run_report.say(
                "Saved: server set to {} (written to {})".format(kept, server_config.config_path()), run_report.OK))
            return_value.append_message(
                "{} project(s) registered there".format(len(answer)) if ok else "Not reachable now: {}".format(answer))
        if stored:
            return_value.append_message(run_report.say("Model: {}".format(why), run_report.OK))
        else:
            return_value.append_message(run_report.say(
                "Model: not stored ({}); the address is kept for this computer only".format(why), run_report.FAILED))
        in_force = server_config.resolve()[0]
        if kept and in_force != kept:
            return_value.append_message(
                "NOTE: the {} environment variable is set, so {} is what is used until it is removed".format(
                    server_config.ENV_VAR, in_force))
    except Exception as e:
        return_value.update_sep(False, "Server setting failed with exception: {}".format(e))
    return return_value


def _edit_rls_settings(selected_doc, forms, return_value):
    """Show the RLS settings window for a model and store what the person saves in the model.

    Reads the model's settings (extensible storage, key `rls`) and the choices the model offers,
    shows `room_m.rls_settings_window`, and writes the result back. Returns the saved settings, or
    None when the window was cancelled or the model could not take them (and says why on
    `return_value`). Shared by the RLS settings button and the Tasks button, which sends a
    person here when the settings are not complete."""
    from room_m import rls_settings_window

    current = project_settings.get_section(project_settings.read_text(selected_doc), rls_settings.PROJECT_KEY) or {}
    options = rls_settings.collect_options(selected_doc)
    for line in options.get("errors") or []:
        return_value.append_message("RLS settings: could not list {}".format(line))
    saved = rls_settings_window.show(forms, selected_doc.Title, current, options)
    if saved is None:
        return_value.append_message(run_report.say(
            "Cancelled: the RLS settings were not changed", run_report.CANCELLED))
        return None
    stored, why = project_settings.write_section(selected_doc, rls_settings.PROJECT_KEY, saved)
    if not stored:
        _fail(return_value, "The RLS settings were NOT saved: the model could not take them ({})".format(why))
        return None
    return_value.append_message(run_report.say(
        "Saved: the RLS settings are stored in the model '{}'".format(selected_doc.Title), run_report.OK))
    return saved


@_finishing("RLS settings")
def rls_settings_entry(doc, uiapp, output, forms):
    """Set how room layout sheets are made in a model, in a window.

    Pick the model, then choose the title block per sheet size, the plan and elevation view types, the
    base schedule, the tags and the number and name logic (`{Room Parameter}` templates) in the window
    (`room_m.rls_settings_window`). What is saved goes into the model's extensible storage, where the
    Tasks button reads it. Nothing is sent to the server.

    **Not yet run in Revit.**

    :return: Result object with status and message.
    :rtype: Result
    """
    return_value = Result()
    try:
        report_build(return_value, output)
        run_report.begin(return_value, title="RLS settings")
        # the settings belong to the model that is open, so there is nothing to pick
        selected_doc = doc
        saved = _edit_rls_settings(selected_doc, forms, return_value)
        if saved is not None:
            todo = rls_settings.missing(saved)
            if todo:
                return_value.append_message("Still to choose before an RLS can be made: {}".format(", ".join(todo)))
            errors, warnings = rls_settings.validate(saved, rls_settings.collect_options(selected_doc))
            for line in errors + warnings:
                return_value.append_message("RLS settings: {}".format(line))
    except Exception as e:
        return_value.update_sep(False, "RLS settings failed with exception: {}".format(e))
    return return_value


class _Asking(object):
    """The Tasks button's answers to a run's questions (`room_m.task_session`): a pyRevit dialog for warned
    tasks, the RLS settings window for settings that need attention, the output window for each line.
    `task_session.Unattended` is the same three for a run nobody watches."""

    def __init__(self, forms, output):
        self.forms = forms
        self.output = output

    def say(self, line):
        try:
            self.output.print_md(line)
        except Exception:
            pass

    def ask_proceed(self, noun, lines):
        message = "Some {} have warnings:\n\n".format(noun) + "\n".join(lines) + "\n\nProceed with them, or abort those tasks?"
        return self.forms.alert(message, title="Roommate - warnings", options=["Proceed", "Abort those tasks"]) == "Proceed"

    def fix_rls_settings(self, doc, problems):
        self.forms.alert(
            "The RLS settings of this model need attention:\n\n{}\n\nThe settings window opens next.".format(
                "\n".join(problems)),
            title="Roommate - RLS settings")
        return _edit_rls_settings(doc, self.forms, Result())


def _run_claimed_tasks(project, tasks, facts, writer, prompts, noun, planner=None):
    """Run a claimed list through `room_m.apply_run.run` with the prompts' question, the server
    report and the console line wired in. Shared by both task handlers, which differ only in the
    planner and writer they hand over and in what the warnings are about (`noun`).
    Returns the reports sent."""
    from room_m.apply_run import run

    def send(reports):
        ok, status, text, outcomes = report_tasks(project["id"], reports)
        if not ok:
            return False, "{}: {}".format(status if status is not None else "no response", text)
        bad = [o.get("error") or "not recorded" for o in outcomes if not o.get("recorded")]
        return (not bad), "; ".join(bad)

    sent, _ = run(tasks, facts, writer, lambda lines: prompts.ask_proceed(noun, lines), send, prompts.say,
                  planner=planner, log=task_log.info)
    return sent


def _free_tasks(project, tasks, status, message):
    """Report `tasks` (claimed, so held `in_progress` by the server) with `status` and `message`, so
    none is left stuck. Returns the reports; a failure to send is logged and never raised."""
    reports = [{"task_id": t.get("id"), "status": status, "messages": [message]} for t in tasks]
    if reports:
        try:
            report_tasks(project["id"], reports)
        except Exception:
            task_log.exception("could not report {} task(s) as {}".format(len(reports), status))
    return reports


def _apply_group(project, selected_doc, tasks, prompts):
    """The `apply` handler: place the items of populate and update tasks (`room_m.apply_write`).
    Returns the reports sent."""
    from room_m.apply_facts import RevitFacts
    from room_m.apply_write import TaskWriter

    task_log.step("apply: reading the model for {} task(s)".format(len(tasks)))
    facts = RevitFacts(selected_doc)
    writer = TaskWriter(selected_doc, facts)
    return _run_claimed_tasks(project, tasks, facts, writer, prompts, "tasks")


def _settings_state(settings, options):
    """`(still to choose, errors, warnings)` for the RLS settings: what is not set (`rls_settings.missing`),
    and what is set and wrong in this model (`rls_settings.validate`)."""
    errors, warnings = rls_settings.validate(settings, options)
    todo = ["not chosen: {}".format(t) for t in rls_settings.missing(settings)]
    return todo, errors, warnings


def _rls_group(project, selected_doc, tasks, prompts):
    """The `rls` handler: make a room layout sheet for each create_rls task, and the sheets of each create_rls_set task.

    The model's RLS settings come first (extensible storage). Missing or incomplete ones are put to the
    prompts (the Tasks button opens the settings window; an unattended run edits nothing); if they are
    still incomplete the tasks are reported aborted, never left claimed. Returns the reports sent."""
    from room_m import rls_task
    from room_m.rls_write import RlsFacts, RlsWriter

    task_log.step("rls: reading the model's RLS settings")
    settings = project_settings.get_section(project_settings.read_text(selected_doc), rls_settings.PROJECT_KEY) or {}
    options = rls_settings.collect_options(selected_doc)
    todo, errors, warnings = _settings_state(settings, options)
    if todo or errors:
        fixed = prompts.fix_rls_settings(selected_doc, todo + errors)
        if fixed is not None:
            settings = fixed
            todo, errors, warnings = _settings_state(settings, rls_settings.collect_options(selected_doc))
        if todo or errors:
            message = "RLS settings are not usable ({})".format("; ".join(todo + errors))
            task_log.warning("rls: {}; {} task(s) aborted".format(message, len(tasks)))
            return _free_tasks(project, tasks, "aborted", message)
    for line in warnings:
        task_log.warning("rls settings: {}".format(line))

    task_log.step("rls: reading the model for {} task(s)".format(len(tasks)))
    facts = RlsFacts(selected_doc)
    single = RlsWriter(selected_doc, facts)
    sets = []

    def writer(verdict):
        # a set of rooms (`create_rls_set`) is planned with `set` in its plan, and written by its own writer
        if (verdict.get("plan") or {}).get("set"):
            if not sets:
                from room_m.rls_set_write import RlsSetWriter
                sets.append(RlsSetWriter(selected_doc, facts))
            return sets[0](verdict)
        return single(verdict)

    return _run_claimed_tasks(
        project, tasks, facts, writer, prompts, "sheets",
        planner=lambda claimed: rls_task.plan_tasks(claimed, settings, facts))


def _replan_sheet(project, doc, task):
    """The sheet task of a room just populated, planned from what is in it now (`room_m.rls_placed`)."""
    from room_m import rls_placed
    from room_m.post_tasks import replan_task
    from room_m.rls_write import RlsFacts

    facts = RlsFacts(doc)
    wanted = task.get("room") or {}
    room = facts.find_room(wanted.get("number"), wanted.get("room_id"))
    if room is None:
        raise ValueError("the room is not in the model")
    items = rls_placed.room_items(doc, room, facts.room_phase_name(room))
    task_log.step("rls: planning the sheet again from the {} item(s) in the room".format(len(items)))
    ok, status, text, planned = replan_task(project["id"], task["id"], items)
    if not ok:
        raise ValueError("{}: {}".format(status if status is not None else "no response", text))
    return planned


# handler name (`room_m.task_dispatch`) -> the function that runs that group of tasks
_GROUP_HANDLERS = {
    task_dispatch.APPLY: _apply_group,
    task_dispatch.RLS: _rls_group,
}


def _run_session(project, doc, model_id, claim, prompts, return_value):
    """Claim, run each group with `prompts`, free what is left (`room_m.task_session.run`), and say what happened
    on `return_value`. Shared by the Tasks button and `tasks_unattended`. Returns the session's outcome."""
    from room_m import task_session

    def log(level, line):
        getattr(task_log, level)(line)

    handlers = dict(
        (name, (lambda fn: lambda group: fn(project, doc, group, prompts))(fn))
        for name, fn in _GROUP_HANDLERS.items())
    outcome = task_session.run(
        claim, handlers, lambda tasks, status, message: _free_tasks(project, tasks, status, message), log=log,
        replan=lambda task: _replan_sheet(project, doc, task))
    claimed = outcome["claimed"]
    if claimed:
        return_value.append_message("{} task(s) claimed for '{}': {}".format(
            len(claimed), model_id, task_dispatch.count_by_kind(claimed)))
    if outcome["unhandled"]:
        return_value.update_sep(False, "{} task(s) of a kind this plug-in does not know were reported failed.".format(
            outcome["unhandled"]))
    for line in outcome["errors"]:
        return_value.update_sep(False, line)
    not_done = task_session.not_done(claimed, outcome["reports"])
    if claimed:
        return_value.append_message("{} report(s) sent, {} failed or aborted".format(len(outcome["reports"]), len(not_done)))
    for line in not_done:
        _fail(return_value, line)
    with_warnings = task_session.warned(outcome["reports"])
    if with_warnings:
        run_report.warned("{} completed with warnings".format(run_report.noun(with_warnings, "task")))
    return outcome


def _room_level_names(doc):
    """`level_of(room)` for the task chooser: the level name of the open model's room a task names, found by
    its number (two rooms sharing one are told apart by id), or None when the model has no such room."""
    from duHast.Revit.Rooms.rooms import get_all_placed_rooms

    by_number, by_id = {}, {}
    for room in get_all_placed_rooms(doc):
        try:
            level = room.Level.Name
            by_number.setdefault(str(room.Number), set()).add(level)
            by_id[element_id_str(room.Id)] = level
        except Exception:
            continue

    def level_of(ref):
        if ref.get("room_id") is not None and str(ref.get("room_id")) in by_id:
            return by_id[str(ref.get("room_id"))]
        levels = by_number.get(str(ref.get("number")))
        return next(iter(levels)) if levels and len(levels) == 1 else None

    return level_of


def _choose_tasks(doc, forms):
    """Show the task chooser for the open model; `{"project", "task_ids"}` or None. The server's projects
    are read first (nothing to choose from without them), the queued tasks per project as it is chosen."""
    from room_m import tasks_form, tasks_window
    from room_m.post_tasks import list_queued

    ok, status, payload = fetch_projects()
    if not ok:
        forms.alert("Could not load projects from the server.\n\n{}".format(payload),
                    title="Roommate - tasks aborted", warn_icon=True)
        return None
    if not payload:
        forms.alert("The server has no registered projects.", title="Roommate - tasks aborted", warn_icon=True)
        return None
    level_of = _room_level_names(doc)
    name = model_name.model_id(doc)

    def load(project):
        ok, status, text, summaries = list_queued(project["id"], name)
        if not ok:
            return False, "Could not list the tasks ({}): {}".format(status if status is not None else "no response", text)
        return True, tasks_form.rows(summaries, level_of)

    return tasks_window.show(forms, name, payload, load, saved=prefs.section("tasks"))


@_finishing("tasks")
def tasks_entry(doc, uiapp, output, forms):
    """Run the room tasks the server holds for the open model: one button for every kind.

    1. **Choose, then claim.** A window (`room_m.tasks_window`) lists the model's queued tasks, filterable by
       room, kind and level, and nothing is claimed until a person ticks some and runs. One request then brings
       exactly those, whatever their kind (`room_m.task_dispatch.claim_kinds`), and marks them in progress.
       The open model is the only one: tasks are never applied to a link.
    2. **Hand each kind to its code** (`room_m.task_dispatch`): populate and update tasks place the
       items (`room_m.apply_write`), then create_rls tasks make the sheets (`room_m.rls_write`). Each
       group checks its whole list first, asks once about warnings and writes one task per
       transaction group (`room_m.apply_run`). A kind nothing handles is reported failed.
    3. **Nothing stays claimed.** A group that raises, and any task never reached, is reported
       failed with the reason, so the server never holds a task `in_progress` for a run that ended.
    4. **A log** (`room_m.task_log`, `RoomMate\\RoomMate.log` in the application data) records every
       step as it happens; its last line says where a run that stopped without a word was.

    **Not yet run in Revit.**

    :return: Result object with status and message.
    :rtype: Result
    """
    return_value = Result()
    try:
        log_path = task_log.start("Tasks")
        report_build(return_value, output)
        run_report.begin(return_value)
        if log_path:
            return_value.append_message(run_report.say("Log file: {}".format(log_path)))
        else:
            return_value.append_message("No log was written: {}".format(
                (task_log.last_error() or "unknown reason").strip().splitlines()[-1]))
        # Tasks are only ever applied to the open model, never to a link.
        selected_doc = doc
        choice = _choose_tasks(selected_doc, forms)
        if choice is None:
            return_value.append_message("Tasks cancelled")
            return return_value
        project = choice["project"]
        from room_m import tasks_form
        prefs.save_section("tasks", tasks_form.to_save(project, choice["filter"], choice["kind"], choice["level"]))
        name = model_name.model_id(selected_doc)
        task_log.info("model '{}', project '{}', {} task(s) chosen".format(
            name, project["id"], len(choice["task_ids"])))

        def claim():
            return claim_tasks(
                project["id"], name, kinds=task_dispatch.claim_kinds(), task_ids=choice["task_ids"])

        outcome = _run_session(project, selected_doc, name, claim, _Asking(forms, output), return_value)
        if outcome["claim_error"]:
            run_report.server_failure(
                "Asking the server for tasks", outcome["claim_status"], outcome["claim_text"], return_value)
        elif not outcome["claimed"]:
            forms.alert("None of the chosen tasks is still queued for model '{}' (another session may have taken them).".format(
                name), title="Roommate - nothing to do")
            return_value.append_message("None of the chosen tasks was still queued for '{}'".format(name))
    except Exception as e:
        task_log.exception("Tasks failed")
        return_value.update_sep(False, "Tasks failed with exception: {} (the log has the steps)".format(e))
    finally:
        task_log.info("run ended")
    return return_value


def tasks_unattended(doc, project_id, proceed_with_warnings=False, say=None, model_id=None):
    """Run EVERY queued task the server holds for `doc` with nobody watching: the Tasks button for a batch flow
    that opens one model after another (Revit Batch Processor; a sample flow is in the SampleCode repository).

    The same run as the button (`_run_session`: claim, items before sheets, the whole list checked first, one
    transaction group per task, every claimed task reported, nothing left `in_progress`), with three differences:

    - **Nothing is chosen.** The project is `project_id`, and the claim takes every queued task of every kind
      this plug-in handles for the model `model_id`, by default `room_m.model_name.model_id(doc)`, the id every
      push uses. A batch run may open a detached or renamed copy, which finds nothing: pass
      the id the model was pushed under (usually the central file's name). The run says which id it asked for.
    - **Nobody is asked** (`room_m.task_session.Unattended`): warned tasks run only with `proceed_with_warnings`,
      else they are reported aborted; RLS settings that need attention abort the create-RLS tasks and are not
      edited.
    - **The server address comes from `doc`'s own settings**, then `ROOMMATE_SERVER` and `server.json` as usual
      (`room_m.server_config`). In pyRevit the model's address is read from the active document, which a batch
      run does not have, so the reader is pointed at `doc` for the run and put back after.

    Saving is the caller's: the model is changed and not saved. `say(line)` prints a line (plain `print` when
    absent). Returns duHast's `Result`; `result.result` holds one dict, `{"model_id", "claimed", "reports",
    "written"}` (`written`: how many tasks completed, with or without warnings), so a flow knows whether to save.
    Never raises.

    **Run in Revit** (2027-01-02, a live session: sheet tasks and an update task).
    """
    from room_m import task_session

    return_value = Result()
    sink = say or run_report._print
    prompts = task_session.Unattended(proceed_with_warnings, sink)
    try:
        model_id = model_id or model_name.model_id(doc)
        task_log.name_run(model_id)
        report_build(return_value)
        for line in run_report.messages_of(return_value):
            sink(line)
        run_report.begin(return_value, sink=sink, title="Tasks (unattended)")
        server_config.set_project_reader(lambda: project_settings.server_of(project_settings.read_text(doc)))
        run_report.say("Server: {}".format(server_config.describe()))
        run_report.say("Model id: '{}', project '{}'".format(model_id, project_id))

        ok, status, payload = fetch_projects()
        if not ok:
            run_report.server_failure("Reading the server's projects", status, payload, return_value)
            return return_value
        project = next((p for p in payload or [] if p.get("id") == project_id), None)
        if project is None:
            _fail(return_value, "The server has no project '{}' (it has: {})".format(
                project_id, ", ".join(p.get("id") or "?" for p in payload or []) or "none"))
            return return_value

        def claim():
            return claim_tasks(project_id, model_id, kinds=task_dispatch.claim_kinds())

        outcome = _run_session(project, doc, model_id, claim, prompts, return_value)
        if outcome["claim_error"]:
            run_report.server_failure(
                "Asking the server for tasks", outcome["claim_status"], outcome["claim_text"], return_value)
        elif not outcome["claimed"]:
            run_report.say("Nothing queued for model '{}' in project '{}'".format(model_id, project_id))
        written = [r for r in outcome["reports"] if r.get("status") in ("completed", "completed_with_warnings")]
        return_value.result.append({
            "model_id": model_id,
            "claimed": len(outcome["claimed"]),
            "reports": outcome["reports"],
            "written": len(written),
        })
    except Exception as e:
        task_log.exception("unattended tasks failed")
        return_value.update_sep(False, "Tasks failed with exception: {} (the log has the steps)".format(e))
    finally:
        server_config.set_project_reader(project_settings.server_of_active_document)
        task_log.info("run ended")
        try:
            run_report.finish(return_value, "unattended tasks for '{}'".format(model_id))
        except Exception:
            pass
    return return_value


@_finishing("export")
def export_all_entry(doc, uiapp, output, forms):
    """Every export in one window: what to push, to which project, under which phase, and how much.

    1. Pick the models (as the other export buttons do).
    2. Read what the window needs: the server's projects, the phases the models share, and their levels.
    3. Show the window (`room_m.export_window`): check boxes for the entities, the project and phase, and
       the whole model or chosen levels. A level choice is by name across the models and becomes a
       level-scoped push per model (`scope` on the model block; the server keeps the other levels).
    4. Run the export as the single-entity buttons do (`_run_export`).

    The Revit export itself still reads whole models (duHast has no level filter yet); a level choice
    narrows what is SENT and replaced, not what Revit reads.

    **Not yet run in Revit.**

    :return: Result object with status and message.
    :rtype: Result
    """
    return_value = Result()
    try:
        report_build(return_value, output)
        run_report.begin(return_value, title="Export")
        selected_docs = pick_document(doc, forms, button_name="Select model(s) to export", multiselect=True)
        if not selected_docs:
            return_value.append_message("No document(s) selected")
            return return_value

        from room_m import export_form, export_window
        from room_m.post_common import fetch_projects
        from room_m.utils.generic import common_phase_names, document_levels

        ok, status, payload = fetch_projects()
        if not ok:
            forms.alert("Could not load projects from the server.\n\n{}".format(payload),
                        title="Roommate - export aborted", warn_icon=True)
            return_value.update_sep(False, "Export aborted: {}".format(payload))
            return return_value
        if not payload:
            return_value.update_sep(False, "Export aborted: the server has no registered projects.")
            return return_value
        phases = common_phase_names(selected_docs)
        if not phases:
            forms.alert("The selected models share no phase name, so there is no single phase to export. "
                        "Export them separately.", title="Roommate - export aborted", warn_icon=True)
            return_value.update_sep(False, "Export aborted: no common phase.")
            return return_value

        model_ids = [model_name.model_id(d) for d in selected_docs]
        from room_m import curtain_panels, curtain_tree_window

        def pick_curtain(chosen):
            """Open the tree of every panel family and type the selected models hold, starting from `chosen`."""
            inventory = []
            for d in selected_docs:
                try:
                    inventory.extend(curtain_panels.inventory(d))
                except Exception as e:
                    return_value.append_message("{}: could not list its curtain panels: {}".format(d.Title, e))
            return curtain_tree_window.show(
                forms, "Models: {}".format(", ".join(model_ids)), curtain_panels.build_tree(inventory), chosen)

        choice = export_window.show(
            forms, selected_docs, payload, phases, [document_levels(d) for d in selected_docs],
            saved=prefs.section("export"),
            phase_lookup=lambda project_id: phase_hint.phases_held(payload, project_id, model_ids),
            curtain_start=curtain_panels.initial_choice(selected_docs, prefs.section(curtain_panels.PREFS_SECTION)),
            curtain_pick=pick_curtain)
        if choice is None:
            return_value.append_message(run_report.say(
                "Cancelled: nothing was exported.", run_report.CANCELLED))
            return return_value
        # what to start with next time: the project, what was ticked and the levels
        prefs.save_section("export", export_form.to_save(
            choice["project"], choice["entities"], choice["levels"], choice["nested"]))
        if CURTAIN_PANELS in choice["entities"]:
            # kept in each model that can take it, and per computer as the fallback (`room_m.curtain_panels`)
            section, problems = curtain_panels.save_choice(
                selected_docs, choice["curtain"], lambda d: d.Title)
            prefs.save_section(curtain_panels.PREFS_SECTION, section)
            for line in problems:
                return_value.append_message(line)

        return_value.append_message(export_form.summary(
            choice["entities"], choice["project"]["name"], choice["phase"], selected_docs, choice["levels"]))
        _run_export(
            selected_docs, choice["project"], choice["phase"], choice["entities"],
            return_value, forms, levels=choice["levels"], nested=choice["nested"],
            curtain=set(curtain_panels.pair(f, t) for f, t in choice["curtain"]))
    except Exception as e:
        return_value.update_sep(False, "Export failed with exception: {}".format(e))
        print("Export failed with exception: {}".format(e))
    return return_value


@_finishing("export")
def export_entry(doc, uiapp, output, forms, entities):

    """
    Exports `entities` from the selected Revit document(s) and pushes them.

    The single run driver behind every export button: document selection,
    the one project, the one phase, and the per-model loop are identical whether
    a run pushes rooms, doors or both, so they are written once. `entities` is
    the only thing that varies, and it varies in one place -- what
    `export_model` reads per document.

    **Every selected model is exported first, then each entity is pushed once.**
    A run used to be N pushes per entity, one per model, which meant a doors push
    depended on whether its siblings had already landed and gave the run's models
    N snapshot ids minutes apart. Now the run reads everything, then sends one
    bucket per entity under one snapshot id.

    :param doc: Current Revit model document.
    :type doc: Autodesk.Revit.DB.Document
    :param output: pyRevit output.
    :type output: pyRevit.output
    :param forms: pyRevit forms.
    :type forms: pyRevit.forms
    :param entities: which `ENTITY_EXPORTERS` keys this run pushes. Order is
        no longer meaningful -- the buckets are independent, see
        `ENTITY_EXPORTERS`.
    :type entities: tuple

    :return: Result object with status and message.
    :rtype: Result
    """

    # set up a status tracker
    return_value = Result()

    try:

        # Which RoomMate and which duHast are about to run, recorded BEFORE a
        # document is picked. Three separate investigations have started with
        # "check which duHast the extension is running", and until this line
        # existed the answer had to be reconstructed from files on disk -- by
        # which time the session that produced the export was long gone. It
        # never fails a run: an unexpected duHast is usually a dev setup.
        report_build(return_value, output)
        run_report.begin(return_value, title="Export")

        # ask user to select active or linked document
        selected_docs = pick_document(
            doc, forms,
            button_name="Select model to collect {} data from".format(entities_label(entities)),
            multiselect=True)
        if not selected_docs or len(selected_docs) == 0:
            return_value.append_message("No document(s) selected")
            return return_value

        # pick ONE server-registered project for this run: every selected
        # model posts under it (matching "several models under one project").
        # None means abort -- server unreachable, nothing registered, or the
        # user cancelled -- so nothing is exported or pushed.
        project = choose_project(forms)
        if project is None:
            return_value.update_sep(False, "Push aborted: no project selected.")
            return return_value

        # Pick ONE phase for the whole run (see choose_phase). Every selected
        # model is filtered to it and declares it on the envelope; the server
        # refuses a push that declares none, and a model whose declared phase
        # disagrees with what it was first pushed under is quarantined rather
        # than made live. Asked once, after the project, because it is a
        # property of what is being pushed rather than of where it goes.
        phase_name = choose_phase(selected_docs, forms)
        if phase_name is None:
            return_value.update_sep(False, "Push aborted: no phase selected.")
            return return_value
        return_value.append_message("Pushing phase '{}'".format(phase_name))

        _run_export(selected_docs, project, phase_name, entities, return_value, forms)

    except Exception as e:
        message = "Failed to export {} data with exception: {}".format(
            entities_label(entities), e)
        return_value.update_sep(False, message)
        print(message)

    return return_value


def _level_ids(levels, selected_doc):
    """The ids of `selected_doc`'s levels named in `levels` (None for the whole model), or None for no
    scope. An empty list is a model with none of the chosen levels: the caller leaves it out."""
    if levels is None:
        return None
    from room_m import export_form
    from room_m.utils.generic import document_levels

    return export_form.scope_for_doc(document_levels(selected_doc), levels)


def _run_export(selected_docs, project, phase_name, entities, return_value, forms, levels=None, nested=None,
                curtain=None):
    """Export `entities` from `selected_docs` and push them to `project` under `phase_name`.

    The part of a run that is the same whichever way the choices were made (the buttons that ask in
    turn, or the export window that asks once). `levels` is None to push whole models, or a list of level
    NAMES: each model then pushes a level-scoped push of its own ids of those levels
    (`utils.phase_filter.in_scope`), and a model that has none of them is left out and said so. `nested` is the
    entity keys whose shared nested families are pushed (None: `export_form.nested_default`, what the single-entity
    buttons always did)."""
    from room_m import export_form

    if nested is None:
        nested = export_form.nested_default()
    # One envelope for the whole run: one project, one phase, one moment
    # of reading. Built before the loop so every model in the push shares a
    # snapshot id -- which is what makes "these documents were read
    # together" a thing the store can express.
    run_envelope = build_run_envelope(project, phase_name)

    # get going
    model_counter = 0

    # One bucket per entity, filled model by model and posted once at the
    # end. The export is the slow half and happens per document; the push is
    # one request per entity for the whole run.
    buckets = dict((entity, []) for entity in entities)

    # Read inside the `with` and acted on outside it, rather than reaching
    # for `pb.cancelled` after the progress bar has exited.
    cancelled = False

    # set up a progress bar
    with forms.ProgressBar(
        title="Exporting model: {value} of {max_value}", cancellable=True
    ) as pb:

        # get data for each selected document. Each model's export runs in
        # its own try: one model failing (an export exception, a broken
        # envelope) must not abandon the remaining models. It costs that
        # model's contribution to every bucket and nothing else -- the run
        # still pushes what it did read, and still ends red.
        for selected_doc in selected_docs:

            # update progress bar
            model_counter += 1
            pb.update_progress(model_counter, max_value=len(selected_docs))

            try:
                level_ids = _level_ids(levels, selected_doc)
                if level_ids is not None and not level_ids:
                    # none of the chosen levels exist here: pushing it unscoped would replace the model's
                    # whole snapshot with nothing, so it is left out
                    return_value.append_message(
                        "{}: has none of the chosen level(s), so it was left out".format(selected_doc.Title))
                else:
                    export_model(
                        selected_doc, phase_name, return_value, entities, buckets,
                        level_ids=level_ids, nested=nested, curtain=curtain)
            except Exception as e:
                return_value.update_sep(
                    False, "{}: failed with exception: {}".format(selected_doc.Title, e)
                )

            # check for cancel
            if pb.cancelled:
                cancelled = True
                return_value.update_sep(False, "User cancelled.")
                break

    # A cancelled run pushes nothing. The alternative -- sending the models
    # read so far -- would store a partial run under one snapshot id, which
    # reads downstream as "these are the documents that were exported
    # together" and would be a lie. Someone who cancels wants nothing sent.
    if cancelled:
        return return_value

    # rooms first, and nothing after a rooms push that did not succeed (`export_form.push_buckets`)
    held = export_form.push_buckets(
        entities, buckets,
        lambda entity, entries: ENTITY_EXPORTERS[entity].post_bucket(run_envelope, entries, return_value))
    if held:
        _fail(return_value, "{}: not sent, because the rooms push did not succeed. Fix that, or export without "
                            "Rooms".format(", ".join(held)))



def export_model(selected_doc, phase_name, return_value, entities, buckets, level_ids=None, nested=None, curtain=None):
    """Export one model's `entities` into the run's `buckets`, scoped to
    `phase_name`, recording any failure on `return_value`.

    Raises on envelope failures -- the caller catches per model so one bad model
    doesn't abandon the rest. An *entity's* export failure is not a raise: the
    exporter records it and answers None, so an unreadable door set does not also
    cost this model's rooms.

    **There is no ordering here, and there used to be.** Rooms had to be pushed
    before doors for the same model, because the server refused a doors push to a
    model with no rooms. It no longer does, so the entities are independent and
    the loop below is genuinely a loop rather than a sequence with a rule in it.

    `level_ids` (the ids of this model's levels to replace, or None for the whole model) is stamped on
    the block as its `scope`. `nested` is the entity keys whose shared nested families are pushed
    (`export_form.apply_nested`; None is the default choice).

    Each entity gets its own deep copy of the model's envelope block: a rooms
    push stamps `room_boundary` and `levels` onto its copy and a doors push has
    no key for either, and two entities sharing one nested dict is the exact
    cross-contamination the old per-push deep copy existed to prevent."""
    from room_m import export_form

    if nested is None:
        nested = export_form.nested_default()
    block = build_model_block(selected_doc, return_value)
    if level_ids:
        # a level-scoped push: the server replaces this model's elements on these levels and keeps the
        # rest. Every exporter's post step drops an element on any other level (`phase_filter.in_scope`).
        block["scope"] = {"levels": list(level_ids)}

    for entity in entities:
        if entity == CURTAIN_PANELS:
            continue  # carried by the windows export below, never a push of its own
        exporter = ENTITY_EXPORTERS[entity]
        entity_block = copy.deepcopy(block)

        # Only the entity actually being pushed stamps its own field. A
        # doors-only run therefore never reads the boundary regime -- which
        # would spend a document read to produce a warning about a value nothing
        # on the wire would carry.
        if exporter.stamp_envelope is not None:
            exporter.stamp_envelope(selected_doc, entity_block, return_value)

        if entity == WINDOWS and CURTAIN_PANELS in entities and curtain:
            contribution = exporter.export_model(
                selected_doc, phase_name, return_value, level_ids=level_ids, curtain=curtain)
        else:
            contribution = exporter.export_model(selected_doc, phase_name, return_value, level_ids=level_ids)
        contribution = export_form.apply_nested(entity, contribution, entity in nested)
        if contribution is None:
            continue
        buckets[entity].append((entity_block, contribution))
