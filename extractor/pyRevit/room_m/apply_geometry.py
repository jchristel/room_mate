"""The arithmetic of applying a task, with no Revit in it.

ASCII only, and no em-dashes: IronPython 2.7 will not parse a file containing one. Written so
that CPython runs it too (`extractor/tests/test_apply_geometry.py`): every rule about WHERE a
thing goes lives here, and `room_m.rls_write` and `room_m.apply_write` only turn the answers into Revit calls.

**Frames.** A task's positions are millimetres in the target model's own coordinates (the
server has already put them back through the inverse of the model's placement), and Revit's
internal unit is the foot. An item's `facing` is a unit vector in plan; its LEFT is the facing
turned a quarter turn counter-clockwise. A tag rule is in paper millimetres in the element's
own frame (x along its facing, y to its left), so a tag's place on this sheet is the element's
point plus the rule's offset times the view scale, turned with the facing. See
`src/tag_rules/`.
"""

import math

from room_m.textutil import non_blank_text

MM_PER_FT = 304.8

# The viewport type a plan is exported as.
PLAN = "floor plan"


def mm_to_ft(mm):
    return mm / MM_PER_FT


def facing_angle(item):
    """The item's facing as an angle in radians, counter-clockwise from +X. A zero vector faces
    +X: an item with no facing is not rotated."""
    fx = item.get("facing_x") or 0.0
    fy = item.get("facing_y") or 0.0
    if fx == 0.0 and fy == 0.0:
        return 0.0
    return math.atan2(fy, fx)


def wants_mirror(item, is_mirrored):
    """Whether a new instance, mirrored or not as `is_mirrored` says, has to be mirrored to be as `item` was captured.
    An item that does not say (`mirrored` absent) asks for nothing."""
    wanted = item.get("mirrored")
    return wanted is not None and bool(wanted) != bool(is_mirrored)


def parameters_to_write(item):
    """`[(name, value)]`: the instance parameters the task says to copy onto a new instance of `item`, in the order it
    lists them. The server sends only the ticked ones the blueprint item had a readable value for; a malformed entry
    (no name, or no value) is skipped here rather than written as nothing."""
    out = []
    for entry in item.get("parameters") or []:
        try:
            name, value = entry.get("name"), entry.get("value")
        except AttributeError:
            continue
        if name and value is not None and str(value).strip() != "":
            out.append((str(name), str(value)))
    return out


def yes_no_value(value):
    """1 or 0 for the text a Yes/No parameter is exported as (`Yes`, `No`), else None. duHast's setter takes an integer
    parameter as a number, and the export writes this kind as the words."""
    text = str(value).strip().lower()
    return 1 if text == "yes" else 0 if text == "no" else None


# The parameters an instance's height above its level is read from, the one a family can usually set
# first. Not every family has both, and some have neither (53 and 2 of 514 on House A).
OFFSET_PARAMETERS = ("Offset from Host", "Elevation from Level")
HEIGHT_TOLERANCE_MM = 1.0


def placement_z_ft(hosted, level_z):
    """The z of the point a new instance is placed with, feet. **The two kinds read it differently.** An
    instance placed on a level takes it as its offset FROM that level, so it is 0 (its height is set
    afterwards, where it can be): passing the level's elevation put a bedside table 113 m above its floor
    (measured 2026-12-05). A wall-hosted one takes a point in the model's own coordinates, so it is
    `level_z` (`utils.rooms.level_z_ft`, never `Level.Elevation`, which can be a shared coordinate)."""
    return level_z if hosted else 0.0


def recorded_height_mm(item):
    """How far above its level the item stood where it was captured, mm, from the properties the task
    carries; None when they do not say. The values are the export's own, taken to be millimetres."""
    values = dict((p.get("name"), p.get("value")) for p in item.get("properties") or [])
    for name in OFFSET_PARAMETERS:
        try:
            return float(values[name])
        except (KeyError, TypeError, ValueError):
            pass
    return None


