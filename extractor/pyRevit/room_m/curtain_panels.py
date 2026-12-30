"""Curtain panels as windows: which panel families and types a run includes, and where that choice is kept.

ASCII only, and no em-dashes: IronPython 2.7 will not parse a file containing one. The Revit calls are made inside the
functions that need them, so the pure half (the tree and its check state, what is stored) is tested on CPython
(`extractor/tests/test_curtain_panels.py`).

**Why a person chooses, and why nothing is guessed.** Curtain glazing is not in Revit's windows category
(`OST_Windows`); it is a panel of a curtain wall (`OST_CurtainWallPanels`). But most panels are NOT windows: solid
infill, spandrels, doors, louvres and empty panels are panels too, and no Revit parameter says which are glazing. A
rule here (glass material, a name containing "glaz") would be right on one office's families and silently wrong on the
next. So the Export window lists every panel family and type the selected models hold, as a tree with a check box on
each node, and a type is exported only when it is ticked. The default is none: ticking "Curtain panels" with nothing
chosen is a problem the window names, not an empty push.

**A choice is a (family name, type name) pair, never an id.** Ids are per document and a linked model has its own, so a
choice made across five models by name applies to all five, as a level choice does (`export_form.scope_for_doc`). A
family ticked as a whole stores each of its types: a type added to that family later is NOT included until someone ticks
it, which is the safe way round for a list that decides what the server is told is a window.

**Pushed with the windows, not beside them.** The server replaces a model's windows on every windows push, so a second
push for panels would delete what the first stored. The panels ride in the windows bucket
(`room_m.exporters.windows.export_model`), which is why the window refuses curtain panels without windows
(`export_form.problems`). They are told apart on the server by their type's family and name.

**Kept in two places.** In each selected model's own RoomMate settings (`project_settings`, key `curtain_panels`), so it
travels with the file and everyone who exports that model starts from the same list; and in the per-computer
`prefs` file as the fallback for a model that cannot take a write (a link that is read only), where it is also the
list the window starts from when no model holds one.
"""

from room_m import project_settings

SECTION = "curtain_panels"
PREFS_SECTION = "curtain_panels"


# -- the choice: pure ---------------------------------------------------------------------------------------------


def pair(family, type_name):
    """The choice's key for one panel type. Blank names are kept as blank: a panel with no family name is still a panel."""
    return (u"{}".format(family or u""), u"{}".format(type_name or u""))


def build_tree(inventory):
    """`[{"family", "count", "types": [{"type", "count"}]}]`, families and types in name order, from `inventory`, a list
    of `(family name, type name, how many)`. The same pair listed twice (two models) is added up, so the tree names
    each family and type once whatever the number of models."""
    counts = {}
    for family, type_name, number in inventory:
        key = pair(family, type_name)
        counts[key] = counts.get(key, 0) + int(number)
    families = {}
    for (family, type_name), number in counts.items():
        families.setdefault(family, []).append({"type": type_name, "count": number})
    tree = []
    for family in sorted(families, key=lambda f: f.lower()):
        types = sorted(families[family], key=lambda t: t["type"].lower())
        tree.append({"family": family, "count": sum(t["count"] for t in types), "types": types})
    return tree


class Choice(object):
    """The ticks of the tree: a set of `(family, type)` pairs, and what a family's box shows (all, none or some)."""

    def __init__(self, tree, included=()):
        self.tree = tree
        self.known = set(pair(n["family"], t["type"]) for n in tree for t in n["types"])
        self.included = set(p for p in (tuple(i) for i in included) if p in self.known)

    def set_type(self, family, type_name, on):
        key = pair(family, type_name)
        if key not in self.known:
            return
        if on:
            self.included.add(key)
        else:
            self.included.discard(key)

    def set_family(self, family, on):
        for node in self.tree:
            if node["family"] == family:
                for t in node["types"]:
                    self.set_type(family, t["type"], on)

    def family_state(self, family):
        """True when every type of the family is ticked, False when none is, None when some are (the third state of
        a tri-state box)."""
        for node in self.tree:
            if node["family"] == family:
                ticked = [pair(family, t["type"]) in self.included for t in node["types"]]
                if ticked and all(ticked):
                    return True
                if any(ticked):
                    return None
                return False
        return False

    def set_all(self, on):
        self.included = set(self.known) if on else set()

    def chosen(self):
        """The ticked pairs, sorted: what is stored and what an export is given."""
        return sorted(self.included)

    def lines(self):
        """One line for the window: how many types out of how many are ticked."""
        return "{} of {} panel type(s) chosen".format(len(self.included), len(self.known))


