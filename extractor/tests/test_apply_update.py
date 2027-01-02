"""The steps of an update_room task (`room_m.apply_update`), with Revit replaced by a dict. Stdlib unittest, CPython."""

import math
import os
import sys
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "pyRevit"))

from room_m import apply_update as au  # noqa: E402
from room_m import task_plan  # noqa: E402


def item(action, x=1000.0, y=2000.0, **extra):
    base = {
        "item_id": "i1", "family_name": "Bed", "type_name": "Queen", "action": action,
        "x_mm": x, "y_mm": y, "facing_x": 1.0, "facing_y": 0.0,
    }
    if action == "move":
        base.update({"element_id": "77", "unique_id": "u-77", "reach_mm": 600.0})
    base.update(extra)
    return base


def live(x=1100.0, y=2000.0, angle=0.0, unique_id="u-77", element="77"):
    return {element: {"unique_id": unique_id, "x_mm": x, "y_mm": y, "angle": angle, "instance": object()}}


def task(*items, **extra):
    t = {"id": "t1", "kind": "update_room", "update_mode": "items", "items": list(items)}
    t.update(extra)
    return t


def warnings(notes):
    return [n for n in notes if not isinstance(n, task_plan.Info)]


class Seen(unittest.TestCase):
    """A move is checked against where the server READ the element, not against how far it has to go."""

    def test_a_long_move_is_made_when_the_element_is_where_the_server_read_it(self):
        # 1700 mm to go, past any reach, and the element has not moved since the read
        wanted = item("move", x=1000.0, y=2000.0, seen_x_mm=2700.0, seen_y_mm=2000.0)
        (s,), notes = au.plan(task(wanted), live(x=2700.0, y=2000.0))
        self.assertEqual([], notes)
        self.assertAlmostEqual(1700.0, s["distance_mm"])

    def test_an_element_that_moved_since_the_read_is_not_moved(self):
        wanted = item("move", seen_x_mm=2700.0, seen_y_mm=2000.0)
        steps, notes = au.plan(task(wanted), live(x=2900.0, y=2000.0))
        self.assertEqual([], steps)
        (note,) = warnings(notes)
        self.assertIn("push the FF&E again", note)
        self.assertIn("200 mm", note)

    def test_a_small_drift_is_rounding_not_a_change(self):
        wanted = item("move", seen_x_mm=2700.0, seen_y_mm=2000.0)
        steps, _ = au.plan(task(wanted), live(x=2710.0, y=2000.0))
        self.assertEqual(1, len(steps))

    def test_the_seen_point_supersedes_the_reach(self):
        wanted = item("move", reach_mm=10.0, seen_x_mm=2700.0, seen_y_mm=2000.0)
        steps, _ = au.plan(task(wanted), live(x=2700.0, y=2000.0))
        self.assertEqual(1, len(steps), "10 mm of reach would refuse a 1700 mm move; the seen point decides")

    def test_a_task_with_neither_has_no_distance_limit(self):
        wanted = item("move")
        wanted.pop("reach_mm")
        steps, _ = au.plan(task(wanted), live(x=9000.0))
        self.assertEqual(1, len(steps))


class Moves(unittest.TestCase):
    def test_a_move_is_the_offset_to_the_items_place(self):
        steps, notes = au.plan(task(item("move")), live())
        self.assertEqual([], notes)
        (s,) = steps
        self.assertEqual((au.MOVE, "77"), (s["op"], s["element_id"]))
        self.assertAlmostEqual(-100.0, s["dx_mm"])
        self.assertAlmostEqual(0.0, s["dy_mm"])
        self.assertAlmostEqual(100.0, s["distance_mm"])
        self.assertAlmostEqual(0.0, s["turn"])

    def test_a_turn_is_the_shortest_way_round(self):
        # the element faces 170 degrees and the item 190 (= -170): 20 degrees on, not 340 back
        wanted = item("move", facing_x=math.cos(math.radians(190)), facing_y=math.sin(math.radians(190)))
        (s,), _ = au.plan(task(wanted), live(angle=math.radians(170)))
        self.assertAlmostEqual(20.0, math.degrees(s["turn"]), places=6)

    def test_an_element_already_in_place_is_a_note_and_no_step(self):
        steps, notes = au.plan(task(item("move", x=1100.4)), live())
        self.assertEqual([], steps)
        self.assertEqual([], warnings(notes))
        self.assertEqual(1, len(notes))

    def test_what_cannot_be_checked_is_never_moved(self):
        cases = {
            "gone": live(element="99"),
            "another element": live(unique_id="u-other"),
            "too far": live(x=1000.0 + 601.0),
        }
        for name, now in cases.items():
            steps, notes = au.plan(task(item("move")), now)
            self.assertEqual([], steps, name)
            self.assertEqual(1, len(warnings(notes)), name)

    def test_a_snapshot_without_a_unique_id_still_matches_by_element_id(self):
        steps, _ = au.plan(task(item("move", unique_id=None)), live(unique_id="whatever"))
        self.assertEqual(1, len(steps))
        steps, _ = au.plan(task(item("move")), live(unique_id=None))
        self.assertEqual(1, len(steps), "the live element states none: no evidence against")

    def test_an_item_with_no_facing_is_not_turned(self):
        (s,), _ = au.plan(task(item("move", facing_x=0.0, facing_y=0.0)), live(angle=1.0))
        self.assertEqual(0.0, s["turn"])


