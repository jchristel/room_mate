"""The arithmetic of `room_m.apply_geometry`. Stdlib unittest, CPython."""

import math
import os
import sys
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "pyRevit"))

from room_m import apply_geometry as g  # noqa: E402


def item(x=1000.0, y=2000.0, fx=1.0, fy=0.0, family="Bed", type_name="Single"):
    return {"x_mm": x, "y_mm": y, "facing_x": fx, "facing_y": fy, "family_name": family, "type_name": type_name}


def rule(head=(10.0, 4.0), rotation=0.0, leader=True, vp="floor plan", family="Bed", type_name="Single"):
    return {
        "key": {"type_code": family, "viewport_type": vp},
        "placement": {"head": {"x": head[0], "y": head[1]}, "rotation": rotation, "has_leader": leader},
    }


class TagPlacement(unittest.TestCase):
    def test_paper_millimetres_become_model_millimetres_at_the_scale(self):
        p = g.tag_placement(item(), rule(head=(20.0, 0.0)), 50)
        self.assertAlmostEqual(p["head"][0], 1000.0 + 1000.0)
        self.assertAlmostEqual(p["head"][1], 2000.0)

    def test_the_offset_turns_with_the_facing(self):
        # facing +Y: x along the facing is +Y, y to the left is -X
        p = g.tag_placement(item(fx=0.0, fy=1.0), rule(head=(10.0, 4.0)), 100)
        self.assertAlmostEqual(p["head"][0], 1000.0 - 400.0)
        self.assertAlmostEqual(p["head"][1], 2000.0 + 1000.0)

    def test_rotation_is_relative_to_the_facing(self):
        p = g.tag_placement(item(fx=0.0, fy=1.0), rule(rotation=0.5), 50)
        self.assertAlmostEqual(p["rotation"], math.pi / 2 + 0.5)

    def test_no_scale_gives_no_placement(self):
        self.assertIsNone(g.tag_placement(item(), rule(), None))
        self.assertIsNone(g.tag_placement(item(), rule(), 0))

    def test_elbow_and_end_follow_the_head(self):
        r = rule()
        r["placement"]["elbow"] = {"x": 5.0, "y": 0.0}
        r["placement"]["end"] = {"x": 1.0, "y": 1.0}
        p = g.tag_placement(item(), r, 10)
        self.assertAlmostEqual(p["elbow"][0], 1050.0)
        self.assertAlmostEqual(p["end"][1], 2010.0)

    def test_an_item_with_no_facing_is_not_rotated(self):
        self.assertEqual(g.facing_angle(item(fx=0.0, fy=0.0)), 0.0)


def room_rule(head=(20.0, 10.0), vp="floor plan"):
    return {
        "tag_kind": "room",
        "key": {"type_code": "", "viewport_type": vp},
        "placement": {"head": {"x": head[0], "y": head[1]}, "rotation": 0.0, "has_leader": False},
    }


