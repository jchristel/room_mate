#!/usr/bin/env python
# License:
#
#
# Revit Batch Processor Sample Code
#
# BSD License
# Copyright 2026, Jan Christel
# All rights reserved.

# Redistribution and use in source and binary forms, with or without modification, are permitted provided that the following conditions are met:

# - Redistributions of source code must retain the above copyright notice, this list of conditions and the following disclaimer.
# - Redistributions in binary form must reproduce the above copyright notice, this list of conditions and the following disclaimer in the documentation and/or other materials provided with the distribution.
# - Neither the name of the copyright holder nor the names of its contributors may be used to endorse or promote products derived from this software without specific prior written permission.
#
# This software is provided by the copyright holder "as is" and any express or implied warranties, including, but not limited to, the implied warranties of merchantability and fitness for a particular purpose are disclaimed.
# In no event shall the copyright holder be liable for any direct, indirect, incidental, special, exemplary, or consequential damages (including, but not limited to, procurement of substitute goods or services; loss of use, data, or profits;
# or business interruption) however caused and on any theory of liability, whether in contract, strict liability, or tort (including negligence or otherwise) arising in any way out of the use of this software, even if advised of the possibility of such damage.
#
#
#
"""
Why a copy of an item, at the same point and facing, ends up in another room.

    Revit    ->  open the model as it was BEFORE a populate task (the originals in the room)
    pyRevit  ->  run this script
    outputs  ->  room-mirroring-probe.json (see default_out_dir)
    then     ->  python scripts/analyse_mirroring_probe.py <that file>

On House A (2026-12-06) a populate task put 13 items at the originals' points and facing, and Revit read 7 of them as in
another room or none. The washbasin's nested trap came out on the other side of its origin, so the original is taken to
be mirrored or hand flipped, which nothing exports today. This measures that, and which operation reproduces it.

**This script decides nothing.** The analyser judges.

PART A, THE CENSUS (reads only): the flip state of every FF&E instance in the model.

PART B, THE TRIALS (writes in ONE transaction that is never committed and is rolled back): for every level based host in
the room `ROOM_NUMBER`, copies are placed at its point, one per entry of `VARIANTS`, turned so the family X axis (what
the export calls the facing) matches the original's, and read before and after the original's own numeric instance
parameters are copied onto them. Each copy is in a sub transaction that is rolled back before the next, so copies never
share the room. The variant "plain" is what the Tasks button does today, and for an item that is not mirrored it is the
control: if it does not come out in the original's room, the room cannot be read this way and no trial counts.

What duHast does not have and this reads from Revit itself (`flip_state`, `calculation_point`, `copy_parameters`, the
flips and the mirror) are the candidates for new duHast functions; they are kept together under that heading below.

REVIT AND duHast IMPORTS ARE DEFERRED into the functions that need them. IronPython 2.7 and CPython 3, ASCII only.
"""

import io
import json
import math
import os
import sys

FEET_TO_MM = 304.8
ROOM_NUMBER = "01.11"
VARIANTS = ["plain", "flip_hand", "flip_facing", "flip_both", "mirror"]


def default_out_dir():
    """Where the result goes: the folder named by the `ROOMMATE_PROBE_DIR` environment variable,
    else `RoomMate-probe` in the user's Documents. Never derived from the script's own location:
    a script run from the pyRevit console has no reliable one. `run` prints the path it wrote."""
    named = os.environ.get("ROOMMATE_PROBE_DIR")
    if named:
        return named
    return os.path.join(os.path.expanduser("~"), "Documents", "RoomMate-probe")


def plain(value):
    """`json.dumps` default: a value the encoder does not know (a .NET Int64 from an ElementId, which
    IronPython's json refuses) becomes an int, else a float, else its text."""
    try:
        return int(value)
    except Exception:
        pass
    try:
        return float(value)
    except Exception:
        return str(value)


