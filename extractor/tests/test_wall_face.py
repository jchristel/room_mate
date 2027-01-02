"""The choice and the direction of `room_m.wall_face`. Stdlib unittest, CPython (the model reading is Revit API)."""

import math
import os
import sys
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "pyRevit"))

from room_m import apply_geometry as g  # noqa: E402
from room_m import wall_face as w  # noqa: E402


def cand(distance, normal=(0.0, -1.0, 0.0), into=True):
    return {"distance_mm": distance, "normal": normal, "into_room": into}


class Choose(unittest.TestCase):
    def test_the_nearest_vertical_face_that_looks_into_the_room(self):
        far = cand(40.0)
        near = cand(5.0)
        self.assertIs(w.choose([far, near]), near)

    def test_the_far_side_of_the_wall_does_not_look_into_the_room(self):
        outside = cand(2.0, normal=(0.0, 1.0, 0.0), into=False)
        inside = cand(60.0)
        self.assertIs(w.choose([outside, inside]), inside)

    def test_nothing_past_the_reach_nor_a_horizontal_face(self):
        self.assertIsNone(w.choose([cand(w.WALL_FACE_REACH_MM + 1)]))
        self.assertIsNone(w.choose([cand(1.0, normal=(0.0, 0.0, 1.0))]))
        self.assertIsNone(w.choose([]))


class Direction(unittest.TestCase):
    def test_a_direction_along_the_face_is_kept_either_way_round(self):
        # a face looking along -Y runs along X
        for d, want in (((1.0, 0.0), (1.0, 0.0)), ((-1.0, 0.0), (-1.0, 0.0))):
            got = w.direction_in_plane(d, (0.0, -1.0, 0.0))
            self.assertAlmostEqual(got[0], want[0])
            self.assertAlmostEqual(got[1], want[1])

    def test_a_direction_square_to_the_face_runs_along_it_instead(self):
        got = w.direction_in_plane((0.0, 1.0), (0.0, -1.0, 0.0))
        self.assertAlmostEqual(math.hypot(*got), 1.0)
        self.assertAlmostEqual(got[1], 0.0)

    def test_the_result_is_always_in_the_face(self):
        n = (math.sqrt(0.5), -math.sqrt(0.5), 0.0)
        got = w.direction_in_plane((1.0, 0.3), n)
        self.assertAlmostEqual(got[0] * n[0] + got[1] * n[1], 0.0)


class LineOnFace(unittest.TestCase):
    def test_the_ends_are_brought_onto_the_face(self):
        a, b = w.line_on_face(((0.0, 0.01), (5.0, 0.01)), (9.0, 0.0), (0.0, 1.0))
        self.assertEqual(((0.0, 0.0), (5.0, 0.0)), (a, b))

    def test_the_direction_of_the_line_is_kept(self):
        a, b = w.line_on_face(((5.0, 0.0), (0.0, 0.0)), (0.0, 0.0), (0.0, -1.0))
        self.assertGreater(a[0], b[0])

    def test_a_face_across_the_line_is_refused(self):
        with self.assertRaises(ValueError):
            w.line_on_face(((0.0, 0.0), (5.0, 0.0)), (0.0, 0.0), (1.0, 0.0))


class Plan(unittest.TestCase):
    def test_a_wall_face_is_a_kind_the_plan_keeps(self):
        self.assertEqual(g.face_plan({"host_face": {"kind": "wall", "height_mm": 1100}}), ("wall", 1100.0))
        self.assertIsNone(g.face_plan({"host_face": {"kind": "roof", "height_mm": 1100}}))


if __name__ == "__main__":
    unittest.main()