class HostedFaces(unittest.TestCase):
    def test_a_line_needs_all_four_numbers_and_a_length(self):
        line = {"start_x_mm": 0, "start_y_mm": 0, "end_x_mm": 200, "end_y_mm": 0}
        self.assertEqual(((0.0, 0.0), (200.0, 0.0)), g.line_ends({"line": line}))
        self.assertIsNone(g.line_ends({}))
        self.assertIsNone(g.line_ends({"line": {"start_x_mm": 0}}))
        self.assertIsNone(g.line_ends({"line": dict(line, end_x_mm=0)}))

    def test_a_ceiling_or_floor_face_is_read_from_the_task(self):
        self.assertEqual(("ceiling", 2700.0), g.face_plan({"host_face": {"kind": "ceiling", "height_mm": 2700}}))
        self.assertEqual(("floor", 0.0), g.face_plan({"host_face": {"kind": "floor", "height_mm": "0.0"}}))
        self.assertEqual(("level", 0.0), g.face_plan({"host_face": {"kind": "level", "height_mm": 0}}))
        self.assertEqual(("wall", 1100.0), g.face_plan({"host_face": {"kind": "wall", "height_mm": 1100}}))

    def test_anything_else_is_not_a_face_and_no_height_is_guessed(self):
        for face in (None, "ceiling", {}, {"kind": "roof", "height_mm": 1}, {"kind": "ceiling"},
                     {"kind": "ceiling", "height_mm": "x"}, {"kind": "ceiling", "height_mm": float("nan")}):
            self.assertIsNone(g.face_plan({"host_face": face}), face)
        self.assertIsNone(g.face_plan({}))

    def test_an_item_the_server_leaves_out_says_why_and_any_other_says_nothing(self):
        self.assertEqual("it is a line based family", g.unplaced_reason({"unplaced": {"kind": "line_based", "why": "it is a line based family"}}))
        self.assertEqual("line_based", g.unplaced_reason({"unplaced": {"kind": "line_based"}}))
        self.assertIsNotNone(g.unplaced_reason({"unplaced": {}}))
        self.assertIsNone(g.unplaced_reason({}))
        self.assertIsNone(g.unplaced_reason({"unplaced": None}))

    def test_the_direction_is_the_facing_and_an_item_with_none_runs_along_x(self):
        self.assertEqual((0.0, -1.0), g.face_direction({"facing_x": 0.0, "facing_y": -1.0}))
        self.assertEqual((1.0, 0.0), g.face_direction({}))
        self.assertEqual((1.0, 0.0), g.face_direction({"facing_x": 0.0, "facing_y": 0.0}))


class RoomTags(unittest.TestCase):
    def test_a_room_rule_is_the_rooms_by_viewport_type_alone(self):
        rules = [room_rule(), room_rule(vp="elevation"), rule()]
        self.assertEqual(len(g.room_rules(rules, "Floor Plan")), 1)

    def test_the_offset_is_in_the_plans_axes_from_the_rooms_point(self):
        p = g.tag_placement(g.room_like(1000.0, 2000.0), room_rule(head=(20.0, 10.0)), 50)
        self.assertAlmostEqual(p["head"][0], 2000.0)
        self.assertAlmostEqual(p["head"][1], 2500.0)
        self.assertAlmostEqual(p["rotation"], 0.0)

    def test_in_a_turned_plan_the_offset_turns_with_the_view(self):
        p = g.tag_placement(g.room_like(1000.0, 2000.0, 90.0), room_rule(head=(20.0, 10.0)), 50)
        self.assertAlmostEqual(p["head"][0], 1000.0 - 500.0)
        self.assertAlmostEqual(p["head"][1], 2000.0 + 1000.0)


class Turns(unittest.TestCase):
    def test_a_direction_turns_about_the_vertical_and_keeps_its_z(self):
        v = g.turn_xy([1.0, 0.0, -1.0], 30.0)
        self.assertAlmostEqual(v[0], math.cos(math.radians(30.0)))
        self.assertAlmostEqual(v[1], 0.5)
        self.assertEqual(v[2], -1.0)
        self.assertEqual([1.0, 2.0, 3.0], g.turn_xy([1.0, 2.0, 3.0], 0.0))

    def test_aim_xy_turns_the_view_to_the_heading_at_its_own_pitch(self):
        # looking east and down at 45 degrees, up is up and a little west
        forward, up = g.aim_xy([1.0, 0.0, -1.0], [-1.0, 0.0, 1.0], [0.0, 5.0])
        self.assertAlmostEqual(0.0, forward[0])
        self.assertAlmostEqual(1.0, forward[1])
        self.assertEqual(-1.0, forward[2])
        self.assertAlmostEqual(0.0, up[0])
        self.assertAlmostEqual(-1.0, up[1])
        self.assertEqual(1.0, up[2])

    def test_aim_xy_gives_a_view_looking_straight_down_45_degrees_and_ignores_no_heading(self):
        forward, _ = g.aim_xy([0.0, 0.0, -2.0], [0.0, 1.0, 0.0], [1.0, 0.0])
        self.assertEqual([2.0, 0.0, -2.0], forward)
        self.assertEqual(([1.0, 0.0, -1.0], [0.0, 0.0, 1.0]), g.aim_xy([1.0, 0.0, -1.0], [0.0, 0.0, 1.0], [0.0, 0.0]))

    def test_a_turned_box_reaches_past_its_unturned_corners(self):
        lo, hi = g.turned_extent([0.0, 0.0], [4.0, 2.0], 90.0)
        for got, want in zip(lo + hi, [1.0, -1.0, 3.0, 3.0]):
            self.assertAlmostEqual(want, got)
        self.assertEqual(([0.0, 0.0], [4.0, 2.0]), g.turned_extent([0.0, 0.0], [4.0, 2.0], 0.0))


