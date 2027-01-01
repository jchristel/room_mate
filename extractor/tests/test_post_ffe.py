"""How an item's Revit facts reach the wire (`post_ffe.translate_item`, `utils.items.item_facts`): the family's
placement type and the instance's UniqueId, both from duHast's `get_item_facts`, and what an older duHast that
returns neither does. Stdlib unittest, CPython."""

import os
import sys
import types
import unittest

ROOM_M = os.path.join(os.path.dirname(__file__), "..", "pyRevit", "room_m")
sys.path.insert(0, os.path.join(ROOM_M, ".."))

# `post_common` loads .NET assemblies at import (the HTTP client); CPython has none, and nothing here sends a request.
from unittest import mock  # noqa: E402

for _name in ("clr", "System", "System.IO", "System.IO.Compression", "System.Net", "System.Net.Http",
              "System.Net.Http.Headers", "System.Text"):
    sys.modules.setdefault(_name, mock.MagicMock())

from room_m import post_ffe  # noqa: E402


def export_item(item_id="42"):
    return {
        "instance_properties": {"id": item_id},
        "type_properties": {"id": "7", "name": "Queen"},
        "level": {"id": "1"},
        "location_point": {"translation_coord": {"x": 1000.0, "y": 2000.0}},
    }


def contribution(facts):
    return {"facts": {"42": facts}}


class ItemFactsOnTheWire(unittest.TestCase):
    def test_placement_type_and_unique_id_ride_the_item(self):
        facts = {"room": "9", "category": "Furniture", "family_name": "Bed", "host": None,
                 "placement_type": "OneLevelBased", "unique_id": "abc-0001", "mirrored": False}
        out = post_ffe.translate_item(export_item(), contribution(facts))
        self.assertEqual("OneLevelBased", out["placement_type"])
        self.assertEqual("abc-0001", out["unique_id"])
        self.assertIs(False, out["mirrored"])

    def test_an_older_duhast_leaves_both_absent_rather_than_guessing(self):
        facts = {"room": "9", "category": "Furniture", "family_name": "Bed", "host": None}
        out = post_ffe.translate_item(export_item(), contribution(facts))
        self.assertIsNone(out["mirrored"])
        self.assertIsNone(out["placement_type"])
        self.assertIsNone(out["unique_id"])

    def test_an_item_with_no_facts_at_all_still_translates(self):
        out = post_ffe.translate_item(export_item(), {"facts": {}})
        self.assertIsNone(out["placement_type"])
        self.assertIsNone(out["unique_id"])


class LineBasedCurve(unittest.TestCase):
    def test_both_ends_ride_the_item_in_feet(self):
        item = export_item()
        item["location_curve"] = {"start_point": {"x": 304.8, "y": 0.0, "z": 5.0}, "end_point": {"x": 609.6, "y": 304.8, "z": 5.0}}
        out = post_ffe.translate_item(item, {"facts": {}})
        self.assertEqual({"start": {"x": 1.0, "y": 0.0}, "end": {"x": 2.0, "y": 1.0}, "height_mm": None}, out["curve"])

    def test_the_height_is_above_the_rooms_level_and_a_sloping_line_has_none(self):
        item = export_item()
        item["location_curve"] = {"start_point": {"x": 0.0, "y": 0.0, "z": 3100.0}, "end_point": {"x": 304.8, "y": 0.0, "z": 3100.0}}
        facts = contribution({"room": "9", "room_level_z_mm": 3000.0})
        self.assertEqual(100.0, post_ffe.translate_item(item, facts)["curve"]["height_mm"])
        item["location_curve"]["end_point"]["z"] = 3200.0
        self.assertIsNone(post_ffe.translate_item(item, facts)["curve"]["height_mm"])

    def test_a_point_item_has_none_and_half_a_curve_is_none(self):
        self.assertIsNone(post_ffe.translate_item(export_item(), {"facts": {}})["curve"])
        item = export_item()
        item["location_curve"] = {"start_point": {"x": 1.0, "y": 2.0}}
        self.assertIsNone(post_ffe.translate_item(item, {"facts": {}})["curve"])


