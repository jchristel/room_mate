"""Check a claimed list of room tasks before anything is written (plan decision 22).

ASCII only, and no em-dashes: IronPython 2.7 will not parse a file containing one. Written so
that CPython runs it too, which is the point: it imports nothing from Revit, so
`extractor/tests/test_task_plan.py` exercises every rule on a CI runner. What Revit is asked is
behind a `facts` object (below); the planner decides what the answers MEAN.

**The whole list is checked first; any abort is reported before work starts.** A task is one
of three things after checking: clear, warned (its families will be short of what the
task asked for) or aborted (nothing of it will be written). Warnings are put to the person once,
for the whole list, with two choices: abort those tasks, or ignore the warnings and proceed.

`facts` answers, for the model open in Revit:
  phase_exists(phase_name) -> bool
  find_room(number, room_id) -> a room handle or None. The room is found by its `Number`
      property, and the id is the fallback when the task carries no number.
  room_has_content(room, phase_name) -> bool  (FF&E placed in the room in that phase)
  family_available(family_name, type_name) -> bool  (in the model or the library location)
"""

POPULATE = "populate_room"
UPDATE = "update_room"
CREATE_RLS = "create_rls"

# What a finding is: `code` is what a test or a report reader matches, `message` is for people.
PHASE_MISSING = "phase_missing"
ROOM_MISSING = "room_missing"
ROOM_HAS_CONTENT = "room_has_content"
SHEETS_ELSEWHERE = "sheets_elsewhere"
FAMILY_MISSING = "family_missing"
NO_SHEETS = "no_sheets"
UNKNOWN_KIND = "unknown_kind"


def finding(code, message):
    return {"code": code, "message": message}


def _room_label(task):
    room = task.get("room") or {}
    return room.get("number") or room.get("name") or room.get("room_id") or "?"


def _check_one(task, facts):
    """`(aborts, warnings)` for one task."""
    aborts = []
    warnings = []
    kind = task.get("kind")
    label = _room_label(task)

    if kind not in (POPULATE, UPDATE, CREATE_RLS):
        return [finding(UNKNOWN_KIND, "room {}: this plug-in does not know a task of kind '{}'".format(label, kind))], []

    phase = task.get("phase")
    if not facts.phase_exists(phase):
        aborts.append(finding(PHASE_MISSING, "phase '{}' does not exist in this model".format(phase)))

    room_ref = task.get("room") or {}
    room = facts.find_room(room_ref.get("number"), room_ref.get("room_id"))
    if room is None:
        aborts.append(finding(ROOM_MISSING, "room {} no longer exists in this model".format(label)))

    # What needs the room and phase to be real is only asked once they are.
    if kind == POPULATE and not aborts:
        if not task.get("overwrite_layout") and facts.room_has_content(room, phase):
            aborts.append(
                finding(
                    ROOM_HAS_CONTENT,
                    "room {} already has content in phase '{}' and this task does not overwrite it".format(label, phase),
                )
            )

    if kind == CREATE_RLS:
        if not task.get("sheets"):
            aborts.append(finding(NO_SHEETS, "room {}: the task carries no sheet layout".format(label)))
    elif task.get("create_rls"):
        # Sheets are made by the Tasks button from a create_rls task (room_m.rls_task);
        # this button places items only.
        warnings.append(
            finding(SHEETS_ELSEWHERE, "room {}: this task asks for sheets too; this button places items only, so make the sheets with a create_rls task".format(label))
        )

    if kind in (POPULATE, UPDATE):
        seen = set()
        for item in task.get("items") or []:
            # an update moves the elements it names: only an item it adds needs its family
            if kind == UPDATE and item.get("action") != "add":
                continue
            key = (item.get("family_name"), item.get("type_name"))
            if key in seen:
                continue
            seen.add(key)
            if not facts.family_available(key[0], key[1]):
                warnings.append(
                    finding(
                        FAMILY_MISSING,
                        "room {}: family '{}' type '{}' is in neither the model nor the library".format(label, key[0] or "?", key[1]),
                    )
                )
    return aborts, warnings


