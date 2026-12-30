"""How a wall reaches the wire (`post_surfaces.translate_surface` bound to `post_walls.WALLS_PUSH`): the rooms it
bounds ride along only for a wall, and a ceiling or floor line is exactly what it was. Stdlib unittest, CPython."""

import os
import sys
import unittest

ROOM_M = os.path.join(os.path.dirname(__file__), "..", "pyRevit", "room_m")
sys.path.insert(0, os.path.join(ROOM_M, ".."))

# `post_common` loads .NET assemblies at import (the HTTP client); CPython has none, and nothing here sends a request.
from unittest import mock  # noqa: E402

for _name in ("clr", "System", "System.IO", "System.IO.Compression", "System.Net", "System.Net.Http",
              "System.Net.Http.Headers", "System.Text"):
    sys.modules.setdefault(_name, mock.MagicMock())

from room_m import post_surfaces, post_walls  # noqa: E402


def exported_wall(**extra):
    wall = {
        "instance_properties": {"id": 2610738},
        "type_properties": {"id": 42},
        "level": {"id": 311},
        "polygon": [{"outer_loop": [[0.0, 0.0], [10.0, 0.0], [10.0, 0.5], [0.0, 0.5]], "inner_loops": []}],
    }
    wall.update(extra)
    return wall


class WallsOnTheWire(unittest.TestCase):
    def test_the_rooms_a_wall_bounds_ride_as_strings(self):
        out = post_surfaces.translate_surface(exported_wall(bounding_room_ids=["2701", 2702]), {"2610738": 1.5})
        self.assertEqual(out["bounds_rooms"], ["2701", "2702"])
        self.assertEqual(out["height_offset"], 1.5)

    def test_a_wall_no_room_names_sends_no_field_at_all(self):
        out = post_surfaces.translate_surface(exported_wall(bounding_room_ids=[]), {})
        self.assertNotIn("bounds_rooms", out)

    def test_the_measured_heights_ride_as_three_numbers_and_absent_means_not_measured(self):
        out = post_surfaces.translate_surface(exported_wall(), {}, {"2610738": (0.5, 8.0, 9.5)})
        self.assertEqual((0.5, 8.0, 9.5), (out["z_base"], out["z_top_min"], out["z_top_max"]))
        for extents in (None, {}, {"someone else": (0.0, 1.0, 1.0)}):
            out = post_surfaces.translate_surface(exported_wall(), {}, extents)
            self.assertNotIn("z_base", out, "never a zero standing in for 'not measured'")
            self.assertNotIn("z_top_max", out)

    def test_a_ceiling_or_floor_line_is_unchanged(self):
        out = post_surfaces.translate_surface(exported_wall(), {})
        self.assertEqual(
            sorted(out),
            ["height_offset", "id", "level_id", "polygons", "properties", "type_id", "type_name", "type_properties"],
        )

    def test_the_walls_push_names_its_own_routes_and_list_key(self):
        push = post_walls.WALLS_PUSH
        self.assertEqual((push.entity, push.list_key, push.url, push.url_stream),
                         ("walls", "wall", "/walls", "/walls/stream"))


if __name__ == "__main__":
    unittest.main()