class MeasuredHeight(unittest.TestCase):
    def test_the_height_is_where_the_item_is_above_its_rooms_level(self):
        item = export_item()
        item["location_point"]["translation_coord"]["z"] = 6115.0
        out = post_ffe.translate_item(item, contribution({"room": "9", "room_level_z_mm": 3395.0}))
        self.assertEqual(2720.0, out["height_mm"])
        self.assertIsNone(post_ffe.translate_item(item, contribution({"room": "9"}))["height_mm"])


def stand_in_for_duhast():
    """Put what `utils.items` imports at its top into `sys.modules`, for a run without Revit."""
    for name, attrs in (("duHast", {}), ("duHast.Revit", {}), ("duHast.Revit.Family", {}),
                        ("duHast.Revit.Family.family_instance_facts", {"get_item_facts": None, "get_placement_type": None}),
                        ("room_m.utils.generic", {"element_id_str": str, "elements_in_phase": None,
                                                  "phase_by_name": None})):
        module = types.ModuleType(name)
        for key, value in attrs.items():
            setattr(module, key, value)
        sys.modules.setdefault(name, module)


class ItemFactsReading(unittest.TestCase):
    """`item_facts` over a stand-in for duHast's `get_item_facts`, which Revit-less CPython cannot import."""

    def run_with(self, found, off_face=None):
        stand_in_for_duhast()
        from room_m.utils import items

        with mock.patch.object(items, "phase_by_name", lambda doc, name: object()), \
                mock.patch.object(items, "room_level_elevations_mm", lambda doc: {"9": 3395.0, "12": 6000.0}), \
                mock.patch.object(items, "rooms_off_face", lambda doc, phase, placed: off_face or {}), \
                mock.patch.object(items, "get_item_facts", lambda doc, phase, categories, identify_by: found):
            return items.item_facts(None, "New Construction", [])

    def test_both_are_passed_through_as_strings(self):
        facts = self.run_with({101: {"reference": 9, "category": "Furniture", "family_name": "Bed", "host": None,
                                     "placement_type": "WorkPlaneBased", "unique_id": "u-101", "mirrored": True}})
        self.assertEqual("WorkPlaneBased", facts["101"]["placement_type"])
        self.assertEqual("u-101", facts["101"]["unique_id"])
        self.assertEqual(3395.0, facts["101"]["room_level_z_mm"], "a face based item in a room gets its room's level")
        self.assertIs(True, facts["101"]["mirrored"])

    def test_a_duhast_without_them_gives_none_not_a_key_error(self):
        facts = self.run_with({101: {"reference": 9, "category": "Furniture", "family_name": "Bed", "host": None}})
        self.assertIsNone(facts["101"]["placement_type"])
        self.assertIsNone(facts["101"]["unique_id"])

    def test_the_room_off_the_face_replaces_the_one_get_room_gave_and_the_height_follows_it(self):
        facts = self.run_with({101: {"reference": 9, "category": "Furniture", "family_name": "Flashing", "host": None,
                                     "placement_type": "CurveBased"}}, off_face={"101": "12"})
        self.assertEqual("12", facts["101"]["room"])
        self.assertEqual(6000.0, facts["101"]["room_level_z_mm"])


class Vector(object):
    def __init__(self, x):
        self.x = x

    def __add__(self, other):
        return Vector(self.x + other.x)

    def __mul__(self, factor):
        return Vector(self.x * factor)


