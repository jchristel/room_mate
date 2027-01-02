"""Make one room layout sheet in Revit, from a checked task. What `room_m.rls_task` planned, done.

ASCII only, and no em-dashes: IronPython 2.7 will not parse a file containing one.

**duHast does the Revit work; this module decides the order and what goes where.** Sheets, views,
viewports, elevation markers, schedules and tags are made by `duHast.Revit.Views`, `.Annotation`,
`.Rooms` and `.Family` (the helpers added for this, and the existing ones it fixed). What stays here is the
arithmetic from the task's millimetres to Revit's feet, and the sequence.

**One task is one transaction group**: when any step fails the group is rolled back and the task is
reported failed, so a failed task leaves no trace (`in_transaction_group`).

**Assumptions to verify in Revit**, each stated where it is made: an elevation marker turned about
its point turns the views on it; a view's `ViewDirection` points at the viewer; the crop box of an
elevation has its far extent at negative z. A view that does not face the way the plan says is
reported as a note, not hidden.

Item tags in the elevations come from the server's elevation rules (`_elevation_tags`).

**Not placed yet**: the
rectangle drawn round an item a person chose to tag, and a tag's own text. Schedule size is Revit's.

**Run in Revit** (from 2026-11-01; section boxes, annotation crops, elevation tags, camera turns and moved viewports
checked against their templates 2027-01-02).
"""

import math

from Autodesk.Revit.DB import (
    TagMode,
    TagOrientation,
    BuiltInCategory,
    BuiltInParameter,
    Element,
    ElevationMarker,
    FilteredElementCollector,
    ScheduleSheetInstance,
    SpatialElementBoundaryOptions,
    Transaction,
    TransactionGroup,
    View,
    ViewFamily,
    ViewSheet,
    Viewport,
    XYZ,
)

from duHast.Revit.Annotation.independent_tags_create import create_independent_tag_without_transaction_wrapper


def _independent_tag(doc, view, element, head, tag_type_id, *rest):
    """Tag `element` in `view` with the project's independent tag, which is a MULTI CATEGORY tag family.

    It must be made in `TM_ADDBY_MULTICATEGORY`: duHast's default, `TM_ADDBY_CATEGORY`, needs a tag type loaded for the
    element's own category and fails with "There is no loaded tag type that can be used when tagging referenceToTag with
    tagMode" in a model that has only the multi category one. A duHast without the `tag_mode` argument (an older copy)
    raises TypeError before it does anything, and then gets the call it always had."""
    try:
        return create_independent_tag_without_transaction_wrapper(
            doc, view, element, head, tag_type_id, *rest, tag_mode=TagMode.TM_ADDBY_MULTICATEGORY)
    except TypeError:
        return create_independent_tag_without_transaction_wrapper(doc, view, element, head, tag_type_id, *rest)
from duHast.Revit.Common.element_id import get_el_id_int, get_element_id_from_int
from duHast.Revit.Common.transaction import in_transaction, in_transaction_group
from duHast.Revit.Family.family_symbol_lookup import (
    get_family_symbol_by_full_name,
    get_title_block_symbol_by_name,
)
from duHast.Revit.Rooms.room_tags_create import create_room_tag_without_transaction_wrapper
from duHast.Revit.Rooms.rooms import get_room_phase
from duHast.Revit.Views.elevation_marker import (
    create_elevation_marker_without_transaction_wrapper,
    create_elevation_on_marker_without_transaction_wrapper,
    rotate_elevation_marker_without_transaction_wrapper,
    set_elevation_extent_without_transaction_wrapper,
)
from duHast.Revit.Views.plan_view_create import create_view_plan
from duHast.Revit.Views.schedules_create import (
    duplicate_schedule_without_transaction_wrapper,
    place_schedule_on_sheet_without_transaction_wrapper,
    set_first_filter_value_without_transaction_wrapper,
)
from duHast.Revit.Views.sheets import get_sheet_num_to_elem_dict
from duHast.Revit.Views.sheets_create import create_sheet
from duHast.Revit.Views.schedules import get_schedule_by_name
from duHast.Revit.Views.views import get_view_family_type_by_name
from duHast.Revit.Views.view_3d_create import create_view_3d_around_box_without_transaction_wrapper
from duHast.Revit.Views.views_crop import set_view_crop_around_point_without_transaction_wrapper
from duHast.Revit.Views.views_names import get_views_in_name_collision
from duHast.Utilities.Objects.result import Result
from duHast.Revit.Views.annotation_crop import set_annotation_crop_without_transaction_wrapper
from duHast.Revit.Views.viewports_create import create_viewport_without_transaction_wrapper

from room_m import apply_geometry as geo
from room_m import section_box
from room_m import view_walls
from room_m.utils.rooms import level_z_ft
from room_m import detail_numbers
from room_m import rls_settings
from room_m import task_log
from room_m.task_plan import info
from room_m.apply_facts import RevitFacts

# How far beyond the room a plan view's crop reaches when the task carries no crop and the template viewport none.
CROP_MARGIN_MM = 600.0
# How far a 3D view's section box stands off the room on every side.
SECTION_MARGIN_MM = 600.0
# A view whose direction is this close to what the plan said (dot product) faces it.
FACES_PLAN = 0.9


