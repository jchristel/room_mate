"""Reading and sending sheets in groups (`room_m.sheet_run`). Stdlib unittest, CPython."""

import os
import sys
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "pyRevit"))

from room_m import sheet_run  # noqa: E402


class Groups(unittest.TestCase):
    def run_with(self, count, unreadable=(), stop_after=None, lands=None):
        events, groups = [], []

        def read(index, assignment):
            events.append(index)
            return ([], [(assignment, "broken")]) if assignment in unreadable else ([assignment], [])

        def send(group):
            groups.append(group)
            events.append("sent")
            return len(group) if lands is None else lands(len(groups), group)

        out = sheet_run.run(list(range(count)), read, send,
                            lambda: stop_after is not None and len([e for e in events if e != "sent"]) >= stop_after, size=3)
        return out, groups, events

    def test_a_group_is_sent_before_the_next_is_read(self):
        out, groups, events = self.run_with(7)
        self.assertEqual([[0, 1, 2], [3, 4, 5], [6]], groups)
        self.assertEqual([1, 2, 3, "sent", 4, 5, 6, "sent", 7, "sent"], events)
        self.assertEqual((7, 7, False, False), (out["read"], out["sent"], out["cancelled"], out["stopped"]))

    def test_a_cancel_keeps_what_was_sent_and_drops_the_group_in_hand(self):
        out, groups, _events = self.run_with(9, stop_after=5)
        self.assertEqual([[0, 1, 2]], groups)
        self.assertEqual((3, True), (out["sent"], out["cancelled"]))

    def test_a_group_that_does_not_land_ends_the_run(self):
        out, groups, events = self.run_with(9, lands=lambda n, group: 1 if n == 2 else len(group))
        self.assertEqual(2, len(groups))
        self.assertNotIn(7, events, "nothing more is read")
        self.assertEqual((4, True), (out["sent"], out["stopped"]))

    def test_an_unreadable_sheet_is_noted_and_the_rest_go(self):
        out, groups, _events = self.run_with(4, unreadable=(1,))
        self.assertEqual([[0, 2, 3]], groups)
        self.assertEqual([(1, "broken")], out["failures"])

    def test_nothing_readable_sends_nothing(self):
        out, groups, _events = self.run_with(2, unreadable=(0, 1))
        self.assertEqual(([], 0, False), (groups, out["read"], out["stopped"]))


if __name__ == "__main__":
    unittest.main()
