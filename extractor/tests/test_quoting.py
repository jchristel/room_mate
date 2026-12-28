"""One path segment, percent-encoded (`room_m.quoting`). Stdlib unittest, CPython."""

import os
import sys
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "pyRevit"))

from room_m.quoting import quote  # noqa: E402


class Quote(unittest.TestCase):
    def test_a_name_with_a_space_and_a_slash_is_one_segment(self):
        self.assertEqual("House%20A", quote("House A"))
        self.assertEqual("a%2Fb", quote("a/b", safe=""))

    def test_an_id_that_is_already_plain_is_unchanged(self):
        self.assertEqual("Building_BF_Framing-1.2~x", quote("Building_BF_Framing-1.2~x"))


if __name__ == "__main__":
    unittest.main()
