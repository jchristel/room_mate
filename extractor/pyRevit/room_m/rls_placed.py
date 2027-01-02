"""The items a just populated room holds, as an FF&E push writes them, for its sheet task to be planned again.

A sheet task queued with a populate task is planned before the room holds the items, so its tags name elements the
populate then replaces. Once the items are placed the session sends them to the server, which plans the sheet as the
RLS tool does (`POST /tasks/{id}/replan`). Nothing is stored: this is not a push, and a viewer session's unsaved
changes must not become the server's data.

Read the way the push reads them (`exporters.ffe`, `post_ffe.translate_item`), for one room only. Needs Revit.

ASCII only: IronPython 2.7 will not parse a file containing an em-dash.
"""

from room_m.post_common import duhast_object_to_plain
from room_m.post_ffe import FFE, translate_item
from room_m.utils.generic import element_id_str, phase_by_name


def room_items(doc, room, phase_name):
    """The contract's `item` objects of every FF&E instance in `room` in `phase_name`."""
    from duHast.Data.Objects.Collectors import data_item as di
    from duHast.Data.Utils.data_to_file import build_json_for_file
    from duHast.Revit.Family.Export.to_data_item import DEFAULT_ITEM_CATEGORIES, populate_data_item_object

    from room_m.utils.items import instances_by_room, items_in_phase
    from room_m.utils.nesting import read_nesting

    phase = phase_by_name(doc, phase_name)
    allowed = set(int(i) for i in items_in_phase(doc, phase_name, DEFAULT_ITEM_CATEGORIES))
    instances = instances_by_room(doc, phase, DEFAULT_ITEM_CATEGORIES, allowed).get(element_id_str(room.Id), [])
    facts, data = {}, []
    for instance in instances:
        symbol = instance.Symbol
        facts[element_id_str(instance.Id)] = {
            "room": element_id_str(room.Id),
            "category": instance.Category.Name if instance.Category is not None else "",
            "family_name": symbol.FamilyName if symbol is not None else None,
        }
        data.append(populate_data_item_object(doc, instance))
    exported = build_json_for_file({di.DataItem.data_type: data}, "{}".format(doc.Title))
    contribution = {"facts": facts, "nesting": read_nesting(doc)}
    raw_items = duhast_object_to_plain(exported).get(FFE.list_key, [])
    return [item for item in (translate_item(raw, contribution) for raw in raw_items) if item is not None]
