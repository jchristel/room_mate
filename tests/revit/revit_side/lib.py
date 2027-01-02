# What the tests do inside Revit. Sent after a head that sets sys.path, ROOMMATE_SERVER and PROJECT; IronPython 3.
# Every function returns plain data. Transactions go through `txn`, which always closes: a script that dies inside
# one leaves the live session unable to start another.
from contextlib import contextmanager

import revit_script_util
from System import Int64
from Autodesk.Revit.DB import (
    BuiltInCategory, BuiltInParameter, ElementId, ElementMulticategoryFilter, ElementTransformUtils, ElevationMarker,
    FamilyInstance, FilteredElementCollector, HostObjectUtils, IndependentTag, Line, ScheduleFieldType, ScheduleFilter,
    ScheduleFilterType, ShellLayerType, SpatialElementBoundaryOptions, Transaction, View, ViewSchedule, ViewSheet,
    Viewport, Wall, XYZ)

doc = revit_script_util.GetScriptDocument()
FT = 304.8
PHASE = "New Construction"
TEST_PREFIX = "T1"
SCHEDULE_BASE = "RLS TEST BASE"


def say(line):
    print(line)


def _run(name, arguments, mark):
    try:
        answer = {"value": globals()[name](**json.loads(arguments))}
    except Exception as e:
        traceback.print_exc()
        answer = {"error": "{}: {}".format(type(e).__name__, e)}
    print(mark + json.dumps(answer))


@contextmanager
def txn(name):
    t = Transaction(doc, name)
    t.Start()
    try:
        yield
        t.Commit()
    except BaseException:
        t.RollBack()
        raise


def _phase():
    return [p for p in doc.Phases if p.Name == PHASE][0]


def _rooms():
    found = FilteredElementCollector(doc).OfCategory(BuiltInCategory.OST_Rooms).WhereElementIsNotElementType()
    return [r for r in found if r.Area > 0]


def _room(number):
    found = [r for r in _rooms() if r.Number == number]
    if len(found) != 1:
        raise ValueError("{} placed rooms numbered {}".format(len(found), number))
    return found[0]


def _id(value):
    return ElementId(Int64(int(value)))


def _mm(p):
    return [round(p.X * FT, 1), round(p.Y * FT, 1), round(p.Z * FT, 1)]


def versions():
    import duHast
    import room_m

    return {"model": doc.Title, "revit": doc.Application.VersionNumber, "add_in": os.path.dirname(room_m.__file__),
            "duhast": os.path.dirname(duHast.__file__)}


def room_id(number):
    return str(_room(number).Id.Value)


# -- the add-in's own runs --------------------------------------------------------------------------------------

def _result(outcome, lines):
    return {"ok": bool(outcome.status), "said": lines[-60:]}


def export(entities, levels=None):
    from room_m.unattended import export_unattended

    said = []
    extra = {"levels": levels} if levels else {}
    return _result(export_unattended(doc, PROJECT, entities=entities, phase_name=PHASE, say=said.append, **extra), said)


def push_sheets(numbers=None):
    from room_m.unattended import sheets_unattended

    said = []
    return _result(sheets_unattended(doc, PROJECT, sheets=numbers, say=said.append), said)


def push_blueprint(number, sheets, name):
    from room_m.unattended import blueprints_unattended

    said = []
    spec = [{"room": str(_room(number).Id.Value), "sheets": sheets, "name": name}]
    return _result(blueprints_unattended(doc, PROJECT, PHASE, spec, say=said.append), said)


def run_tasks(fail_step=None):
    """Every queued task, warnings accepted. `fail_step` names a method of the sheet writer made to raise."""
    from room_m.room_mate import tasks_unattended

    if fail_step:
        import room_m.rls_write as writer

        def boom(self, *a, **k):
            raise RuntimeError("forced failure")

        setattr(writer.RlsWriter, fail_step, boom)
    said = []
    return _result(tasks_unattended(doc, PROJECT, proceed_with_warnings=True, say=said.append), said)


# -- room layout sheets -----------------------------------------------------------------------------------------

