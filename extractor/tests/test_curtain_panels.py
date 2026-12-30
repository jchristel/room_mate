"""Curtain panels: the tree, its check state and what is stored (`room_m.curtain_panels`), plus the export form's rule
for them. Stdlib unittest, CPython."""

import os
import sys
import unittest

ROOM_M = os.path.join(os.path.dirname(__file__), "..", "pyRevit", "room_m")
sys.path.insert(0, os.path.join(ROOM_M, ".."))

from room_m import curtain_panels as cp  # noqa: E402
from room_m import export_form as form  # noqa: E402

INVENTORY = [
    ("System Panel", "Glazed", 40),
    ("System Panel", "Solid", 12),
    ("Door Panel", "Single", 3),
    ("System Panel", "Glazed", 10),  # the same type in a second model: added up
    ("", "Empty", 1),
]


class Tree(unittest.TestCase):
    def test_a_type_in_two_models_is_listed_once_with_its_counts_added(self):
        tree = cp.build_tree(INVENTORY)
        self.assertEqual(["", "Door Panel", "System Panel"], [n["family"] for n in tree])
        system = tree[2]
        self.assertEqual(62, system["count"])
        self.assertEqual([("Glazed", 50), ("Solid", 12)], [(t["type"], t["count"]) for t in system["types"]])


class Ticks(unittest.TestCase):
    def setUp(self):
        self.tree = cp.build_tree(INVENTORY)

    def test_nothing_is_chosen_until_someone_ticks_it(self):
        self.assertEqual([], cp.Choice(self.tree).chosen())

    def test_a_family_is_all_none_or_some(self):
        c = cp.Choice(self.tree)
        self.assertIs(False, c.family_state("System Panel"))
        c.set_type("System Panel", "Glazed", True)
        self.assertIsNone(c.family_state("System Panel"))
        c.set_family("System Panel", True)
        self.assertIs(True, c.family_state("System Panel"))
        self.assertEqual([("System Panel", "Glazed"), ("System Panel", "Solid")], c.chosen())
        c.set_family("System Panel", False)
        self.assertEqual([], c.chosen())

    def test_a_stored_type_no_model_holds_any_more_is_dropped(self):
        c = cp.Choice(self.tree, [("System Panel", "Glazed"), ("Old Family", "Gone")])
        self.assertEqual([("System Panel", "Glazed")], c.chosen())

    def test_check_all_and_none(self):
        c = cp.Choice(self.tree)
        c.set_all(True)
        self.assertEqual("4 of 4 panel type(s) chosen", c.lines())
        c.set_all(False)
        self.assertEqual("0 of 4 panel type(s) chosen", c.lines())

    def test_a_type_the_tree_does_not_have_cannot_be_ticked(self):
        c = cp.Choice(self.tree)
        c.set_type("Nope", "Nope", True)
        self.assertEqual([], c.chosen())


class Stored(unittest.TestCase):
    def test_the_section_round_trips_and_is_sorted(self):
        section = cp.to_section([("B", "2"), ("A", "1"), ("A", "1")])
        self.assertEqual({"included": [["A", "1"], ["B", "2"]]}, section)
        self.assertEqual({("A", "1"), ("B", "2")}, cp.from_section(section))

    def test_anything_that_is_not_a_section_is_an_empty_choice(self):
        for bad in (None, [], "x", {"included": "x"}, {"included": [["only one"]]}):
            self.assertEqual(set(), cp.from_section(bad))

    def test_the_models_choices_are_added_up(self):
        self.assertEqual({("A", "1"), ("B", "2")}, cp.merge([{("A", "1")}, {("B", "2")}, set()]))

    def test_wants_matches_the_family_and_type_together(self):
        chosen = {("A", "1")}
        self.assertTrue(cp.wants(chosen, "A", "1"))
        self.assertFalse(cp.wants(chosen, "A", "2"))
        self.assertFalse(cp.wants(chosen, "B", "1"))


class ExportForm(unittest.TestCase):
    TICKED = {"cb_rooms", "cb_windows", "cb_curtain"}

    def run_problems(self, ticked, curtain_types):
        return form.problems(ticked, {"id": "p"}, "New Construction", True, [], curtain_types=curtain_types)

    def test_curtain_panels_need_windows_and_a_choice(self):
        self.assertEqual([], self.run_problems(self.TICKED, 2))
        self.assertEqual(1, len(self.run_problems({"cb_rooms", "cb_curtain"}, 2)))
        self.assertEqual(1, len(self.run_problems(self.TICKED, 0)))

    def test_a_caller_with_no_tree_is_not_asked(self):
        self.assertEqual([], self.run_problems(self.TICKED, None))

    def test_check_all_does_not_tick_curtain_panels(self):
        self.assertNotIn("cb_curtain", form.entities_all())
        self.assertIn("cb_windows", form.entities_all())

    def test_it_is_ticked_in_the_windows_order_after_windows(self):
        keys = form.entities_ticked({"cb_curtain", "cb_windows", "cb_rooms"})
        self.assertEqual(("rooms", "windows", "curtain_panels"), keys)


if __name__ == "__main__":
    unittest.main()
