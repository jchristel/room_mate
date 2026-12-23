"""The window shown when a blueprint export finds the server's FFE push out of date (`room_m.ffe_freshness`):
two lists, what the server holds that the room no longer does, and what the room has that the server does not.
Drawn from `ffe_stale.xaml`.

ASCII only, and no em-dashes: IronPython 2.7 will not parse a file containing one.

A message box cannot show this once a few rooms differ, so each side is a list with a row per item (room, code,
type, family, id) that scrolls. **Cancel is the default button**: the safe answer is to push the FFE and export
again. The rows are made in code, as the other windows do (no DataGrid or ListView).

**Not yet run in Revit.**
"""

import os

from System.Windows import FontWeights, GridLength, GridUnitType, Thickness, TextTrimming
from System.Windows.Media import Color, SolidColorBrush
from System.Windows.Controls import ColumnDefinition, Grid, TextBlock

from room_m import ffe_freshness

XAML_PATH = os.path.join(os.path.dirname(__file__), "ffe_stale.xaml")

# (heading, width in pixels, or None for the share left over): the columns of both lists
COLUMNS = (("Room", 170), ("Code", 110), ("Type", None), ("Family", None), ("Id", 80))


def _row(texts, bold=False):
    grid = Grid()
    for _, width in COLUMNS:
        column = ColumnDefinition()
        column.Width = GridLength(1, GridUnitType.Star) if width is None else GridLength(width)
        grid.ColumnDefinitions.Add(column)
    for index, text in enumerate(texts):
        block = TextBlock()
        block.Text = text or ""
        block.Margin = Thickness(0, 1, 8, 1)
        block.TextTrimming = TextTrimming.CharacterEllipsis
        block.ToolTip = text or None
        if bold:
            block.FontWeight = FontWeights.SemiBold
        Grid.SetColumn(block, index)
        grid.Children.Add(block)
    return grid


GREY = SolidColorBrush(Color.FromRgb(238, 238, 238))


def _fill(panel, border, rows):
    """The list, or when it is empty a greyed, faded panel saying so: a list with nothing in it is the half of the
    window the person can ignore, and it should look like it."""
    panel.Children.Clear()
    if not rows:
        block = TextBlock()
        block.Text = "Nothing."
        block.Margin = Thickness(0, 1, 0, 1)
        panel.Children.Add(block)
        border.Opacity = 0.45
        border.Background = GREY
        return
    panel.Children.Add(_row([heading for heading, _ in COLUMNS], bold=True))
    for row in rows:
        panel.Children.Add(_row(row))


def show(forms, gone, added, added_unexplained):
    """Show the window and return True when the person chose to export anyway, False otherwise (the default).

    `gone` and `added` are `[(room label, row dict), ...]`. `added_unexplained` is how many of the `added` rows the server's
    own skipping (items with no footprint) does not account for: the rest may be such items, which a blueprint never holds."""

    class StaleWindow(forms.WPFWindow):
        def __init__(self):
            forms.WPFWindow.__init__(self, XAML_PATH)
            self.go = False
            self.tx_gone.Text = "In the server's FFE push, not in the model now: {}".format(len(gone))
            _fill(self.sp_gone, self.bd_gone, ffe_freshness.table(gone))
            self.tx_added.Text = "In the model now, not in the server's FFE push: {}".format(len(added))
            note = "Items the room has that the server does not hold."
            if added and added_unexplained < len(added):
                note += " {} of these may be items without a footprint, which a blueprint never holds.".format(
                    len(added) - added_unexplained)
            self.tx_added_note.Text = note
            _fill(self.sp_added, self.bd_added, ffe_freshness.table(added))

        def on_go(self, sender, args):
            self.go = True
            self.Close()

        def on_cancel(self, sender, args):
            self.go = False
            self.Close()

    window = StaleWindow()
    window.ShowDialog()
    return window.go
