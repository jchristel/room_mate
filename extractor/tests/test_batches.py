"""Batching a push of authored things (`room_m.batches`). Stdlib unittest, CPython."""

import os
import sys
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "pyRevit"))

from room_m import batches as b  # noqa: E402


class Batches(unittest.TestCase):
    def test_nothing_is_no_batch(self):
        self.assertEqual([], b.batches([], 10))

    def test_a_batch_closes_at_the_size_and_keeps_the_order(self):
        self.assertEqual([["aaaa", "bbbb"], ["cccc"]], b.batches(["aaaa", "bbbb", "cccc"], 10, 8))

    def test_a_batch_closes_at_the_count(self):
        self.assertEqual([["a", "b"], ["c"]], b.batches(["a", "b", "c"], 2, 100))

    def test_an_item_over_the_size_goes_alone(self):
        self.assertEqual([["a"], ["x" * 50], ["b"]], b.batches(["a", "x" * 50, "b"], 10, 8))

    def test_the_size_for_the_log(self):
        self.assertEqual(3, b.kilobytes("x" * 2600))


if __name__ == "__main__":
    unittest.main()
