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
"""
Can a work plane based family be put on a face in another room, and on which face?

    Revit    ->  open the model WITH the originals in the room (House A WC 01.11: the drain, the diffuser, and the
                 face based family a person has added to a wall for this)
    pyRevit  ->  run this script
    outputs  ->  room-hosted-faces-probe.json (see default_out_dir)

On House A (2026-12-06) a populate task placed 13 of 15 items in WC 01.11 and refused the two work plane based ones
("placement type WorkPlaneBased is not supported"). 106 of the model's 642 hosts are work plane based, and every one
is on a FACE of something: a ceiling (30), a roof (20), another family (24: a mixer on a wall finish), a stair (16), a
floor (12), a level (2). None is on a wall. This measures what Revit gives for such an instance and which way of
putting a copy on a face works.

**This script decides nothing.**

PART A, THE CENSUS (reads only): every work plane based instance in the model: its host, the face it is on (type,
normal, where), its height as a reduced level and which model level, if any, that height equals; plus every loaded
family that is work plane based, with how many are placed and on what, so a face based family for a wall can be chosen.

PART B, THE TRIALS (writes in ONE transaction that is never committed and is rolled back): for every work plane based
host in the room `ROOM_NUMBER`, copies are put on a face, one per entry of `WAYS`, each in a sub transaction rolled back
before the next. A copy is read for the room Revit puts it in (what a push reads), its point and its axes against the
original's. The ways:

- `same_face`: the original's own face reference. Says whether the API call works at all and what it returns.
- `level_plane`: the plane of the model level whose height the original's face is at (a horizontal face only). The
  rule being tested: a face at a level's height was meant to be on that level, with no floor element looked for.
- `found_horizontal`: the floor top face or ceiling bottom face, found by plan point, nearest in height to the original's.
- `found_wall_side`: the interior or exterior side face of the nearest wall to the point (a vertical face only).
- `refound_same_host`: the face of the original's own host element with the same normal that contains the point, found
  by searching its geometry, which is what a target model's wall would be searched with.

What duHast does not have and this reads from Revit itself (`host_facts`, `face_at`, `level_match`, `horizontal_faces`,
`wall_side_faces`, `place_on_face`) are the candidates for new duHast functions.

REVIT AND duHast IMPORTS ARE DEFERRED into the functions that need them. IronPython 2.7 and CPython 3, ASCII only.
"""

import io
import json
import math
import os
import sys

FEET_TO_MM = 304.8
ROOM_NUMBER = "01.11"
WAYS = ["same_face", "level_plane", "found_horizontal", "found_wall_side", "refound_same_host"]
# a face is "at a level" when its height is within this of the level's (mm)
LEVEL_TOLERANCE_MM = 1.0
# the farthest a wall may be from the point and still be the wall for it (mm)
WALL_REACH_MM = 600.0


def default_out_dir():
    """Where the result goes: the folder named by the `ROOMMATE_PROBE_DIR` environment variable,
    else `RoomMate-probe` in the user's Documents. `run` prints the path it wrote."""
    named = os.environ.get("ROOMMATE_PROBE_DIR")
    if named:
        return named
    return os.path.join(os.path.expanduser("~"), "Documents", "RoomMate-probe")


def plain(value):
    """`json.dumps` default: a .NET Int64 from an ElementId becomes an int, else a float, else its text."""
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


def vector(xyz):
    return None if xyz is None else [xyz.X, xyz.Y, xyz.Z]


def point_mm(xyz):
    return None if xyz is None else [xyz.X * FEET_TO_MM, xyz.Y * FEET_TO_MM, xyz.Z * FEET_TO_MM]


def eid(element_id):
    from duHast.Revit.Common.element_id import get_el_id_int

    return None if element_id is None else get_el_id_int(element_id)


# -- what duHast does not have yet ----------------------------------------------------------