def write_json(path, payload):
    """UTF-8, LF, binary, so Windows never writes CRLF."""
    text = json.dumps(payload, indent=2, sort_keys=True, default=plain)
    if not isinstance(text, bytes):
        text = text.encode("utf-8")
    with io.open(path, "wb") as handle:
        handle.write(text + b"\n")


def safe(read, default=None):
    """Run one read; a Revit call that raises costs that fact and nothing else."""
    try:
        return read()
    except Exception:
        return default


# -- what duHast does not have yet ----------------------------------------------------------


def vector(xyz):
    return None if xyz is None else [xyz.X, xyz.Y, xyz.Z]


def point_mm(xyz):
    return None if xyz is None else [xyz.X * FEET_TO_MM, xyz.Y * FEET_TO_MM, xyz.Z * FEET_TO_MM]


def flip_state(instance):
    """The flags Revit keeps about an instance's handedness."""
    out = {}
    for name in ("Mirrored", "HandFlipped", "FacingFlipped", "CanFlipHand", "CanFlipFacing", "IsWorkPlaneFlipped", "CanFlipWorkPlane"):
        out[name] = safe(lambda: bool(getattr(instance, name)))
    out["hand_orientation"] = safe(lambda: vector(instance.HandOrientation))
    out["facing_orientation"] = safe(lambda: vector(instance.FacingOrientation))
    return out


def calculation_point(instance):
    """The family's room calculation point (mm), None where the family has none."""
    if not safe(lambda: bool(instance.HasSpatialElementCalculationPoint), False):
        return None
    return safe(lambda: point_mm(instance.GetSpatialElementCalculationPoint()))


def numeric_parameters(instance):
    """The writable length, number and yes/no instance parameters a family author added (built in ones, which carry
    marks, phases and the like, are left out)."""
    from Autodesk.Revit.DB import BuiltInParameter, StorageType

    found = {}
    for parameter in instance.Parameters:
        if safe(lambda: parameter.IsReadOnly, True):
            continue
        if safe(lambda: parameter.Definition.BuiltInParameter, None) != BuiltInParameter.INVALID:
            continue
        if parameter.StorageType == StorageType.Double:
            found[parameter.Definition.Name] = parameter.AsDouble()
        elif parameter.StorageType == StorageType.Integer:
            found[parameter.Definition.Name] = parameter.AsInteger()
    return found


def copy_parameters(values, instance):
    """Write `values` (internal units) onto the instance's parameters of the same name. Returns what changed."""
    changed = []
    current = numeric_parameters(instance)
    for name in sorted(values):
        if name not in current or abs(current[name] - values[name]) < 1e-9:
            continue
        if safe(lambda: instance.LookupParameter(name).Set(values[name]), False):
            changed.append(name)
    return changed


def apply_variant(doc, instance, variant):
    """Do to a fresh copy what `variant` names. Raises when the family does not allow it."""
    from Autodesk.Revit.DB import ElementId, ElementTransformUtils, Plane
    from System.Collections.Generic import List

    if variant in ("flip_hand", "flip_both"):
        if not instance.CanFlipHand:
            raise ValueError("cannot flip hand")
        instance.flipHand()
    if variant in ("flip_facing", "flip_both"):
        if not instance.CanFlipFacing:
            raise ValueError("cannot flip facing")
        instance.flipFacing()
    if variant == "mirror":
        transform = instance.GetTransform()
        plane = Plane.CreateByNormalAndOrigin(transform.BasisY, instance.Location.Point)
        ids = List[ElementId]()
        ids.Add(instance.Id)
        ElementTransformUtils.MirrorElements(doc, ids, plane, False)


# -- the reading ----------------------------------------------------------------------------


def x_angle(instance):
    basis = instance.GetTransform().BasisX
    return math.atan2(basis.Y, basis.X)


