"""One run of the room tasks for one model: claim, hand each kind to its handler, leave nothing claimed. No Revit in it.

ASCII only, and no em-dashes: IronPython 2.7 will not parse a file containing one.

**Why this is its own module.** The Tasks button and an unattended run (`room_mate.tasks_unattended`, for a batch
flow that opens one model after another) differ only in how the tasks are CHOSEN (a person ticks them, or every
queued one is taken) and in who answers the two questions a run may ask (proceed with warned tasks; the RLS
settings are incomplete). The part that keeps the server honest is the same for both and is written once here:
every claimed task is reported, by its handler, as unhandled, or as stranded when a handler raised or the run
stopped, because the server holds a claimed task `in_progress` and nothing else would free it.

The questions are answered by a `prompts` object the handlers are given (`ask_proceed(noun, lines)`,
`fix_rls_settings(doc, problems)`, `say(line)`); `Unattended` is the one that asks nobody. Pure, so it is tested
on CPython in `extractor/tests/test_task_session.py`.
"""

from room_m import task_dispatch

UNHANDLED = "this plug-in has no handler for this kind of task"
STRANDED = "the session ended before this task was reached"
NO_POPULATE = "the room's populate task did not complete, so no sheet was made"

DONE = ("completed", "completed_with_warnings")


def without_their_items(group, claimed, reports):
    """The tasks of `group` whose items are not there: a `create_rls` task that came with a populate task (it names
    the blueprint, which one made in the RLS tool does not), where this session claimed that room's populate task
    and it did not complete. A sheet of a room that was not populated would be a sheet of the wrong room."""
    status = dict((r.get("task_id"), r.get("status")) for r in reports)
    unmade = set(
        (t.get("room") or {}).get("room_id") for t in claimed
        if t.get("kind") == "populate_room" and status.get(t.get("id")) not in DONE)
    return [t for t in group
            if t.get("kind") == "create_rls" and t.get("blueprint") and (t.get("room") or {}).get("room_id") in unmade]


NOT_REPLANNED = "the sheet could not be planned from the items placed: {}"


def replanned(group, claimed, replan, free):
    """`(tasks, reports)`: the sheet tasks of `group` with each one that came with a populate task (it names the
    blueprint) planned again by `replan(task)`, which returns the task as the server now holds it. One that cannot
    be planned again is freed as failed: its first plan names items the populate replaced."""
    out, reports = [], []
    for task in group:
        if task.get("kind") != "create_rls" or not task.get("blueprint"):
            out.append(task)
            continue
        try:
            out.append(replan(task))
        except Exception as e:
            reports.extend(free([task], "failed", NOT_REPLANNED.format(e)))
    return out, reports


