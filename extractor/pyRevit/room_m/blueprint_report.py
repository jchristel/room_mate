"""What a blueprint push reports, in words. No Revit and no .NET, so it is tested on its own.

ASCII only, and no em-dashes: IronPython 2.7 will not parse a file containing one."""


def describe_skipped(outcome):
    """What capture left out of the room, or "" when it took everything."""
    skipped = outcome.get("skipped") or {}
    parts = []
    if skipped.get("no_footprint"):
        parts.append("{} with no footprint (flat symbols have no position to capture)".format(skipped["no_footprint"]))
    if skipped.get("nested"):
        parts.append("{} nested (they move with their parent)".format(skipped["nested"]))
    return "left out: " + ", ".join(parts) if parts else ""


def describe_outcome(name, outcome):
    """One line for the run's output. A pending revision says what to do next, and what was left out is said."""
    line = _describe_made(name, outcome)
    left = describe_skipped(outcome)
    return "{}; {}".format(line, left) if left else line


def _describe_made(name, outcome):
    what = outcome.get("outcome")
    if what == "created":
        line = "{}: blueprint created, {} sheet(s) bound to it".format(name, outcome.get("library_sheets", 0))
        if outcome.get("unlinked_sheets"):
            line += ", {} no longer carried (generic now)".format(outcome["unlinked_sheets"])
        return line
    if what == "pending":
        return (
            "{}: a blueprint of this name exists, so this is a PENDING revision; its sheets and tags wait "
            "with it. Accept or reject it in the blueprint viewer".format(name)
        )
    return "{}: {}".format(name, what)
