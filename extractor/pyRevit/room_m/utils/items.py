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
The extraction side of an FF&E ITEM -- what Revit knows that the duHast export
does not carry.

**Deliberately shorter than `room_m.utils.openings`, and the difference is the
point.** An opening pass reads four facts from Revit -- both room references,
the insertion point and the facing -- because the export's own room references
are unusable and its placement had to agree with them. An item pass reads two,
and only one of them is really from Revit:

- the **room**, for the run's single phase, because the export's `rooms` field
  is a list unioned across every phase with nothing saying which entry belongs
  to which, and its third fallback is a geometric lookup computed producer-side
  where the server can no longer report it as derived. A face or line based item is asked a second time, off its
  face (`_room_off_face`), because Revit can answer with the room behind it;
- the **category**, because `DataItem` has no field for it at all -- despite
  `get_all_item_data` walking nine categories and discarding which one each
  instance came from.

Everything else an item needs is in the export and is read from there:
position, rotation, level, type, both property tiers, and (once upstream change
U1 ships) the footprint. That is the standing rule from the door work -- an
extractor that re-measures what the export already carries silently discards
whatever the producer sent, which is exactly how a correct duHast fix produced a
byte-identical bad export.

**There is no nested-component filter here, and its absence is a decision.**
`room_m.utils.openings.nested_opening_ids` drops a door leaf at the producer and
is right to: "is this door leaf a door" has one answer, always. "Is this
component an item" does not -- a joinery handle is not, a chair nested in a
workstation group might be -- so it is a project convention, and it lives in the
server's `[ffe] nested_components`, applied at read time where it can be changed
after the fact and where the count of what it removed is reported.

The measurement behind that: on House A, 179 of 647 instances had a
super-component, and the same-category test doors use would have caught 10 of
them -- an item's parent is usually in a DIFFERENT category (87 furniture
components of casework, 70 generic models inside electrical fixtures). Nor does
the doors discriminator transfer: 97.8% of those components named a room, where
a nested door component named none.