def sheet_settings(values, schedule_room):
    from room_m import project_settings, rls_settings

    if not [s for s in FilteredElementCollector(doc).OfClass(ViewSchedule) if s.Name == SCHEDULE_BASE]:
        with txn("base schedule"):
            schedule = ViewSchedule.CreateSchedule(doc, ElementId(BuiltInCategory.OST_Furniture))
            schedule.Name = SCHEDULE_BASE
            definition = schedule.Definition
            wanted = {}
            for f in definition.GetSchedulableFields():
                if f.FieldType == ScheduleFieldType.Room and f.ParameterId.Value == int(BuiltInParameter.ROOM_NUMBER):
                    wanted["room"] = f
                elif (f.FieldType == ScheduleFieldType.Instance
                        and f.ParameterId.Value == int(BuiltInParameter.ELEM_FAMILY_AND_TYPE_PARAM)):
                    wanted["type"] = f
                elif f.FieldType == ScheduleFieldType.Count:
                    wanted["count"] = f
            room_field = definition.AddField(wanted["room"])
            for key in ("type", "count"):
                if key in wanted:
                    definition.AddField(wanted[key])
            definition.AddFilter(ScheduleFilter(room_field.FieldId, ScheduleFilterType.Equal, schedule_room))
    settings = dict(values, schedule_base=SCHEDULE_BASE)
    written, why = project_settings.write_section(doc, "rls", settings)
    return {"written": bool(written), "why": why, "missing": rls_settings.missing(settings),
            "problems": [list(x) for x in rls_settings.validate(settings, rls_settings.collect_options(doc))]}


def _test_sheets():
    return [s for s in FilteredElementCollector(doc).OfClass(ViewSheet) if s.SheetNumber.startswith(TEST_PREFIX + "-")]


def _test_views():
    return [v for v in FilteredElementCollector(doc).OfClass(View)
            if not v.IsTemplate and not isinstance(v, ViewSheet) and v.Name.startswith(TEST_PREFIX + " ")]


def sheet_state():
    sheets = {}
    for sheet in _test_sheets():
        views = sheet.GetAllPlacedViews()
        tags = sum(len(list(FilteredElementCollector(doc, v).OfClass(IndependentTag))) for v in views)
        sheets[sheet.SheetNumber] = {"id": str(sheet.Id.Value), "tags": tags, "views": len(list(views))}
    return {"sheets": sheets, "views": len(_test_views()),
            "markers": len(list(FilteredElementCollector(doc).OfClass(ElevationMarker))),
            "all_views": len(list(FilteredElementCollector(doc).OfClass(View)))}


def remove_test_sheets(keep_views=False):
    with txn("remove test sheets"):
        markers = list(FilteredElementCollector(doc).OfClass(ElevationMarker))
        for sheet_id in [s.Id for s in _test_sheets()]:
            doc.Delete(sheet_id)
        for other_id in [s.Id for s in FilteredElementCollector(doc).OfClass(ViewSheet) if s.SheetNumber == "ZZ-1"]:
            doc.Delete(other_id)
        if not keep_views:
            for view_id in [v.Id for v in _test_views()]:
                if doc.GetElement(view_id) is not None:
                    doc.Delete(view_id)
            for marker in markers:
                if marker.IsValidObject and marker.CurrentViewCount == 0:
                    doc.Delete(marker.Id)
    return True


def move_view_to_other_sheet(name):
    view = [v for v in _test_views() if v.Name == name][0]
    with txn("move view"):
        for port in list(FilteredElementCollector(doc).OfClass(Viewport)):
            if port.ViewId == view.Id:
                doc.Delete(port.Id)
        other = ViewSheet.Create(doc, ElementId.InvalidElementId)
        other.SheetNumber = "ZZ-1"
        Viewport.Create(doc, other.Id, view.Id, XYZ(0, 0, 0))
    return True


# -- items in a room --------------------------------------------------------------------------------------------

def _in_room(number):
    from duHast.Revit.Family.Export.to_data_item import DEFAULT_ITEM_CATEGORIES
    from room_m.utils.items import instances_by_room, items_in_phase

    allowed = set(int(i) for i in items_in_phase(doc, PHASE, DEFAULT_ITEM_CATEGORIES))
    by_room = instances_by_room(doc, _phase(), DEFAULT_ITEM_CATEGORIES, allowed)
    return [i for i in by_room.get(str(_room(number).Id.Value), []) if i.SuperComponent is None]


