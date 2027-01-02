# -*- coding: utf-8 -*-
"""The side of a wall a work plane based item (a shower head, a socket) is hung on, found from the room it goes in.

A blueprint says an item is on a WALL's face and how high, not which side: the side is not captured. The side is the one
that looks INTO the room, so of the faces of walls within `WALL_FACE_REACH_MM` of the item's point, the nearest vertical
one whose outward normal leads into the room is the face. Nothing is guessed past that: no such face is a ValueError saying so.

The choice (`choose`) and the direction (`direction_in_plane`) are plain arithmetic and are tested; reading the model
(`find_wall_face_into_room`) is Revit API and has been run in Revit only as far as the notes say."""

import math

# How far a wall face may be from where the room's edges put the item. The item sat ON a face when it was captured, and the
# room's edge is the wall's finish face, so the two are a few millimetres apart; a bigger gap is another wall.
WALL_FACE_REACH_MM = 100.0
# How far into the room, from the face, the point is that says which room the face looks into.
INTO_ROOM_MM = 150.0
# A face is vertical when its normal has no more than this much of Z.
VERTICAL_Z = 0.01
MM_PER_FT = 304.8


def choose(candidates):
    """The nearest of `[{"distance_mm", "normal": (x, y, z), "into_room": bool, ...}]` that is vertical and looks into the
    room, or None."""
    fit = [c for c in candidates if c["into_room"] and abs(c["normal"][2]) <= VERTICAL_Z and c["distance_mm"] <= WALL_FACE_REACH_MM]
    return min(fit, key=lambda c: c["distance_mm"]) if fit else None


def direction_in_plane(direction, normal):
    """`direction` (x, y) as a unit vector lying IN the vertical face whose normal is `normal` (x, y, z): the family's X axis
    runs along the face. The item's own direction is kept as far as the face allows; one square to the face (a wall the
    other way round to the one it was on) runs along the face instead, with the face's horizontal tangent."""
    nx, ny = normal[0], normal[1]
    length = math.hypot(nx, ny) or 1.0
    tx, ty = -ny / length, nx / length
    along = direction[0] * tx + direction[1] * ty
    sign = -1.0 if along < -1e-6 else 1.0
    return sign * tx, sign * ty


# How much of a line's length must survive being brought onto a face: less, and the face runs across the line.
LINE_KEPT = 0.99


def line_on_face(ends, point, normal):
    """The two plan ends of `ends` brought onto the vertical face through `point` with `normal` (all `(x, y)`, one unit),
    or a ValueError when the face does not run along the line: a wall the line crosses is not the wall it lies on."""
    length = math.hypot(normal[0], normal[1]) or 1.0
    nx, ny = normal[0] / length, normal[1] / length
    out = []
    for x, y in ends:
        off = (x - point[0]) * nx + (y - point[1]) * ny
        out.append((x - off * nx, y - off * ny))
    was = math.hypot(ends[1][0] - ends[0][0], ends[1][1] - ends[0][1])
    now = math.hypot(out[1][0] - out[0][0], out[1][1] - out[0][1])
    if now < LINE_KEPT * was:
        raise ValueError("the wall face under its middle does not run along its line")
    return out[0], out[1]


def find_wall_face_into_room(doc, room, at):
    """`(reference, point, normal)` for the wall face under `at` that looks into `room`, `point` being `at` on that face, or
    raises ValueError saying why there is none. `at` is an XYZ in the model's frame, feet."""
    from Autodesk.Revit.DB import FilteredElementCollector, HostObjectUtils, ShellLayerType, Wall, XYZ

    candidates = []
    seen = 0
    for wall in FilteredElementCollector(doc).OfClass(Wall):
        for layer in (ShellLayerType.Interior, ShellLayerType.Exterior):
            try:
                references = list(HostObjectUtils.GetSideFaces(wall, layer))
            except Exception:
                continue
            for reference in references:
                face = wall.GetGeometryObjectFromReference(reference)
                projected = face.Project(at) if face is not None else None
                if projected is None:
                    continue
                seen += 1
                normal = face.FaceNormal
                mm = projected.Distance * MM_PER_FT
                if mm > WALL_FACE_REACH_MM:
                    continue
                on_face = projected.XYZPoint
                inside = on_face + normal.Multiply(INTO_ROOM_MM / MM_PER_FT)
                candidates.append({
                    "distance_mm": mm, "normal": (normal.X, normal.Y, normal.Z), "reference": reference, "point": on_face,
                    "into_room": bool(room.IsPointInRoom(inside)),
                })
    found = choose(candidates)
    if found is None:
        near = len(candidates)
        raise ValueError("no wall face within {:.0f} mm of this point looks into the room ({} wall faces near it, {} looked at)".format(
            WALL_FACE_REACH_MM, near, seen))
    return found["reference"], found["point"], XYZ(*found["normal"])
