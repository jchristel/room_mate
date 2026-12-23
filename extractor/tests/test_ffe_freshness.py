"""`room_m.ffe_freshness`: is the server's FF&E for a room still Revit's? CPython."""

import json
import os
import sys
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "pyRevit"))

from room_m import ffe_freshness as ff  # noqa: E402


def stored(*ids):
    return [{"id": i, "type_name": "Rail" if i < "5" else "Lamp"} for i in ids]


class Compare(unittest.TestCase):
    def test_the_same_ids_is_fresh(self):
        self.assertEqual({"gone": [], "added_ids": [], "added": 0}, ff.compare(stored("1", "2"), {}, ["1", "2"]))

    def test_an_item_the_room_no_longer_has_is_gone_and_named(self):
        found = ff.compare(stored("1", "2", "3"), {}, ["1", "2"])
        self.assertEqual(["3"], [i["id"] for i in found["gone"]])
        self.assertEqual(0, found["added"])

    def test_what_the_server_skips_is_not_reported_as_added(self):
        # two nested components and one item with no footprint are in Revit and not in the capture
        found = ff.compare(stored("1"), {"nested": 2, "no_footprint": 1}, ["1", "7", "8", "9"])
        self.assertEqual(0, found["added"])
        self.assertEqual(1, ff.compare(stored("1"), {"nested": 2, "no_footprint": 1}, ["1", "7", "8", "9", "10"])["added"])


class Rows(unittest.TestCase):
    def test_a_gone_item_carries_its_code_type_family_and_category(self):
        item = {"id": "9", "type_name": "FIRT-106 Towel Rail", "family_name": "Rail_Towel", "category": "Furniture",
                "type_properties": [{"name": "ItemCode", "value": "FIRT-106"}], "properties": []}
        found = ff.compare([item], {}, [], code_name="ItemCode")
        self.assertEqual(
            {"id": "9", "code": "FIRT-106", "type_name": "FIRT-106 Towel Rail", "family_name": "Rail_Towel", "category": "Furniture"},
            found["gone"][0])
        self.assertIsNone(ff.compare([item], {}, [])["gone"][0]["code"], "no code parameter named")

    def test_a_code_of_none_is_no_code(self):
        item = {"id": "9", "type_properties": [{"name": "ItemCode", "value": "None"}]}
        self.assertIsNone(ff.compare([item], {}, [], code_name="ItemCode")["gone"][0]["code"])

    def test_revit_can_say_which_unheld_instances_are_nested(self):
        found = ff.compare(stored("1"), {"nested": 5, "no_footprint": 1}, ["1", "7", "8", "9"], nested_of=lambda ids: ["7"])
        self.assertEqual(["8", "9"], found["added_ids"], "7 is nested, Revit said so")
        self.assertEqual(1, found["added"], "two unheld, one explained by an item with no footprint")


class Table(unittest.TestCase):
    def test_rows_group_by_room_then_code(self):
        rows = ff.table([
            ("B room", {"id": 5, "code": "X-1", "type_name": "T", "family_name": "F"}),
            ("A room", {"id": 7, "code": "Z-9", "type_name": "T", "family_name": "F"}),
            ("A room", {"id": 6, "code": None, "type_name": None, "family_name": None}),
        ])
        self.assertEqual(["A room", "A room", "B room"], [r[0] for r in rows])
        self.assertEqual(("A room", "", "", "", "6"), rows[0], "a missing field is an empty cell, the id is text")


class Check(unittest.TestCase):
    def answer(self, items, skipped=None):
        return lambda url: (True, 200, json.dumps({"items": items, "skipped": skipped or {}}))

    def test_fresh_stale_and_unknown(self):
        self.assertEqual("fresh", ff.check(self.answer(stored("1")), "House A", "M", "5", ["1"])[0])
        state, found = ff.check(self.answer(stored("1", "2")), "House A", "M", "5", ["1"])
        self.assertEqual(("stale", 1), (state, len(found["gone"])))
        state, why = ff.check(lambda url: (False, 404, "no such room"), "House A", "M", "5", ["1"])
        self.assertEqual("unknown", state)
        self.assertIn("404", why)

    def test_the_url_names_project_model_and_room_safely(self):
        seen = []
        ff.check(lambda url: seen.append(url) or (False, 500, ""), "House A", "My Model", "5", [])
        self.assertEqual("/projects/House%20A/blueprints/capture?model_id=My%20Model&room_id=5", seen[0])

    def test_the_words_say_what_to_do_about_it(self):
        found = ff.compare(stored("1", "2", "3"), {}, ["1"])
        text = " ".join(ff.describe("ENS 01.04", found))
        self.assertIn("2 item(s) that are not in the room now", text)
        self.assertIn("2 x Rail", text)
        self.assertEqual([], ff.describe("ENS 01.04", {"gone": [], "added": 0}))


class Progress(unittest.TestCase):
    def test_a_bar_is_moved_by_duhasts_callback(self):
        moved = []

        class Bar(object):
            def update_progress(self, value, max_value=100):
                moved.append((value, max_value))

        callback = ff.BarProgress(Bar())
        callback.update(25, 600)
        callback.update(600, 600, "done")
        self.assertEqual([(25, 600), (600, 600)], moved)
        self.assertFalse(callback.is_cancelled())

    def test_only_a_missing_argument_is_taken_for_an_older_duhast(self):
        self.assertTrue(ff.is_missing_progress(TypeError("get_item_facts() got an unexpected keyword argument 'progress_callback'")))
        self.assertFalse(ff.is_missing_progress(TypeError("something else")))
        self.assertFalse(ff.is_missing_progress(ValueError("progress_callback")))


if __name__ == "__main__":
    unittest.main()