class RoomsOffAFace(unittest.TestCase):
    """`rooms_off_face` over a model of one axis: the face is at 0 and faces +x, and rooms are spans of it (mm)."""

    def read(self, rooms, placed, calculation_point=False):
        stand_in_for_duhast()
        from room_m.utils import items

        instance = types.SimpleNamespace(
            Id=101, HasSpatialElementCalculationPoint=calculation_point,
            Location=types.SimpleNamespace(Point=Vector(0.0)),
            GetTotalTransform=lambda: types.SimpleNamespace(BasisZ=Vector(1.0)))

        def room_at(point, phase):
            for room_id, low, high in rooms:
                if low <= point.x * 304.8 <= high:
                    return types.SimpleNamespace(Id=room_id)
            return None

        collector = mock.Mock()
        collector.return_value.OfClass.return_value = [instance]
        revit = types.ModuleType("Autodesk.Revit.DB")
        revit.FamilyInstance, revit.FilteredElementCollector = object, collector
        modules = {"Autodesk": types.ModuleType("Autodesk"), "Autodesk.Revit": types.ModuleType("Autodesk.Revit"),
                   "Autodesk.Revit.DB": revit}
        with mock.patch.dict(sys.modules, modules), mock.patch.object(items, "element_id_str", str):
            return items.rooms_off_face(types.SimpleNamespace(GetRoomAtPoint=room_at), None, placed)

    def test_the_room_off_the_face_wins_over_the_one_behind_it(self):
        self.assertEqual({"101": "11"}, self.read([("11", 0, 2000)], {"101": "12"}))
        self.assertEqual({}, self.read([("11", 0, 2000)], {"101": "11"}))

    def test_no_room_off_the_face_keeps_revits_answer(self):
        self.assertEqual({}, self.read([("12", -2000, -1)], {"101": "12"}))

    def test_only_an_item_with_no_room_is_looked_for_further_out(self):
        ceiling = [("11", 250, 2000)]
        self.assertEqual({"101": "11"}, self.read(ceiling, {"101": None}))
        self.assertEqual({}, self.read(ceiling, {"101": "12"}))

    def test_a_family_with_a_room_calculation_point_is_left_alone(self):
        self.assertEqual({}, self.read([("11", 0, 2000)], {"101": "12"}, calculation_point=True))

    def test_what_acts_on_a_room_reads_it_the_same_way(self):
        """`instances_by_room`: a line behind whose face is room 12 is in room 11, a level based item stays put, and one
        with no room anywhere is in none."""
        stand_in_for_duhast()
        from room_m.utils import items

        def instance(item_id, placement, answered):
            return types.SimpleNamespace(
                Id=item_id, placement=placement, HasSpatialElementCalculationPoint=False,
                Location=types.SimpleNamespace(Point=Vector(0.0)),
                GetTotalTransform=lambda: types.SimpleNamespace(BasisZ=Vector(1.0)),
                get_Room=lambda phase: types.SimpleNamespace(Id=answered) if answered else None)

        placed = [instance(101, "CurveBased", "12"), instance(102, "OneLevelBased", "12"),
                  instance(103, "OneLevelBased", None), instance(104, "CurveBased", "12")]
        collector = mock.Mock()
        collector.return_value.OfClass.return_value.WherePasses.return_value = placed
        revit = types.ModuleType("Autodesk.Revit.DB")
        revit.FamilyInstance, revit.FilteredElementCollector = object, collector
        revit.ElementCategoryFilter = lambda category: category
        modules = {"Autodesk": types.ModuleType("Autodesk"), "Autodesk.Revit": types.ModuleType("Autodesk.Revit"),
                   "Autodesk.Revit.DB": revit}
        doc = types.SimpleNamespace(GetRoomAtPoint=lambda point, phase: types.SimpleNamespace(Id="11"))
        with mock.patch.dict(sys.modules, modules), mock.patch.object(items, "element_id_str", str), \
                mock.patch.object(items, "get_placement_type", lambda i: i.placement):
            by_room = items.instances_by_room(doc, None, ["furniture"], set([101, 102, 103]))
        self.assertEqual({"11": [101], "12": [102]}, dict((room, [i.Id for i in found]) for room, found in by_room.items()))


if __name__ == "__main__":
    unittest.main()