def levels_of(doc):
    """`[(name, project elevation ft)]`, lowest first. Project elevation, because a face's height is read in project
    coordinates; `Level.Elevation` is the shared one."""
    from Autodesk.Revit.DB import FilteredElementCollector, Level

    found = [(str(l.Name), l.ProjectElevation) for l in FilteredElementCollector(doc).OfClass(Level)]
    return sorted(found, key=lambda pair: pair[1])


def level_match(levels, z_ft):
    """The model level nearest `z_ft`, and how far (mm, signed: the height is above the level when positive), and whether
    that is within `LEVEL_TOLERANCE_MM`."""
    if not levels:
        return {"level": None, "delta_mm": None, "at_level": False}
    name, elevation = min(levels, key=lambda pair: abs(pair[1] - z_ft))
    delta = (z_ft - elevation) * FEET_TO_MM
    return {"level": name, "delta_mm": delta, "at_level": abs(delta) <= LEVEL_TOLERANCE_MM}


def face_at(doc, reference, at):
    """`(face, normal)` for a face reference, the normal where `at` projects onto it. Either is None when unread."""
    owner = safe(lambda: doc.GetElement(reference.ElementId))
    obj = safe(lambda: owner.GetGeometryObjectFromReference(reference))
    if obj is None:
        return None, None
    projected = safe(lambda: obj.Project(at))
    uv = None if projected is None else projected.UVPoint
    normal = safe(lambda: obj.ComputeNormal(uv)) if uv is not None else safe(lambda: obj.FaceNormal)
    return obj, normal


def host_facts(doc, instance, levels):
    """What a work plane based instance says about where it is and what it is on."""
    from Autodesk.Revit.DB import BuiltInParameter

    at = safe(lambda: instance.Location.Point)
    host = safe(lambda: instance.Host)
    reference = safe(lambda: instance.HostFace)
    face, normal = (None, None) if reference is None or at is None else face_at(doc, reference, at)
    horizontal = normal is not None and abs(normal.Z) > 0.99
    offset = safe(lambda: instance.get_Parameter(BuiltInParameter.INSTANCE_ELEVATION_PARAM).AsDouble())
    return {
        "point_mm": point_mm(at),
        "level_id": eid(safe(lambda: instance.LevelId)),
        "elevation_from_level_mm": None if offset is None else offset * FEET_TO_MM,
        "host_id": eid(safe(lambda: host.Id)),
        "host_category": safe(lambda: str(host.Category.Name)),
        "host_class": safe(lambda: host.GetType().Name),
        "host_type": safe(lambda: str(host.Name)),
        "has_host_face": reference is not None,
        "face_class": safe(lambda: face.GetType().Name),
        "face_normal": vector(normal),
        "face_horizontal": horizontal,
        "face_vertical": normal is not None and abs(normal.Z) < 0.01,
        "level_match": level_match(levels, at.Z) if (horizontal and at is not None) else None,
        "x_axis": safe(lambda: vector(instance.GetTransform().BasisX)),
        "y_axis": safe(lambda: vector(instance.GetTransform().BasisY)),
        "z_axis": safe(lambda: vector(instance.GetTransform().BasisZ)),
        "mirrored": safe(lambda: bool(instance.Mirrored)),
        "hand_flipped": safe(lambda: bool(instance.HandFlipped)),
        "facing_flipped": safe(lambda: bool(instance.FacingFlipped)),
        "work_plane_flipped": safe(lambda: bool(instance.IsWorkPlaneFlipped)),
    }


