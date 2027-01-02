"""The rules of `room_m.task_plan`, with Revit replaced by a fake. Stdlib unittest, CPython."""

import os
import sys
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "pyRevit"))

from room_m import task_plan as tp  # noqa: E402


class Facts(object):
    """A model with one phase, rooms by number, and what exists in it."""

    def __init__(self, phases=("New Construction",), rooms=("01.02", "01.05"), content=(), families=None):
        self.phases = set(phases)
        self.rooms = set(rooms)
        self.content = set(content)
        self.families = families  # None: everything is available

    def phase_exists(self, name):
        return name in self.phases

    def find_room(self, number, room_id):
        return number if number in self.rooms else None

    def room_has_content(self, room, phase):
        return room in self.content

    def family_available(self, family, type_name):
        return self.families is None or (family, type_name) in self.families


def populate(room="01.02", **extra):
    task = {
        "id": "t-" + room,
        "kind": "populate_room",
        "phase": "New Construction",
        "room": {"room_id": "9", "number": room},
        "overwrite_layout": False,
        "create_rls": False,
        "overwrite_rls": False,
        "items": [{"family_name": "Bed", "type_name": "Queen"}],
        "sheets": [],
    }
    task.update(extra)
    return task


def codes(findings):
    return [f["code"] for f in findings]


class AbortRules(unittest.TestCase):
    def test_a_clean_task_has_no_findings(self):
        (v,) = tp.plan_tasks([populate()], Facts())
        self.assertEqual(([], []), (v["aborts"], v["warnings"]))

    def test_a_missing_phase_aborts(self):
        (v,) = tp.plan_tasks([populate(phase="Future")], Facts())
        self.assertIn(tp.PHASE_MISSING, codes(v["aborts"]))

    def test_a_missing_room_aborts_and_asks_nothing_more_of_it(self):
        (v,) = tp.plan_tasks([populate(room="99.99")], Facts())
        self.assertEqual([tp.ROOM_MISSING], codes(v["aborts"]))

    def test_content_in_the_phase_aborts_unless_overwriting(self):
        facts = Facts(content=["01.02"])
        (kept,) = tp.plan_tasks([populate()], facts)
        (over,) = tp.plan_tasks([populate(overwrite_layout=True)], facts)
        self.assertEqual([tp.ROOM_HAS_CONTENT], codes(kept["aborts"]))
        self.assertEqual([], over["aborts"])

    def test_an_unknown_kind_aborts(self):
        (v,) = tp.plan_tasks([populate(kind="rearrange_room")], Facts())
        self.assertEqual([tp.UNKNOWN_KIND], codes(v["aborts"]))

    def test_an_update_checks_the_phase_and_room_but_not_for_content_and_needs_only_the_families_it_adds(self):
        items = [
            {"family_name": "Bed", "type_name": "Queen", "action": "add"},
            {"family_name": "Lamp", "type_name": "Tall", "action": "move", "element_id": "5"},
        ]
        task = populate(kind="update_room", items=items)
        (v,) = tp.plan_tasks([task], Facts(content=("01.02",), families={("Bed", "Queen")}))
        self.assertEqual(([], []), (v["aborts"], v["warnings"]), "content is the point of an update, and a moved item needs no family")
        (v,) = tp.plan_tasks([task], Facts(families=set()))
        self.assertEqual([tp.FAMILY_MISSING], codes(v["warnings"]), "only the added one is short")
        (v,) = tp.plan_tasks([populate(kind="update_room", phase="Future")], Facts())
        self.assertEqual([tp.PHASE_MISSING], codes(v["aborts"]))


class SheetRules(unittest.TestCase):
    def test_a_populate_that_asks_for_sheets_places_without_a_warning(self):
        """The server queues a sheet task beside it; a warning would hold an unattended run."""
        (v,) = tp.plan_tasks([populate(create_rls=True, sheets=[{"sheet_name": "RLS A"}])], Facts())
        self.assertEqual(([], []), (v["aborts"], v["warnings"]))

    def test_create_rls_with_no_sheet_layout_aborts(self):
        task = populate(kind="create_rls")
        (v,) = tp.plan_tasks([task], Facts())
        self.assertEqual([tp.NO_SHEETS], codes(v["aborts"]))

    def test_create_rls_checks_no_layout(self):
        task = populate(kind="create_rls", sheets=[{"sheet_name": "RLS A"}], items=[])
        (v,) = tp.plan_tasks([task], Facts(content=["01.02"]))
        self.assertEqual(([], []), (v["aborts"], v["warnings"]))


class FamilyRules(unittest.TestCase):
    def test_a_missing_family_warns_once_per_family_and_type(self):
        items = [{"family_name": "Bed", "type_name": "Queen"}] * 3 + [{"family_name": "Desk", "type_name": "S"}]
        (v,) = tp.plan_tasks([populate(items=items)], Facts(families={("Desk", "S")}))
        self.assertEqual([tp.FAMILY_MISSING], codes(v["warnings"]))
        self.assertIn("Bed", v["warnings"][0]["message"])