def face_plan(item):
    """What a work plane based item is to be hung on, from the task: `(kind, height_mm)` with `kind` 'ceiling', 'floor', 'level' or 'wall' and the
    height above the room's level, or None when the server did not derive one (another family's face, a roof, or a blueprint that did
    not record the hosting): such an item is not placed. A malformed entry is None too, never a guessed height."""
    face = item.get("host_face")
    if not isinstance(face, dict):
        return None
    kind = face.get("kind")
    try:
        height = float(face.get("height_mm"))
    except (TypeError, ValueError):
        return None
    if kind not in ("ceiling", "floor", "level", "wall") or height != height:
        return None
    return kind, height


def line_ends(item):
    """Where a line based item runs: `((x, y), (x, y))` mm in the model's frame, or None when the task carries no line
    (an older server) or a malformed one: such an item is not placed, never placed from its middle."""
    line = item.get("line")
    if not isinstance(line, dict):
        return None
    try:
        values = [float(line[key]) for key in ("start_x_mm", "start_y_mm", "end_x_mm", "end_y_mm")]
    except (KeyError, TypeError, ValueError):
        return None
    if any(v != v for v in values) or math.hypot(values[2] - values[0], values[3] - values[1]) < HEIGHT_TOLERANCE_MM:
        return None
    return (values[0], values[1]), (values[2], values[3])


def unplaced_reason(item):
    """Why the server says this item is not placed, as text, or None when it is. The server is the one place that knows
    (`service::hosted_face::unplaced`); the plug-in reports its words and places nothing."""
    unplaced = item.get("unplaced")
    if not isinstance(unplaced, dict):
        return None
    return unplaced.get("why") or unplaced.get("kind") or "the server says it is not placed"


def face_direction(item):
    """The way the family's X axis runs along the face it is hung on, as `(x, y)`: the item's facing, which the export takes from the
    instance's X axis in plan. An item with no facing runs along +X."""
    fx = item.get("facing_x") or 0.0
    fy = item.get("facing_y") or 0.0
    if fx == 0.0 and fy == 0.0:
        return 1.0, 0.0
    return fx, fy


def height_differs(wanted_mm, actual_ft):
    return abs(actual_ft * MM_PER_FT - wanted_mm) > HEIGHT_TOLERANCE_MM


def height_note(item, wanted_mm, actual_ft):
    """A warning for a level-based instance that is not at its height, else None. `wanted_mm` None means the
    item records none, so it belongs on its level; `actual_ft` None means the new instance has no parameter
    to read, which is a finding only when a height was wanted."""
    wanted = wanted_mm or 0.0
    name = "item '{}' / '{}'".format(item.get("family_name"), item.get("type_name"))
    if actual_ft is None:
        if abs(wanted) <= HEIGHT_TOLERANCE_MM:
            return None
        return "{} has no height to set: it belongs {:.0f} mm from its level".format(name, wanted)
    if not height_differs(wanted, actual_ft):
        return None
    return "{} is {:.0f} mm from its level and belongs at {:.0f} mm: check its height".format(
        name, actual_ft * MM_PER_FT, wanted)


def to_model(item, offset, scale):
    """A rule's `offset` (`{x, y}` paper mm, element frame) as a model point in mm, for `item`
    drawn at `scale` (50 for 1:50)."""
    angle = facing_angle(item)
    c, s = math.cos(angle), math.sin(angle)
    ox = offset["x"] * scale
    oy = offset["y"] * scale
    return (
        item["x_mm"] + ox * c - oy * s,
        item["y_mm"] + ox * s + oy * c,
    )


