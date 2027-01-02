"""What an `update_room` task asks of the open model: the steps, decided with no Revit in it.

ASCII only, and no em-dashes: IronPython 2.7 will not parse a file containing one. Written so that CPython runs
it too (`extractor/tests/test_apply_update.py`): `room_m.apply_write` only turns the steps into Revit calls.

**The server compared; this module checks.** The task already says, per item, whether to `add` it or to `move` a
named element (`TaskItem.action`, `element_id`, `unique_id`, `reach_mm`): the room was audited against the layout
when the task was made. But the server's snapshot of the room may be older than the model open now, so a move is
only made after the live element is found and is still the element meant:

- it is in the room now (by element id) and, when the task names a `UniqueId`, carries that one;
- it is still where the server read it: within `SEEN_TOLERANCE_MM` of the task's `seen_x_mm`, `seen_y_mm` (the
  element's origin, the point Revit moves). If it has moved since, the room is no longer what the audit judged, so
  nothing is moved and the note says to push the FF&E again. A task made before the `seen` point carries `reach_mm`
  instead (how far from its place the element may stand), and one made for a pair matched by count carries neither.

**x_mm and y_mm are where the family's ORIGIN goes**, not where the middle of its footprint does: the server turns the
middle the resolver placed into the origin with the family's offset (`TaskItem.origin_mm`). The move is the offset
between two origins and the turn is about the new origin, so the footprint's middle ends on the item's middle.

A **removal** is the one step that deletes, so it is checked harder than a move. The server asks for one only for an
element its record says a task placed, for an item the blueprint no longer has (`TaskItem.action` `remove`, with the
element's `element_id`, `unique_id` and `seen_x_mm`, `seen_y_mm`). The element is deleted only when it is in the room now,
carries that `UniqueId` and is still where the server read it; a task that names no `seen` point removes nothing. Update
mode `locations` never removes.

A check that fails is a note, never a guess at another element, and the other items still go ahead. Nothing here
retypes or replaces an element: a type that changed is a removal of the old element and an add of the new one.
"""

import math

from room_m import apply_geometry as geo
from room_m import task_plan
from room_m import wall_face

ADD = "add"
MOVE = "move"
REMOVE = "remove"

# Within these an element already stands where the item goes, and a move is not made.
IN_PLACE_MM = 1.0
IN_PLACE_RAD = math.radians(0.5)

# How far the live element's origin may be from where the server read it. Revit's units and the snapshot's rounding
# differ by a fraction of a millimetre; a person's nudge is more.
SEEN_TOLERANCE_MM = 50.0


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
    seen_x, seen_y = item.get("seen_x_mm"), item.get("seen_y_mm")
    reach = item.get("reach_mm")
    if seen_x is not None and seen_y is not None:
        drift = math.hypot(now["x_mm"] - seen_x, now["y_mm"] - seen_y)
        if drift > SEEN_TOLERANCE_MM:
            return None, (
                "{}: element {} is {:.0f} mm from where the server read it, so the room has changed since the last push "
                "and it was not moved: push the FF&E again".format(where, element_id, drift)
            )
    elif reach is not None and distance > reach:
        return None, "{}: element {} is {:.0f} mm from its place, past the {:.0f} mm the task allows, so it was not moved".format(
            where, element_id, distance, reach
        )
    # A line is moved by giving it its new line, which sets its length and direction too, so there is no turn.
    ends = geo.line_ends(item)
    if (ends is None) != (now.get("line") is None):
        return None, "{}: element {} and the item are not both lines, so it was not moved".format(where, element_id)
    if ends is not None:
        ends = _on_own_face(ends, now)
        if ends is None:
            return None, (
                "{}: element {} is on a wall face and its new place is not on that face, so it was not moved: delete it "
                "and run the update again to have it placed".format(where, element_id)
            )
        distance = max(math.hypot(a[0] - b[0], a[1] - b[1]) for a, b in zip(ends, now["line"]))
    turn = 0.0 if ends is not None else _turn(now.get("angle"), item)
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
        "line": ends,
    }, None


