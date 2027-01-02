"""Plan a room layout sheet (RLS) task against the model's RLS settings. No Revit in it.

ASCII only, and no em-dashes: IronPython 2.7 will not parse a file containing one. Written so
that CPython runs it too (`extractor/tests/test_rls_task.py`): what Revit is asked is behind a
`facts` object, and what the answers MEAN is decided here.

**RoomMate decides, Revit applies** (the RLS methodology). The task already says the sheet size, where
each elevation marker and its views go in this room and which items are tagged where
(`rls` in the task, built by the server). This module adds what only the model can say: the title
block family for that size, the view types and the base schedule, the room tag and the tag family,
and the number and names, worked out from the room's own parameters by the templates in the model's
settings (`rls_settings`). Nothing here guesses a convention: a template or a mapping that is missing
is an abort that says which.

**The unhappy path, as the methodology states it.** Aborts (nothing is written, the task is
reported aborted with the reason): the sheet already exists, a view already exists, no title block
family for the size, a view type or the base schedule that is not in the model, a template that
cannot be filled from the room, the room or the phase is missing, the settings are incomplete.
Warnings (written, reported as completed with warnings): no room tag defined, no independent tag
defined, elevations the server could not place.

`facts` answers, for the model open in Revit:
  room_phase_name(room) -> str or None
  find_room(number, room_id) -> a room handle or None
  room_values(room) -> {parameter name: text} for the naming templates
  title_block_exists(name) -> bool          ("Family : Type")
  view_type_exists(kind, name) -> bool      (kind "plan", "elevation", "three_d" or "viewport")
  schedule_exists(name) -> bool
  schedule_filters_on_room_number(name) -> bool   (its FIRST filter is on the room number)
  tag_type_exists(kind, name) -> bool       (kind "room" or "independent")
  sheet_exists(number) -> bool
  views_in_use(names) -> [names that are the name of a view already]
  line_detail_exists(name) -> bool          ("Family : Type" of a line based detail family)
"""

import re

from room_m import apply_geometry as geo
from room_m import detail_numbers
from room_m import rls_settings
from room_m.rls_template import SEQ_COUNTER, TOKEN

CREATE_RLS = "create_rls"

SHEET_EXISTS = "sheet_exists"
VIEW_EXISTS = "view_exists"
NO_TITLE_BLOCK = "no_title_block"
NO_SIZE = "no_sheet_size"
SETTINGS_INCOMPLETE = "settings_incomplete"
VIEW_TYPE_MISSING = "view_type_missing"
SCHEDULE_MISSING = "schedule_missing"
SCHEDULE_NOT_ROOM_FILTERED = "schedule_not_room_filtered"
TEMPLATE_UNRESOLVED = "template_unresolved"
ROOM_MISSING = "room_missing"
PHASE_MISSING = "phase_missing"
THREE_D_NO_DIRECTION = "three_d_no_direction"
UNKNOWN_KIND = "unknown_kind"
NO_ROOM_TAG = "no_room_tag"
NO_INDEPENDENT_TAG = "no_independent_tag"
ELEVATION_NOT_PLACED = "elevation_not_placed"
NO_ELEVATION_GRID = "no_elevation_grid"

_BAD_NUMBER_CHARS = re.compile(r"[\\/:*?\"<>|{}\[\];~`]")
DEFAULT_SCALE = 50


def finding(code, message):
    return {"code": code, "message": message}


def render(template, values):
    """`(text, missing)`: `template` with each `{Name}` replaced by the room's value of that
    parameter (case ignored), and the names that the room has no value for. A name the room does
    not have is never replaced by nothing: the caller refuses."""
    lowered = dict((str(k).strip().lower(), v) for k, v in (values or {}).items())
    missing = []

    def replace(m):
        key = m.group(1).strip().lower()
        if key in lowered:
            return "" if lowered[key] is None else str(lowered[key])
        missing.append(m.group(1))
        return ""

    return TOKEN.sub(replace, template or ""), missing


