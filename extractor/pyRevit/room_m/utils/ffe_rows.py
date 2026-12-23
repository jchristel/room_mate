"""What Revit says about a few FF&E instances, for the list of items the server does not hold (`room_m.ffe_freshness`).

ASCII only, and no em-dashes: IronPython 2.7 will not parse a file containing one.

Only ever asked about the handful of ids the comparison found, never about the model, so it is not the slow
walk. A failure on one element is an empty row and never a failed export.
"""

from duHast.Revit.Common.element_id import get_element_id_from_int


def _element(doc, item_id):
    try:
        return doc.GetElement(get_element_id_from_int(int(item_id)))
    except Exception:
        return None


def nested_among(doc, ids):
    """The ids of `ids` that are components nested in another family instance (the server leaves those out)."""
    found = []
    for item_id in ids:
        element = _element(doc, item_id)
        try:
            if element is not None and element.SuperComponent is not None:
                found.append(item_id)
        except Exception:
            continue
    return found


def rows_of(doc, ids, code_name):
    """`[{"id", "code", "type_name", "family_name", "category"}]` for the instances `ids`, the code being the type
    parameter named `code_name` (the project's `tag_type_code`; None when the project names none)."""
    from Autodesk.Revit.DB import Element

    rows = []
    for item_id in ids:
        row = {"id": item_id, "code": None, "type_name": None, "family_name": None, "category": None}
        element = _element(doc, item_id)
        try:
            if element is not None:
                symbol = doc.GetElement(element.GetTypeId())
                row["category"] = element.Category.Name if element.Category is not None else None
                if symbol is not None:
                    row["type_name"] = Element.Name.GetValue(symbol)
                    row["family_name"] = symbol.FamilyName
                    if code_name:
                        parameter = symbol.LookupParameter(code_name)
                        value = parameter.AsString() if parameter is not None else None
                        row["code"] = value if value and value != "None" else None
        except Exception:
            pass
        rows.append(row)
    return rows