class Viewports(unittest.TestCase):
    def test_centre_is_converted_from_mm(self):
        c = g.viewport_centre_ft({"centre_point": {"x": 304.8, "y": 609.6}})
        self.assertAlmostEqual(c[0], 1.0)
        self.assertAlmostEqual(c[1], 2.0)

    def test_crop_never_shrinks_below_the_room(self):
        vp = {"view": {"bounding_box": {"min": {"x": 0, "y": 0}, "max": {"x": 3000, "y": 2000}}}}
        self.assertEqual(g.crop_size_mm(vp, 4000, 1000), (4000, 2000))

    def test_crop_reads_flat_fields_too(self):
        vp = {"view": {"bounding_box": {"min_x": 0, "min_y": 0, "max_x": 10, "max_y": 20}}}
        self.assertEqual(g.crop_size_mm(vp), (10, 20))

    def test_no_crop_exported(self):
        self.assertIsNone(g.crop_size_mm({"view": {}}))

    def test_scale(self):
        self.assertEqual(g.viewport_scale({"view": {"view_scale": 50}}), 50)
        self.assertIsNone(g.viewport_scale({"view": {"view_scale": 0}}))


class AnnotationCrop(unittest.TestCase):
    def test_on_with_its_offsets_off_with_none_and_unread_as_none(self):
        offsets = {"left": 3.0, "right": 3.0, "top": 3.0, "bottom": 3.0}
        on = {"view": {"annotation_crop_active": True, "annotation_crop_offsets": offsets}}
        self.assertEqual((True, offsets), g.annotation_crop_of(on))
        off = {"view": {"annotation_crop_active": False, "annotation_crop_offsets": None}}
        self.assertEqual((False, None), g.annotation_crop_of(off))
        self.assertIsNone(g.annotation_crop_of({"view": {"view_scale": 50}}), "a template exported before it was read")
        self.assertIsNone(g.annotation_crop_of(None))


class ViewportLabel(unittest.TestCase):
    def test_the_title_offset_and_line_length_come_back_in_feet(self):
        offset, length = g.viewport_label_ft({"label_offset": {"x": 304.8, "y": 609.6}, "label_line_length": 152.4})
        self.assertAlmostEqual(1.0, offset[0])
        self.assertAlmostEqual(2.0, offset[1])
        self.assertAlmostEqual(0.5, length)

    def test_a_viewport_exported_before_the_title_was_has_neither(self):
        self.assertEqual((None, None), g.viewport_label_ft({"centre_point": {"x": 1, "y": 2}}))
        self.assertEqual((None, None), g.viewport_label_ft(None))


