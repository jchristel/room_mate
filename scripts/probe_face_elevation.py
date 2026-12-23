#!/usr/bin/env python
"""
Which way of putting a face based family on a ceiling leaves `Elevation from Level` right?

    Revit    ->  open House A with at least one `TYPE_NAME` placed BY HAND on a ceiling (any room)
    pyRevit  ->  run this script
    outputs  ->  room-face-elevation-probe.json (see default_out_dir)

A copy placed by `NewFamilyInstance(face reference, point, direction, symbol)` (what duHast and the plug-in do) stands at
the ceiling's height and reads `Elevation from Level` 0.0, where one placed by hand reads 2700 (2026-12-07). This records
every instance already placed, then tries each other way at the same point, in a transaction that is ROLLED BACK.
**It decides nothing.**

IronPython 2.7 and CPython 3, ASCII only.
"""

import io
import json
import os

FEET_TO_MM = 304.8
TYPE_NAME = "3-SLOT LINEAR - 150W x 900L - GRILLE ONLY"
LEVEL_NAME = "LEVEL 01"
# where the task put it, mm in the model's own frame, and the ceiling's height above the level
AT_MM = (9155.308, 7320.000)
HEIGHT_MM = 2700.0
PARAMETERS = ["Elevation from Level", "Offset from Host", "Schedule Level", "Level", "Host", "Work Plane"]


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


def type_name_of(element):
    from Autodesk.Revit.DB import Element

    return safe(lambda: Element.Name.GetValue(element))


def read_instance(instance):
    parameters = {}
    for name in PARAMETERS:
        p = instance.LookupParameter(name)
        if p is not None:
            parameters[name] = {"value": safe(p.AsValueString) or safe(p.AsString), "read_only": safe(lambda: p.IsReadOnly)}
    return {
        "id": str(instance.Id),
        "point_mm": safe(lambda: point_mm(instance.Location.Point)),
        "host_category": safe(lambda: str(instance.Host.Category.Name)),
        "has_host_face": safe(lambda: instance.HostFace is not None),
        "level_id": str(instance.LevelId),
        "x_axis": safe(lambda: [instance.GetTransform().BasisX.X, instance.GetTransform().BasisX.Y]),
        "z_axis_z": safe(lambda: instance.GetTransform().BasisZ.Z),
        "work_plane_flipped": safe(lambda: instance.IsWorkPlaneFlipped),
        "parameters": parameters,
    }


def level_of(doc):
    from Autodesk.Revit.DB import FilteredElementCollector, Level

    return [l for l in FilteredElementCollector(doc).OfClass(Level) if l.Name == LEVEL_NAME][0]


def symbol_of(doc):
    from Autodesk.Revit.DB import FamilySymbol, FilteredElementCollector

    found = [s for s in FilteredElementCollector(doc).OfClass(FamilySymbol) if type_name_of(s) == TYPE_NAME]
    if not found:
        raise ValueError("the model has no type named " + TYPE_NAME)
    return found[0]


def instances_of(doc, symbol):
    from Autodesk.Revit.DB import FamilyInstance, FilteredElementCollector

    return [i for i in FilteredElementCollector(doc).OfClass(FamilyInstance) if str(i.Symbol.Id) == str(symbol.Id)]


def target(doc):
    from Autodesk.Revit.DB import XYZ

    z = level_of(doc).ProjectElevation + HEIGHT_MM / FEET_TO_MM
    return XYZ(AT_MM[0] / FEET_TO_MM, AT_MM[1] / FEET_TO_MM, z)


def ceiling_face(doc):
    """The underside of the ceiling at the height over the point: `(ceiling, reference, face)`."""
    from Autodesk.Revit.DB import Ceiling, FilteredElementCollector, HostObjectUtils

    at = target(doc)
    for ceiling in FilteredElementCollector(doc).OfClass(Ceiling):
        for reference in safe(lambda: list(HostObjectUtils.GetBottomFaces(ceiling)), []):
            face = safe(lambda: ceiling.GetGeometryObjectFromReference(reference))
            hit = safe(lambda: face.Project(at))
            if hit is not None and hit.Distance < 0.01:
                return ceiling, reference, face
    raise ValueError("no ceiling at the height over the point")


def east():
    from Autodesk.Revit.DB import XYZ

    return XYZ(1.0, 0.0, 0.0)


def non_structural():
    from Autodesk.Revit.DB.Structure import StructuralType

    return StructuralType.NonStructural


# -- the ways --------------------------------------------------------------------------------


def by_reference(doc, symbol):
    """What the plug-in does now."""
    return doc.Create.NewFamilyInstance(ceiling_face(doc)[1], target(doc), east(), symbol)


