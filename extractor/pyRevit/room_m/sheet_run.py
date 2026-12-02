"""Read chosen sheets and send them in groups, so a long export keeps what it has done. No Revit in it.

ASCII only, and no em-dashes: IronPython 2.7 will not parse a file containing one. Tested on CPython
(`extractor/tests/test_sheet_run.py`).

Reading a sheet is the slow part (duHast converts every view of it, minutes for a few), and the library keeps each
sheet on its own. So a group is sent as soon as it is read: a cancel or a Revit that dies loses at most the group in
hand, and no more than a group is held in memory. (A blueprint's sheets are not sent this way: they must arrive
together.)
"""

GROUP = 10


def run(assignments, read, send, cancelled, size=GROUP):
    """Read `assignments` one at a time and send every `size` of them, and the last few.

    `read(index, assignment)` returns `(sheets read, [(label, reason)])` for one (index from 1); `send(group)` sends
    the sheets of a group, reports them, and returns how many from the first landed; `cancelled()` says the person
    asked to stop. A group that does not land whole ends the run, since the next would meet the same server. On a
    cancel the group in hand is not sent.

    Returns `{"read", "sent", "failures", "cancelled", "stopped"}`: sheets read, sheets on the server, the reading
    failures, and why it ended early."""
    out = {"read": 0, "sent": 0, "failures": [], "cancelled": False, "stopped": False}
    group = []

    def flush():
        landed = send(list(group)) if group else 0
        out["sent"] += landed
        whole = landed == len(group)
        del group[:]
        return whole

    for index, assignment in enumerate(assignments, 1):
        got, failed = read(index, assignment)
        group.extend(got)
        out["read"] += len(got)
        out["failures"].extend(failed)
        if cancelled():
            out["cancelled"] = True
            return out
        if len(group) >= size and not flush():
            out["stopped"] = True
            return out
    if not flush():
        out["stopped"] = True
    return out