def clean_number(text):
    """A sheet number Revit accepts: its refused characters become a dash."""
    return _BAD_NUMBER_CHARS.sub("-", (text or "").strip())


def _size_of(task):
    rls = task.get("rls") or {}
    size = rls.get("sheet_size")
    if size:
        return str(size).strip().lower()
    for sheet in task.get("sheets") or []:
        size = geo.sheet_size_of(sheet)
        if size:
            return str(size).strip().lower()
    return None


def _template_sheet(task):
    sheets = task.get("sheets") or []
    return sheets[0] if sheets else {}


def _template_viewport(sheet, view_id):
    for vp in geo.viewports_of(sheet):
        if vp.get("view_id") == view_id:
            return vp
    return None


def _first_of_type(sheet, vp_type):
    for vp in geo.viewports_of(sheet):
        if (vp.get("vp_type") or "").lower() == vp_type:
            return vp
    return None


def _elevations(task, template, names):
    """The elevation views to make, in the order they are named: marker by marker, by index. Each is named by the
    elevation view name logic with `{Seq_Counter}` its place in that order, from 1 (the Title on Sheet's count too)."""
    out = []
    for marker in (task.get("rls") or {}).get("markers") or []:
        for view in sorted(marker.get("views") or [], key=lambda v: v.get("marker_index", 0)):
            vp = _template_viewport(template, view.get("view_id"))
            out.append({
                "name": names("elevation", len(out) + 1),
                "marker_id": marker.get("marker_id"),
                "marker_location": marker.get("location"),
                "marker_index": view.get("marker_index", 0),
                "view_id": view.get("view_id"),
                "line_start": view.get("line_start"),
                "line_end": view.get("line_end"),
                "looks": view.get("looks"),
                "depth_mm": view.get("depth_mm"),
                "height_mm": geo.crop_height_mm(vp),
                "faces_edge": view.get("faces_edge"),
                "viewport": vp,
                "scale": geo.viewport_scale(vp) if vp else None,
            })
    return out


THREE_D = "three d"


def _direction(point):
    """`[x, y, z]` of an exported direction (any length, so a unit vector in millimetres is fine), or None
    when it is missing or has no length."""
    try:
        v = [float(point["x"]), float(point["y"]), float(point["z"])]
    except (KeyError, TypeError, ValueError):
        return None
    return v if (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]) > 0 else None


def _three_ds(template, names):
    """The 3D views to make, one per 3D viewport of the template: the direction it looks along and its
    up, copied from the template's view. **Its eye is not read**: a 3D view looks at a box from as far
    back along the direction as it takes, so the camera sits at the same pitch above THIS room whatever
    height the template's room was at. A viewport whose view has no usable direction is left out and
    said in `skipped`."""
    views, skipped = [], []
    ports = [vp for vp in geo.viewports_of(template) if (vp.get("vp_type") or "").lower() == THREE_D]
    for n, vp in enumerate(ports, 1):
        view = vp.get("view") or {}
        forward = _direction(view.get("forward_direction"))
        up = _direction(view.get("up_direction"))
        if forward is None or up is None:
            skipped.append(n)
            continue
        views.append({
            "index": n,
            "name": names("three_d", n),
            "forward": forward,
            "up": up,
            "viewport": vp,
        })
    return views, skipped


def _moves(task):
    """`{template viewport id: [x, y]}`: where a person moved a viewport on the new sheet (`rls.viewport_moves`), the
    viewport's CENTRE in mm from the paper's bottom left, y up. A viewport not in it goes where the template has it."""
    out = {}
    for move in (task.get("rls") or {}).get("viewport_moves") or []:
        centre = move.get("centre_mm")
        if move.get("view_id") is not None and centre and len(centre) == 2:
            out[move["view_id"]] = [centre[0], centre[1]]
    return out