def horizontal_faces(doc, z_ft_hint, at):
    """Floor top faces and ceiling bottom faces whose plan outline holds `at`, as
    `[{"element", "category", "top", "reference", "z_ft"}]`, nearest in height to `z_ft_hint` first."""
    from Autodesk.Revit.DB import Ceiling, Floor, FilteredElementCollector, HostObjectUtils, XYZ

    found = []
    for cls, top in ((Floor, True), (Ceiling, False)):
        for host in FilteredElementCollector(doc).OfClass(cls):
            refs = safe(lambda: list(HostObjectUtils.GetTopFaces(host) if top else HostObjectUtils.GetBottomFaces(host)), [])
            for reference in refs:
                face = safe(lambda: host.GetGeometryObjectFromReference(reference))
                z = safe(lambda: face.Origin.Z)
                if face is None or z is None:
                    continue
                projected = safe(lambda: face.Project(XYZ(at.X, at.Y, z)))
                if projected is None or projected.Distance > 1e-4:
                    continue
                found.append({
                    "element": eid(host.Id), "category": safe(lambda: str(host.Category.Name)), "top": top,
                    "reference": reference, "z_ft": z,
                })
    return sorted(found, key=lambda f: abs(f["z_ft"] - z_ft_hint))


def wall_side_faces(doc, at):
    """The interior and exterior side faces of walls within `WALL_REACH_MM` of `at` (in 3D, so a wall that does not reach
    the point's height is too far), nearest first: `[{"element", "side", "reference", "distance_mm", "point"}]`, `point`
    being `at` projected onto the face. **No filter on the wall's level**: the first run filtered on the instance's level
    and found nothing, because a face hosted instance's level is not the level of the wall it is on."""
    from Autodesk.Revit.DB import FilteredElementCollector, HostObjectUtils, ShellLayerType, Wall

    found = []
    for wall in FilteredElementCollector(doc).OfClass(Wall):
        for side, layer in (("interior", ShellLayerType.Interior), ("exterior", ShellLayerType.Exterior)):
            for reference in safe(lambda: list(HostObjectUtils.GetSideFaces(wall, layer)), []):
                face = safe(lambda: wall.GetGeometryObjectFromReference(reference))
                projected = safe(lambda: face.Project(at))
                if projected is None:
                    continue
                mm = projected.Distance * FEET_TO_MM
                if mm <= WALL_REACH_MM:
                    found.append({"element": eid(wall.Id), "side": side, "reference": reference, "distance_mm": mm, "point": projected.XYZPoint})
    return sorted(found, key=lambda f: f["distance_mm"])


def refound_face(doc, host, normal, at):
    """The face of `host` (an element) whose normal matches `normal` and that holds `at`, found by searching its geometry:
    `(reference, point, how, stats)`; `reference` is None when none was found. `stats` counts what was looked at, so a miss
    says why: faces seen, planar, with a reference, with the normal, holding the point.

    Two routes, because a family instance's faces differ: its INSTANCE geometry is in the model's coordinates but its faces
    may carry no reference; its SYMBOL geometry is in the family's own coordinates and its faces do, so the point and the
    normal are turned into the family's coordinates (`GeometryInstance.Transform`) to test them, and the point back."""
    from Autodesk.Revit.DB import GeometryInstance, Options, PlanarFace

    options = Options()
    options.ComputeReferences = True
    stats = {"instance": {}, "symbol": {}}

    def faces_of(geometry, into):
        for obj in geometry:
            if isinstance(obj, GeometryInstance):
                for inner in faces_of(safe(lambda: obj.GetInstanceGeometry(), []), into):
                    yield inner
            elif hasattr(obj, "Faces"):
                for face in obj.Faces:
                    yield face

    def judge(face, into, to_local, to_world):
        into["faces"] = into.get("faces", 0) + 1
        if not isinstance(face, PlanarFace):
            return None
        into["planar"] = into.get("planar", 0) + 1
        if face.Reference is None:
            return None
        into["with_reference"] = into.get("with_reference", 0) + 1
        face_normal = face.FaceNormal
        wanted = normal if to_local is None else to_local.OfVector(normal)
        if face_normal.DotProduct(wanted) < 0.99:
            return None
        into["normal_matches"] = into.get("normal_matches", 0) + 1
        probe = at if to_local is None else to_local.OfPoint(at)
        projected = safe(lambda: face.Project(probe))
        if projected is None:
            return None
        gap = projected.Distance * FEET_TO_MM
        into["nearest_mm"] = min(into.get("nearest_mm", 1e9), gap)
        if gap > 1.0:
            return None
        into["holding_the_point"] = into.get("holding_the_point", 0) + 1
        point = projected.XYZPoint if to_world is None else to_world.OfPoint(projected.XYZPoint)
        return (face.Reference, point, gap)

    geometry = safe(lambda: host.get_Geometry(options), None)
    if geometry is None:
        return None, None, None, stats
    best = None
    for face in faces_of(geometry, stats["instance"]):
        hit = judge(face, stats["instance"], None, None)
        if hit is not None and (best is None or hit[2] < best[2]):
            best = hit + ("instance geometry",)
    if best is None:
        for obj in geometry:
            if not isinstance(obj, GeometryInstance):
                continue
            transform = obj.Transform
            for solid in safe(lambda: obj.GetSymbolGeometry(), []):
                for face in (safe(lambda: list(solid.Faces), []) if hasattr(solid, "Faces") else []):
                    hit = judge(face, stats["symbol"], transform.Inverse, transform)
                    if hit is not None and (best is None or hit[2] < best[2]):
                        best = hit + ("symbol geometry",)
    if best is None:
        return None, None, None, stats
    return best[0], best[1], best[3], stats