def run(claim, handlers, free, log=None, replan=None):
    """Claim, dispatch and report. Returns a dict:

    - `claimed`: the tasks the claim brought (empty when it failed or there were none);
    - `claim_error`: why the claim failed (`"<status>: <text>"`), else None, with `claim_status` (the HTTP
      code, None for no answer) and `claim_text` (the reply) for a caller that reports it;
    - `reports`: every report a handler or this function sent;
    - `unhandled`: how many claimed tasks had a kind no handler knows;
    - `errors`: one line per handler that raised.

    `replan(task)`, when given, is asked for each sheet task that came with a populate task, after the items ran
    (`replanned`).

    `claim()` returns `(ok, status, text, tasks)` (`post_tasks.claim_tasks`). `handlers` maps a handler name
    (`task_dispatch.APPLY`, `RLS`) to `fn(tasks) -> reports sent`. `free(tasks, status, message)` reports tasks
    and returns the reports; it must not raise. `log(level, line)` is told each step and never fails a run.

    Whatever happens after the claim, including an exception, which is raised again, every claimed task that no
    report names is freed as failed."""
    out = {"claimed": [], "claim_error": None, "claim_status": None, "claim_text": None,
           "reports": [], "unhandled": 0, "errors": []}
    reported = set()

    def note(level, line):
        if log is not None:
            try:
                log(level, line)
            except Exception:
                pass

    def record(reports):
        reports = reports or []
        out["reports"].extend(reports)
        reported.update(r.get("task_id") for r in reports)

    note("step", "claiming the tasks")
    ok, status, text, claimed = claim()
    if not ok:
        out["claim_error"] = "{}: {}".format(status if status is not None else "no response", text)
        out["claim_status"], out["claim_text"] = status, text
        note("error", "claim failed: {}".format(out["claim_error"]))
        return out
    claimed = claimed or []
    out["claimed"] = claimed
    if not claimed:
        note("info", "nothing was queued")
        return out
    note("info", "claimed {}".format(task_dispatch.count_by_kind(claimed)))
    try:
        groups, unhandled = task_dispatch.split(claimed)
        out["unhandled"] = len(unhandled)
        if unhandled:
            record(free(unhandled, "failed", UNHANDLED))
        for name, group in groups:
            if name == task_dispatch.RLS:
                blocked = without_their_items(group, claimed, out["reports"])
                if blocked:
                    record(free(blocked, "aborted", NO_POPULATE))
                    group = [t for t in group if t not in blocked]
                    if not group:
                        continue
                if replan is not None:
                    group, failed = replanned(group, claimed, replan, free)
                    record(failed)
                    if not group:
                        continue
            note("step", "{}: {} task(s)".format(name, len(group)))
            handler = handlers.get(name)
            if handler is None:
                # a handler in task_dispatch with no function here: the group is stranded, and freed below
                out["errors"].append("{}: no function runs this handler".format(name))
                continue
            try:
                record(handler(group))
            except Exception as e:
                note("exception", "{} failed".format(name))
                out["errors"].append("{} failed with exception: {}".format(name, e))
    finally:
        stranded = [t for t in claimed if t.get("id") not in reported]
        if stranded:
            note("warning", "{} claimed task(s) were never reported; reporting them failed".format(len(stranded)))
            record(free(stranded, "failed", STRANDED))
    return out


NOT_DONE = ("failed", "aborted")


def not_done(claimed, reports):
    """One line for each report of a task that was not done, naming the room (by number, else the task id), the
    status and why. A run with any is not a clean run."""
    labels = dict((t.get("id"), (t.get("room") or {}).get("number") or t.get("id")) for t in claimed or [])
    lines = []
    for r in reports or []:
        if r.get("status") not in NOT_DONE:
            continue
        why = "; ".join(r.get("messages") or [])
        line = "task {} {}".format(labels.get(r.get("task_id")) or r.get("task_id"), r.get("status"))
        lines.append("{}: {}".format(line, why) if why else line)
    return lines


def warned(reports):
    """How many of the reports say a task was done with warnings. Such a run is not red, and not "no problems"."""
    return len([r for r in reports or [] if r.get("status") == "completed_with_warnings"])


class Unattended(object):
    """The answers of a run nobody watches: a batch flow's.

    - Warned tasks are written only when `proceed_with_warnings` is set, else reported aborted (the planner's
      own rule for a warning a person declined). Off by default: a warning is the planner saying "look first".
    - Incomplete or wrong RLS settings are never edited: the create-RLS tasks are reported aborted with what is
      missing, and the model's settings are left as they were. A person fixes them with the RLS settings button.
    - Everything is said through `say` (the flow's console)."""

    def __init__(self, proceed_with_warnings=False, say=None):
        self.proceed_with_warnings = bool(proceed_with_warnings)
        self._say = say

    def say(self, line):
        if self._say is not None:
            try:
                self._say(line)
            except Exception:
                pass

    def ask_proceed(self, noun, lines):
        verdict = "proceeding with them" if self.proceed_with_warnings else "aborting those (proceed_with_warnings is off)"
        self.say("Some {} have warnings; {}:".format(noun, verdict))
        for line in lines:
            self.say("  {}".format(line))
        return self.proceed_with_warnings

    def fix_rls_settings(self, doc, problems):
        self.say("The RLS settings of this model need attention, and an unattended run does not edit them:")
        for line in problems:
            self.say("  {}".format(line))
        return None