def _plan_tags(task):
    """The tags the server worked out for the plan view: `[tag]`, each with an item id and a head."""
    tags = (task.get("rls") or {}).get("tags") or {}
    for view in tags.get("views") or []:
        if view.get("view_type") == geo.PLAN:
            return [t for t in view.get("tagged") or [] if t.get("head")]
    return []


def _elevation_tags(task):
    """The tags the server worked out for the elevations, by the template view's id: `{view_id: [tag]}`, each
    with an item id and `view_offset_mm` (`[right, up]` from the item's point, model mm); a rule with a leader
    also has `has_leader`, `elbow_offset_mm` and `end_offset_mm` the same way, and `orientation` is `Horizontal` or `Vertical`.
    `from_centre` says the offsets are from the middle of the item's bounding box and not its insertion point."""
    out = {}
    tags = (task.get("rls") or {}).get("tags") or {}
    for view in tags.get("views") or []:
        if view.get("view_type") != "elevation":
            continue
        placed = [t for t in view.get("tagged") or [] if t.get("view_offset_mm")]
        if placed:
            out[view.get("view_id")] = placed
    return out


def _room_tag_head(task):
    """Where the server put the room tag in this room, `[x, y]` in the model's frame (mm), when its
    rule was written against a room boundary; None when the plug-in is to apply the rule's offset in
    the plan's axes instead."""
    placed = (task.get("rls") or {}).get("room_tag") or {}
    head = placed.get("head")
    if isinstance(head, (list, tuple)) and len(head) == 2:
        return [float(head[0]), float(head[1])]
    return None


TITLE_KINDS = (
    ("plan", "title_on_sheet_plan", "plan"),
    ("elevation", "title_on_sheet_elevation", "elevation"),
    ("three_d", "title_on_sheet_three_d", "3D"),
    ("schedule", "title_on_sheet_schedule", "schedule"),
)


def _name_renderer(settings, values, aborts):
    """`names(kind, n)`: the name of the `n`th view of `kind` (from 1), from that kind's view name logic
    (`rls_settings.VIEW_NAMES`; a model saved with the old single view name reads it per kind). `{Seq_Counter}` is `n`.
    A room parameter the room lacks, a logic that gives an empty name, or none for a kind the template has, aborts the
    task once per kind; the name is then empty, and nothing is made."""
    s = rls_settings.with_view_names(settings)
    templates = dict((kind, (s.get(key) or "").strip()) for kind, key, _label, _needed in rls_settings.VIEW_NAMES)
    labels = dict((kind, label) for kind, _key, label, _needed in rls_settings.VIEW_NAMES)
    reported = set()

    def report(kind, message):
        if kind not in reported:
            reported.add(kind)
            aborts.append(finding(TEMPLATE_UNRESOLVED, message))

    def names(kind, n):
        template = templates.get(kind)
        if not template:
            report(kind, "the settings have no {}".format(labels[kind]))
            return ""
        filled = dict(values or {})
        filled[SEQ_COUNTER] = n
        text, missing = render(template, filled)
        if missing:
            report(kind, "the {} uses {} which the room does not have".format(
                labels[kind], ", ".join("{" + m + "}" for m in missing)))
        text = text.strip()
        if not text:
            report(kind, "the {} gives an empty name for this room".format(labels[kind]))
        return text

    return names


def _title_renderer(settings, values, aborts):
    """`titles(kind, n)`: the Title on Sheet of the `n`th viewport of `kind` on the sheet (from 1), or None when
    the settings have no template for that kind (the view keeps Revit's own title). `{Seq_Counter}` is `n`; every
    other word is a room parameter, and one the room lacks aborts the task once per kind, as the naming logic does."""
    templates = dict((kind, (settings.get(key) or "").strip()) for kind, key, _label in TITLE_KINDS)
    labels = dict((kind, label) for kind, _key, label in TITLE_KINDS)
    reported = set()

    def titles(kind, n):
        template = templates.get(kind)
        if not template:
            return None
        filled = dict(values or {})
        filled[SEQ_COUNTER] = n
        text, missing = render(template, filled)
        if missing and kind not in reported:
            reported.add(kind)
            aborts.append(finding(
                TEMPLATE_UNRESOLVED,
                "the {} title on sheet uses {} which the room does not have".format(
                    labels[kind], ", ".join("{" + m + "}" for m in missing))))
        return text.strip() or None

    return titles