class ElevationHead(unittest.TestCase):
    def test_the_head_is_the_items_point_moved_along_the_views_right_and_up(self):
        # an elevation looking along +y: right is +x, up is +z; 304.8 mm is a foot
        head = g.elevation_head_ft((10.0, 20.0, 1.0), (1, 0, 0), (0, 0, 1), [304.8, 609.6])
        self.assertEqual((11.0, 20.0, 3.0), tuple(round(v, 9) for v in head))
        # looking along -y the viewer's right is -x
        head = g.elevation_head_ft((10.0, 20.0, 0.0), (-1, 0, 0), (0, 0, 1), [304.8, 0.0])
        self.assertEqual((9.0, 20.0, 0.0), tuple(round(v, 9) for v in head))

    def test_a_rule_from_the_centre_starts_at_the_middle_of_the_box_and_an_older_one_at_the_point(self):
        # three towel rails share one insertion point at the level; only their boxes are at their heights
        point = (10.0, 20.0, 0.0)
        box = ((9.0, 19.9, 2.8), (11.0, 20.1, 3.2))
        self.assertEqual((10.0, 20.0, 3.0), g.elevation_reference_ft({"from_centre": True}, point, box))
        self.assertEqual(point, g.elevation_reference_ft({}, point, box))
        self.assertEqual(point, g.elevation_reference_ft({"from_centre": False}, point, None))
        # from the centre with no box: no place the rule measured
        self.assertIsNone(g.elevation_reference_ft({"from_centre": True}, point, None))


class ElevationBottom(unittest.TestCase):
    def test_the_offset_is_honoured_unless_the_task_says_otherwise(self):
        self.assertEqual(9.0, g.elevation_bottom_ft(10.0, -1.0))
        self.assertEqual(10.5, g.elevation_bottom_ft(10.0, 0.5))
        self.assertEqual(10.0, g.elevation_bottom_ft(10.0, None))

    def test_an_ignored_offset_starts_at_the_level_either_way(self):
        self.assertEqual(10.0, g.elevation_bottom_ft(10.0, -1.0, True))
        self.assertEqual(10.0, g.elevation_bottom_ft(10.0, 0.5, True))


class MarkerSlots(unittest.TestCase):
    WEST, NORTH, EAST, SOUTH = (-1.0, 0.0), (0.0, 1.0), (1.0, 0.0), (0.0, -1.0)
    ROUND = [WEST, NORTH, EAST, SOUTH]

    def slots(self, indices, looks, maximum, numbered_for=None):
        return g.marker_slots(indices, looks, maximum, numbered_for)

    def test_a_set_on_a_marker_of_eight_keeps_the_servers_slots(self):
        self.assertEqual(self.slots([0, 2, 4, 6], self.ROUND, 8, 8), [0, 2, 4, 6])

    def test_a_set_on_a_marker_of_four_takes_each_quarter_turn(self):
        self.assertEqual(self.slots([0, 2, 4, 6], self.ROUND, 4, 8), [0, 1, 2, 3])

    def test_a_template_of_eight_goes_on_a_marker_of_four(self):
        self.assertEqual(self.slots([0, 2, 4, 6], self.ROUND, 4), [0, 1, 2, 3])

    def test_two_views_of_eight_are_told_apart_by_how_they_look(self):
        # 0 and 2 a quarter turn apart: on a marker of four, 2 would look the opposite way
        self.assertEqual(self.slots([0, 2], [self.WEST, self.NORTH], 4), [0, 1])

    def test_two_views_of_four_looking_opposite_ways_stay(self):
        self.assertEqual(self.slots([0, 2], [self.WEST, self.EAST], 4), [0, 2])

    def test_a_template_of_four_goes_on_a_marker_of_eight(self):
        self.assertEqual(self.slots([0, 1, 2, 3], self.ROUND, 8), [0, 2, 4, 6])

    def test_a_template_stays_on_a_marker_of_its_own_size(self):
        self.assertEqual(self.slots([0, 1, 2, 3], self.ROUND, 4), [0, 1, 2, 3])
        self.assertEqual(self.slots([0, 2, 4, 6], self.ROUND, 8), [0, 2, 4, 6])

    def test_walls_a_little_off_square_do_not_change_the_answer(self):
        looks = [self.WEST, (0.2, 0.98)]
        self.assertEqual(self.slots([0, 2], looks, 4), [0, 1])
        self.assertEqual(self.slots([0, 1], looks, 4), [0, 1])

    def test_a_lone_view_takes_a_slot_the_marker_has(self):
        self.assertEqual(self.slots([6], [self.SOUTH], 4), [0])
        self.assertEqual(self.slots([2], [self.NORTH], 4), [2])

    def test_a_view_between_the_quarters_has_no_slot_on_a_marker_of_four(self):
        self.assertEqual(self.slots([0, 5], [self.WEST, (0.707, -0.707)], 4), [0, 5])