def tag_placement(item, rule, scale):
    """Where to put the tag a `rule` describes on `item`, at view `scale`.

    Returns `{head, elbow, end, rotation, has_leader}`: points are `(x_mm, y_mm)` in the model
    (`elbow` and `end` are None when the rule has none), `rotation` is the tag's own angle in
    radians in the view, and `has_leader` is whether it draws one. None when `scale` is not a
    usable number: a tag at an unknown scale is a guess."""
    if not scale or scale <= 0:
        return None
    p = rule["placement"]
    elbow = p.get("elbow")
    end = p.get("end")
    return {
        "head": to_model(item, p["head"], scale),
        "elbow": to_model(item, elbow, scale) if elbow else None,
        "end": to_model(item, end, scale) if end else None,
        "rotation": facing_angle(item) + (p.get("rotation") or 0.0),
        "has_leader": bool(p.get("has_leader")),
    }


def elevation_head_ft(point_ft, right, up, offset_mm):
    """Where an elevation tag's head goes, `(x, y, z)` in feet: the item's own point moved `offset_mm` (`[right, up]`,
    model mm, as the server worked it out from the rule) along the new view's right and up directions (unit
    vectors, `(x, y, z)`). The item's height is Revit's to read, which is why the server sends an offset and
    not a point."""
    dx, dy = mm_to_ft(offset_mm[0]), mm_to_ft(offset_mm[1])
    return tuple(point_ft[i] + right[i] * dx + up[i] * dy for i in range(3))


def elevation_reference_ft(tag, point_ft, box_ft):
    """The point an elevation tag's offsets are added to, `(x, y, z)` in feet: the middle of the item's bounding box
    (`box_ft`, `(min, max)`) when the server's rule was measured from it (`from_centre`), else the insertion point. A
    family that lifts itself with a parameter keeps its insertion point at the level, so three rails at three heights
    would otherwise get one tag place. None when the rule is from the centre and the item has no box: the tag would go
    somewhere the rule never measured."""
    if not tag.get("from_centre"):
        return tuple(point_ft)
    if not box_ft:
        return None
    low, high = box_ft
    return tuple((low[i] + high[i]) / 2.0 for i in range(3))


def _norm(s):
    return (s or "").strip().lower()


def room_rules(rules, viewport_type):
    """The room tag rules for a viewport of `viewport_type`. A room has no family or type, so
    these are matched by the viewport type alone (the server only carries rules of the task's
    viewport types, and a room tag rule is keyed by the category `Rooms`)."""
    return [
        r for r in rules
        if (r.get("tag_kind") or "") == "room" and _norm(r["key"]["viewport_type"]) == _norm(viewport_type)
    ]


def room_like(x_mm, y_mm, turn_deg=0.0):
    """A room as `tag_placement` wants an element: a point, and no orientation of its own, so its
    tag's offset is in the plan's own axes (+x, then +y), as the server learned it. In a plan turned by
    `turn_deg` (the task's `plan_crop.turn`) those axes are the view's right and up, so the offset turns
    with the view and the tag sits where it would on an unturned sheet."""
    a = math.radians(turn_deg or 0.0)
    return {"x_mm": x_mm, "y_mm": y_mm, "facing_x": math.cos(a), "facing_y": math.sin(a)}


def turn_xy(vector, turn_deg):
    """`vector` (`[x, y, z]`) turned counter-clockwise by `turn_deg` about the vertical: a template 3D view's
    direction carried into a plan turned by that much (`service::rls_three_d` turns its eye the same way)."""
    if not turn_deg:
        return list(vector)
    a = math.radians(turn_deg)
    c, s = math.cos(a), math.sin(a)
    return [vector[0] * c - vector[1] * s, vector[0] * s + vector[1] * c, vector[2]]