def _describe(instance):
    location = instance.Location
    transform = instance.GetTotalTransform()
    curve = getattr(location, "Curve", None)
    ends = [_mm(curve.GetEndPoint(0)), _mm(curve.GetEndPoint(1))] if curve is not None else [_mm(location.Point)]
    return {"id": str(instance.Id.Value), "family": instance.Symbol.Family.Name, "type": instance.Name,
            "at": ends, "x": [round(transform.BasisX.X, 2), round(transform.BasisX.Y, 2), round(transform.BasisX.Z, 2)],
            "flipped": bool(instance.FacingFlipped), "line": curve is not None,
            "host": str(instance.Host.Id.Value) if instance.Host is not None else None}


def room_items(number):
    return [_describe(i) for i in _in_room(number)]


def move_item(element_id, mm):
    """Along its own line for a line based instance, else along the model's X."""
    instance = doc.GetElement(_id(element_id))
    curve = getattr(instance.Location, "Curve", None)
    direction = curve.Direction if curve is not None else XYZ(1, 0, 0)
    with txn("move item"):
        ElementTransformUtils.MoveElement(doc, instance.Id, direction * (mm / FT))
    return _describe(instance)


def delete_item(element_id):
    with txn("delete item"):
        doc.Delete(_id(element_id))
    return True


def flip_item(element_id):
    instance = doc.GetElement(_id(element_id))
    if not instance.CanFlipFacing:
        raise ValueError("cannot be flipped")
    with txn("flip item"):
        instance.flipFacing()
    return _describe(instance)


# -- line based items on faces ----------------------------------------------------------------------------------

def _line_symbol(family, code_parameter, code):
    types = FilteredElementCollector(doc).OfCategory(BuiltInCategory.OST_GenericModel).WhereElementIsElementType()
    for s in list(types):
        if getattr(s, "Family", None) is not None and s.Family.Name == family:
            with txn("code the line type"):
                s.Activate()
                s.LookupParameter(code_parameter).Set(code)
            return s
    raise ValueError("no family {}".format(family))


def remove_family_instances(family):
    found = [f.Id for f in FilteredElementCollector(doc).OfClass(FamilyInstance) if f.Symbol.Family.Name == family]
    with txn("remove " + family):
        for element_id in found:
            doc.Delete(element_id)
    return len(found)


def wall_lines(number, family, code_parameter, code, count):
    """A level 500 mm line on the room side of `count` of the room's walls, at 900 mm and 200 mm higher for each."""
    symbol = _line_symbol(family, code_parameter, code)
    room = _room(number)
    base = doc.GetElement(room.LevelId).ProjectElevation
    made, used = [], set()
    with txn("wall lines"):
        for loop in room.GetBoundarySegments(SpatialElementBoundaryOptions()):
            for segment in loop:
                wall, curve = doc.GetElement(segment.ElementId), segment.GetCurve()
                if not isinstance(wall, Wall) or curve.Length * FT < 700 or len(made) >= count or wall.Id.Value in used:
                    continue
                along = (curve.GetEndPoint(1) - curve.GetEndPoint(0)).Normalize()
                middle = curve.Evaluate(0.5, True)
                at = XYZ(middle.X, middle.Y, base + (900 + 200 * len(made)) / FT)
                for layer in (ShellLayerType.Interior, ShellLayerType.Exterior):
                    for reference in HostObjectUtils.GetSideFaces(wall, layer):
                        hit = wall.GetGeometryObjectFromReference(reference).Project(at)
                        if hit is None or hit.Distance * FT > 20 or wall.Id.Value in used:
                            continue
                        p = hit.XYZPoint
                        line = Line.CreateBound(p - along * (250 / FT), p + along * (250 / FT))
                        made.append(str(doc.Create.NewFamilyInstance(reference, line, symbol).Id.Value))
                        used.add(wall.Id.Value)
    return made