def _plan_crop(task):
    """The plan view's crop the server worked out for this room (the template crop's offset from its room's box,
    side by side): `{"centre": [x, y], "size": [w, h], "min": [x, y], "max": [x, y], "turn_deg": a}` in the model's
    frame, mm; None when the task carries none and the writer is to crop round the room as before. The 3D views take
    the same footprint (min and max) for their section box.

    `turn_deg` is how far the view is turned, counter-clockwise, about the centre (`rls.plan_crop.turn.angle_deg`,
    `service::rls_turn`), 0.0 when the task says none: a room at an angle to its template. `min` and `max` are then
    the crop's corners BEFORE the turn, so cropping round the centre at that size and turning it after is right."""
    crop = (task.get("rls") or {}).get("plan_crop") or {}
    lo, hi = crop.get("min"), crop.get("max")
    try:
        lo, hi = [float(v) for v in lo], [float(v) for v in hi]
    except (TypeError, ValueError):
        return None
    if len(lo) != 2 or len(hi) != 2 or hi[0] <= lo[0] or hi[1] <= lo[1]:
        return None
    try:
        turn = float((crop.get("turn") or {}).get("angle_deg") or 0.0)
    except (AttributeError, TypeError, ValueError):
        turn = 0.0
    if turn != turn or abs(turn) > 360.0:  # NaN or nonsense: no turn
        turn = 0.0
    return {"centre": [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0], "size": [hi[0] - lo[0], hi[1] - lo[1]],
            "min": lo, "max": hi, "turn_deg": turn}


