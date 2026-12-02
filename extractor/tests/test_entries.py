"""Where each button's closing line comes from (`room_mate._finishing`). Read from the source: the module imports
Revit."""

import ast
import io
import os
import unittest

ROOM_MATE = os.path.join(os.path.dirname(__file__), "..", "pyRevit", "room_m", "room_mate.py")

BUTTONS = ["export_all_entry", "export_entry", "sheets_export_entry", "blueprint_export_entry", "server_entry",
           "rls_settings_entry", "tasks_entry"]


def finishing():
    """`{function name: its argument names}` for every function wrapped in `_finishing`."""
    with io.open(ROOM_MATE, encoding="utf-8") as handle:
        tree = ast.parse(handle.read())
    out = {}
    for node in tree.body:
        if isinstance(node, ast.FunctionDef) and any(
                isinstance(d, ast.Call) and getattr(d.func, "id", None) == "_finishing" for d in node.decorator_list):
            out[node.name] = [getattr(a, "arg", getattr(a, "id", None)) for a in node.args.args]
    return out


class Finishing(unittest.TestCase):
    def test_every_button_is_closed_once_and_nothing_else_is(self):
        self.assertEqual(sorted(BUTTONS), sorted(finishing()))

    def test_what_is_wrapped_takes_what_a_button_is_given(self):
        for name, args in finishing().items():
            self.assertEqual(["doc", "uiapp", "output", "forms"], args[:4], name)


if __name__ == "__main__":
    unittest.main()