def horizontal_lines(number, family, code_parameter, code):
    """A 600 mm line on the floor under the room's middle and one on the ceiling over it."""
    from Autodesk.Revit.DB import Ceiling, Floor

    symbol = _line_symbol(family, code_parameter, code)
    room = _room(number)
    box = room.get_BoundingBox(None)
    centre = room.Location.Point
    made = {}
    with txn("floor and ceiling lines"):
        for name, cls, faces in (("floor", Floor, HostObjectUtils.GetTopFaces),
                                 ("ceiling", Ceiling, HostObjectUtils.GetBottomFaces)):
            for host in list(FilteredElementCollector(doc).OfClass(cls)):
                bounds = host.get_BoundingBox(None)
                if name in made or bounds is None:
                    continue
                z = bounds.Max.Z if cls is Floor else bounds.Min.Z
                if not box.Min.Z - 200 / FT < z < box.Max.Z + 500 / FT:
                    continue
                for reference in faces(host):
                    hit = host.GetGeometryObjectFromReference(reference).Project(XYZ(centre.X, centre.Y, z))
                    if hit is None or hit.Distance * FT > 20:
                        continue
                    p = hit.XYZPoint
                    line = Line.CreateBound(p - XYZ(0, 300 / FT, 0), p + XYZ(0, 300 / FT, 0))
                    made[name] = str(doc.Create.NewFamilyInstance(reference, line, symbol).Id.Value)
                    break
    return made


def move_guard(number):
    """What the update planner says of each wall line of the room asked to go along its wall, onto another and off it.
    Plans only: nothing moves."""
    from room_m import apply_update
    from room_m.apply_facts import RevitFacts

    live = RevitFacts(doc).live_items(_room(number), PHASE)
    walls = sorted((i for i, n in live.items() if n.get("line") and n.get("normal")
                    and abs(n["normal"][0]) + abs(n["normal"][1]) > 0.5), key=int)
    out = []
    for index, element_id in enumerate(walls):
        now = live[element_id]
        (ax, ay), (bx, by) = now["line"]
        k = 150.0 / max(1.0, ((bx - ax) ** 2 + (by - ay) ** 2) ** 0.5)
        nx, ny = now["normal"]
        targets = (("along", ((ax + (bx - ax) * k, ay + (by - ay) * k), (bx + (bx - ax) * k, by + (by - ay) * k))),
                   ("other", live[walls[(index + 1) % len(walls)]]["line"]),
                   ("off", ((ax + nx * 500, ay + ny * 500), (bx + nx * 500, by + ny * 500))))
        answers = {}
        for name, ends in targets:
            line = {"start_x_mm": ends[0][0], "start_y_mm": ends[0][1], "end_x_mm": ends[1][0], "end_y_mm": ends[1][1]}
            item = {"action": "move", "element_id": element_id, "unique_id": now["unique_id"], "family_name": "t",
                    "type_name": "t", "x_mm": 0, "y_mm": 0, "seen_x_mm": now["x_mm"], "seen_y_mm": now["y_mm"],
                    "line": line}
            steps, _notes = apply_update.plan({"update_mode": "items", "items": [item]}, live)
            answers[name] = bool(steps)
        out.append(answers)
    return out


# -- a model with no sheets of its own --------------------------------------------------------------------------

def make_sheets(numbers, level):
    """A sheet `BP-<room number>` for each room that has none, holding a plan of the room, so it can be captured."""
    from Autodesk.Revit.DB import Level, ViewFamily, ViewFamilyType, ViewPlan

    title = list(FilteredElementCollector(doc).OfCategory(BuiltInCategory.OST_TitleBlocks).WhereElementIsElementType())
    family_type = [v for v in FilteredElementCollector(doc).OfClass(ViewFamilyType)
                   if v.ViewFamily == ViewFamily.FloorPlan][0]
    on = [l for l in FilteredElementCollector(doc).OfClass(Level) if l.Name == level][0]
    have = set(s.SheetNumber for s in FilteredElementCollector(doc).OfClass(ViewSheet))
    with txn("test sheets"):
        for number in numbers:
            if "BP-" + number in have:
                continue
            bounds = _room(number).get_BoundingBox(None)
            view = ViewPlan.Create(doc, family_type.Id, on.Id)
            view.Name = "BP " + number
            view.Scale = 50
            box = view.CropBox
            box.Min = XYZ(bounds.Min.X - 1.0, bounds.Min.Y - 1.0, box.Min.Z)
            box.Max = XYZ(bounds.Max.X + 1.0, bounds.Max.Y + 1.0, box.Max.Z)
            view.CropBox = box
            view.CropBoxActive = True
            sheet = ViewSheet.Create(doc, title[0].Id if title else ElementId.InvalidElementId)
            sheet.SheetNumber = "BP-" + number
            sheet.Name = number
            Viewport.Create(doc, sheet.Id, view.Id, XYZ(1.0, 0.7, 0))
    return True


