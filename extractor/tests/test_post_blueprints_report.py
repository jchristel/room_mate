"""The line a blueprint push reports."""

import os
import sys
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "pyRevit"))

from room_m.blueprint_report import describe_outcome  # noqa: E402


class Report(unittest.TestCase):
    def test_what_capture_left_out_is_counted(self):
        line = describe_outcome("A", {"outcome": "created", "library_sheets": 1,
                                      "skipped": {"no_footprint": 6, "nested": 2}})
        self.assertIn("1 sheet(s) bound to it; left out: 6 with no footprint", line)
        self.assertIn("2 nested", line)

    def test_a_pending_revision_says_it_too(self):
        line = describe_outcome("A", {"outcome": "pending", "skipped": {"no_footprint": 1, "nested": 0}})
        self.assertIn("left out: 1 with no footprint", line)
        self.assertNotIn("nested", line)

    def test_nothing_left_out_says_nothing(self):
        line = describe_outcome("A", {"outcome": "created", "skipped": {"no_footprint": 0, "nested": 0}})
        self.assertNotIn("left out", line)


if __name__ == "__main__":
    unittest.main()
