#!/usr/bin/env python
"""
Which Revit call puts a line based family on a level, or on a floor's face, along a given line?

    Revit    ->  open House A (the family `FAMILY_NAME` must still be loaded; the room may be empty)
    pyRevit  ->  run this script
    outputs  ->  room-line-placement-probe.json (see default_out_dir)

A populate task (2026-12-07) placed 15 of 16 items in WC 01.11 and refused the line based one on the level's plane:
`NewFamilyInstance(level.GetPlaneReference(), line, symbol)` raised "Family cannot be placed on this line as it does not
coincide with the input face", although the same plane reference takes a point item. This tries each candidate call with
the task's own line, in a transaction that is ROLLED BACK, and records what each makes: the error, or the new instance's
line, work plane, host and offset. **It decides nothing.**

IronPython 2.7 and CPython 3, ASCII only.
"""

import io
import json
import os

FEET_TO_MM = 304.8
FAMILY_NAME = "Family1"
LEVEL_NAME = "LEVEL 01"
# the task's line, mm, in the model's own frame
START_MM = (8962.495, 8624.614)
END_MM = (9101.109, 8486.000)
PARAMETERS = ["Work Plane", "Host", "Level", "Elevation from Level", "Offset from Host", "Length"]


def default_out_dir():
    named = os.environ.get("ROOMMATE_PROBE_DIR")
    return named or os.path.join(os.path.expanduser("~"), "Documents", "RoomMate-probe")


def safe(read, default=None):
    try:
        return read()
    except Exception:
        return default


def point_mm(xyz):
    return [xyz.X * FEET_TO_MM, xyz.Y * FEET_TO_MM, xyz.Z * FEET_TO_MM]


def line_at(z):
    from Autodesk.Revit.DB import Line, XYZ

    return Line.CreateBound(XYZ(START_MM[0] / FEET_TO_MM, START_MM[1] / FEET_TO_MM, z),
                            XYZ(END_MM[0] / FEET_TO_MM, END_MM[1] / FEET_TO_MM, z))


def read_instance(instance):
    curve = safe(lambda: instance.Location.Curve)
    parameters = {}
    for name in PARAMETERS:
        parameter = instance.LookupParameter(name)
        if parameter is not None:
            parameters[name] = safe(parameter.AsValueString) or safe(parameter.AsString)
    return {
        "start_mm": None if curve is None else point_mm(curve.GetEndPoint(0)),
        "end_mm": None if curve is None else point_mm(curve.GetEndPoint(1)),
        "host_category": safe(lambda: str(instance.Host.Category.Name)),
        "parameters": parameters,
    }


def floor_top_face(doc):
    """The highest floor top face under the line's middle, as `(reference, z)`, else None."""
    from Autodesk.Revit.DB import FilteredElementCollector, Floor, HostObjectUtils, XYZ

    middle = XYZ((START_MM[0] + END_MM[0]) / 2.0 / FEET_TO_MM, (START_MM[1] + END_MM[1]) / 2.0 / FEET_TO_MM, 0.0)
    best = None
    for floor in FilteredElementCollector(doc).OfClass(Floor):
        for reference in safe(lambda: list(HostObjectUtils.GetTopFaces(floor)), []):
            face = safe(lambda: floor.GetGeometryObjectFromReference(reference))
            z = safe(lambda: face.Origin.Z)
            if z is None:
                continue
            hit = safe(lambda: face.Project(XYZ(middle.X, middle.Y, z)))
            if hit is None or hit.Distance > 0.01:
                continue
            if abs(z - level_of(doc).ProjectElevation) < 1.0 and (best is None or z > best[1]):
                best = (reference, z)
    return best


def level_of(doc):
    from Autodesk.Revit.DB import FilteredElementCollector, Level

    return [l for l in FilteredElementCollector(doc).OfClass(Level) if l.Name == LEVEL_NAME][0]


def symbol_of(doc):
    from Autodesk.Revit.DB import FamilySymbol, FilteredElementCollector

    found = [s for s in FilteredElementCollector(doc).OfClass(FamilySymbol) if s.Family.Name == FAMILY_NAME]
    if not found:
        raise ValueError("the model has no family named " + FAMILY_NAME)
    return found[0]


# -- the candidates --------------------------------------------------------------------------


def on_level_plane_reference(doc, symbol, level, facts):
    """What the plug-in does now."""
    return doc.Create.NewFamilyInstance(level.GetPlaneReference(), line_at(level.ProjectElevation), symbol)


def on_sketch_plane(doc, symbol, level, facts):
    """A sketch plane made on the level, the line at THAT plane's own height."""
    from Autodesk.Revit.DB import SketchPlane

    sketch = SketchPlane.Create(doc, level.Id)
    plane = sketch.GetPlane()
    facts["plane_origin_mm"] = point_mm(plane.Origin)
    return doc.Create.NewFamilyInstance(sketch.GetPlaneReference(), line_at(plane.Origin.Z), symbol)


def by_curve_and_level(doc, symbol, level, facts):
    """The curve and level overload, with no reference at all."""
    from Autodesk.Revit.DB.Structure import StructuralType

    return doc.Create.NewFamilyInstance(line_at(level.ProjectElevation), symbol, level, StructuralType.NonStructural)


def on_floor_face(doc, symbol, level, facts):
    """The top of a floor near the level's height, under the line's middle."""
    found = floor_top_face(doc)
    if found is None:
        raise ValueError("no floor top face found under the line")
    facts["face_z_mm"] = found[1] * FEET_TO_MM
    return doc.Create.NewFamilyInstance(found[0], line_at(found[1]), symbol)


WAYS = [on_level_plane_reference, on_sketch_plane, by_curve_and_level, on_floor_face]


def trials(doc):
    from Autodesk.Revit.DB import SubTransaction, Transaction

    symbol = symbol_of(doc)
    level = level_of(doc)
    rows = []
    transaction = Transaction(doc, "RoomMate probe: line placement (rolled back)")
    transaction.Start()
    try:
        if not symbol.IsActive:
            symbol.Activate()
            doc.Regenerate()
        for way in WAYS:
            row = {"way": way.__name__}
            sub = SubTransaction(doc)
            sub.Start()
            try:
                instance = way(doc, symbol, level, row)
                doc.Regenerate()
                row["made"] = read_instance(instance)
            except Exception as e:
                row["error"] = str(e)
            finally:
                sub.RollBack()
            rows.append(row)
    finally:
        transaction.RollBack()
    return {
        "level_project_elevation_mm": level.ProjectElevation * FEET_TO_MM,
        "level_elevation_mm": level.Elevation * FEET_TO_MM,
        "placement_type": str(symbol.Family.FamilyPlacementType),
        "trials": rows,
    }


def run(doc, out_dir=None):
    """Every candidate, written to `room-line-placement-probe.json`. Returns the path."""
    out_dir = out_dir or default_out_dir()
    if not os.path.isdir(out_dir):
        os.makedirs(out_dir)
    path = os.path.join(out_dir, "room-line-placement-probe.json")
    text = json.dumps(trials(doc), indent=2, sort_keys=True)
    if not isinstance(text, bytes):
        text = text.encode("utf-8")
    with io.open(path, "wb") as handle:
        handle.write(text + b"\n")
    for line in text.decode("utf-8").splitlines():
        print(line)
    return path


print("wrote {}".format(run(doc)))
