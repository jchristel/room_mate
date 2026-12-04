"""The id a document is pushed under (`room_m.model_name`)."""

import os
import sys
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "pyRevit"))

from room_m import model_name as names  # noqa: E402


class Doc(object):
    """A document that can answer only what it is given, like one on an older Revit."""

    def __init__(self, **facts):
        for key, value in facts.items():
            setattr(self, key, value)


class Resolve(unittest.TestCase):
    def test_a_workshared_local_file_is_named_after_its_central_model(self):
        for path in ("\\\\server\\jobs\\Tower_AR.rvt", "RSN://host/jobs/Tower_AR.rvt", "C:/jobs/Tower_AR.RVT"):
            self.assertEqual("Tower_AR", names.resolve("Tower_AR_sam.lee", True, False, False, path, "sam.lee"))

    def test_the_central_name_wins_over_a_user_name_that_is_not_the_files(self):
        # a local file copied from a colleague: the suffix is theirs, the central path is still right
        self.assertEqual("Tower_AR", names.resolve("Tower_AR_sam.lee", True, False, False, "x/Tower_AR.rvt", "kim"))

    def test_without_a_central_path_the_users_own_suffix_comes_off(self):
        self.assertEqual("Tower_AR", names.resolve("Tower_AR_Sam.Lee.rvt", True, False, False, "", "sam.lee"))
        self.assertEqual("Tower_AR", names.resolve("Tower_AR", True, False, False, "", "sam.lee"))
        self.assertEqual("_sam", names.resolve("_sam", True, False, False, "", "sam"))
        self.assertEqual("Tower_AR_kim", names.resolve("Tower_AR_kim", True, False, False, "", ""))

    def test_a_file_that_is_not_workshared_or_is_detached_keeps_its_title(self):
        self.assertEqual("Plan_sam.rvt", names.resolve("Plan_sam.rvt", False, False, False, "", "sam"))
        self.assertEqual("Tower_AR_detached", names.resolve(
            "Tower_AR_detached", True, True, False, "x/Tower_AR.rvt", "sam"))

    def test_a_cloud_model_keeps_its_title(self):
        self.assertEqual("Tower_AR_sam", names.resolve("Tower_AR_sam", True, False, True, "x/other.rvt", "sam"))


class ModelId(unittest.TestCase):
    def test_a_document_that_cannot_say_keeps_its_title(self):
        self.assertEqual("Plan", names.model_id(Doc(Title="Plan")))

    def test_without_the_revit_api_the_user_name_is_still_removed(self):
        doc = Doc(Title="Tower_AR_sam", IsWorkshared=True, Application=Doc(Username="sam"))
        self.assertEqual("Tower_AR", names.model_id(doc))


if __name__ == "__main__":
    unittest.main()
