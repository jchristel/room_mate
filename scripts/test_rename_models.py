"""`rename_models.py` run on copies of the House A sample.

    python scripts/test_rename_models.py
"""

import contextlib
import io
import json
import os
import shutil
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)

import rename_models as tool  # noqa: E402

SAMPLE = os.path.join(HERE, "..", "samples", "house-a")
PROJECT = "House A"
OLD = "Building_BF_Framing_jan.r.christel"
NEW = "Building_BF_Framing"
OTHER = "Building_BF_Framing_sam_lee"
LATER = "2027-01-01T09:33:52.288000Z"


def tree(folder):
    found = {}
    for base, _, files in os.walk(folder):
        for name in files:
            path = os.path.join(base, name)
            found[os.path.relpath(path, folder)] = tool.read(path)
    return found


class OnASample(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.mkdtemp()
        self.addCleanup(shutil.rmtree, self.temp)
        self.home = os.path.join(self.temp, "house-a")
        shutil.copytree(SAMPLE, self.home, ignore=shutil.ignore_patterns(".backups", "*.log"))
        self.layout = tool.Layout(os.path.join(self.home, "server.toml"), os.path.join(self.home, "projects"))
        self.backup = os.path.join(self.temp, "backup")
        # whatever the sample's model is called today, these tests start from a user's local file name
        current = self.layout.stored_models(PROJECT)[0]
        if current != OLD:
            tool.apply(self.layout, {PROJECT: {current: OLD}}, os.path.join(self.temp, "setup"))

    def add_second_user(self):
        """A colleague's copy of the model: the newest rooms snapshot under another name, and the
        same assignment made against it, older."""
        base = os.path.join(self.layout.store, PROJECT)
        os.makedirs(os.path.join(base, OTHER))
        source = tool.json_files(os.path.join(base, OLD))[-1]
        tool.write(os.path.join(base, OTHER, LATER.replace(":", "-") + ".json"),
                   tool.retarget(tool.read(source), OLD, OTHER))
        path = self.layout.manifest_path(PROJECT)
        with open(path, "a", encoding="utf-8") as handle:
            handle.write('\n[models."%s"]\nname = "%s"\nphase = "New Construction"\n'
                         'snapshots = ["%s"]\n' % (OTHER, OTHER, LATER))
        settings = self.layout.settings_files(PROJECT)[0]
        text = tool.read(settings).decode("utf-8")
        head, tail = text.rsplit("[milestones.attachments]\n", 1)
        tool.write(settings, (head + '[milestones.attachments]\n"%s" = "%s"\n' % (OTHER, LATER)
                              + tail).encode("utf-8"))
        original = tool.in_folder(self.layout, PROJECT, "assignments")[0]
        record = tool.read_json(original)
        record["room"]["model_id"] = OTHER
        record["taken_at"] = "2000-01-01T00:00:00Z"
        record["id"] = "older"
        tool.write_json(os.path.join(os.path.dirname(original), "older.json"), record)

    def test_a_rename_moves_everything_and_leaves_no_old_name(self):
        before = tree(os.path.join(self.layout.store, PROJECT, OLD))
        rooms = tool.read_toml(self.layout.manifest_path(PROJECT))["models"][OLD]["snapshots"]
        notes = tool.apply(self.layout, {PROJECT: {OLD: NEW}}, self.backup)
        self.assertEqual([], notes)
        self.assertEqual([NEW], self.layout.stored_models(PROJECT))
        self.assertEqual([NEW], self.layout.all_names(PROJECT))
        after = tree(os.path.join(self.layout.store, PROJECT, NEW))
        self.assertEqual(sorted(before), sorted(after))
        for name, data in after.items():
            self.assertNotIn(OLD.encode(), data, name)
            self.assertEqual(before[name], tool.retarget(data, NEW, OLD), name)
        settings = tool.read_toml(self.layout.settings_files(PROJECT)[0])
        for milestone in settings["milestones"]:
            self.assertEqual([NEW], list(milestone["attachments"]))
        manifest = tool.read_toml(self.layout.manifest_path(PROJECT))
        self.assertEqual(rooms, manifest["models"][NEW]["snapshots"])
        self.assertEqual("New Construction", manifest["models"][NEW]["phase"])

    def test_two_users_copies_merge_into_one_model(self):
        rooms = tool.read_toml(self.layout.manifest_path(PROJECT))["models"][OLD]["snapshots"]
        self.add_second_user()
        notes = tool.apply(self.layout, {PROJECT: {OLD: NEW, OTHER: NEW}}, self.backup)
        self.assertEqual([NEW], self.layout.stored_models(PROJECT))
        manifest = tool.read_toml(self.layout.manifest_path(PROJECT))
        self.assertEqual(rooms + [LATER], manifest["models"][NEW]["snapshots"])
        settings = tool.read_toml(self.layout.settings_files(PROJECT)[0])
        self.assertEqual({NEW: LATER}, settings["milestones"][-1]["attachments"])
        self.assertEqual(1, len(tool.in_folder(self.layout, PROJECT, "assignments")))
        self.assertTrue(any("two assignments" in n for n in notes), notes)
        self.assertTrue(any("two pins" in n for n in notes), notes)

    def test_a_backup_puts_everything_back(self):
        before = tree(self.home)
        tool.apply(self.layout, {PROJECT: {OLD: NEW}}, self.backup)
        self.assertNotEqual(before, tree(self.home))
        tool.restore(self.backup)
        self.assertEqual(before, tree(self.home))

    def test_different_phases_are_not_merged_and_nothing_is_written(self):
        self.add_second_user()
        path = self.layout.manifest_path(PROJECT)
        text = tool.read(path).decode()
        tool.write(path, (text.rsplit("New Construction", 1)[0] + "Future" +
                          text.rsplit("New Construction", 1)[1]).encode())
        before = tree(self.home)
        with self.assertRaises(tool.Refused):
            tool.apply(self.layout, {PROJECT: {OLD: NEW, OTHER: NEW}}, self.backup)
        self.assertEqual(before, tree(self.home))
        self.assertFalse(os.path.exists(self.backup))

    def test_a_change_of_capitals_alone_is_refused(self):
        before = tree(self.home)
        with self.assertRaises(tool.Refused):
            tool.apply(self.layout, {PROJECT: {OLD: OLD.upper()}}, self.backup)
        self.assertEqual(before, tree(self.home))

    def test_unknown_user_names_are_suggested_and_learned_from_the_first_answer(self):
        self.add_second_user()
        answers = iter(["%s" % NEW, "1"])
        with contextlib.redirect_stdout(io.StringIO()):
            chosen = tool.ask(self.layout, PROJECT, [], ask_line=lambda _: next(answers))
        self.assertEqual({OLD: NEW, OTHER: NEW}, chosen)

    def test_nothing_changes_without_apply(self):
        before = tree(self.home)
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            code = tool.main(["--server-settings", os.path.join(self.home, "server.toml"), "--project-settings",
                              os.path.join(self.home, "projects"), "--user", "jan.r.christel",
                              "--server-is-stopped"])
        self.assertEqual(0, code)
        self.assertIn(NEW, out.getvalue())
        self.assertEqual(before, tree(self.home))


class Names(unittest.TestCase):
    def test_every_underscore_is_a_possible_user_name(self):
        self.assertEqual([("A_b", "c"), ("A", "b_c")], tool.splits("A_b_c.rvt"))
        self.assertEqual([], tool.splits("Tower"))

    def test_a_name_that_cannot_be_a_folder_is_refused(self):
        for bad in ("a/b", "..", "", "reference"):
            with self.assertRaises(tool.Refused):
                tool.check_name(bad)

    def test_a_bare_toml_key_is_renamed_too(self):
        text = tool.rename_settings('[milestones.attachments]\nT_sam = "x"\n', {"T_sam": "T"}, [], "s")
        self.assertEqual('[milestones.attachments]\n"T" = "x"\n', text)


if __name__ == "__main__":
    unittest.main()