class RlsFacts(RevitFacts):
    """What the open model can say about an RLS task (the `facts` `room_m.rls_task` asks)."""

    def room_values(self, room):
        """Every parameter of the room by name, as text, for the naming templates."""
        values = {}
        for p in room.Parameters:
            try:
                name = p.Definition.Name
                text = p.AsString()
                if text is None:
                    text = p.AsValueString()
                values.setdefault(name, text if text is not None else "")
            except Exception:
                continue
        return values

    def title_block_exists(self, name):
        return get_title_block_symbol_by_name(self.doc, name) is not None

    def view_type_exists(self, kind, name):
        if kind == "viewport":
            return self.viewport_type(name) is not None
        wanted = {"plan": ViewFamily.FloorPlan, "three_d": ViewFamily.ThreeDimensional}.get(kind, ViewFamily.Elevation)
        return self._view_type(wanted, name) is not None

    def viewport_type(self, name):
        """The viewport type with this name, or None (see `rls_settings.viewport_types`)."""
        for t in rls_settings.viewport_types(self.doc):
            if Element.Name.GetValue(t) == name:
                return t
        return None

    def _view_type(self, family, name):
        return get_view_family_type_by_name(self.doc, family, name)

    def schedule(self, name):
        return get_schedule_by_name(self.doc, name)

    def schedule_exists(self, name):
        return self.schedule(name) is not None

    def schedule_filters_on_room_number(self, name):
        schedule = self.schedule(name)
        try:
            return schedule is not None and rls_settings.first_filter_is_room_number(schedule)
        except Exception:
            return False

    def tag_symbol(self, kind, name):
        category = BuiltInCategory.OST_RoomTags if kind == "room" else BuiltInCategory.OST_MultiCategoryTags
        return get_family_symbol_by_full_name(self.doc, category, name)

    def tag_type_exists(self, kind, name):
        return bool(name) and self.tag_symbol(kind, name) is not None

    def line_detail_symbol(self, name):
        """The type of a line based detail family named "Family : Type", or None (also for a detail family of another kind)."""
        symbol = get_family_symbol_by_full_name(self.doc, BuiltInCategory.OST_DetailComponents, name) if name else None
        return symbol if symbol is not None and rls_settings.is_line_based_detail(symbol) else None

    def line_detail_exists(self, name):
        return self.line_detail_symbol(name) is not None

    def sheet_exists(self, number):
        return number in get_sheet_num_to_elem_dict(self.doc)

    def views_in_use(self, names):
        return get_views_in_name_collision(self.doc, names)

    def views_named(self, names):
        """The views and schedules (no templates) with one of these names, whatever their case."""
        wanted = set(n.strip().lower() for n in names)
        return [v for v in FilteredElementCollector(self.doc).OfClass(View)
                # a sheet is a View too, and one may well be named like a view that is wanted
                if not v.IsTemplate and not isinstance(v, ViewSheet) and Element.Name.GetValue(v).strip().lower() in wanted]

    def views_kept(self, names, numbers):
        """Of `names`, those an overwrite of the sheets `numbers` would have to delete a view it may not: one on
        another sheet (a schedule can be on several), or the view that is open, which Revit cannot delete."""
        replaced = set(
            get_el_id_int(sheet.Id)
            for number, sheet in get_sheet_num_to_elem_dict(self.doc).items() if number in numbers)
        on = {}
        for port in FilteredElementCollector(self.doc).OfClass(Viewport):
            on.setdefault(get_el_id_int(port.ViewId), set()).add(get_el_id_int(port.SheetId))
        for placed in FilteredElementCollector(self.doc).OfClass(ScheduleSheetInstance):
            on.setdefault(get_el_id_int(placed.ScheduleId), set()).add(get_el_id_int(placed.OwnerViewId))
        active = self.doc.ActiveView
        open_id = get_el_id_int(active.Id) if active is not None else None
        kept = [Element.Name.GetValue(v) for v in self.views_named(names)
                if on.get(get_el_id_int(v.Id), set()) - replaced or get_el_id_int(v.Id) == open_id]
        if open_id in replaced:
            kept.append(Element.Name.GetValue(active))
        return kept


MM_PER_FT = geo.MM_PER_FT
# How transparent (0 to 100) an item along a hidden wall is drawn in a new 3D view: seen, without hiding the room.
SEE_THROUGH = 70


def _ft(mm):
    return geo.mm_to_ft(mm)


def _bottom_edge(view):
    """`(start, end)`: the bottom edge of `view`'s crop box in the model, left to right as the view is looked at. The
    crop box's own x runs along the view's right and its y up, so its bottom left corner is (Min.X, Min.Y) and the edge
    is the crop's width; its z is the near plane, and duHast projects onto the view's plane in any case."""
    crop = view.CropBox
    t = crop.Transform
    return t.OfPoint(XYZ(crop.Min.X, crop.Min.Y, crop.Max.Z)), t.OfPoint(XYZ(crop.Max.X, crop.Min.Y, crop.Max.Z))


def _reference_point(element, tag):
    """The XYZ an elevation tag's offsets start from (`geo.elevation_reference_ft`): the item's bounding box in the
    model, not in a view, because the samples were read that way."""
    point = element.Location.Point
    box = element.get_BoundingBox(None)
    box_ft = ((box.Min.X, box.Min.Y, box.Min.Z), (box.Max.X, box.Max.Y, box.Max.Z)) if box is not None else None
    at = geo.elevation_reference_ft(tag, (point.X, point.Y, point.Z), box_ft)
    return XYZ(*at) if at is not None else None