ASCII only, and no em-dashes: IronPython 2.7 will not parse a file containing
one, not even inside a docstring.
"""

from room_m.utils.generic import (
    element_id_str,
    elements_in_phase,
    phase_by_name,
)

from duHast.Revit.Family.family_instance_facts import get_item_facts, get_placement_type


# the placement types that stand on a face or along a line, and how far off it their room is looked for (mm)
_OFF_A_FACE = ("CurveBased", "WorkPlaneBased")
_PROBE_MM = 100.0
_PROBE_FAR_MM = 300.0


def items_in_phase(doc, phase_name, categories):
    """The ids of every instance of `categories` that exists in `phase_name`.

    The RANGE test, not the equality test rooms use -- an item is placed in one
    phase and may be demolished in a later one, so it exists across a span, the
    same shape a door or a window has. Running items through the room predicate
    would return nothing, silently, which is the failure that cost five empty
    pushes to find and is written down here for the fourth time rather than
    assumed to be common knowledge.

    Unioned across nine categories where an opening filters one, which is the
    only structural difference. `elements_in_phase` raises on an unknown phase
    name, and that guard is the one thing standing between a typo and another
    empty snapshot -- so it is called per category rather than guarded once and
    bypassed."""
    allowed = set()
    for category in categories:
        allowed |= elements_in_phase(doc, phase_name, category)
    return allowed


def item_facts(doc, phase_name, categories, identify_by="room", progress_callback=None):
    """`{item id: {"room", "owner_spaces", "category", "family_name", "host", "placement_type", "unique_id", "mirrored"}}` for every instance of
    `categories` (duHast `get_item_facts`), with every id as the string the wire uses. `progress_callback` is duHast's
    (`update(count, total, message=None)`), told how far the walk is.

    **ONE spatial reference, not two.** `identify_by` picks which: `"room"` (the default)
    reads `get_Room(phase)`, for a document that holds the rooms FF&E serves; `"space"`
    reads `get_Space(phase)`, for a services model that holds Spaces and no Room elements
    at all. Never both per instance: this walk is already the slow half of a push (House A
    alone is 647 Revit calls). `owner_spaces` is a list on the wire even though this only
    ever populates zero or one, following `owner_rooms`'s shape.

    The category is `instance.Category.Name` ("Furniture", not "OST_Furniture"): what a
    `?category=` filter is written against. Family name and host are read from Revit because
    the export carries neither (probed on a large real export); absent means unread.

    **`placement_type` and `unique_id` are read the same way** (duHast `get_item_facts`, 2026-11-28), and for
    the same reason: the export has neither. The placement type is the family's `FamilyPlacementType`
    (`OneLevelBased`, `WorkPlaneBased`, `OneLevelBasedHosted`, `CurveBased`, ...). The room-state audit needs it
    **beside `host`, not instead of it**: measured on a real model, the placement type alone would accept about
    90 face-hosted work-plane items and `host` alone would accept the wall-hosted and line-based ones, whose
    `Host` is empty. The `unique_id` is what a placed element is known by across saves. **An older duHast returns
    neither key**, so both are read with `.get` and an absent one stays absent: the audit then flags the item
    `unsupported_host` rather than guessing."""
    if identify_by not in ("room", "space"):
        raise ValueError("identify_by must be 'room' or 'space', got {!r}".format(identify_by))
    # `mirrored` is duHast's too (2026-12-06), read with `.get` like the two above: absent means not known.
    phase = phase_by_name(doc, phase_name)
    facts = {}
    # Only passed when asked for: an older duHast's `get_item_facts` has no such argument (the caller falls back
    # on that TypeError, `room_m.ffe_freshness.is_missing_progress`).
    extra = {} if progress_callback is None else {"progress_callback": progress_callback}
    for item_id, found in get_item_facts(doc, phase, categories, identify_by, **extra).items():
        reference = None if found["reference"] is None else str(found["reference"])
        host = found["host"]
        if host is not None:
            host = {"kind": host["kind"], "id": str(host["id"]), "face_hosted": host["face_hosted"]}
        facts[str(item_id)] = {
            "room": reference if identify_by == "room" else None,
            "owner_spaces": [reference] if identify_by == "space" and reference else [],
            "category": found["category"],
            "family_name": found["family_name"],
            "host": host,
            "placement_type": found.get("placement_type"),
            "unique_id": found.get("unique_id"),
            "mirrored": found.get("mirrored"),
        }
    # Revit answers `get_Room` for a line on a face with the room on the OTHER side of the host (measured on House A,
    # 2027-01-02: four wall faces of one room and its floor, each given the neighbour), and with none for one on a
    # ceiling above the room's upper limit. So a face or line based item is asked again just off its face.
    if identify_by == "room":
        placed = dict(
            (item_id, f["room"]) for item_id, f in facts.items() if f["placement_type"] in _OFF_A_FACE)
        if placed:
            for item_id, room_id in rooms_off_face(doc, phase, placed).items():
                facts[item_id]["room"] = room_id
    # A face or line based item's height is measured from where it IS against its ROOM's level. A line may have no
    # `Elevation from Level` and no level at all, and a family placed on a face through the API reads 0.0 there while
    # standing at the face's height (measured, Revit 2026). Only walked when such an item is in a room.
    measured = [f for f in facts.values() if f["placement_type"] in _OFF_A_FACE and f["room"]]
    if measured:
        elevations = room_level_elevations_mm(doc)
        for f in measured:
            f["room_level_z_mm"] = elevations.get(f["room"])
    return facts


def rooms_off_face(doc, phase, placed):
    """`{item id: room id}` for the items of `placed` (`{item id: the room get_Room answered, or None}`) whose room just
    off their face is another one, or is one where `get_Room` had none (`_room_off_face`)."""
    from Autodesk.Revit.DB import FamilyInstance, FilteredElementCollector

    found = {}
    for instance in FilteredElementCollector(doc).OfClass(FamilyInstance):
        item_id = element_id_str(instance.Id)
        if item_id not in placed:
            continue
        other = _room_off_face(doc, phase, instance, placed[item_id])
        if other is not None and other != placed[item_id]:
            found[item_id] = other
    return found


def _room_off_face(doc, phase, instance, answered):
    """The id of the room just off this face or line based instance, or None to keep what `get_Room` answered
    (`answered`).

    The probe is along the instance's own Z, which is the face's normal pointing away from its host. **A family with a
    room calculation point is left alone**: its author said where its room is. **So is an item with no room off its
    face**: a ceiling fitting's normal can point up, out of the room, and Revit's answer is then the right one
    (House A: 50 such items). Of the 300 face and line based items there, this changes only one that had no room."""
    try:
        if instance.HasSpatialElementCalculationPoint:
            return None
        curve = getattr(instance.Location, "Curve", None)
        point = curve.Evaluate(0.5, True) if curve is not None else instance.Location.Point
        normal = instance.GetTotalTransform().BasisZ
        # further out only for an item with no room: a ceiling may sit above its room's upper limit
        for offset_mm in (_PROBE_MM,) if answered else (_PROBE_MM, _PROBE_FAR_MM):
            room = doc.GetRoomAtPoint(point + normal * (offset_mm / 304.8), phase)
            if room is not None:
                return element_id_str(room.Id)
    except Exception:
        # an instance with no point, curve or transform
        return None
    return None


def room_of(doc, phase, instance, answered):
    """The room of one instance as the push will read it: `answered` (what `get_Room` said) but for a face or line
    based one, which is asked again just off its face."""
    if get_placement_type(instance) in _OFF_A_FACE:
        return _room_off_face(doc, phase, instance, answered) or answered
    return answered


def instances_by_room(doc, phase, categories, allowed_ids=None):
    """`{room id: [instances]}` of the family instances of `categories` in `phase`, by the same reading of a face or
    line based item's room as `item_facts`. What acts on a room's contents must ask this and not `get_Room`: the server
    holds the room the push reported, and an update that looked for the item anywhere else would not find it
    (measured on House A: "element is no longer in the room, so it was not moved" for a line that had not left it)."""
    from Autodesk.Revit.DB import ElementCategoryFilter, FamilyInstance, FilteredElementCollector

    by_room = {}
    for category in categories:
        collector = FilteredElementCollector(doc).OfClass(FamilyInstance).WherePasses(ElementCategoryFilter(category))
        for instance in collector:
            if allowed_ids is not None and int(element_id_str(instance.Id)) not in allowed_ids:
                continue
            try:
                room = instance.get_Room(phase)
                room_id = None if room is None else element_id_str(room.Id)
            except Exception:
                room_id = None
            room_id = room_of(doc, phase, instance, room_id)
            if room_id is not None:
                by_room.setdefault(room_id, []).append(instance)
    return by_room


def room_level_elevations_mm(doc):
    """`{room id: elevation of the room's level, mm}` against the project origin (`Level.ProjectElevation`, the datum the
    export's points are in; `Level.Elevation` is a shared coordinate). A room whose level cannot be read is left out."""
    from duHast.Revit.Rooms.rooms import get_all_placed_rooms
    from room_m.utils.generic import element_id_str

    out = {}
    for room in get_all_placed_rooms(doc):
        try:
            out[element_id_str(room.Id)] = room.Level.ProjectElevation * 304.8
        except Exception:
            continue
    return out