def to_section(chosen):
    """The settings object for a choice: `{"included": [[family, type], ...]}`, sorted so a save that changes nothing
    writes the same text."""
    return {"included": [[f, t] for f, t in sorted(set(tuple(c) for c in chosen))]}


def from_section(section):
    """The set of `(family, type)` pairs in a stored settings object; an object that is not one is an empty choice."""
    if not isinstance(section, dict):
        return set()
    out = set()
    for entry in section.get("included") or []:
        if isinstance(entry, (list, tuple)) and len(entry) == 2:
            out.add(pair(entry[0], entry[1]))
    return out


def merge(choices):
    """The union of several models' stored choices: a pair ticked in any selected model is ticked."""
    out = set()
    for c in choices:
        out |= set(c)
    return out


def wants(chosen, family, type_name):
    """Whether a panel of this family and type is in the choice."""
    return pair(family, type_name) in chosen


# -- the choice's home: the model's settings, then the prefs file -------------------------------------------------


def read_from_doc(doc):
    """This model's stored choice as a set of pairs (empty when it holds none)."""
    return from_section(project_settings.get_section(project_settings.read_text(doc), SECTION))


def initial_choice(docs, saved):
    """What the tree starts with: the union of what the selected models store, else the per-computer copy (`saved`, the
    prefs section) for models that hold none."""
    stored = merge(read_from_doc(d) for d in docs)
    return stored or from_section(saved)


def save_choice(docs, chosen, title_of):
    """Keep `chosen` in every selected model that can take it. Returns `(section for prefs, [problem lines])`: a model
    that cannot be written (read only, a link) is named, and the prefs copy still holds the choice, so it is never lost."""
    section = to_section(chosen)
    problems = []
    for doc in docs:
        ok, message = project_settings.write_section(doc, SECTION, section)
        if not ok:
            problems.append("{}: the curtain panel choice was not stored in the model ({})".format(title_of(doc), message))
    return section, problems


# -- Revit ------------------------------------------------------------------------------------------------------------


def _type_name(symbol):
    """A type's name. `Element.Name` raises on a type in IronPython; the property getter does not (the walls
    exporter found this the same way)."""
    from Autodesk.Revit.DB import Element

    try:
        return Element.Name.GetValue(symbol)
    except Exception:
        return u""


def panel_instances(doc):
    """Every curtain panel instance in `doc`. System panels (glazed, solid, empty) and loaded panel families are both
    `FamilyInstance`s in the `OST_CurtainWallPanels` category."""
    from Autodesk.Revit.DB import BuiltInCategory, FamilyInstance, FilteredElementCollector

    return (
        FilteredElementCollector(doc)
        .OfCategory(BuiltInCategory.OST_CurtainWallPanels)
        .WhereElementIsNotElementType()
        .OfClass(FamilyInstance)
    )


def family_and_type(panel):
    """`(family name, type name)` of a panel, or None when its type cannot be read."""
    try:
        symbol = panel.Symbol
        return pair(symbol.FamilyName, _type_name(symbol))
    except Exception:
        return None


def inventory(doc):
    """`[(family name, type name, count)]` for the panels of `doc`: what the tree lists."""
    counts = {}
    for panel in panel_instances(doc):
        key = family_and_type(panel)
        if key is not None:
            counts[key] = counts.get(key, 0) + 1
    return [(f, t, n) for (f, t), n in counts.items()]


def chosen_panels(doc, chosen):
    """The panel instances of `doc` whose family and type are in `chosen`."""
    out = []
    for panel in panel_instances(doc):
        key = family_and_type(panel)
        if key is not None and key in chosen:
            out.append(panel)
    return out


# -- reading a panel as a window --------------------------------------------------------------------------------------


def to_window_data(doc, panel):
    """A duHast `DataWindow` for one curtain panel, or None when it has nothing to outline: the window reader, told to
    measure solids that have no element id. **Every solid of a curtain panel has none** (measured 2026-12-30 on House A: 17
    panels, every one solid with volume above zero and `Solid.Id` -1), and duHast skips such a solid unless asked not to
    (`include_solids_without_id`), so without it every panel measured as "no geometry"."""
    from duHast.Revit.Windows.Export.to_data_window import populate_data_window_object

    return populate_data_window_object(doc, panel, include_solids_without_id=True)