def place_on_face(doc, symbol, reference, point, direction):
    """A new instance on a face or plane reference: `point` on it, `direction` the way the family's X axis runs along it."""
    if not symbol.IsActive:
        symbol.Activate()
        doc.Regenerate()
    return doc.Create.NewFamilyInstance(reference, point, direction, symbol)


# -- the reading ----------------------------------------------------------------------------


def read_copy(doc, instance, phase, room_numbers, levels, original_at, original_x):
    """What is compared between an original and a copy, with the differences worked out."""
    from duHast.Revit.Family.family_instance_facts import get_room_or_space_id

    row = host_facts(doc, instance, levels)
    try:
        room = get_room_or_space_id(instance, phase, "Room")
        row["room"] = None if room is None else room_numbers.get(room, "id {}".format(room))
    except Exception as e:
        row["room"] = "unread: {}".format(e)
    at = safe(lambda: instance.Location.Point)
    if at is not None and original_at is not None:
        row["moved_mm"] = [(at.X - original_at.X) * FEET_TO_MM, (at.Y - original_at.Y) * FEET_TO_MM, (at.Z - original_at.Z) * FEET_TO_MM]
    x = safe(lambda: instance.GetTransform().BasisX)
    if x is not None and original_x is not None:
        row["x_axis_turn_deg"] = math.degrees(math.atan2(x.Y, x.X) - math.atan2(original_x.Y, original_x.X))
        row["x_axis_dot"] = x.DotProduct(original_x)
    return row