def plan_tasks(tasks, facts):
    """Check every task. Returns a list of verdicts in the order given, each
    `{"task": task, "aborts": [...], "warnings": [...]}`."""
    verdicts = []
    for task in tasks:
        aborts, warnings = _check_one(task, facts)
        verdicts.append({"task": task, "aborts": aborts, "warnings": warnings})
    return verdicts


def has_warnings(verdicts):
    return any(v["warnings"] and not v["aborts"] for v in verdicts)


class Info(str):
    """A writer's note that says what was done ("sheet RLS-01 made", "12 tag(s) placed"), not what went wrong. It is
    reported like any note, but does not make a task "completed with warnings": every sheet made said so, so every task
    was reported with warnings and a real one could not be told from a clean run. A plain `str` note is a warning."""


def info(text):
    """`text` as an `Info` note."""
    return Info(text)


def capped(messages, limit, kind):
    """The first `limit` of `messages`, then a count of the rest. **The count says what the messages it stands for say**:
    a run of `Info` notes ("dry run: would add ...") is followed by an `Info` count, never a plain one, because a plain
    note is a warning and a clean dry run of more than `limit` steps was reported "completed with warnings" for the
    count alone."""
    out = list(messages[:limit])
    if len(messages) > limit:
        text = "... and {} more {}".format(len(messages) - limit, kind)
        out.append(info(text) if all(isinstance(m, Info) for m in messages) else text)
    return out


def _messages(findings):
    return [f["message"] for f in findings]


def aborted_reports(verdicts, proceed):
    """The reports to send BEFORE any work: a task that aborted on its own checks, and, when the
    person chose not to proceed, every task that only had warnings, with the reason."""
    reports = []
    for v in verdicts:
        task_id = v["task"].get("id")
        if v["aborts"]:
            reports.append({"task_id": task_id, "status": "aborted", "messages": _messages(v["aborts"])})
        elif v["warnings"] and not proceed:
            msgs = ["stopped at the warnings"] + _messages(v["warnings"])
            reports.append({"task_id": task_id, "status": "aborted", "messages": msgs})
    return reports


def runnable(verdicts, proceed):
    """The verdicts to write, in order: those with no abort, and with no warning unless the
    person chose to proceed."""
    out = []
    for v in verdicts:
        if v["aborts"]:
            continue
        if v["warnings"] and not proceed:
            continue
        out.append(v)
    return out


def result_report(verdict, error=None, notes=None):
    """The report for a task that was run. `error` is what went wrong (the task is failed);
    otherwise a task that had warnings, or that wrote a note that is not an `Info`, is completed with warnings.
    Every note is sent, the `Info` ones too, as plain text."""
    task_id = verdict["task"].get("id")
    if error:
        return {"task_id": task_id, "status": "failed", "messages": [str(error)]}
    warnings = _messages(verdict["warnings"]) + [n for n in notes or [] if not isinstance(n, Info)]
    status = "completed_with_warnings" if warnings else "completed"
    messages = _messages(verdict["warnings"]) + [str(n) for n in notes or []]
    report = {"task_id": task_id, "status": status, "messages": messages}
    if verdict.get("placed"):
        # what was written, so the server knows which elements its tasks put there
        report["placed"] = verdict["placed"]
    sheets = made_sheets(verdict)
    if sheets:
        report["sheets"] = sheets
    return report


SHEET_KINDS = ("create_rls", "create_rls_set")


def made_sheets(verdict):
    """The numbers of the sheets a done sheet task made, from its plan (a failed one is rolled back, so made none).
    The server keeps them: it is how a room's sheet is known to have come from a task."""
    if verdict["task"].get("kind") not in SHEET_KINDS:
        return []
    plan = verdict.get("plan") or {}
    sheets = plan.get("sheets") if "sheets" in plan else [plan]
    return [s["number"] for s in sheets or [] if s.get("number")]


def summarise(verdicts):
    """Counts for the dialog: `(clear, warned, aborted)`."""
    aborted = sum(1 for v in verdicts if v["aborts"])
    warned = sum(1 for v in verdicts if v["warnings"] and not v["aborts"])
    return len(verdicts) - aborted - warned, warned, aborted