def build(task, settings, values):
    """`(plan, aborts)`: what to make for `task`, and what stops it. The plan is plain data (names,
    sizes, template viewports, markers, tags), so the writer only has to do it."""
    aborts = []
    template = _template_sheet(task)
    size = _size_of(task)
    if not size:
        aborts.append(finding(NO_SIZE, "no sheet size: the task names none and its template sheet has none"))
        title_block = None
    else:
        title_block = (settings.get("sheet_sizes") or {}).get(size)
        if not title_block:
            aborts.append(finding(NO_TITLE_BLOCK, "the settings map no title block to size {}".format(size.upper())))

    rendered = {}
    for key, label in (("sheet_number", "sheet number"), ("sheet_name", "sheet name")):
        text, missing = render(settings.get(key), values)
        if missing:
            aborts.append(finding(
                TEMPLATE_UNRESOLVED,
                "the {} logic uses {} which the room does not have".format(
                    label, ", ".join("{" + m + "}" for m in missing))))
        rendered[key] = text.strip()
    number = clean_number(rendered["sheet_number"])
    if not number:
        aborts.append(finding(TEMPLATE_UNRESOLVED, "the sheet number logic gives an empty number for this room"))
    names = _name_renderer(settings, values, aborts)

    plan_vp = _first_of_type(template, geo.PLAN)
    titles = _title_renderer(settings, values, aborts)
    schedule_vp = _first_of_type(template, "schedule")
    elevations = _elevations(task, template, names)
    three_ds, three_d_skipped = _three_ds(template, names)
    for n, e in enumerate(elevations, 1):
        e["title"] = titles("elevation", n)
    # what the server says each 3D view hides and sees through, by its place among the template's 3D viewports
    server_three_ds = dict((t.get("index"), t) for t in (task.get("rls") or {}).get("three_ds") or [])
    plan_crop = _plan_crop(task)
    turn = plan_crop["turn_deg"] if plan_crop else 0.0
    for n, v in enumerate(three_ds, 1):
        v["title"] = titles("three_d", n)
        v["server"] = server_three_ds.get(v["index"])
        # a turned plan turns its 3D views with it, so the camera faces the walls the template's faced
        v["forward"] = geo.turn_xy(v["forward"], turn)
        v["up"] = geo.turn_xy(v["up"], turn)
        # a person aimed it in plan on the turned plan (`rls.three_ds[].direction`): that heading, at the template's pitch
        aim = (v["server"] or {}).get("direction")
        if aim and len(aim) == 2:
            v["forward"], v["up"] = geo.aim_xy(v["forward"], v["up"], aim)
    plan = {
        "number": number,
        "name": rendered["sheet_name"],
        "size": size,
        "title_block": title_block,
        "plan_name": names("plan", 1),
        "plan_title": titles("plan", 1),
        "plan_viewport": plan_vp,
        "plan_scale": (geo.viewport_scale(plan_vp) if plan_vp else None) or DEFAULT_SCALE,
        "elevations": elevations,
        "three_ds": three_ds,
        "three_d_skipped": three_d_skipped,
        "schedule_name": names("schedule", 1),
        "schedule_title": titles("schedule", 1),
        "schedule_viewport": schedule_vp,
        "schedule_count": len([vp for vp in geo.viewports_of(template)
                               if (vp.get("vp_type") or "").lower() == "schedule"]),
        "plan_view_type": settings.get("plan_view_type"),
        "elevation_view_type": settings.get("elevation_view_type"),
        "three_d_view_type": settings.get("three_d_view_type"),
        "viewport_type": settings.get("viewport_type") or None,
        "schedule_base": settings.get("schedule_base"),
        "room_tag": settings.get("room_tag") or None,
        "independent_tag": settings.get("independent_tag") or None,
        # a line based detail family drawn along the bottom of every elevation, last of all (`rls_write._elevation_grids`)
        "elevation_grid": settings.get("elevation_grid") or None,
        "tags": _plan_tags(task),
        "untagged_items": len(((task.get("rls") or {}).get("tags") or {}).get("items_without_tags") or []),
        "elevation_tags": _elevation_tags(task),
        "room_tag_head": _room_tag_head(task),
        "plan_crop": plan_crop,
        # a person's choice when the task was made: elevations start at the level, not at the room's base offset
        "ignore_base_offset": bool((task.get("rls") or {}).get("ignore_base_offset")),
    }
    # where a person moved a viewport (the tasks page): the writer asks each item for `centre_mm`, as a set's does
    moves = _moves(task)
    at = lambda vp: moves.get((vp or {}).get("view_id"))  # noqa: E731
    plan["centre_mm"] = at(plan_vp)
    plan["schedule_centre_mm"] = at(schedule_vp)
    for e in elevations:
        e["centre_mm"] = at(e["viewport"])
    for v in three_ds:
        v["centre_mm"] = at(v["viewport"])
    # the detail number each viewport gets, in the order the writer makes them (`detail_numbers`)
    plan["detail_numbers"] = detail_numbers.assign(
        {"elevation": len(elevations), "plan": 1, "three_d": len(three_ds)}, settings)
    return plan, aborts


def name_clashes(named):
    """The views given one name, as words: `'RLS 012' (plan, 3D view, schedule)`. `named` is `[(what, name), ...]`;
    empty when every name is its own. Names are compared as Revit does, without case."""
    by_name = {}
    for what, name in named:
        by_name.setdefault(name.strip().lower(), []).append((what, name))
    out = []
    for key in sorted(by_name):
        views = by_name[key]
        if len(views) < 2:
            continue
        kinds, counts = [], {}
        for what, _name in views:
            if what not in counts:
                kinds.append(what)
            counts[what] = counts.get(what, 0) + 1
        out.append("'{}' ({})".format(views[0][1], ", ".join(
            "{} {}s".format(counts[k], k) if counts[k] > 1 else k for k in kinds)))
    return ", ".join(out)