def read_instance(doc, instance, phase, room_numbers):
    """Everything compared between an original and a copy."""
    from duHast.Revit.Common.element_id import get_el_id_int
    from duHast.Revit.Family.family_instance_facts import get_family_name, get_room_or_space_id

    transform = safe(lambda: instance.GetTransform())
    at = safe(lambda: instance.Location.Point)
    try:
        room = get_room_or_space_id(instance, phase, "Room")
        room = None if room is None else room_numbers.get(room, "id {}".format(room))
    except Exception as e:
        room = "unread: {}".format(e)
    nested = []
    for child_id in safe(lambda: list(instance.GetSubComponentIds()), []):
        child = doc.GetElement(child_id)
        child_at = safe(lambda: child.Location.Point)
        if child_at is None or at is None:
            continue
        nested.append({"family": get_family_name(child), "offset_mm": [(child_at.X - at.X) * FEET_TO_MM, (child_at.Y - at.Y) * FEET_TO_MM]})
    return {
        "id": get_el_id_int(instance.Id),
        "family": get_family_name(instance),
        "type": safe(lambda: str(instance.Name)),
        "point_mm": point_mm(at),
        "basis_x": safe(lambda: vector(transform.BasisX)),
        "basis_y": safe(lambda: vector(transform.BasisY)),
        "basis_z": safe(lambda: vector(transform.BasisZ)),
        "flip": flip_state(instance),
        "calculation_point_mm": calculation_point(instance),
        "room": room,
        "nested": sorted(nested, key=lambda n: n["family"]),
    }


def item_categories():
    from duHast.Revit.Family.Export.to_data_item import DEFAULT_ITEM_CATEGORIES

    return DEFAULT_ITEM_CATEGORIES


def census(doc):
    """Part A: family, room independent flip state, one record per instance."""
    from Autodesk.Revit.DB import ElementCategoryFilter, FamilyInstance, FilteredElementCollector
    from duHast.Revit.Common.element_id import get_el_id_int
    from duHast.Revit.Family.family_instance_facts import get_family_name, get_placement_type

    records = []
    for category in item_categories():
        collector = FilteredElementCollector(doc).OfClass(FamilyInstance).WherePasses(ElementCategoryFilter(category))
        for instance in collector:
            record = {
                "id": get_el_id_int(instance.Id),
                "family": get_family_name(instance),
                "placement_type": get_placement_type(instance),
                "is_component": safe(lambda: instance.SuperComponent) is not None,
                "has_calculation_point": safe(lambda: bool(instance.HasSpatialElementCalculationPoint)),
            }
            record.update(flip_state(instance))
            records.append(record)
    return records


def trial(doc, original, symbol, level, phase, room_numbers, variant, wanted_angle, values):
    """One copy, one variant, in a sub transaction that is rolled back."""
    from Autodesk.Revit.DB import ElementTransformUtils, Line, SubTransaction, XYZ
    from duHast.Revit.Family.family_instance_place import (
        place_instance_on_level_without_transaction_wrapper,
        set_created_phase_without_transaction_wrapper,
    )

    sub = SubTransaction(doc)
    sub.Start()
    try:
        at = original.Location.Point
        # z 0.0 is what the Tasks button asks for a level based family: read as the offset from the level
        point = XYZ(at.X, at.Y, 0.0)
        copy = place_instance_on_level_without_transaction_wrapper(doc, symbol, point, level, wanted_angle)
        set_created_phase_without_transaction_wrapper(copy, phase)
        doc.Regenerate()
        apply_variant(doc, copy, variant)
        doc.Regenerate()
        turn = wanted_angle - x_angle(copy)
        if abs(turn) > 1e-6:
            here = copy.Location.Point
            ElementTransformUtils.RotateElement(doc, copy.Id, Line.CreateBound(here, XYZ(here.X, here.Y, here.Z + 1.0)), turn)
            doc.Regenerate()
        row = {"variant": variant, "as_placed": read_instance(doc, copy, phase, room_numbers)}
        row["parameters_changed"] = copy_parameters(values, copy)
        doc.Regenerate()
        row["with_parameters"] = read_instance(doc, copy, phase, room_numbers)
        return row
    except Exception as e:
        return {"variant": variant, "error": str(e)}
    finally:
        sub.RollBack()