class Mirroring(unittest.TestCase):
    def test_only_a_stated_difference_asks_for_a_mirror(self):
        self.assertTrue(g.wants_mirror({"mirrored": True}, False))
        self.assertTrue(g.wants_mirror({"mirrored": False}, True))
        self.assertFalse(g.wants_mirror({"mirrored": True}, True))
        self.assertFalse(g.wants_mirror({}, True))
        self.assertFalse(g.wants_mirror({"mirrored": None}, False))


class CopiedParameters(unittest.TestCase):
    def test_only_a_named_value_is_written_in_the_order_listed(self):
        item = {"parameters": [
            {"name": "WIDTH_BVN", "value": "1182.0"},
            {"name": "", "value": "x"},
            {"name": "Mark", "value": None},
            {"name": "Note", "value": "  "},
            "not a record",
            {"name": "Void_Width", "value": 930},
        ]}
        self.assertEqual([("WIDTH_BVN", "1182.0"), ("Void_Width", "930")], g.parameters_to_write(item))

    def test_a_yes_no_value_is_a_number_and_anything_else_is_not(self):
        self.assertEqual(1, g.yes_no_value("Yes"))
        self.assertEqual(0, g.yes_no_value(" no "))
        self.assertIsNone(g.yes_no_value("1182.0"))

    def test_an_item_without_parameters_writes_nothing(self):
        self.assertEqual([], g.parameters_to_write({}))
        self.assertEqual([], g.parameters_to_write({"parameters": None}))


class PlacementHeight(unittest.TestCase):
    def test_an_instance_on_a_level_is_placed_at_no_offset_from_it(self):
        # The level's elevation passed here put a table 113 m above its floor.
        self.assertEqual(g.placement_z_ft(False, 371.4), 0.0)

    def test_a_wall_hosted_one_is_placed_at_the_levels_own_height(self):
        self.assertEqual(g.placement_z_ft(True, 11.5), 11.5)

    def test_the_height_an_item_records_is_read_from_either_parameter(self):
        def with_properties(**values):
            return {"properties": [{"name": n.replace("_", " "), "value": v} for n, v in values.items()]}

        self.assertEqual(g.recorded_height_mm(with_properties(Offset_from_Host="900.000", Elevation_from_Level="1.0")), 900.0)
        self.assertEqual(g.recorded_height_mm(with_properties(Elevation_from_Level="2700.0")), 2700.0)
        self.assertIsNone(g.recorded_height_mm(with_properties(Elevation_from_Level="None")))
        self.assertIsNone(g.recorded_height_mm({}))

    def test_an_instance_not_at_its_height_is_said(self):
        note = g.height_note(item(), 0.0, 113195.0 / g.MM_PER_FT)
        self.assertIn("is 113195 mm from its level and belongs at 0 mm", note)
        self.assertIn("belongs at 910 mm", g.height_note(item(), 910.0, 0.0))

    def test_an_instance_at_its_height_is_not(self):
        self.assertIsNone(g.height_note(item(), 910.0, 910.0 / g.MM_PER_FT))
        self.assertIsNone(g.height_note(item(), None, 0.0))

    def test_no_parameter_to_read_matters_only_when_a_height_was_wanted(self):
        self.assertIsNone(g.height_note(item(), 0.0, None))
        self.assertIsNone(g.height_note(item(), None, None))
        self.assertIn("has no height to set", g.height_note(item(), 910.0, None))

if __name__ == "__main__":
    unittest.main()