def existing(task, facts, taken, numbers, names):
    """`(sheets, views, replace)`: the sheet numbers and view names this task cannot have, and what it deletes first.

    A number or name an earlier task of this list will take is never free. One the MODEL holds is free only to a task
    with `overwrite_rls`: its sheets of those numbers are replaced, with the views of those names that are on them or on
    no sheet. A view on another sheet, or the open view, is kept and stays a clash."""
    overwrite = bool(task.get("overwrite_rls"))
    sheets = [n for n in numbers if n in taken["sheets"] or (not overwrite and facts.sheet_exists(n))]
    in_model = facts.views_kept(names, numbers) if overwrite else facts.views_in_use(names)
    views = list(in_model) + [n for n in names if n.strip().lower() in taken["views"]]
    replace = None
    if overwrite:
        replace = {"sheets": [n for n in numbers if facts.sheet_exists(n)], "views": list(names)}
    return sorted(set(sheets)), sorted(set(views)), replace


def view_clash_text(task, names):
    """What an abort says of view names a task cannot have. With overwrite on, "already exists" alone would read as
    the overwrite not working."""
    kept = " on a sheet this task does not replace" if task.get("overwrite_rls") else ""
    return "a view named {} already exists{}".format(", ".join("'{}'".format(n) for n in names), kept)