def trial(doc, way, original, symbol, phase, room_numbers, levels):
    """One copy by one way, in a sub transaction that is rolled back."""
    from Autodesk.Revit.DB import SubTransaction, XYZ

    sub = SubTransaction(doc)
    sub.Start()
    try:
        at = original.Location.Point
        x_axis = original.GetTransform().BasisX
        facts = host_facts(doc, original, levels)
        reference = safe(lambda: original.HostFace)
        info = {}
        target, point = None, at
        if way == "same_face":
            target = reference
        elif way == "level_plane":
            match = facts.get("level_match")
            if not (facts["face_horizontal"] and match and match["at_level"]):
                return {"way": way, "skipped": "the face is not horizontal at a model level"}
            named = _levels_named(doc, match["level"])
            if not named:
                return {"way": way, "skipped": "the level {} was not found".format(match["level"])}
            level = named[0]
            target = level.GetPlaneReference()
            point = XYZ(at.X, at.Y, level.ProjectElevation)
            info["level"] = match["level"]
        elif way == "found_horizontal":
            if not facts["face_horizontal"]:
                return {"way": way, "skipped": "the face is not horizontal"}
            found = horizontal_faces(doc, at.Z, at)
            if not found:
                return {"way": way, "skipped": "no floor top or ceiling bottom face holds the point"}
            chosen = found[0]
            target, point = chosen["reference"], XYZ(at.X, at.Y, chosen["z_ft"])
            info.update({"element": chosen["element"], "category": chosen["category"], "top": chosen["top"],
                         "height_difference_mm": (chosen["z_ft"] - at.Z) * FEET_TO_MM, "candidates": len(found)})
        elif way == "found_wall_side":
            if not facts["face_vertical"]:
                return {"way": way, "skipped": "the face is not vertical"}
            found = wall_side_faces(doc, at)
            if not found:
                return {"way": way, "skipped": "no wall within {} mm".format(WALL_REACH_MM)}
            chosen = found[0]
            target, point = chosen["reference"], chosen["point"]
            info.update({"element": chosen["element"], "side": chosen["side"], "distance_mm": chosen["distance_mm"], "candidates": len(found)})
        elif way == "refound_same_host":
            host = safe(lambda: original.Host)
            normal = None if facts["face_normal"] is None else XYZ(*facts["face_normal"])
            if host is None or normal is None:
                return {"way": way, "skipped": "no host or no face normal"}
            target, point, how, stats = refound_face(doc, host, normal, at)
            if target is None:
                return {"way": way, "skipped": "no face of the host with that normal holds the point", "searched": stats}
            info.update({"found_in": how, "searched": stats})
        if target is None:
            return {"way": way, "skipped": "no reference"}
        copy = place_on_face(doc, symbol, target, point, x_axis)
        doc.Regenerate()
        row = {"way": way, "info": info}
        row["copy"] = read_copy(doc, copy, phase, room_numbers, levels, at, x_axis)
        return row
    except Exception as e:
        return {"way": way, "error": str(e)}
    finally:
        sub.RollBack()


def _levels_named(doc, name):
    from Autodesk.Revit.DB import FilteredElementCollector, Level

    return [l for l in FilteredElementCollector(doc).OfClass(Level) if str(l.Name) == name]


def work_plane_instances(doc):
    from Autodesk.Revit.DB import FamilyInstance, FamilyPlacementType, FilteredElementCollector

    for instance in FilteredElementCollector(doc).OfClass(FamilyInstance):
        if safe(lambda: instance.Symbol.Family.FamilyPlacementType) == FamilyPlacementType.WorkPlaneBased \
                and safe(lambda: instance.SuperComponent) is None:
            yield instance


def census(doc, levels):
    """Part A."""
    from Autodesk.Revit.DB import Family, FamilyPlacementType, FilteredElementCollector
    from duHast.Revit.Family.family_instance_facts import get_family_name

    rows = []
    placed = {}
    for instance in work_plane_instances(doc):
        facts = host_facts(doc, instance, levels)
        facts.update({"id": eid(instance.Id), "family": get_family_name(instance), "type": safe(lambda: str(instance.Name))})
        rows.append(facts)
        kind = placed.setdefault(facts["family"], {})
        # a key of None cannot be sorted against text (`sort_keys`), and an instance with no host has no category
        host = facts["host_category"] or "no host"
        kind[host] = kind.get(host, 0) + 1
    families = []
    for family in FilteredElementCollector(doc).OfClass(Family):
        if safe(lambda: family.FamilyPlacementType) != FamilyPlacementType.WorkPlaneBased:
            continue
        name = str(family.Name)
        families.append({"family": name, "category": safe(lambda: str(family.FamilyCategory.Name)), "placed_on": placed.get(name, {})})
    return {"instances": rows, "work_plane_families": sorted(families, key=lambda f: f["family"])}