def aim_xy(forward, up, direction):
    """`(forward, up)` aimed along `direction` (`[x, y]`, a heading in plan a person chose, `rls.three_ds[].direction`):
    the view's pitch is kept and the view is turned about the vertical so that its plan direction is the heading, the
    up vector turned with it. A view that looks straight down is given 45 degrees. A heading with no length leaves
    both as they are."""
    length = math.hypot(direction[0], direction[1])
    if length < 1e-9:
        return list(forward), list(up)
    ux, uy = direction[0] / length, direction[1] / length
    plan = math.hypot(forward[0], forward[1])
    pitch = plan if plan > 1e-6 else abs(forward[2]) or 1.0
    aimed = [ux * pitch, uy * pitch, forward[2] if (plan > 1e-6 or forward[2]) else -1.0]
    # the turn the plan direction makes (a view looking straight down has none to turn the up vector by)
    now = math.atan2(forward[1], forward[0]) if plan > 1e-6 else math.atan2(uy, ux)
    turned = turn_xy(up, math.degrees(math.atan2(uy, ux) - now))
    return aimed, turned


def turned_extent(lo, hi, turn_deg):
    """The axis-aligned `(lo, hi)` (`[x, y]` each) round the box `lo`..`hi` turned by `turn_deg` about its centre:
    what a collector must search to find everything inside a turned section box, whose `lo` and `hi` are its
    corners BEFORE the turn."""
    if not turn_deg:
        return list(lo), list(hi)
    cx, cy = (lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0
    a = math.radians(turn_deg)
    c, s = math.cos(a), math.sin(a)
    xs, ys = [], []
    for x, y in ((lo[0], lo[1]), (hi[0], lo[1]), (hi[0], hi[1]), (lo[0], hi[1])):
        dx, dy = x - cx, y - cy
        xs.append(cx + dx * c - dy * s)
        ys.append(cy + dx * s + dy * c)
    return [min(xs), min(ys)], [max(xs), max(ys)]


def sheet_size_of(sheet):
    """The size the layout asks for, as duHast exported it; None when it did not say."""
    body = sheet.get("sheet") or {}
    size = body.get("sheet_size")
    return non_blank_text(size)


def viewports_of(sheet):
    """The viewports of a task sheet, in the order exported."""
    return list((sheet.get("sheet") or {}).get("view_ports") or [])


def viewport_scale(viewport):
    """The view scale the viewport was exported at, or None."""
    view = viewport.get("view") or {}
    scale = view.get("view_scale")
    return scale if isinstance(scale, (int, float)) and scale > 0 else None


def viewport_rotation(viewport):
    """"clockwise" or "counterclockwise" for a viewport turned on the template sheet, else None."""
    turned = (viewport or {}).get("rotation")
    return turned if turned in ("clockwise", "counterclockwise") else None


def viewport_centre_ft(viewport):
    """Where the viewport's centre sits on the sheet, in feet, or None.

    duHast exports `centre_point` through `convert_XYZ_to_point2`, which is millimetres."""
    c = viewport.get("centre_point")
    if not c:
        return None
    x = c.get("x")
    y = c.get("y")
    if x is None or y is None:
        return None
    return (mm_to_ft(x), mm_to_ft(y))


def annotation_crop_of(viewport):
    """`(active, offsets)` of the template viewport's view annotation crop, `offsets` being `{"left", "right",
    "top", "bottom"}` in mm on paper (None when it is off); None altogether when the export did not read it (a
    view that cannot have an annotation crop, or a duHast from before it was exported)."""
    view = (viewport or {}).get("view") or {}
    active = view.get("annotation_crop_active")
    if active is None:
        return None
    offsets = view.get("annotation_crop_offsets")
    return bool(active), (offsets if active and offsets else None)


def viewport_label_ft(viewport):
    """`(offset, length)` of the template viewport's title, in feet: `offset` is `(x, y)` from the bottom left
    corner of the viewport box to the left end of the title line, `length` the line's length. Either is None
    when the export (a duHast before the title was exported) did not carry it."""
    offset = (viewport or {}).get("label_offset")
    length = (viewport or {}).get("label_line_length")
    try:
        at = (mm_to_ft(offset["x"]), mm_to_ft(offset["y"]))
    except (KeyError, TypeError):
        at = None
    return at, (mm_to_ft(length) if length is not None else None)


def crop_size_mm(viewport, room_width_mm=0.0, room_height_mm=0.0):
    """The crop box a made view takes: the size the source view had, but never smaller than the
    target room's own extent (a bigger room must not be cut off by a small room's crop).
    `(width, height)` in mm, or None when the export carried no crop."""
    box = (viewport.get("view") or {}).get("bounding_box") or {}
    extent = _extent(box)
    if extent is None:
        return None
    w, h = extent
    return (max(w, room_width_mm), max(h, room_height_mm))


def crop_height_mm(viewport):
    """How tall the template's view is cropped, mm; None when the export carried no crop. An elevation
    made in another room is cut to this, so a tall room beside it does not make the view tall."""
    extent = _extent(((viewport or {}).get("view") or {}).get("bounding_box") or {})
    return extent[1] if extent else None


def _extent(box):
    """`(width, height)` of an exported 2D box, whichever way duHast spelt its corners
    (`min`/`max` points, or `min_x`/`max_x` fields); None when it holds neither."""
    lo = box.get("min") or box.get("min_point")
    hi = box.get("max") or box.get("max_point")
    if lo and hi:
        return (abs(hi["x"] - lo["x"]), abs(hi["y"] - lo["y"]))
    try:
        return (abs(box["max_x"] - box["min_x"]), abs(box["max_y"] - box["min_y"]))
    except (KeyError, TypeError):
        return None


# How many views an elevation marker can hold: the elevation mark family decides.
MARKER_SIZES = (4, 8)


def _angle_between(a, b):
    """The angle between two plan directions, degrees, 0 to 180."""
    turn = math.atan2(a[0] * b[1] - a[1] * b[0], a[0] * b[0] + a[1] * b[1])
    return abs(math.degrees(turn))


def _numbered_for(indices, looks):
    """The size of the marker these slot numbers were read from: the one whose steps put the views as far apart as
    they look. Compared without a sense of rotation, so only the size of each step counts."""
    if max(indices) >= 4:
        return 8

    def miss(size):
        total = 0.0
        for i in range(1, len(indices)):
            steps = ((indices[i] - indices[0]) * 360.0 / size) % 360.0
            total += (min(steps, 360.0 - steps) - _angle_between(looks[0], looks[i])) ** 2
        return total

    return min(MARKER_SIZES, key=miss)


def marker_slots(indices, looks, maximum, numbered_for=None):
    """The slot of a marker holding `maximum` views for each elevation of one marker.

    `indices` are the slot numbers the task carries and `looks` the plan direction of each view. The numbers count
    the slots of the marker they come from: for a set, the server's marker of eight (`numbered_for`); for one room,
    the template's, whose size the task does not carry, so it is read from how far apart the views look. On a marker
    of four, the quarter turns 0, 2, 4, 6 of eight are 0, 1, 2, 3, and asking it for slot 4 fails the whole sheet.

    A lone view takes any slot (the marker is turned to face it), so it keeps its number if the marker has it, else
    takes 0. A number with no slot on this marker (a 45 degree view on a marker of four) is left as it is: Revit then
    refuses it, or the view is noted as facing the wrong way.
    """
    indices = list(indices)
    if maximum not in MARKER_SIZES or not indices:
        return indices
    if len(indices) == 1 and numbered_for is None:
        return indices if indices[0] < maximum else [0]
    size = numbered_for or _numbered_for(indices, looks)
    return [i * maximum // size if (i * maximum) % size == 0 else i for i in indices]


def elevation_bottom_ft(level_z, base_offset, ignore_offset=False):
    """Where the bottom of a room's elevations is, feet: its level plus its base offset, or the level itself when the
    task says to ignore the offset (a person's choice, made when the task was)."""
    return level_z if ignore_offset else level_z + (base_offset or 0.0)