class Reporting(unittest.TestCase):
    def mixed(self):
        tasks = [populate("01.02"), populate("99.99"), populate("01.05", items=[{"family_name": "X", "type_name": "Y"}])]
        return tp.plan_tasks(tasks, Facts(families=set()))

    def test_counts(self):
        # 01.02 warns too (its Bed is missing), so: 0 clear, 2 warned, 1 aborted.
        self.assertEqual((0, 2, 1), tp.summarise(self.mixed()))
        self.assertTrue(tp.has_warnings(self.mixed()))

    def test_aborts_are_reported_before_work_whatever_the_person_chooses(self):
        reports = tp.aborted_reports(self.mixed(), proceed=True)
        self.assertEqual(["t-99.99"], [r["task_id"] for r in reports])
        self.assertEqual("aborted", reports[0]["status"])

    def test_declining_the_warnings_aborts_those_tasks_with_the_reason(self):
        reports = tp.aborted_reports(self.mixed(), proceed=False)
        self.assertEqual(["t-01.02", "t-99.99", "t-01.05"], [r["task_id"] for r in reports])
        self.assertEqual("stopped at the warnings", reports[0]["messages"][0])
        self.assertEqual([], tp.runnable(self.mixed(), proceed=False))

    def test_proceeding_runs_the_warned_tasks_and_reports_them_with_warnings(self):
        run = tp.runnable(self.mixed(), proceed=True)
        self.assertEqual(["t-01.02", "t-01.05"], [v["task"]["id"] for v in run])
        self.assertEqual("completed_with_warnings", tp.result_report(run[0])["status"])

    def test_a_done_sheet_task_reports_the_numbers_it_made(self):
        verdict = {"task": {"id": "t", "kind": "create_rls"}, "aborts": [], "warnings": [], "plan": {"number": "R-1"}}
        self.assertEqual(["R-1"], tp.result_report(verdict)["sheets"])
        self.assertNotIn("sheets", tp.result_report(verdict, error="Revit refused"))
        verdict["task"]["kind"] = "create_rls_set"
        verdict["plan"] = {"sheets": [{"number": "R-1"}, {"number": "R-2"}]}
        self.assertEqual(["R-1", "R-2"], tp.result_report(verdict)["sheets"])
        verdict["task"]["kind"] = "populate_room"
        self.assertNotIn("sheets", tp.result_report(verdict))

    def test_what_was_written_is_reported_and_a_failure_reports_none(self):
        element = {"item_id": "i", "element_id": "1", "unique_id": "u", "op": "add"}
        verdict = {"task": {"id": "t", "kind": "populate_room"}, "aborts": [], "warnings": [], "placed": [element]}
        self.assertEqual([element], tp.result_report(verdict)["placed"])
        self.assertNotIn("placed", tp.result_report(verdict, error="Revit refused"))

    def test_a_clean_run_completes_and_an_error_fails(self):
        (v,) = tp.plan_tasks([populate()], Facts())
        self.assertEqual("completed", tp.result_report(v)["status"])
        self.assertEqual("completed_with_warnings", tp.result_report(v, notes=["moved a door"])["status"])
        failed = tp.result_report(v, error="Revit refused")
        self.assertEqual(("failed", ["Revit refused"]), (failed["status"], failed["messages"]))

    def test_a_note_of_what_was_done_is_sent_but_is_no_warning(self):
        (v,) = tp.plan_tasks([populate()], Facts())
        done = [tp.info("sheet RLS-01 made"), tp.info("33 tag(s) placed")]
        report = tp.result_report(v, notes=done)
        self.assertEqual("completed", report["status"])
        self.assertEqual(["sheet RLS-01 made", "33 tag(s) placed"], report["messages"])
        self.assertTrue(all(type(m) is str for m in report["messages"]), "sent as plain text")
        mixed = tp.result_report(v, notes=done + ["tag on item 7 not placed"])
        self.assertEqual("completed_with_warnings", mixed["status"])
        self.assertEqual(3, len(mixed["messages"]))

    def test_a_long_clean_dry_run_is_not_a_warning_for_its_count(self):
        v = {"task": {"id": "t"}, "warnings": [], "aborts": []}
        steps = [tp.info("dry run: step {}".format(i)) for i in range(8)]
        notes = tp.capped(steps, 5, "steps") + [tp.info("dry run: 8 step(s) found, nothing was changed")]
        self.assertEqual("... and 3 more steps", notes[5])
        self.assertIsInstance(notes[5], tp.Info)
        self.assertEqual("completed", tp.result_report(v, notes=notes)["status"])

    def test_a_cap_over_warnings_ends_in_a_plain_count_and_stays_a_warning(self):
        problems = ["could not add {}".format(i) for i in range(7)]
        out = tp.capped(problems, 5, "steps not done")
        self.assertEqual("... and 2 more steps not done", out[-1])
        self.assertNotIsInstance(out[-1], tp.Info)
        self.assertEqual(["a"], tp.capped(["a"], 5, "steps"))


if __name__ == "__main__":
    unittest.main()