# -- hand edits that the audit and a new revision must see ------------------------------------------------------

def copy_item(element_id, mm):
    with txn("copy item"):
        made = ElementTransformUtils.CopyElement(doc, _id(element_id), XYZ(mm / FT, 0, 0))
    return _describe(doc.GetElement(list(made)[0]))


def _point_items(number):
    found = [i for i in _in_room(number) if getattr(i.Location, "Point", None) is not None]
    return sorted(found, key=lambda i: (i.Symbol.Family.Name, i.Location.Point.X, i.Location.Point.Y))


def _attempt(candidates, used, name, change):
    """The first element not yet used that takes the change; some families refuse a move or a turn."""
    for instance in candidates:
        if not instance.IsValidObject:  # an earlier change deleted it
            continue
        element_id = instance.Id.Value  # read first: the change may delete the element
        if element_id in used:
            continue
        try:
            with txn(name):
                result = change(instance)
        except Exception:
            continue
        used.add(element_id)
        return result
    raise ValueError("no item of the room could be {}".format(name))


def edit_room(number):
    """One item each moved, turned, retyped, copied (added) and deleted."""
    items = _point_items(number)
    used, made = set(), {}

    def moved(i):
        ElementTransformUtils.MoveElement(doc, i.Id, XYZ(300 / FT, 0, 0))
        return str(i.Id.Value)

    def turned(i):
        before = i.FacingOrientation
        at = i.Location.Point
        ElementTransformUtils.RotateElement(doc, i.Id, Line.CreateBound(at, at + XYZ(0, 0, 1)), 1.5707963267948966)
        doc.Regenerate()
        if abs(before.DotProduct(i.FacingOrientation)) > 0.5:
            raise ValueError("did not turn")
        return str(i.Id.Value)

    def retyped(i):
        others = [s for s in i.Symbol.Family.GetFamilySymbolIds() if s != i.Symbol.Id]
        if not others:
            raise ValueError("one type only")
        i.ChangeTypeId(others[0])
        return str(i.Id.Value)

    def added(i):
        return str(list(ElementTransformUtils.CopyElement(doc, i.Id, XYZ(0, 400 / FT, 0)))[0].Value)

    def removed(i):
        element_id = str(i.Id.Value)
        doc.Delete(i.Id)
        return element_id

    made["retyped"] = _attempt(items, used, "retyped", retyped)
    made["turned"] = _attempt(items, used, "turned", turned)
    made["moved"] = _attempt(items, used, "moved", moved)
    made["added"] = _attempt(items, used, "added", added)
    made["removed"] = _attempt(items, used, "removed", removed)
    return made


# -- counts -----------------------------------------------------------------------------------------------------

def room_levels():
    names = {}
    for r in _rooms():
        name = doc.GetElement(r.LevelId).Name
        names[name] = names.get(name, 0) + 1
    return names


def count_windows(level):
    found = FilteredElementCollector(doc).OfCategory(BuiltInCategory.OST_Windows).WhereElementIsNotElementType()
    phase = _phase()
    total = 0
    for w in found:
        if not isinstance(w, FamilyInstance) or w.SuperComponent is not None:
            continue
        on = doc.GetElement(w.LevelId)
        status = w.GetPhaseStatus(phase.Id).ToString()
        if on is not None and on.Name == level and status in ("New", "Existing"):
            total += 1
    return total
