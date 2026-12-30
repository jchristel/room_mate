"""The curtain panel tree: every panel family and type the selected models hold, a check box on each node, drawn from
`curtain_tree.xaml`.

ASCII only, and no em-dashes: IronPython 2.7 will not parse a file containing one. All the state is
`room_m.curtain_panels.Choice` (tested without Revit); this only mirrors it into a WPF `TreeView`. The nodes are made
in code because their number is whatever the models hold.

A family box is tri-state (checked, clear, or filled in when only some of its types are ticked) and a click on it ticks
or clears all its types. **Not yet run in Revit.**
"""

import os

from System.Windows.Controls import CheckBox, TreeViewItem

from room_m import curtain_panels

XAML_PATH = os.path.join(os.path.dirname(__file__), "curtain_tree.xaml")


def show(forms, models_text, tree, included):
    """Show the tree for `tree` (`curtain_panels.build_tree`), starting from `included`. Returns the chosen
    `(family, type)` pairs as a sorted list, or None when cancelled."""
    choice = curtain_panels.Choice(tree, included)

    class TreeWindow(forms.WPFWindow):
        def __init__(self):
            forms.WPFWindow.__init__(self, XAML_PATH)
            self.result = None
            self._busy = True
            self._family_boxes = {}
            self._type_boxes = []
            self.tx_models.Text = models_text
            for node in tree:
                family_box = CheckBox()
                family_box.Content = u"{} ({})".format(node["family"] or u"(no family name)", node["count"])
                family_box.IsThreeState = True
                family_box.Tag = node["family"]
                family_box.Click += self.on_family
                item = TreeViewItem()
                item.Header = family_box
                item.IsExpanded = len(tree) <= 6
                for t in node["types"]:
                    type_box = CheckBox()
                    type_box.Content = u"{} ({})".format(t["type"] or u"(no type name)", t["count"])
                    type_box.Tag = (node["family"], t["type"])
                    type_box.Click += self.on_type
                    sub = TreeViewItem()
                    sub.Header = type_box
                    item.Items.Add(sub)
                    self._type_boxes.append(type_box)
                self.tv_panels.Items.Add(item)
                self._family_boxes[node["family"]] = family_box
            self._busy = False
            self._draw()

        def _draw(self):
            self._busy = True
            for box in self._type_boxes:
                family, type_name = box.Tag
                box.IsChecked = curtain_panels.pair(family, type_name) in choice.included
            for family, box in self._family_boxes.items():
                box.IsChecked = choice.family_state(family)
            self.tx_count.Text = choice.lines()
            self._busy = False

        def on_family(self, sender, args):
            if self._busy:
                return
            # a click on a tri-state box goes checked -> clear -> filled in; a family is all or none
            choice.set_family(sender.Tag, choice.family_state(sender.Tag) is not True)
            self._draw()

        def on_type(self, sender, args):
            if self._busy:
                return
            family, type_name = sender.Tag
            choice.set_type(family, type_name, bool(sender.IsChecked))
            self._draw()

        def on_all(self, sender, args):
            choice.set_all(True)
            self._draw()

        def on_none(self, sender, args):
            choice.set_all(False)
            self._draw()

        def on_cancel(self, sender, args):
            self.result = None
            self.Close()

        def on_ok(self, sender, args):
            self.result = choice.chosen()
            self.Close()

    window = TreeWindow()
    window.ShowDialog()
    return window.result
