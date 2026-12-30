"""What a run with nobody to ask decides for itself (`room_m.unattended_choices`). Stdlib unittest, CPython."""

import os
import sys
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "pyRevit"))

from room_m import unattended_choices as c  # noqa: E402

SHEETS = [{"number": "A1", "name": "Plan"}, {"number": "A2", "name": "Elevations"}, {"number": "A3", "name": "3D"}]
ROOMS = [{"id": "10", "name": "Kitchen"}, {"id": "11", "name": "Hall"}, {"id": "12", "name": ""}]


def name_of(room):
    return room.get("name") or ""


class QuietForms(unittest.TestCase):
    def test_a_bar_never_cancels(self):
        with c.QuietForms().ProgressBar(title="x", cancellable=True) as bar:
            bar.update_progress(1, max_value=2)
            self.assertFalse(bar.cancelled)

    def test_a_question_is_said_and_answered_no(self):
        said = []
        self.assertFalse(c.QuietForms(said.append).alert("Push anyway?", yes=True, no=True))
        self.assertIn("Push anyway?", said[0])


class Entities(unittest.TestCase):
    def test_none_is_what_check_all_ticks_so_ffe_by_space_is_left_out(self):
        self.assertEqual((["rooms", "ffe"], []), c.choose_entities(None, ["rooms", "ffe", "ffe_by_space"]))

    def test_both_ways_of_identifying_ffe_are_refused_as_in_the_window(self):
        chosen, problems = c.choose_entities(["ffe", "ffe_by_space"], ["rooms", "ffe", "ffe_by_space"])
        self.assertEqual([], chosen)
        self.assertIn("room OR by space", problems[0])
        self.assertEqual((["ffe_by_space"], []), c.choose_entities(["ffe_by_space"], ["rooms", "ffe", "ffe_by_space"]))

    def test_a_choice_keeps_the_order_of_the_known(self):
        self.assertEqual((["rooms", "doors"], []), c.choose_entities(None, ["rooms", "doors"]))
        self.assertEqual((["rooms", "doors"], []), c.choose_entities(["doors", "rooms"], ["rooms", "doors", "ffe"]))

    def test_a_key_that_is_no_entity_is_named_with_the_known_ones(self):
        chosen, problems = c.choose_entities(["roomz"], ["rooms", "doors"])
        self.assertEqual([], chosen)
        self.assertIn("roomz", problems[0])
        self.assertIn("rooms, doors", problems[0])

    def test_nothing_is_a_mistake(self):
        self.assertEqual(["No entity was chosen."], c.choose_entities([], ["rooms"])[1])


class Phase(unittest.TestCase):
    def test_one_shared_phase_is_taken_and_several_are_a_question(self):
        self.assertEqual(("New", []), c.choose_phase(None, ["New"]))
        phase, problems = c.choose_phase(None, ["New", "Existing"])
        self.assertIsNone(phase)
        self.assertIn("New, Existing", problems[0])

    def test_a_named_phase_must_be_shared(self):
        self.assertEqual(("Existing", []), c.choose_phase("Existing", ["New", "Existing"]))
        self.assertIsNone(c.choose_phase("Demo", ["New"])[0])
        self.assertIn("share no phase", c.choose_phase(None, [])[1][0])


class Sheets(unittest.TestCase):
    def test_all_or_the_numbers_named_in_sheet_order(self):
        self.assertEqual(3, len(c.choose_sheets(None, SHEETS)[0]))
        self.assertEqual(["A1", "A3"], [s["number"] for s in c.choose_sheets(["A3", "A1"], SHEETS)[0]])

    def test_a_number_that_names_no_sheet_stops_the_run(self):
        chosen, problems = c.choose_sheets(["A1", "Z9"], SHEETS)
        self.assertEqual([], chosen)
        self.assertIn("Z9", problems[0])

    def test_a_model_with_no_sheets_is_said(self):
        self.assertEqual(["The model has no sheets."], c.choose_sheets(None, [])[1])

    def test_rooms_are_found_by_id_and_a_sheet_may_cover_none(self):
        chosen = SHEETS[:2]
        got, problems = c.sheet_assignments(chosen, {"A1": [10, "11"]}, ROOMS)
        self.assertEqual([], problems)
        self.assertEqual(["Kitchen", "Hall"], [r["name"] for r in got[0][2]])
        self.assertEqual([], got[1][2])

    def test_an_unknown_room_or_a_sheet_not_being_exported_is_named(self):
        got, problems = c.sheet_assignments(SHEETS[:1], {"A1": ["99"], "A3": ["10"]}, ROOMS)
        self.assertEqual([], got)
        self.assertEqual(2, len(problems))


class Blueprints(unittest.TestCase):
    def plan(self, specs):
        return c.blueprint_plan(specs, ROOMS, SHEETS, name_of)

    def test_a_room_and_its_sheets_become_a_named_blueprint(self):
        plan, problems = self.plan([{"room": "10", "sheets": ["A1", "A2"]}, {"room": "11", "sheets": ["A3"], "name": "Entry"}])
        self.assertEqual([], problems)
        self.assertEqual(["Kitchen", "Entry"], [p[1] for p in plan])
        self.assertEqual(["A1", "A2"], [s["number"] for s in plan[0][2]])

    def test_a_room_with_no_sheet_is_not_pushed(self):
        plan, problems = self.plan([{"room": "10", "sheets": []}])
        self.assertEqual([], plan)
        self.assertIn("at least one sheet", problems[0])

    def test_a_sheet_is_offered_once(self):
        _, problems = self.plan([{"room": "10", "sheets": ["A1"]}, {"room": "11", "sheets": ["A1"]}])
        self.assertIn("already used by room 10", problems[0])

    def test_two_blueprints_may_not_share_a_name(self):
        _, problems = self.plan([{"room": "10", "sheets": ["A1"], "name": "Same"}, {"room": "11", "sheets": ["A2"], "name": "same"}])
        self.assertIn("both be called", problems[0])

    def test_a_room_with_no_name_needs_one_given(self):
        self.assertIn("no name", self.plan([{"room": "12", "sheets": ["A1"]}])[1][0])
        self.assertEqual("Mine", self.plan([{"room": "12", "sheets": ["A1"], "name": "Mine"}])[0][0][1])

    def test_an_unknown_room_or_sheet_or_no_request_is_said(self):
        self.assertIn("No placed room", self.plan([{"room": "99", "sheets": ["A1"]}])[1][0])
        self.assertIn("no sheet numbered Z9", self.plan([{"room": "10", "sheets": ["Z9"]}])[1][0])
        self.assertEqual(["No blueprint was asked for."], self.plan([])[1])


if __name__ == "__main__":
    unittest.main()