def by_reference_point_on_the_level(doc, symbol):
    """The same call with the point given at the LEVEL's height, not the face's."""
    from Autodesk.Revit.DB import XYZ

    at = target(doc)
    return doc.Create.NewFamilyInstance(
        ceiling_face(doc)[1], XYZ(at.X, at.Y, level_of(doc).ProjectElevation), east(), symbol)


def by_face_object(doc, symbol):
    return doc.Create.NewFamilyInstance(ceiling_face(doc)[2], target(doc), east(), symbol)


def by_host_element(doc, symbol):
    return doc.Create.NewFamilyInstance(target(doc), symbol, ceiling_face(doc)[0], non_structural())


def by_host_element_and_level(doc, symbol):
    return doc.Create.NewFamilyInstance(target(doc), symbol, ceiling_face(doc)[0], level_of(doc), non_structural())


def by_host_element_and_direction(doc, symbol):
    return doc.Create.NewFamilyInstance(target(doc), symbol, east(), ceiling_face(doc)[0], non_structural())


def by_copying_one(doc, symbol):
    """A copy of an instance already on a ceiling, moved to the point."""
    from Autodesk.Revit.DB import ElementTransformUtils

    for source in instances_of(doc, symbol):
        if safe(lambda: str(source.Host.Category.Name)) == "Ceilings":
            move = target(doc) - source.Location.Point
            ids = ElementTransformUtils.CopyElement(doc, source.Id, move)
            return doc.GetElement(list(ids)[0])
    raise ValueError("no instance on a ceiling to copy")


def reference_then_set_elevation(doc, symbol):
    """Place as now, then write the height into the parameter, where Revit allows it."""
    instance = by_reference(doc, symbol)
    doc.Regenerate()
    parameter = instance.LookupParameter("Elevation from Level")
    parameter.Set(HEIGHT_MM / FEET_TO_MM)
    return instance


def reference_then_nudge(doc, symbol):
    """Place as now, then move it 10 mm and back, in case a move works the value out."""
    from Autodesk.Revit.DB import ElementTransformUtils, XYZ

    instance = by_reference(doc, symbol)
    doc.Regenerate()
    step = XYZ(10.0 / FEET_TO_MM, 0.0, 0.0)
    ElementTransformUtils.MoveElement(doc, instance.Id, step)
    doc.Regenerate()
    ElementTransformUtils.MoveElement(doc, instance.Id, step.Negate())
    return instance


def reference_then_set_schedule_level(doc, symbol):
    """Place as now, then give it the level. The first run's one difference between a hand placed instance and every one
    made here: by hand it has `Schedule Level` and `Level` filled, ours have neither, and `Schedule Level` is writable."""
    from Autodesk.Revit.DB import BuiltInParameter

    instance = by_reference(doc, symbol)
    doc.Regenerate()
    parameter = instance.get_Parameter(BuiltInParameter.INSTANCE_SCHEDULE_ONLY_LEVEL_PARAM)
    if parameter is None:
        parameter = instance.LookupParameter("Schedule Level")
    parameter.Set(level_of(doc).Id)
    return instance


WAYS = [reference_then_set_schedule_level, by_reference, by_reference_point_on_the_level, by_face_object, by_host_element, by_host_element_and_level,
        by_host_element_and_direction, by_copying_one, reference_then_set_elevation, reference_then_nudge]


def trials(doc):
    from Autodesk.Revit.DB import SubTransaction, Transaction

    symbol = symbol_of(doc)
    already = [read_instance(i) for i in instances_of(doc, symbol)]
    rows = []
    transaction = Transaction(doc, "RoomMate probe: face elevation (rolled back)")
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
                instance = way(doc, symbol)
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
        "wanted_point_mm": point_mm(target(doc)),
        "level_project_elevation_mm": level_of(doc).ProjectElevation * FEET_TO_MM,
        "already_placed": already,
        "trials": rows,
    }


def run(doc, out_dir=None):
    """Every way, written to `room-face-elevation-probe.json`. Returns the path."""
    out_dir = out_dir or default_out_dir()
    if not os.path.isdir(out_dir):
        os.makedirs(out_dir)
    path = os.path.join(out_dir, "room-face-elevation-probe.json")
    text = json.dumps(trials(doc), indent=2, sort_keys=True)
    if not isinstance(text, bytes):
        text = text.encode("utf-8")
    with io.open(path, "wb") as handle:
        handle.write(text + b"\n")
    for line in text.decode("utf-8").splitlines():
        print(line)
    return path


print("wrote {}".format(run(doc)))