def _plan_remove(item, live):
    """`(step, note)`: one of them is None. The checks of a move, with no way past the `seen` point."""
    element_id = item.get("element_id")
    where = _label(item)
    if not element_id:
        return None, "{}: the task names no element to remove".format(where)
    now = live.get(str(element_id))
    if now is None:
        return None, task_plan.info("{}: element {} is already gone from the room".format(where, element_id))
    wanted = item.get("unique_id")
    if wanted and now.get("unique_id") and wanted != now["unique_id"]:
        return None, "{}: element {} is not the element the server read, so it was not removed".format(where, element_id)
    seen_x, seen_y = item.get("seen_x_mm"), item.get("seen_y_mm")
    if seen_x is None or seen_y is None:
        return None, "{}: the task does not say where element {} stood, so it was not removed".format(where, element_id)
    drift = math.hypot(now["x_mm"] - seen_x, now["y_mm"] - seen_y)
    if drift > SEEN_TOLERANCE_MM:
        return None, (
            "{}: element {} is {:.0f} mm from where the server read it, so the room has changed since the last push "
            "and it was not removed: push the FF&E again".format(where, element_id, drift)
        )
    return {"op": REMOVE, "item": item, "element_id": str(element_id)}, None


# How far off an instance's own face a line's new place may be and still be on it: rounding, not another wall.
OFF_FACE_MM = 5.0


def _on_own_face(ends, now):
    """`ends` brought onto the upright face a line based instance is on, or None when they are not on it. Only for an
    instance whose face is upright (`normal` is level): a line on a floor or a ceiling moves anywhere in plan.

    **Revit must not be given a line off the face** (measured, Revit 2026): set onto another wall's line it moves there
    and stays hosted by the old wall; set 500 mm off the face it raises an internal error."""
    normal = now.get("normal")
    if not normal or math.hypot(normal[0], normal[1]) < 0.5:
        return ends
    length = math.hypot(normal[0], normal[1])
    nx, ny = normal[0] / length, normal[1] / length
    start = now["line"][0]
    if any(abs((x - start[0]) * nx + (y - start[1]) * ny) > OFF_FACE_MM for x, y in ends):
        return None
    try:
        return wall_face.line_on_face(ends, start, (nx, ny))
    except ValueError:
        return None


def plan(task, live):
    """`(steps, notes)` for an update task against the room as it is now.

    `live` is `{element id (text): {"unique_id", "x_mm", "y_mm", "angle", "line"}}` for the FF&E in the room in the
    task's phase (`angle` in radians, or None; `line` is a line based instance's two ends, mm, and its `x_mm`, `y_mm`
    the middle of them, else None). A step is `{"op": "add", "item"}`, `{"op": "move", ...}` or `{"op": "remove", ...}`; a note is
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
        elif action == REMOVE:
            if locations_only:
                notes.append(task_plan.info("{}: not removed (this update moves what is there and removes nothing)".format(_label(item))))
            else:
                step, note = _plan_remove(item, live)
                if step is not None:
                    steps.append(step)
                if note is not None:
                    notes.append(note)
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
    if step["op"] == REMOVE:
        return "would remove element {} ({})".format(step["element_id"], _label(item))
    if step["op"] == ADD:
        mirrored = ", mirrored" if item.get("mirrored") else ""
        return "would add {} at ({:.0f}, {:.0f}) mm{}".format(_label(item), item["x_mm"], item["y_mm"], mirrored)
    text = "would move element {} ({}) by {:.0f} mm".format(step["element_id"], _label(item), step["distance_mm"])
    if step.get("line"):
        text = "would move element {} ({}) onto its line, {:.0f} mm at the farther end".format(
            step["element_id"], _label(item), step["distance_mm"])
    if abs(step["turn"]) > IN_PLACE_RAD:
        text += " and turn it {:.0f} degrees".format(math.degrees(step["turn"]))
    return text
