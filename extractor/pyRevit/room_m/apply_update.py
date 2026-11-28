"""What an `update_room` task asks of the open model: the steps, decided with no Revit in it.

ASCII only, and no em-dashes: IronPython 2.7 will not parse a file containing one. Written so that CPython runs
it too (`extractor/tests/test_apply_update.py`): `room_m.apply_write` only turns the steps into Revit calls.

**The server compared; this module checks.** The task already says, per item, whether to `add` it or to `move` a
named element (`TaskItem.action`, `element_id`, `unique_id`, `reach_mm`): the room was audited against the layout
when the task was made. But the server's snapshot of the room may be older than the model open now, so a move is
only made after the live element is found and is still the element meant:

- it is in the room now (by element id) and, when the task names a `UniqueId`, carries that one;
- it stands within `reach_mm` of the place it is to move to. Further, and the snapshot no longer describes the
  room, so nothing is moved and the note says so.

A check that fails is a note, never a guess at another element, and the other items still go ahead. Nothing here
removes, retypes or replaces an element: without a ledger of what Revit placed they are not known to be the
blueprint's, so the server never asks.
"""

import math

from room_m import apply_geometry as geo
from room_m import task_plan

ADD = "add"
MOVE = "move"

# Within these an element already stands where the item goes, and a move is not made.
IN_PLACE_MM = 1.0
IN_PLACE_RAD = math.radians(0.5)


def _turn(live_angle, item):
    """The turn, in radians within -pi..pi, that takes an element facing `live_angle` to the item's facing; 0.0 when
    either is unknown (an item with no facing is not rotated)."""
    if live_angle is None or (not item.get("facing_x") and not item.get("facing_y")):
        return 0.0
    delta = geo.facing_angle(item) - live_angle
    return math.atan2(math.sin(delta), math.cos(delta))


def _label(item):
    return "'{}' / '{}'".format(item.get("family_name") or "?", item.get("type_name"))


def _plan_move(item, live):
    """`(step, note)`: one of them is None. `live` maps element id to what is known of it now."""
    element_id = item.get("element_id")
    where = _label(item)
    if not element_id:
        return None, "{}: the task names no element to move".format(where)
    now = live.get(str(element_id))
    if now is None:
        return None, "{}: element {} is no longer in the room, so it was not moved".format(where, element_id)
    wanted = item.get("unique_id")
    if wanted and now.get("unique_id") and wanted != now["unique_id"]:
        return None, "{}: element {} is not the element the server read, so it was not moved".format(where, element_id)
    dx = item["x_mm"] - now["x_mm"]
    dy = item["y_mm"] - now["y_mm"]
    distance = math.hypot(dx, dy)
    reach = item.get("reach_mm")
    if reach is not None and distance > reach:
        return None, "{}: element {} is {:.0f} mm from its place, past the {:.0f} mm the task allows, so it was not moved".format(
            where, element_id, distance, reach
        )
    turn = _turn(now.get("angle"), item)
    if distance <= IN_PLACE_MM and abs(turn) <= IN_PLACE_RAD:
        return None, task_plan.info("{}: element {} is already in place".format(where, element_id))
    return {
        "op": MOVE,
        "item": item,
        "element_id": str(element_id),
        "dx_mm": dx,
        "dy_mm": dy,
        "distance_mm": distance,
        "turn": turn,
    }, None


def plan(task, live):
    """`(steps, notes)` for an update task against the room as it is now.

    `live` is `{element id (text): {"unique_id", "x_mm", "y_mm", "angle"}}` for the FF&E in the room in the task's
    phase (`angle` in radians, or None). A step is `{"op": "add", "item"}` or `{"op": "move", ...}`; a note is
    a plain string (a warning) or a `task_plan.Info`."""
    steps = []
    notes = []
    locations_only = task.get("update_mode") == "locations"
    for item in task.get("items") or []:
        action = item.get("action")
        if action == ADD:
            if locations_only:
                notes.append(task_plan.info("{}: not added (this update moves what is there and adds nothing)".format(_label(item))))
            else:
                steps.append({"op": ADD, "item": item})
        elif action == MOVE:
            step, note = _plan_move(item, live)
            if step is not None:
                steps.append(step)
            if note is not None:
                notes.append(note)
        else:
            notes.append("{}: the task gives this item no action, so it was left alone".format(_label(item)))
    return steps, notes


def describe(step):
    """One line for a dry run: what would be done."""
    item = step["item"]
    if step["op"] == ADD:
        return "would add {} at ({:.0f}, {:.0f}) mm".format(_label(item), item["x_mm"], item["y_mm"])
    text = "would move element {} ({}) by {:.0f} mm".format(step["element_id"], _label(item), step["distance_mm"])
    if abs(step["turn"]) > IN_PLACE_RAD:
        text += " and turn it {:.0f} degrees".format(math.degrees(step["turn"]))
    return text
