"""What a run with nobody to ask needs to decide for itself. No Revit in it.

ASCII only, and no em-dashes: IronPython 2.7 will not parse a file containing one. Tested on CPython
(`extractor/tests/test_unattended_choices.py`).

The buttons put each of these questions to a person in a window: which entities, which phase, which sheets on which
rooms, which rooms get a blueprint. A batch flow answers them as arguments instead, and these are the checks the
window's own rules make on a person's answer -- so a wrong argument is refused by name BEFORE anything is read or
pushed, never half-way through. Every function answers `(value, problems)`: an empty `problems` means go on.
"""


class _NoBar(object):
    """A progress bar nobody watches. It never says it was cancelled."""

    cancelled = False

    def __enter__(self):
        return self

    def __exit__(self, *exc_info):
        return False

    def update_progress(self, *args, **kwargs):
        pass


class QuietForms(object):
    """Stands in for pyRevit's `forms` in a run with nobody to ask, so the code the buttons share (`_run_export`,
    `_push_sheets`) runs unchanged and holds no second, unattended copy of itself.

    A progress bar that never cancels, and an `alert` that is SAID and answers "no": a question the run was not given
    an answer to is never taken as a yes. `say(line)` is where the words go (nothing when absent)."""

    def __init__(self, say=None):
        self._say = say

    def ProgressBar(self, *args, **kwargs):
        return _NoBar()

    def alert(self, message, *args, **kwargs):
        if self._say is not None:
            try:
                self._say("Not asked (nobody to ask): {}".format(message))
            except Exception:
                pass
        return False


# The two ways to identify FF&E fill the same list, and the window refuses both (`export_form.problems`); `Check all`
# leaves the second out (`export_form.entities_all`). Found 2026-12-28: "every entity" here once pushed FF&E twice.
FFE_BY_ROOM = "ffe"
FFE_BY_SPACE = "ffe_by_space"


def choose_entities(wanted, known):
    """`wanted` (a list of entity keys, or None for every one of `known`) in the order of `known`, and the keys that
    are not entities. None is what `Check all` ticks: every entity but FF&E by space, the services-model alternative to
    FF&E, since the two are never both wanted. An empty choice is a problem: a run that pushes nothing is a mistake."""
    known = list(known)
    if wanted is None:
        return [k for k in known if k != FFE_BY_SPACE], []
    wanted = [wanted] if hasattr(wanted, "lower") else list(wanted)
    unknown = [w for w in wanted if w not in known]
    if unknown:
        return [], ["No such entity: {}. The entities are: {}.".format(", ".join(unknown), ", ".join(known))]
    chosen = [k for k in known if k in wanted]
    if not chosen:
        return [], ["No entity was chosen."]
    if FFE_BY_ROOM in chosen and FFE_BY_SPACE in chosen:
        return [], ["FF&E is identified by room OR by space, not both: they fill the same list."]
    return chosen, []


def choose_phase(wanted, common):
    """The phase to export under. `wanted` must be one of `common` (the phases every model shares). Without one, a
    single shared phase is taken; several is a question the run cannot answer, so it is refused and the choices named."""
    common = list(common)
    if not common:
        return None, ["The models share no phase name, so there is no single phase to export. Export them separately."]
    if wanted:
        if wanted in common:
            return wanted, []
        return None, ["No phase '{}' common to the models. The phases are: {}.".format(wanted, ", ".join(common))]
    if len(common) == 1:
        return common[0], []
    return None, ["The models share several phases and none was named: {}.".format(", ".join(common))]


def choose_sheets(wanted, sheets):
    """The sheet entries whose `number` is in `wanted` (None: every sheet), in sheet order, and what was not found.
    A number that names no sheet is a problem, not a skip: the flow said it wanted that sheet."""
    if wanted is None:
        return list(sheets), [] if sheets else ["The model has no sheets."]
    wanted = [wanted] if hasattr(wanted, "lower") else [str(w) for w in wanted]
    held = dict((s.get("number"), s) for s in sheets)
    missing = [w for w in wanted if w not in held]
    if missing:
        return [], ["No sheet numbered: {}.".format(", ".join(missing))]
    chosen = [s for s in sheets if s.get("number") in wanted]
    return chosen, [] if chosen else ["No sheet was chosen."]


def sheet_assignments(chosen, rooms_by_sheet, rooms):
    """`[(sheet entry, None, [room entries])]`, what the Sheets window hands over. `rooms_by_sheet` maps a sheet
    number to the ids of the rooms it covers (none by default: the rooms only supply the figures the library ranks a sheet on)."""
    rooms_by_sheet = rooms_by_sheet or {}
    by_id = dict((str(r.get("id")), r) for r in rooms)
    unknown_sheets = [n for n in rooms_by_sheet if n not in [s.get("number") for s in chosen]]
    problems = []
    if unknown_sheets:
        problems.append("Rooms were given for sheets that are not being exported: {}.".format(", ".join(unknown_sheets)))
    assignments = []
    for sheet in chosen:
        ids = [str(i) for i in rooms_by_sheet.get(sheet.get("number"), [])]
        missing = [i for i in ids if i not in by_id]
        if missing:
            problems.append("Sheet {}: no placed room with id {}.".format(sheet.get("number"), ", ".join(missing)))
            continue
        assignments.append((sheet, None, [by_id[i] for i in ids]))
    return assignments, problems


def blueprint_plan(specs, rooms, sheets, default_name):
    """`[(room entry, name, [sheet entries])]`, what the Blueprint window hands over.

    `specs` is a list of `{"room": room id, "sheets": [sheet numbers], "name": optional}`. The window's rules hold:
    **a room with no sheet is not pushed** (a blueprint is a room and its sheets together), a sheet is offered
    once (one ticked for a room is not offered to another), and two blueprints may not take one name."""
    if not specs:
        return [], ["No blueprint was asked for."]
    room_by_id = dict((str(r.get("id")), r) for r in rooms)
    sheet_by_number = dict((s.get("number"), s) for s in sheets)
    plan, problems, used, names = [], [], {}, {}
    for spec in specs:
        room = room_by_id.get(str(spec.get("room")))
        if room is None:
            problems.append("No placed room with id {} in that phase.".format(spec.get("room")))
            continue
        numbers = spec.get("sheets") or []
        if not numbers:
            problems.append("Room {}: a blueprint needs at least one sheet.".format(spec.get("room")))
            continue
        missing = [n for n in numbers if n not in sheet_by_number]
        if missing:
            problems.append("Room {}: no sheet numbered {}.".format(spec.get("room"), ", ".join(missing)))
            continue
        again = [n for n in numbers if n in used]
        if again:
            problems.append("Sheet {} is already used by room {}.".format(", ".join(again), used[again[0]]))
            continue
        name = (spec.get("name") or default_name(room) or "").strip()
        if not name:
            problems.append("Room {}: no name, and the room has none to start from.".format(spec.get("room")))
            continue
        if name.lower() in names:
            problems.append("Rooms {} and {} would both be called '{}'.".format(names[name.lower()], spec.get("room"), name))
            continue
        for n in numbers:
            used[n] = spec.get("room")
        names[name.lower()] = spec.get("room")
        plan.append((room, name, [sheet_by_number[n] for n in numbers]))
    return plan, problems
