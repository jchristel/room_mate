"""What is said about items outside their room (`room_m.placed_check`). Stdlib unittest, CPython."""

import os
import sys
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "pyRevit"))

from room_m import placed_check as pc  # noqa: E402


def stray(element_id, found=None, family="Hook"):
    return {"family": family, "element_id": str(element_id), "found": found}


class Words(unittest.TestCase):
    def test_another_room_no_room_and_unread_read_differently(self):
        self.assertEqual("'Hook' (element 1) is in room 01.12", pc.describe(stray(1, "01.12")))
        self.assertEqual("'Hook' (element 2) is in no room", pc.describe(stray(2)))
        self.assertEqual("'Hook' (element 3) is in a room that could not be read", pc.describe(stray(3, pc.UNREAD)))

    def test_the_summary_counts_them_and_lists_every_id(self):
        text = pc.summary([stray(6400366), stray(6400373)], 13, "01.11")
        self.assertIn("2 of 13 item(s)", text)
        self.assertIn("room 01.11", text)
        self.assertIn("6400366, 6400373", text)

    def test_a_long_list_of_ids_is_cut_and_says_so(self):
        text = pc.summary([stray(n) for n in range(pc.MAX_IDS + 3)], 99, "1")
        self.assertIn("and 3 more in the log", text)


if __name__ == "__main__":
    unittest.main()