class Lines(unittest.TestCase):
    """A line based element is moved onto the item's line: compared end by end, never turned."""

    LINE = {"start_x_mm": 900.0, "start_y_mm": 2000.0, "end_x_mm": 1100.0, "end_y_mm": 2000.0}

    def now(self, ends):
        there = live(x=1000.0, y=2000.0, angle=None)
        there["77"]["line"] = ends
        return there

    def test_the_same_middle_with_a_shorter_line_is_moved_by_its_farther_end(self):
        (step,), notes = au.plan(task(item("move", line=self.LINE)), self.now(((960.0, 2000.0), (1040.0, 2000.0))))
        self.assertEqual([], notes)
        self.assertAlmostEqual(60.0, step["distance_mm"])
        self.assertEqual(0.0, step["turn"])
        self.assertEqual(((900.0, 2000.0), (1100.0, 2000.0)), step["line"])
        self.assertIn("onto its line", au.describe(step))

    def test_a_line_already_there_is_left_alone(self):
        steps, notes = au.plan(task(item("move", line=self.LINE)), self.now(((900.0, 2000.0), (1100.0, 2000.0))))
        self.assertEqual([], steps)
        self.assertEqual([], warnings(notes))

    def test_a_line_is_never_made_from_a_point_element_or_the_reverse(self):
        for wanted, there in ((item("move", line=self.LINE), live()), (item("move"), self.now(((0.0, 0.0), (1.0, 0.0))))):
            steps, notes = au.plan(task(wanted), there)
            self.assertEqual([], steps)
            self.assertIn("not both lines", warnings(notes)[0])


class LinesOnAWall(unittest.TestCase):
    """An upright face keeps a line: moved along it, never onto another wall or off it."""

    def move(self, start_y, end_y, normal=(0.0, 1.0)):
        line = {"start_x_mm": 900.0, "start_y_mm": start_y, "end_x_mm": 1100.0, "end_y_mm": end_y}
        there = live(x=1200.0, y=2000.0, angle=None)
        there["77"].update({"line": ((1100.0, 2000.0), (1300.0, 2000.0)), "normal": normal})
        return au.plan(task(item("move", line=line)), there)

    def test_along_the_face_is_moved_and_rounding_is_brought_onto_it(self):
        (step,), notes = self.move(2002.0, 2002.0)
        self.assertEqual([], notes)
        self.assertEqual(((900.0, 2000.0), (1100.0, 2000.0)), step["line"])

    def test_off_the_face_or_onto_another_wall_is_not_moved_and_says_so(self):
        for start_y, end_y in ((2500.0, 2500.0), (2000.0, 2200.0)):
            steps, notes = self.move(start_y, end_y)
            self.assertEqual([], steps)
            self.assertIn("not on that face", warnings(notes)[0])

    def test_a_line_on_a_floor_or_ceiling_moves_anywhere_in_plan(self):
        (step,), _ = self.move(2500.0, 2500.0, normal=(0.0, 0.0))
        self.assertEqual(((900.0, 2500.0), (1100.0, 2500.0)), step["line"])


class Adds(unittest.TestCase):
    def test_an_add_is_a_step_and_an_item_with_no_action_is_left_alone(self):
        steps, notes = au.plan(task(item("add"), item(None)), {})
        self.assertEqual([au.ADD], [s["op"] for s in steps])
        self.assertEqual(1, len(warnings(notes)))

    def test_locations_mode_adds_nothing(self):
        steps, notes = au.plan(task(item("add"), update_mode="locations"), {})
        self.assertEqual([], steps)
        self.assertEqual([], warnings(notes))

    def test_a_dry_run_line_says_what_would_be_done(self):
        (move,), _ = au.plan(task(item("move")), live())
        (add,), _ = au.plan(task(item("add")), {})
        self.assertIn("would move element 77", au.describe(move))
        self.assertIn("would add", au.describe(add))


class Remove(unittest.TestCase):
    """A removal is the one step that deletes, so it has no way past the checks."""

    def removal(self, **extra):
        base = {"item_id": "gone", "family_name": "Guard", "type_name": "Rail", "action": "remove",
                "element_id": "77", "unique_id": "u-77", "x_mm": 1100.0, "y_mm": 2000.0,
                "seen_x_mm": 1100.0, "seen_y_mm": 2000.0, "facing_x": 1.0, "facing_y": 0.0}
        base.update(extra)
        return base

    def test_the_element_the_server_read_is_removed(self):
        (s,), notes = au.plan(task(self.removal()), live())
        self.assertEqual(("remove", "77"), (s["op"], s["element_id"]))
        self.assertEqual([], warnings(notes))
        self.assertEqual("would remove element 77 ('Guard' / 'Rail')", au.describe(s))

    def test_another_element_under_that_id_is_not_removed(self):
        steps, notes = au.plan(task(self.removal()), live(unique_id="someone-elses"))
        self.assertEqual([], steps)
        self.assertIn("not the element the server read", warnings(notes)[0])

    def test_an_element_that_moved_since_the_read_is_not_removed(self):
        steps, notes = au.plan(task(self.removal()), live(x=1400.0))
        self.assertEqual([], steps)
        self.assertIn("push the FF&E again", warnings(notes)[0])

    def test_a_task_that_does_not_say_where_it_stood_removes_nothing(self):
        wanted = self.removal()
        del wanted["seen_x_mm"]
        steps, notes = au.plan(task(wanted), live())
        self.assertEqual([], steps)
        self.assertEqual(1, len(warnings(notes)))

    def test_an_element_already_gone_is_a_note_not_a_warning(self):
        steps, notes = au.plan(task(self.removal()), {})
        self.assertEqual(([], []), (steps, warnings(notes)))

    def test_the_locations_mode_never_removes(self):
        steps, notes = au.plan(task(self.removal(), update_mode="locations"), live())
        self.assertEqual([], steps)
        self.assertEqual([], warnings(notes))


if __name__ == "__main__":
    unittest.main()