def trials(doc, room_number):
    """Part B."""
    from Autodesk.Revit.DB import FamilyPlacementType, Transaction
    from duHast.Revit.Common.element_id import get_el_id_int
    from duHast.Revit.Family.family_instance_facts import get_instances_by_room_id
    from duHast.Revit.Rooms.rooms import get_all_placed_rooms, get_room_phase

    rooms = get_all_placed_rooms(doc)
    room_numbers = dict((get_el_id_int(r.Id), str(r.Number)) for r in rooms)
    matches = [r for r in rooms if str(r.Number) == room_number]
    if len(matches) != 1:
        return {"skipped": "{} placed rooms are numbered {}".format(len(matches), room_number)}
    room = matches[0]
    phase = get_room_phase(doc, room)
    inside = get_instances_by_room_id(doc, phase, item_categories()).get(get_el_id_int(room.Id), [])
    hosts = [i for i in inside if safe(lambda: i.SuperComponent) is None]

    rows = []
    transaction = Transaction(doc, "RoomMate probe: mirroring (rolled back)")
    transaction.Start()
    try:
        for original in hosts:
            symbol = original.Symbol
            row = {"original": read_instance(doc, original, phase, room_numbers)}
            kind = symbol.Family.FamilyPlacementType
            if kind != FamilyPlacementType.OneLevelBased:
                row["skipped"] = "placement type {}".format(kind)
            else:
                level = doc.GetElement(original.LevelId)
                values = numeric_parameters(original)
                angle = x_angle(original)
                row["trials"] = [trial(doc, original, symbol, level, phase, room_numbers, v, angle, values) for v in VARIANTS]
            rows.append(row)
    finally:
        transaction.RollBack()
    return {"room": room_number, "hosts": rows}


def use_duhast_at(path):
    """Put a duHast checkout's `src` folder first on `sys.path`, so the probe measures THAT duHast.

    Set `DUHAST_PATH` below, or the `ROOMMATE_DUHAST_PATH` environment variable, to the folder that
    CONTAINS the `duHast` package (`...\\src`, not `...\\src\\duHast`). Empty uses whatever the pyRevit
    session already imported. **A session that has already imported duHast keeps it** (restart Revit
    to change it), which is why `run` records where the loaded one actually came from."""
    if path and path not in sys.path:
        sys.path.insert(0, path)


# The duHast the installed extension ships, which is the one the Tasks button writes with. Set ROOMMATE_DUHAST_PATH to
# measure another checkout; a session that has already imported duHast keeps it either way.
DUHAST_PATH = os.path.join(os.environ.get("APPDATA", ""), "pyRevit", "Extensions", "RoomMate.extension", "lib")


def run(doc, room_number=ROOM_NUMBER, out_dir=None):
    """Both parts, written to `room-mirroring-probe.json`. Returns the path."""
    use_duhast_at(os.environ.get("ROOMMATE_DUHAST_PATH") or DUHAST_PATH)
    out_dir = out_dir or default_out_dir()
    if not os.path.isdir(out_dir):
        os.makedirs(out_dir)

    import duHast

    payload = {
        "probe": "mirroring",
        "version": 1,
        "document": safe(lambda: doc.Title),
        "duhast_path": safe(lambda: list(duHast.__path__)[0]),
        "revit_version": safe(lambda: doc.Application.VersionNumber),
        "census": census(doc),
        "trials": trials(doc, room_number),
    }
    path = os.path.join(out_dir, "room-mirroring-probe.json")
    write_json(path, payload)
    return path


print("wrote {}".format(run(doc)))