def trials(doc, room_number, levels):
    """Part B."""
    from Autodesk.Revit.DB import Transaction
    from duHast.Revit.Common.element_id import get_el_id_int
    from duHast.Revit.Family.Export.to_data_item import DEFAULT_ITEM_CATEGORIES
    from duHast.Revit.Family.family_instance_facts import get_instances_by_room_id
    from duHast.Revit.Rooms.rooms import get_all_placed_rooms, get_room_phase

    rooms = get_all_placed_rooms(doc)
    room_numbers = dict((get_el_id_int(r.Id), str(r.Number)) for r in rooms)
    matches = [r for r in rooms if str(r.Number) == room_number]
    if len(matches) != 1:
        return {"skipped": "{} placed rooms are numbered {}".format(len(matches), room_number)}
    room = matches[0]
    phase = get_room_phase(doc, room)
    inside = get_instances_by_room_id(doc, phase, DEFAULT_ITEM_CATEGORIES).get(get_el_id_int(room.Id), [])
    work_plane = set(eid(i.Id) for i in work_plane_instances(doc))
    in_room = set(eid(i.Id) for i in inside if eid(i.Id) in work_plane)
    # The room's own, and one example per (family, host category, face direction) elsewhere in the model, because the room
    # holds only what a person put there and a populate never placed the drain and the diffuser.
    hosts, seen = [], set()
    for instance in work_plane_instances(doc):
        facts = host_facts(doc, instance, levels)
        kind = (str(safe(lambda: instance.Symbol.Family.Name)), facts["host_category"], facts["face_horizontal"], facts["face_vertical"])
        if eid(instance.Id) in in_room or kind not in seen:
            seen.add(kind)
            hosts.append(instance)

    rows = []
    transaction = Transaction(doc, "RoomMate probe: hosted faces (rolled back)")
    transaction.Start()
    try:
        for original in hosts:
            row = {"original": read_copy(doc, original, phase, room_numbers, levels, None, None)}
            row["original"]["id"] = eid(original.Id)
            row["original"]["family"] = safe(lambda: str(original.Symbol.Family.Name))
            row["original"]["in_the_room"] = eid(original.Id) in in_room
            row["trials"] = [trial(doc, way, original, original.Symbol, phase, room_numbers, levels) for way in WAYS]
            rows.append(row)
    finally:
        transaction.RollBack()
    return {"room": room_number, "hosts": rows}


def use_duhast_at(path):
    """Put a duHast checkout's `src` folder first on `sys.path`, so the probe measures THAT duHast. Set `DUHAST_PATH`
    below, or the `ROOMMATE_DUHAST_PATH` environment variable, to the folder that CONTAINS the `duHast` package.
    **A session that has already imported duHast keeps it** (restart Revit to change it)."""
    if path and path not in sys.path:
        sys.path.insert(0, path)


# The duHast the installed extension ships, which is the one the Tasks button writes with.
DUHAST_PATH = os.path.join(os.environ.get("APPDATA", ""), "pyRevit", "Extensions", "RoomMate.extension", "lib")


def run(doc, room_number=ROOM_NUMBER, out_dir=None):
    """Both parts, written to `room-hosted-faces-probe.json`. Returns the path."""
    use_duhast_at(os.environ.get("ROOMMATE_DUHAST_PATH") or DUHAST_PATH)
    out_dir = out_dir or default_out_dir()
    if not os.path.isdir(out_dir):
        os.makedirs(out_dir)

    import duHast

    levels = levels_of(doc)
    payload = {
        "probe": "hosted_faces",
        "version": 1,
        "document": safe(lambda: doc.Title),
        "duhast_path": safe(lambda: list(duHast.__path__)[0]),
        "revit_version": safe(lambda: doc.Application.VersionNumber),
        "levels": [{"name": n, "project_elevation_mm": e * FEET_TO_MM} for n, e in levels],
        "census": census(doc, levels),
        "trials": trials(doc, room_number, levels),
    }
    path = os.path.join(out_dir, "room-hosted-faces-probe.json")
    write_json(path, payload)
    return path


print("wrote {}".format(run(doc)))