def check(task, settings, facts, taken):
    """`(plan, aborts, warnings)` for one task. `taken` holds the sheet numbers and view names the
    tasks before this one will make, so two tasks of one list cannot collide with each other."""
    aborts, warnings = [], []
    label = (task.get("room") or {}).get("number") or task.get("id") or "?"
    if task.get("kind") == "create_rls_set":
        # a set of rooms has a planner of its own, with the same facts, findings and `taken`
        from room_m import rls_set_plan
        return rls_set_plan.check(task, settings, facts, taken)
    if task.get("kind") != CREATE_RLS:
        return None, [finding(UNKNOWN_KIND, "{}: this script makes room layout sheets, not {} tasks".format(label, task.get("kind")))], []
    missing = rls_settings.missing(settings)
    if missing:
        return None, [finding(SETTINGS_INCOMPLETE, "the RLS settings are incomplete: {}".format(", ".join(missing)))], []
    room = facts.find_room((task.get("room") or {}).get("number"), (task.get("room") or {}).get("room_id"))
    if room is None:
        return None, aborts + [finding(ROOM_MISSING, "{}: the room is no longer in the model".format(label))], []

    # The views belong to the phase the room does; the task names none.
    if facts.room_phase_name(room) is None:
        aborts.append(finding(PHASE_MISSING, "{}: the room has no phase".format(label)))

    plan, built = build(task, settings, facts.room_values(room))
    aborts.extend(built)
    plan["room"] = room
    if aborts:
        return plan, aborts, []

    if not facts.title_block_exists(plan["title_block"]):
        aborts.append(finding(NO_TITLE_BLOCK, "{}: the model has no title block '{}' (size {})".format(
            label, plan["title_block"], plan["size"].upper())))
    for kind, name, what in (
        ("plan", plan["plan_view_type"], "plan view type"),
        ("elevation", plan["elevation_view_type"], "elevation view type"),
    ):
        if not facts.view_type_exists(kind, name):
            aborts.append(finding(VIEW_TYPE_MISSING, "{}: the {} '{}' is not in the model".format(label, what, name)))
    if plan["viewport_type"] and not facts.view_type_exists("viewport", plan["viewport_type"]):
        aborts.append(finding(VIEW_TYPE_MISSING, "{}: the viewport type '{}' is not in the model".format(label, plan["viewport_type"])))
    if plan["three_ds"]:
        # only a sheet with a 3D view needs the type: the settings do not demand one of every project
        if not plan["three_d_view_type"]:
            aborts.append(finding(VIEW_TYPE_MISSING, "{}: the template has a 3D view and the settings choose no 3D view type".format(label)))
        elif not facts.view_type_exists("three_d", plan["three_d_view_type"]):
            aborts.append(finding(VIEW_TYPE_MISSING, "{}: the 3D view type '{}' is not in the model".format(label, plan["three_d_view_type"])))
    if not facts.schedule_exists(plan["schedule_base"]):
        aborts.append(finding(SCHEDULE_MISSING, "{}: the base schedule '{}' is not in the model".format(label, plan["schedule_base"])))
    elif not facts.schedule_filters_on_room_number(plan["schedule_base"]):
        # the writer sets the FIRST filter to the room number: on any other filter it would list the wrong items
        aborts.append(finding(SCHEDULE_NOT_ROOM_FILTERED, "{}: the base schedule '{}' does not have the room number as its first filter".format(
            label, plan["schedule_base"])))

    number = plan["number"]
    named = ([("plan", plan["plan_name"]), ("schedule", plan["schedule_name"])]
             + [("elevation", e["name"]) for e in plan["elevations"]] + [("3D view", v["name"]) for v in plan["three_ds"]])
    names = [n for _what, n in named]
    sheet_clash, view_clash, plan["replace"] = existing(task, facts, taken, [number], names)
    if sheet_clash:
        aborts.append(finding(SHEET_EXISTS, "{}: sheet {} already exists".format(label, number)))
    if view_clash:
        aborts.append(finding(VIEW_EXISTS, "{}: {}".format(label, view_clash_text(task, view_clash))))
    # the view name logic of two kinds, or one without {Seq_Counter}, can give two views of this sheet one name
    clashes = name_clashes(named)
    if clashes:
        aborts.append(finding(VIEW_EXISTS, "{}: the view name logic gives more than one view the name {}. "
                                           "Change the view name logic of those kinds in the RLS settings".format(label, clashes)))

    if plan["room_tag"] is None or not facts.tag_type_exists("room", plan["room_tag"]):
        warnings.append(finding(NO_ROOM_TAG, "{}: no room tag is defined (or it is not in the model): the room is not tagged".format(label)))
    if plan["independent_tag"] is None or not facts.tag_type_exists("independent", plan["independent_tag"]):
        warnings.append(finding(NO_INDEPENDENT_TAG, "{}: no independent tag is defined (or it is not in the model): no item is tagged".format(label)))
    if plan["elevation_grid"] and plan["elevations"] and not facts.line_detail_exists(plan["elevation_grid"]):
        warnings.append(finding(NO_ELEVATION_GRID, "{}: the model has no line based detail family '{}': the elevations get no 2D grid".format(
            label, plan["elevation_grid"])))
    for n in plan["three_d_skipped"]:
        warnings.append(finding(THREE_D_NO_DIRECTION, "{}: the template's 3D view {} has no direction to copy: no 3D view is made for it".format(label, n)))
    for f in task.get("findings") or []:
        if f.get("kind") == "elevation_not_placed":
            warnings.append(finding(ELEVATION_NOT_PLACED, "{}: {}".format(label, f.get("message"))))

    if not aborts:
        taken["sheets"].add(number)
        taken["views"].update(n.strip().lower() for n in names)
    return plan, aborts, warnings


def plan_tasks(tasks, settings, facts):
    """Check every task. Returns the verdicts in the order given, in the shape `room_m.task_plan`
    and `room_m.apply_run` use: `{"task", "aborts", "warnings", "plan"}`."""
    taken = {"sheets": set(), "views": set()}
    verdicts = []
    for task in tasks:
        plan, aborts, warnings = check(task, settings, facts, taken)
        verdicts.append({"task": task, "aborts": aborts, "warnings": warnings, "plan": plan})
    return verdicts