class RlsWriter(object):
    def __init__(self, doc, facts):
        self.doc = doc
        self.facts = facts
        self._ports = {}
        self._viewport_type_id = None
        self._level_z = 0.0
        self._elevation_views = {}
        self._centres = []

    def __call__(self, verdict):
        """Make the sheet of `verdict`; return its notes. Raises, with the model rolled back, when
        a step fails."""
        plan = verdict["plan"]
        notes = []
        self._ports = dict((kind, []) for kind in detail_numbers.KINDS)
        self._elevation_views = {}
        self._centres = []
        task_log.step("sheet {} {}: transaction group".format(plan["number"], plan["name"]))
        group = TransactionGroup(self.doc, "RoomMate RLS {}".format(plan["number"]))
        outcome = in_transaction_group(group, lambda: self._write(verdict["task"], plan, notes))
        self.facts.refresh()
        if not outcome.status:
            task_log.error("sheet {}: rolled back: {}".format(plan["number"], outcome.message.strip()))
            raise RuntimeError(outcome.message.strip() or "the sheet could not be made")
        task_log.info("sheet {}: made".format(plan["number"]))
        return notes

    # -- the sequence -----------------------------------------------------------------------

    def _write(self, task, plan, notes):
        result = Result()
        try:
            task_log.step("find the room, its level and phase")
            room = plan["room"]
            level = room.Level
            self._level_z = level_z_ft(room, level)
            # the views belong to the phase the room does, whatever the task says
            phase = get_room_phase(self.doc, room)
            task_log.step("sheet {}".format(plan["number"]))
            vp_type = self.facts.viewport_type(plan["viewport_type"]) if plan.get("viewport_type") else None
            self._viewport_type_id = vp_type.Id if vp_type is not None else None
            self._replace(plan, notes)
            sheet = self._sheet(plan)
            task_log.step("plan view")
            plan_view = self._plan_view(plan, room, level, phase, sheet, notes)
            task_log.step("elevations")
            self._elevations(plan, room, level, phase, plan_view, sheet, notes)
            task_log.step("3D views")
            self._three_ds(plan, room, level, phase, sheet, notes)
            task_log.step("schedule")
            self._schedule(plan, room, sheet, notes)
            task_log.step("detail numbers")
            self._number_details(plan)
            task_log.step("tags")
            self._tags(task, plan, room, plan_view, level, notes)
            task_log.step("2D grids")
            self._elevation_grids(plan, notes)
            task_log.step("viewport positions")
            self._centre_viewports(notes)
            notes.append(info("sheet {} made".format(plan["number"])))
        except Exception as e:
            task_log.exception("sheet {} failed".format(plan.get("number")))
            result.update_sep(False, str(e))
        return result

    def _replace(self, plan, notes):
        """Delete what an `overwrite_rls` task replaces (`rls_task.existing`), inside the task's transaction group:
        a sheet that then fails to be made leaves the old one where it was."""
        replace = plan.get("replace")
        if not replace:
            return
        sheets = get_sheet_num_to_elem_dict(self.doc)
        old_sheets = [sheets[n] for n in replace["sheets"] if n in sheets]
        old_views = self.facts.views_named(replace["views"])
        if not old_sheets and not old_views:
            return

        markers = self._markers_of([v.Id for v in old_views])

        def work():
            for element_id in [v.Id for v in old_views] + [s.Id for s in old_sheets]:
                # deleting one element can take another with it (the last view of an elevation marker)
                if self.doc.GetElement(element_id) is not None:
                    self.doc.Delete(element_id)
            # an elevation marker stays when its views are deleted: one left with none is taken with them
            # (measured: one stray marker per overwrite without this)
            for marker_id in markers:
                marker = self.doc.GetElement(marker_id)
                if marker is not None and marker.CurrentViewCount == 0:
                    self.doc.Delete(marker_id)
            return Result()

        self._step("replace what exists", work)
        notes.append(info("replaced {} sheet(s) and {} view(s) that already existed".format(len(old_sheets), len(old_views))))

    def _markers_of(self, view_ids):
        """The ids of the elevation markers that hold one of these views."""
        wanted = set(get_el_id_int(i) for i in view_ids)
        found = []
        for marker in FilteredElementCollector(self.doc).OfClass(ElevationMarker):
            if any(not marker.IsAvailableIndex(i) and get_el_id_int(marker.GetViewId(i)) in wanted
                   for i in range(marker.MaximumViewCount)):
                found.append(marker.Id)
        return found

    def _step(self, name, work):
        """Run `work` (returns a duHast Result) in a transaction of its own; a failure raises."""
        task_log.step(name)
        outcome = in_transaction(Transaction(self.doc, name), work)
        if not outcome.status:
            task_log.error("{}: {}".format(name, outcome.message.strip()))
            raise RuntimeError("{}: {}".format(name, outcome.message.strip()))
        return outcome

    def _regenerate(self):
        """Bring the document up to date. Revit refuses `Regenerate` outside a transaction, so it gets one."""
        def work():
            result = Result()
            self.doc.Regenerate()
            return result

        self._step("RoomMate: regenerate", work)

    def _sheet(self, plan):
        symbol = get_title_block_symbol_by_name(self.doc, plan["title_block"])
        outcome = create_sheet(self.doc, str(plan["number"]), str(plan["name"]), symbol)
        if not outcome.status or not outcome.result:
            raise RuntimeError("sheet {}: {}".format(plan["number"], outcome.message.strip()))
        return outcome.result[0]

    def _plan_view(self, plan, room, level, phase, sheet, notes):
        view_type = self.facts._view_type(ViewFamily.FloorPlan, plan["plan_view_type"])
        outcome = create_view_plan(self.doc, level, view_type, plan["plan_name"], phase)
        if not outcome.status or not outcome.result:
            raise RuntimeError("plan view {}: {}".format(plan["plan_name"], outcome.message.strip()))
        view = outcome.result[0]

        vp = plan["plan_viewport"]
        placed = plan.get("plan_crop")
        if placed:
            # The server kept the template crop's offset from its room's box on every side (rls_plan::plan_crop).
            size = placed["size"]
            centre = XYZ(_ft(placed["centre"][0]), _ft(placed["centre"][1]), self._level_z)
        else:
            box = room.get_BoundingBox(None)
            room_w = (box.Max.X - box.Min.X) * geo.MM_PER_FT + 2 * CROP_MARGIN_MM
            room_h = (box.Max.Y - box.Min.Y) * geo.MM_PER_FT + 2 * CROP_MARGIN_MM
            size = (geo.crop_size_mm(vp, room_w, room_h) if vp else None) or (room_w, room_h)
            centre = XYZ((box.Max.X + box.Min.X) / 2.0, (box.Max.Y + box.Min.Y) / 2.0, self._level_z)

        def crop():
            view.Scale = int(plan["plan_scale"])
            return set_view_crop_around_point_without_transaction_wrapper(view, centre, _ft(size[0]), _ft(size[1]))

        self._step("RoomMate: crop {}".format(plan["plan_name"]), crop)
        if placed and placed.get("turn_deg"):
            self._turn_plan(view, centre, placed["turn_deg"], plan["plan_name"], notes)
        self._annotation_crop(view, vp, plan["plan_name"])
        self._title_on_sheet(view, plan.get("plan_title"), plan["plan_name"], notes)
        on, at_mm = self._place_on(plan, sheet)
        self._viewport(on, view, vp, notes, "plan", "plan", at_mm)
        return view

    def _turn_plan(self, view, centre, turn_deg, name, notes):
        """Turn the plan by `turn_deg` about the crop's centre, so a room at an angle to its template sits on the sheet
        the way the template's does (`rls.plan_crop.turn`, chosen by the server from the walls). The crop is already
        the right size round `centre`, and a turn about its own centre keeps that. A plan ignores a turned
        `CropBox.Transform`, so duHast turns the element that draws the crop (`views_crop.rotate_view_crop`, measured in
        Revit 2026). **A failure is a note, never an abort**: the view keeps its crop in the right place, unturned."""
        try:
            from duHast.Revit.Views.views_crop import rotate_view_crop_without_transaction_wrapper
        except ImportError:
            notes.append("{}: not turned {:.1f} degrees to the room: the duHast loaded cannot turn a plan view "
                         "(it is older than the one this needs)".format(name, turn_deg))
            return
        try:
            self._regenerate()
            self._step(
                "RoomMate: turn {} {:.2f} deg".format(name, turn_deg),
                lambda: rotate_view_crop_without_transaction_wrapper(self.doc, view, centre, math.radians(turn_deg)),
            )
            notes.append(info("{}: turned {:.1f} degrees to the room".format(name, turn_deg)))
        except Exception as e:
            task_log.exception("turning {}".format(name))
            notes.append("{}: not turned {:.1f} degrees to the room ({})".format(name, turn_deg, e))

    def _title_on_sheet(self, view, title, name, notes):
        """Write `title` to the view's Title on Sheet (`BuiltInParameter.VIEW_DESCRIPTION`, which the Revit API
        documents as `ParameterTypeId.ViewDescription`), the text the viewport's title shows instead of the view
        name. Nothing is done when the settings have no template for this kind. A view without the parameter (a
        schedule may have none) or one that refuses it is a note: the view is made either way."""
        if not title:
            return
        parameter = view.get_Parameter(BuiltInParameter.VIEW_DESCRIPTION) or view.LookupParameter("Title on Sheet")
        if parameter is None or parameter.IsReadOnly:
            notes.append("{}: it has no Title on Sheet to write '{}' to".format(name, title))
            return

        def work():
            result = Result()
            if not parameter.Set(str(title)):
                result.update_sep(False, "Revit did not take the value")
            return result

        try:
            self._step("RoomMate: title on sheet of {}".format(name), work)
        except Exception as e:
            notes.append("{}: its Title on Sheet was not set ({})".format(name, e))

    def _annotation_crop(self, view, template_vp, name):
        """Give the view the annotation crop its template view has (on or off, and where its edges are from the
        view crop), once its own crop is final. Nothing is done for a template that did not carry it."""
        wanted = geo.annotation_crop_of(template_vp)
        if wanted is None:
            return
        self._step(
            "RoomMate: annotation crop of {}".format(name),
            lambda: set_annotation_crop_without_transaction_wrapper(view, wanted[0], wanted[1]),
        )

    def _place_on(self, item, sheet):
        """`(sheet, centre_mm)`: where a view of `item` goes. One sheet; the centre is where a person moved it on the
        tasks page (`rls.viewport_moves`, mm from the paper's bottom left), else `None`: the template viewport's place.
        A set's writer (`room_m.rls_set_write`) answers the item's own sheet and centre from the task."""
        return sheet, item.get("centre_mm")

    def _viewport(self, sheet, view, template_vp, notes, label, kind, at_mm=None):
        # a set's task says where each viewport's centre is on its sheet (mm from the paper's bottom left)
        at = (_ft(at_mm[0]), _ft(at_mm[1])) if at_mm else None
        if at is None:
            at = (geo.viewport_centre_ft(template_vp) if template_vp else None)
        if at is None:
            at = (0.0, 0.0)
            notes.append("the {} viewport had no place on the template sheet: put at the sheet's origin".format(label))
        self._regenerate()
        type_id = self._viewport_type_id
        label_offset, label_length = geo.viewport_label_ft(template_vp)
        outcome = self._step(
            "RoomMate: viewport {}".format(view.Name),
            lambda: create_viewport_without_transaction_wrapper(
                self.doc, sheet, view, XYZ(at[0], at[1], 0.0), type_id,
                XYZ(label_offset[0], label_offset[1], 0.0) if label_offset else None, label_length),
        )
        port = outcome.result[0] if outcome.result else None
        if port is not None:
            self._ports[kind].append(port)
            self._centres.append((port, at, label))
        return port

    def _centre_viewports(self, notes):
        """Put every viewport's centre back where it was asked for. **Last**: a viewport's box changes with what is
        drawn in its view (tags, the 2D grid), and Revit does not keep the centre when it does (measured: up to
        17 mm on an elevation)."""
        if not self._centres:
            return
        self._regenerate()

        def work():
            for port, at, _label in self._centres:
                port.SetBoxCenter(XYZ(at[0], at[1], 0.0))
            return Result()

        try:
            self._step("RoomMate: viewport positions", work)
        except Exception as e:
            notes.append("the viewports were not put back at their places ({})".format(e))

    def _number_details(self, plan):
        """Give the viewports their detail numbers (`room_m.detail_numbers`). Revit numbers a new viewport
        itself and a number may be used once per sheet, so each viewport is first parked on a place holder
        and only then given its real number: an automatic number can never block one of ours."""
        ports = [(kind, port) for kind in detail_numbers.KINDS for port in self._ports.get(kind, [])]
        wanted = []
        for kind in detail_numbers.KINDS:
            labels = plan["detail_numbers"].get(kind, [])
            # a viewport that failed to be made leaves its label unused rather than shifting the rest
            wanted.extend(labels[:len(self._ports.get(kind, []))])
        if not ports:
            return

        def put(values):
            result = Result()
            try:
                for (_kind, port), value in zip(ports, values):
                    port.get_Parameter(BuiltInParameter.VIEWPORT_DETAIL_NUMBER).Set(value)
            except Exception as e:
                result.update_sep(False, str(e))
            return result

        self._step("RoomMate: detail numbers (place holders)", lambda: put(detail_numbers.placeholders(len(ports))))
        self._step("RoomMate: detail numbers", lambda: put(wanted))

    def _elevations(self, plan, room, level, phase, plan_view, sheet, notes):
        if not plan["elevations"]:
            return
        view_type = self.facts._view_type(ViewFamily.Elevation, plan["elevation_view_type"])
        bottom = self._bottom_of(room, plan.get("ignore_base_offset"))
        by_marker = {}
        order = []
        for e in plan["elevations"]:
            key = e["marker_id"]
            if key not in by_marker:
                by_marker[key] = []
                order.append(key)
            by_marker[key].append(e)
        for key in order:
            self._marker(by_marker[key], view_type, level, phase, plan_view, plan, sheet, notes, bottom)

    def _bottom_of(self, room, ignore_offset):
        """The bottom of every elevation of `room` (`apply_geometry.elevation_bottom_ft`); `_level_z` is its level."""
        base = room.get_Parameter(BuiltInParameter.ROOM_LOWER_OFFSET)
        return geo.elevation_bottom_ft(self._level_z, base.AsDouble() if base is not None else None, ignore_offset)

    # the size of the marker the task's slot numbers count; None: the template's, read from the views
    _slots_numbered_for = None

    def _slots(self, marker, elevations):
        """The slot of `marker` each of its elevations goes on (`apply_geometry.marker_slots`)."""
        return geo.marker_slots(
            [e["marker_index"] for e in elevations], [e["looks"] for e in elevations],
            marker.MaximumViewCount, self._slots_numbered_for)

    def _marker(self, elevations, view_type, level, phase, plan_view, plan, sheet, notes, bottom):
        first = elevations[0]
        loc = first["marker_location"]
        location = XYZ(_ft(loc[0]), _ft(loc[1]), self._level_z)
        scale = first["scale"] or plan["plan_scale"]
        marker = self._step(
            "RoomMate: elevation marker",
            lambda: create_elevation_marker_without_transaction_wrapper(self.doc, view_type, location, scale),
        ).result[0]

        made = []
        for e, slot in zip(elevations, self._slots(marker, elevations)):
            outcome = self._step(
                "RoomMate: {}".format(e["name"]),
                lambda e=e, slot=slot: create_elevation_on_marker_without_transaction_wrapper(
                    self.doc, marker, plan_view, slot, e["name"], phase.Id),
            )
            made.append((e, outcome.result[0]))
            # the template's view id says which server tags belong to this new view
            self._elevation_views[e["view_id"]] = outcome.result[0]

        # Which way index 0 of a new marker looks is Revit's to say: turn the marker by how far the
        # first view is from where the plan wants it, then check every view.
        first_view = made[0][1]
        wanted = math.atan2(first["looks"][1], first["looks"][0])
        direction = first_view.ViewDirection
        actual = math.atan2(-direction.Y, -direction.X)
        delta = math.atan2(math.sin(wanted - actual), math.cos(wanted - actual))
        if abs(delta) > 1e-3:
            self._step(
                "RoomMate: turn elevation marker",
                lambda: rotate_elevation_marker_without_transaction_wrapper(self.doc, marker, location, delta),
            )
        self._regenerate()

        for e, view in made:
            line_start = XYZ(_ft(e["line_start"][0]), _ft(e["line_start"][1]), self._level_z)
            line_end = XYZ(_ft(e["line_end"][0]), _ft(e["line_end"][1]), self._level_z)
            self._step(
                "RoomMate: extent of {}".format(e["name"]),
                lambda view=view, e=e, s=line_start, t=line_end: set_elevation_extent_without_transaction_wrapper(
                    view, s, t, _ft(e["depth_mm"]) if e.get("depth_mm") else None,
                    _ft(e["height_mm"]) if e.get("height_mm") else None, bottom),
            )
            self._check_vertical_extent(view, e, bottom, notes)
            self._annotation_crop(view, e["viewport"], e["name"])
            d = view.ViewDirection
            looks = e["looks"]
            if (-d.X * looks[0] - d.Y * looks[1]) < FACES_PLAN:
                notes.append("{} does not face the way the plan says (the marker's other views are at fixed quarter turns)".format(e["name"]))
            self._title_on_sheet(view, e.get("title"), e["name"], notes)
            on, at_mm = self._place_on(e, sheet)
            self._viewport(on, view, e["viewport"], notes, e["name"], "elevation", at_mm)

    def _elevation_grids(self, plan, notes):
        """The 2D grid (`elevation_grid`, a line based detail family) along the bottom of every new elevation: from the
        crop's bottom left corner to its bottom right, so it is as long as the elevation is wide. **The last step of the
        sheet**, after every tag, so the crop is final; and it never stops the sheet: anything that goes wrong, in all the
        elevations or in one, is a note and the sheet is made without that grid. duHast places it
        (`place_a_line_based_detail_family_instance_in_view`, newer than duHast's last release: an older one is a note)."""
        name = plan.get("elevation_grid")
        if not name or not plan["elevations"]:
            return
        try:
            try:
                from duHast.Revit.Family.family_instance_create import place_a_line_based_detail_family_instance_in_view
            except ImportError:
                notes.append("no 2D grid placed: the duHast loaded cannot place a line based detail family (it is older than the one this needs)")
                return
            symbol = self.facts.line_detail_symbol(name)
            if symbol is None:
                notes.append("no 2D grid placed: the model has no line based detail family '{}'".format(name))
                return
            placed = 0
            for e in plan["elevations"]:
                view = self._elevation_views.get(e["view_id"])
                if view is None:
                    continue
                try:
                    start, end = _bottom_edge(view)
                    task_log.step("RoomMate: 2D grid in {}".format(e["name"]))
                    outcome = place_a_line_based_detail_family_instance_in_view(self.doc, start, end, symbol, view)
                    if outcome.status:
                        placed += 1
                    else:
                        notes.append("{}: 2D grid not placed ({})".format(e["name"], outcome.message.strip()))
                except Exception as ex:
                    task_log.exception("2D grid in {}".format(e["name"]))
                    notes.append("{}: 2D grid not placed ({})".format(e["name"], ex))
            notes.append(info("{} 2D grid(s) placed".format(placed)))
        except Exception as ex:
            task_log.exception("2D grids")
            notes.append("no 2D grid placed ({})".format(ex))

    def _check_vertical_extent(self, view, e, bottom, notes):
        """Say so when the crop box is not where it was asked to be: its bottom the room's floor, its top the
        template's height above that."""
        try:
            crop = view.CropBox
            low = crop.Min.Y + crop.Transform.Origin.Z
            high = crop.Max.Y + crop.Transform.Origin.Z
        except Exception:
            return
        if abs(low - bottom) > _ft(2.0):
            notes.append("{}: the crop box starts {:.0f} mm from the room's floor".format(e["name"], abs(low - bottom) * MM_PER_FT))
        if e.get("height_mm") and abs((high - low) - _ft(e["height_mm"])) > _ft(2.0):
            notes.append("{}: the crop box is {:.0f} mm tall, the template's is {:.0f} mm".format(
                e["name"], (high - low) * MM_PER_FT, e["height_mm"]))

    def _three_ds(self, plan, room, level, phase, sheet, notes):
        """A new 3D view for each 3D viewport of the template: the template's direction, looking at THIS
        room, cut in plan to the plan view's crop (the server's `plan_crop`, so the two views frame the same
        footprint), else to the room plus a margin. The template view itself is never placed."""
        if not plan["three_ds"]:
            return
        view_type = self.facts._view_type(ViewFamily.ThreeDimensional, plan["three_d_view_type"])
        if view_type is None:
            notes.append("the model has no 3D view type '{}': no 3D view was made".format(plan["three_d_view_type"]))
            return
        box = room.get_BoundingBox(None)
        margin = _ft(SECTION_MARGIN_MM)
        low = XYZ(box.Min.X - margin, box.Min.Y - margin, min(box.Min.Z, self._level_z) - margin)
        high = XYZ(box.Max.X + margin, box.Max.Y + margin, box.Max.Z + margin)
        footprint = plan.get("plan_crop")
        turn = 0.0
        if footprint:
            low = XYZ(_ft(footprint["min"][0]), _ft(footprint["min"][1]), low.Z)
            high = XYZ(_ft(footprint["max"][0]), _ft(footprint["max"][1]), high.Z)
            # a turned plan: min and max are the corners before the turn, and the section box is turned about its
            # centre by the same angle (the directions were turned by the planner, `rls_task.build`)
            turn = footprint.get("turn_deg") or 0.0
        room_low, room_high = low, high
        for v in plan["three_ds"]:
            # the template's section box height, above THIS room's level, where the template carried one; each
            # view starts from the room's box, so a view without heights never takes the previous view's
            low, high = room_low, room_high
            heights = section_box.above_floor_ft(v["viewport"], geo.mm_to_ft)
            if heights is not None:
                low = XYZ(low.X, low.Y, self._level_z + heights[0])
                high = XYZ(high.X, high.Y, self._level_z + heights[1])
            if turn:
                # only a turned box passes `rotation`, so an unturned task still runs on a duHast without it
                make = lambda v=v, lo=low, hi=high: create_view_3d_around_box_without_transaction_wrapper(
                    self.doc, view_type, v["name"], v["forward"], v["up"], lo, hi, phase, rotation=math.radians(turn))
            else:
                make = lambda v=v, lo=low, hi=high: create_view_3d_around_box_without_transaction_wrapper(
                    self.doc, view_type, v["name"], v["forward"], v["up"], lo, hi, phase)
            view = self._step("RoomMate: {}".format(v["name"]), make).result[0]
            # what the turned box can reach, as an axis-aligned box for the wall search
            reach_lo, reach_hi = geo.turned_extent([low.X, low.Y], [high.X, high.Y], turn)
            self._hide_walls_in_the_way(
                view, room, XYZ(reach_lo[0], reach_lo[1], low.Z), XYZ(reach_hi[0], reach_hi[1], high.Z), v, notes)
            self._title_on_sheet(view, v.get("title"), v["name"], notes)
            on, at_mm = self._place_on(v, sheet)
            self._viewport(on, view, v["viewport"], notes, v["name"], "three_d", at_mm)

    def _hide_walls_in_the_way(self, view, room, low, high, three_d, notes):
        """Hide, in the new 3D view, the walls on the camera's side of the room and make the items along them
        transparent (`SEE_THROUGH`). **The server decides which** (`three_d["server"]`, `service::rls_three_d`): the
        edges of the room's outline whose walls go, and every wall with a face along one within its band is hidden
        (`view_walls.walls_along`). A task without it (made before, or for a room the server has no outline of)
        falls back on the plug-in's own rule from Revit's boundary (`view_walls.walls_to_hide`) and sees through
        nothing. A failure here is a note: the view is made and placed either way."""
        name = three_d["name"]
        server = three_d.get("server")
        if three_d.get("keep_walls"):
            # a set's 3D view: the plug-in's own rule judges one room, and would hide the walls between the set's rooms
            notes.append(info("{}: no walls hidden (a set of rooms)".format(name)))
            return
        try:
            if server:
                ids = self._walls_along(server, low, high)
            else:
                ids = self._walls_by_boundary(room, low, high, three_d["forward"])
            if ids:
                self._hide(view, ids, name)
                notes.append(info("{}: {} wall(s) facing the camera or in its way hidden".format(name, len(ids))))
        except Exception as e:
            task_log.exception("hiding walls in {}".format(name))
            notes.append("{}: walls in the way were not hidden ({})".format(name, e))
        if server:
            self._see_through(view, server.get("see_through") or [], name, notes)

    def _walls_along(self, server, low, high):
        """The ids of the straight walls inside the section box with a face along one of the server's edges."""
        from Autodesk.Revit.DB import BoundingBoxIntersectsFilter, FilteredElementCollector, Line, Outline, Wall

        if not server.get("hide"):
            return []
        walls = []
        by_key = {}
        found = FilteredElementCollector(self.doc).OfClass(Wall).WherePasses(BoundingBoxIntersectsFilter(Outline(low, high)))
        for wall in found:
            curve = getattr(wall.Location, "Curve", None)
            if not isinstance(curve, Line):
                continue  # a curved wall has no straight face to compare
            a, b = curve.GetEndPoint(0), curve.GetEndPoint(1)
            key = get_el_id_int(wall.Id)
            by_key[key] = wall.Id
            walls.append((key, (a.X * MM_PER_FT, a.Y * MM_PER_FT), (b.X * MM_PER_FT, b.Y * MM_PER_FT), wall.Width * MM_PER_FT / 2.0))
        return [by_key[k] for k in view_walls.walls_along(walls, server["hide"], float(server.get("band_mm") or 0.0))]

    def _walls_by_boundary(self, room, low, high, forward):
        """The plug-in's own rule, for a task the server sent no edges for: the room's boundary walls crossed by the
        line from the camera to the middle of the room, or facing the camera."""
        centre = ((low.X + high.X) / 2.0, (low.Y + high.Y) / 2.0)
        eye = view_walls.eye_xy(centre, forward, low.DistanceTo(high) * 2.0)
        if eye is None:
            return []
        # every piece of every loop, in order (a piece that is not a wall keeps its place with no key, so the
        # loop's direction still reads right); the first loop is the room's outer boundary
        loops = []
        by_value = {}
        for loop in room.GetBoundarySegments(SpatialElementBoundaryOptions()) or []:
            pieces = []
            for segment in loop:
                curve = segment.GetCurve()
                a, b = curve.GetEndPoint(0), curve.GetEndPoint(1)
                wall = self.doc.GetElement(segment.ElementId)
                key = None
                if wall is not None and wall.Category is not None and get_el_id_int(wall.Category.Id) == int(BuiltInCategory.OST_Walls):
                    key = get_el_id_int(segment.ElementId)
                    by_value[key] = segment.ElementId
                pieces.append((key, (a.X, a.Y), (b.X, b.Y)))
            loops.append(pieces)
        # the room's own centre in plan is what the camera looks at
        box = room.get_BoundingBox(None)
        looked_at = ((box.Min.X + box.Max.X) / 2.0, (box.Min.Y + box.Max.Y) / 2.0)
        return [by_value[k] for k in view_walls.walls_to_hide(eye, looked_at, loops)]

    def _hide(self, view, element_ids, name):
        from System.Collections.Generic import List
        from Autodesk.Revit.DB import ElementId

        hide = List[ElementId]()
        for element_id in element_ids:
            hide.Add(element_id)

        def work():
            result = Result()
            view.HideElements(hide)
            return result

        self._step("RoomMate: hide walls in {}".format(name), work)

    def _see_through(self, view, item_ids, name, notes):
        """Make the items standing along the hidden walls (the server's `see_through`) transparent in `view` only.
        An id the model no longer has is skipped; a failure is a note."""
        if not item_ids:
            return
        try:
            from Autodesk.Revit.DB import OverrideGraphicSettings

            elements = [self.doc.GetElement(get_element_id_from_int(int(i))) for i in item_ids]
            elements = [e for e in elements if e is not None]

            def work():
                result = Result()
                for element in elements:
                    settings = OverrideGraphicSettings()
                    settings.SetSurfaceTransparency(SEE_THROUGH)
                    view.SetElementOverrides(element.Id, settings)
                return result

            if elements:
                self._step("RoomMate: see through items in {}".format(name), work)
            notes.append(info("{}: {} item(s) along the hidden walls made transparent".format(name, len(elements))))
        except Exception as e:
            task_log.exception("making items transparent in {}".format(name))
            notes.append("{}: items along the hidden walls were not made transparent ({})".format(name, e))

    def _schedule(self, plan, room, sheet, notes):
        base = self.facts.schedule(plan["schedule_base"])
        copy = self._step(
            "RoomMate: schedule {}".format(plan["schedule_name"]),
            lambda: duplicate_schedule_without_transaction_wrapper(self.doc, base, plan["schedule_name"]),
        ).result[0]
        self._step(
            "RoomMate: schedule filter",
            lambda: set_first_filter_value_without_transaction_wrapper(copy, str(room.Number)),
        )
        self._title_on_sheet(copy, plan.get("schedule_title"), plan["schedule_name"], notes)
        if plan.get("schedule_count", 1) > 1:
            notes.append("the template sheet has {} schedule pieces (a split or several schedules): only one, unsplit, "
                         "was placed".format(plan["schedule_count"]))
        vp = plan["schedule_viewport"]
        box = (vp or {}).get("bounding_box") or {}
        moved = plan.get("schedule_centre_mm")
        try:
            if moved:
                # moved by a person: its centre, so the upper left corner is half the template box's size from it
                at = (_ft(moved[0] - (box["max_x"] - box["min_x"]) / 2), _ft(moved[1] + (box["max_y"] - box["min_y"]) / 2))
            else:
                # the schedule's upper left corner: the template box's smallest x and largest y (mm)
                at = (_ft(box["min_x"]), _ft(box["max_y"]))
        except (KeyError, TypeError):
            at = (0.0, 0.0)
            notes.append("the schedule had no place on the template sheet: put at the sheet's origin")
        self._step(
            "RoomMate: place schedule",
            lambda: place_schedule_on_sheet_without_transaction_wrapper(self.doc, sheet, copy, XYZ(at[0], at[1], 0.0)),
        )

    def _elevation_tags(self, plan, independent, problems):
        """Tag items in the new elevations where the server's rules put them: the item's own point (or the middle of
        its bounding box, when the rule was measured from it) moved along the view's right and up
        (`geo.elevation_head_ft`). Returns how many were placed."""
        made = 0
        for view_id, tags in (plan.get("elevation_tags") or {}).items():
            view = self._elevation_views.get(view_id)
            if view is None:
                continue
            right, up = view.RightDirection, view.UpDirection
            at = lambda point, offset: XYZ(*geo.elevation_head_ft(  # noqa: E731
                (point.X, point.Y, point.Z), (right.X, right.Y, right.Z), (up.X, up.Y, up.Z), offset))
            for tag in tags:
                try:
                    element = self.doc.GetElement(get_element_id_from_int(int(tag["item_id"])))
                    point = _reference_point(element, tag)
                    if point is None:
                        problems.append("elevation tag on item {} not placed: its rule is measured from the item's "
                                        "middle and the item has no bounding box".format(tag.get("item_id")))
                        continue
                    head = at(point, tag["view_offset_mm"])
                    leader = bool(tag.get("has_leader")) and tag.get("end_offset_mm") is not None
                    elbow = at(point, tag["elbow_offset_mm"]) if leader and tag.get("elbow_offset_mm") else None
                    end = at(point, tag["end_offset_mm"]) if leader else None
                    orientation = TagOrientation.Vertical if str(tag.get("orientation")).lower() == "vertical" else TagOrientation.Horizontal
                    outcome = self._step(
                        "RoomMate: elevation tag",
                        lambda element=element, head=head, view=view, leader=leader, elbow=elbow, end=end, orientation=orientation:
                        _independent_tag(
                            self.doc, view, element, head, independent.Id, orientation, leader, elbow, end),
                    )
                    made += 1 if outcome.status else 0
                except Exception as e:
                    problems.append("elevation tag on item {} not placed: {}".format(tag.get("item_id"), e))
        return made

    def _tags(self, task, plan, room, plan_view, level, notes):
        z = self._level_z
        independent = self.facts.tag_symbol("independent", plan["independent_tag"]) if plan["independent_tag"] else None
        room_tag = self.facts.tag_symbol("room", plan["room_tag"]) if plan["room_tag"] else None
        made, problems = 0, []
        elevation_planned = sum(len(v) for v in (plan.get("elevation_tags") or {}).values())
        task_log.info("tags: the task carries {} plan tag(s) and {} elevation tag(s) for items; {} item(s) have no "
                      "tag from the server; independent tag {}; room tag {}".format(
                          len(plan["tags"]), elevation_planned, plan.get("untagged_items", 0),
                          "'{}' found".format(plan["independent_tag"]) if independent is not None
                          else "{} NOT FOUND in the model".format(repr(plan["independent_tag"])),
                          "'{}' found".format(plan["room_tag"]) if room_tag is not None
                          else "{} NOT FOUND in the model".format(repr(plan["room_tag"]))))
        if independent is not None:
            for tag in plan["tags"]:
                try:
                    element = self.doc.GetElement(get_element_id_from_int(int(tag["item_id"])))
                    head = XYZ(_ft(tag["head"][0]), _ft(tag["head"][1]), z)
                    outcome = self._step(
                        "RoomMate: tag",
                        lambda element=element, head=head: _independent_tag(
                            self.doc, plan_view, element, head, independent.Id),
                    )
                    made += 1 if outcome.status else 0
                except Exception as e:
                    problems.append("tag on item {} not placed: {}".format(tag.get("item_id"), e))
        if independent is not None:
            made += self._elevation_tags(plan, independent, problems)
        if room_tag is not None:
            head = None
            if plan.get("room_tag_head"):
                # The server worked the place out against this room's boundary (plan decision 27).
                head = XYZ(_ft(plan["room_tag_head"][0]), _ft(plan["room_tag_head"][1]), z)
            else:
                # A rule learned before its room was on the server: the offset in the plan's axes, which in a
                # turned plan are the view's right and up.
                turn = (plan.get("plan_crop") or {}).get("turn_deg") or 0.0
                for rule in geo.room_rules(task.get("tag_rules") or [], geo.PLAN):
                    point = room.Location.Point
                    placement = geo.tag_placement(
                        geo.room_like(point.X * geo.MM_PER_FT, point.Y * geo.MM_PER_FT, turn), rule, plan["plan_scale"])
                    if placement:
                        head = XYZ(_ft(placement["head"][0]), _ft(placement["head"][1]), z)
                    break
            try:
                self._step(
                    "RoomMate: room tag",
                    lambda: create_room_tag_without_transaction_wrapper(self.doc, plan_view, room, room_tag.Id, head),
                )
            except Exception as e:
                problems.append("room tag not placed: {}".format(e))
        if not plan["tags"] and not elevation_planned and plan.get("untagged_items"):
            notes.append("no item was tagged: the server found no tag rule for {} item(s) in this room (a rule bound to a "
                         "blueprint applies only to a room the blueprint is assigned to)".format(plan["untagged_items"]))
        task_log.info("tags: {} placed, {} not placed".format(made, len(problems)))
        notes.append(info("{} tag(s) placed".format(made)))
        for p in problems[:5]:
            notes.append(p)
        if len(problems) > 5:
            notes.append("... and {} more tags not placed".format(len(problems) - 5))
