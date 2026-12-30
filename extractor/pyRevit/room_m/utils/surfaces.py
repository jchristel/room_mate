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

"""The slab facts the duHast export does not carry USABLY.

One function, and the reason it exists is worth stating carefully, because on a
quick read it looks like the thing `CLAUDE.md` forbids.

**The rule is "the extractor reads from Revit what the export does not contain,
and does not re-measure what it does".** A ceiling's or floor's height above its
level IS in the export -- duHast puts it on the level block as
`offset_from_level`. It arrives as the string `"2700"`.

That is not a number in the contract's units. It is Revit's DISPLAY value: a
millimetre figure, formatted, rounded to the document's display precision, and
typed as text. The contract declares `height_offset` as decimal feet, matching
`loops`, and the API answers 8.858267716535433 for that same ceiling. So this is
not a second implementation competing with duHast's -- there is no measurement
here to disagree about. It is reading the parameter in its own units instead of
a rendering of it.

**The spaces probe learned exactly this and paid for it.** Its v1 read compared
properties with `AsValueString`, which returned `"71 m2"` for a space duHast
exports as `71.27892877719862`, and any threshold calibrated on that would have
been calibrated on the rounding. Same shape of mistake, same fix.

Parameterised by category and parameter because those are the only two things
that differ between the two slabs: `CEILING_HEIGHTABOVELEVEL_PARAM` on
`OST_Ceilings`, `FLOOR_HEIGHTABOVELEVEL_PARAM` on `OST_Floors` -- the same pair
duHast's own `get_level_data` is handed for each.
"""


def host_offsets(doc, category, built_in_parameter):
    """`{element id: height above its level}` in Revit's internal feet, for
    every instance of `category`.

    An element missing the parameter is simply absent from the map, and
    `translate_surface` then sends `None`. Absent is a legal value on the
    contract -- it means the export could not say, not that the offset is zero,
    and zero would be a plausible-looking lie. An in-place floor family is the
    expected case: it is a FamilyInstance, and carries no floor offset parameter.
    """
    from duHast.Revit.Common.parameter_values_by_category import get_built_in_parameter_double_by_element_id

    values = get_built_in_parameter_double_by_element_id(doc, category, built_in_parameter)
    return dict((str(element_id), value) for element_id, value in values.items())


def wall_extents(doc):
    """`{wall id: (z_base, z_top_min, z_top_max)}`, each in Revit's internal feet ABOVE THE WALL'S OWN LEVEL (the base
    constraint), for every wall of `doc` whose height could be measured.

    **Measured from the geometry, not worked out from the wall's parameters**, for the reason `Surface::z_base` gives:
    74 of House A's 190 walls have their top attached to a roof or a floor and 21 their base, and the parameters then
    say nothing about where the wall ends up. The base is the lowest point of the solid, the top's maximum its highest
    point, and the top's minimum the lowest vertex of an upward facing planar face (a flat top has one value; a top that
    follows a roof has the eaves). A wall with no solid (a curtain wall) falls back to its bounding box, and one with
    neither is absent from the map: a missing wall is "not measured", never zero. Relative to the level so the numbers
    mean what `height_offset` means, and so they do not depend on which coordinate system an elevation is quoted in.
    Never raises for one wall: an unreadable wall is left out."""
    from Autodesk.Revit.DB import BuiltInCategory, FilteredElementCollector, GeometryInstance, Options, PlanarFace, Solid

    options = Options()
    out = {}

    def solids_of(geometry, found):
        for item in geometry:
            if item is None:
                continue
            if isinstance(item, Solid):
                if item.Volume > 0:
                    found.append(item)
            elif isinstance(item, GeometryInstance):
                placed = item.GetInstanceGeometry()
                if placed is not None:
                    solids_of(placed, found)
        return found

    for wall in FilteredElementCollector(doc).OfCategory(BuiltInCategory.OST_Walls).WhereElementIsNotElementType():
        try:
            level = doc.GetElement(wall.LevelId)
            if level is None:
                continue
            # Geometry is in project coordinates, and Level.Elevation is the shared one (361.7 ft against 1.5 on
            # House A), so the wall is measured from ProjectElevation: the level on the geometry's own axis.
            floor = level.ProjectElevation
            geometry = wall.get_Geometry(options)
            solids = solids_of(geometry, []) if geometry is not None else []
            zs, tops = [], []
            for solid in solids:
                for edge in solid.Edges:
                    curve = edge.AsCurve()
                    zs.append(curve.GetEndPoint(0).Z)
                    zs.append(curve.GetEndPoint(1).Z)
                for face in solid.Faces:
                    if isinstance(face, PlanarFace) and face.FaceNormal.Z > 0.1:
                        for loop in face.GetEdgesAsCurveLoops():
                            for curve in loop:
                                tops.append(curve.GetEndPoint(0).Z)
            if zs:
                low, high = min(zs), max(zs)
                top_min = min(tops) if tops else high
            else:
                box = wall.get_BoundingBox(None)
                if box is None:
                    continue
                low, high = box.Min.Z, box.Max.Z
                top_min = high
            out[str(wall.Id.Value)] = (low - floor, top_min - floor, high - floor)
        except Exception:
            continue
    return out
