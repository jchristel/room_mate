"""The runner's own parts, and that every committed step is defined. No Revit: `python3 -m unittest discover -s
tests/revit/tests`."""

import sys
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(HERE))

import run  # noqa: E402
from rvtest import gherkin, registry  # noqa: E402


class Reader(unittest.TestCase):
    def test_and_takes_the_keyword_before_it_and_tags_carry_down(self):
        feature = gherkin.parse("@a\nFeature: F\n  @b\n  Scenario: S\n    Given x\n    And y\n    Then z\n")
        scenario = feature.scenarios[0]
        self.assertEqual(("a", "b"), scenario.tags)
        self.assertEqual([("Given", "x"), ("Given", "y"), ("Then", "z")], [(s.keyword, s.text) for s in scenario.steps])

    def test_what_is_not_understood_is_refused(self):
        for text in ("Scenario: S\n", "Feature: F\n  Scenario: S\n    Given x\n    | a |\n",
                     "Feature: F\n  Scenario Outline: S\n    Given x\n    Examples:\n"):
            with self.assertRaises(ValueError):
                gherkin.parse(text)


class Features(unittest.TestCase):
    def test_every_step_has_exactly_one_definition(self):
        run.load_steps()
        self.assertEqual([], run.check(run.features([], [])))

    def test_an_unknown_step_is_refused(self):
        with self.assertRaises(ValueError):
            registry.find("nothing says this")


if __name__ == "__main__":
    unittest.main()
