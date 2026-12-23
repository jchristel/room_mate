"""Is the server's copy of a room's FF&E still what Revit holds? Asked before a blueprint is pushed.

ASCII only, and no em-dashes: IronPython 2.7 will not parse a file containing one.

**Why it is asked.** A blueprint is built from the LAST FF&E PUSH, never from Revit as it is now
(`post_blueprints`): the plug-in sends the room and its sheets and the server captures the items it
already holds. A person who deleted an item, or moved one out of the room, and did not push the FFE
again gets a blueprint with items that are not in the model, and no hint why. So the Export button
compares first, and says "push the FFE first" when the two disagree.

**What is compared**: element ids, because both sides know them. The server's side is its own capture
of the room (`GET /projects/{id}/blueprints/capture`: the items it would put in the blueprint, and the
numbers it left out); Revit's is every FF&E instance whose room is this one (`utils.items.item_facts`).

- **Gone**: an item the server would put in the blueprint that Revit no longer has in the room. Exact:
  the id is named, with its type.
- **Added**: Revit has instances in the room the server does not hold. The server leaves out nested
  components and items with no footprint, and says how many, so only the instances beyond those two
  counts are reported, and only as a number (which ones cannot be told).

Pure: the caller reads Revit and fetches the server's answer, so this is testable without either.
"""

import json

try:
    from urllib import quote
except ImportError:  # CPython 3
    from urllib.parse import quote

CAPTURE_URL = "/projects/{}/blueprints/capture?model_id={}&room_id={}"


def compare(stored_items, skipped, revit_ids):
    """`{"gone": [item, ...], "added": n}`: the stored items whose id Revit does not hold in the room, and how many
    Revit instances in the room the server neither holds nor accounts for as skipped."""
    revit_ids = set(revit_ids)
    stored_ids = set(i["id"] for i in stored_items)
    gone = [i for i in stored_items if i["id"] not in revit_ids]
    unseen = len(revit_ids - stored_ids)
    allowed = int((skipped or {}).get("nested", 0)) + int((skipped or {}).get("no_footprint", 0))
    return {"gone": gone, "added": max(0, unseen - allowed)}


def check(fetch, project_id, model_id, room_id, revit_ids):
    """`(state, result)` for one room. `fetch` is `post_common.fetch_text`. `state` is `"fresh"`, `"stale"` (with the
    `compare` answer) or `"unknown"` (with a reason: the server could not be asked, so nothing is claimed)."""
    url = CAPTURE_URL.format(quote(project_id, safe=""), quote(model_id, safe=""), quote(str(room_id), safe=""))
    ok, status, text = fetch(url)
    if not ok:
        return ("unknown", "the server could not capture the room ({}): {}".format(status, text))
    try:
        answer = json.loads(text)
        found = compare(answer.get("items") or [], answer.get("skipped"), revit_ids)
    except Exception as e:
        return ("unknown", "the server's answer could not be read: {}".format(e))
    return ("stale", found) if (found["gone"] or found["added"]) else ("fresh", found)


def describe(room_label, found):
    """What to tell the person about one stale room, in plain words."""
    lines = []
    if found["gone"]:
        names = {}
        for item in found["gone"]:
            name = item.get("type_name") or item.get("family_name") or "item"
            names[name] = names.get(name, 0) + 1
        what = ", ".join("{} x {}".format(n, name) for name, n in sorted(names.items()))
        lines.append("{}: the server holds {} item(s) that are not in the room now ({}).".format(
            room_label, len(found["gone"]), what))
    if found["added"]:
        lines.append("{}: the room has {} item(s) the server does not hold.".format(room_label, found["added"]))
    return lines


class BarProgress(object):
    """duHast's progress callback (`update(count, total, message=None)`, the convention of its swap functions) over a
    pyRevit progress bar. It is never cancelled: a half-read model would compare as a stale one."""

    def __init__(self, bar):
        self.bar = bar

    def update(self, count, total, message=None):
        self.bar.update_progress(count, max_value=total)

    def is_cancelled(self):
        return False


def is_missing_progress(error):
    """True when `error` is the TypeError of a duHast whose `get_item_facts` takes no `progress_callback` yet: the walk
    is then run without one. Any other error is a real one."""
    return isinstance(error, TypeError) and "progress_callback" in str(error)
