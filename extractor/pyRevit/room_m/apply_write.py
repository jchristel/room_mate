"""Write one room task into the open Revit model.

ASCII only, and no em-dashes: IronPython 2.7 will not parse a file containing one.

The decisions are not here: `room_m.task_plan` has already checked the task, and
`room_m.apply_geometry` works out where things go. This module turns those answers into Revit
calls, one task per `TransactionGroup`, so a task that fails leaves the model as it found it.

**What it does, and does not.**

- Items: places each task item as a new instance, in the task's phase, on the room's level. A
  family placed on a level is rotated to the item's facing; a host based one (needs a wall or ceiling) is not placed. A work plane (face)
  based one that the server says hangs on a ceiling, a floor, a level or a wall (`host_face`) goes on a ceiling at exactly its height, a
  floor or level plane, or the wall side that looks into the room (`_place_on_face`).
  Anything else (another family's face, a blueprint that does not say) is reported and left out. The task's instance and type parameters are
  NOT applied yet, with one exception: a level-based instance is given the height above its level that the
  item records, where it has a parameter that can be set; where it ends up anywhere else it is said.
- The instance parameters the project ticked for the family (the task's `parameters`) are copied onto each new instance as the
  blueprint had them, in whatever room; one that cannot be set is a warning. Moves never write them.
- A level-based instance whose item was captured mirrored is mirrored in place (duHast
  `mirror_instance_without_transaction_wrapper`).
- After writing, Revit is asked which room each instance placed or moved is in, and any that is not in the task's
  room is a warning with its element id (`room_m.placed_check`).
- An `update_room` task (`room_m.apply_update`): the SERVER compared the room with the layout and named, per item,
  one to add or one element to move. Each move is checked against the live element first (still in the room, the
  same `UniqueId`, within reach of its place) and made with `MoveElement` and `RotateElement`. Nothing is removed,
  retyped or replaced. A dry run (`dry_run` on the task) does every check and writes nothing: it says what it would do.
- Sheets are not made here: a `create_rls` task goes through the Tasks button (`room_m.rls_task`,
  `room_m.rls_write`); a populate task that asks for sheets is warned about and places items only.

**Run in Revit**: `update_room` (moves 2026-11-29; adds, with a height set, 2026-12-05) and populate tasks into
an empty room (2026-12-06, the second with mirroring and the room check). The room check's warning, an overwrite,
a mirrored `update_room` add ran 2027-01-02 (back where the deleted one was, same facing and hand), and a host based item (one that needs a wall or ceiling to host it) is refused, not placed. Face based items on a level plane and a ceiling ran 2026-12-06 and one on a wall face 2026-12-20
(`_place_on_face`); a ceiling item with no ceiling at its height, and a floor face off a level, have not. Line based items on three wall faces were
populated, re-added and moved along their wall 2027-01-02. The copy of instance parameters ran on House A (2026-12-06).
"""

from Autodesk.Revit.DB import (
    BuiltInParameter,
    ElementTransformUtils,
    FamilyPlacementType,
    Line,
    StorageType,
    Transaction,
    TransactionGroup,
    TransactionStatus,
    XYZ,
)
from Autodesk.Revit.DB.Structure import StructuralType

from duHast.Revit.Family.family_instance_facts import get_family_name, get_room_or_space_id
from duHast.Revit.Family.family_instance_place import (
    mirror_instance_without_transaction_wrapper,
    place_instance_on_level_without_transaction_wrapper,
    set_created_phase_without_transaction_wrapper,
)
from duHast.Revit.Family.family_instance_place_on_face import (
    find_horizontal_face_at_height,
    get_level_at_height,
    place_instance_on_face_without_transaction_wrapper,
    place_instance_on_level_plane_without_transaction_wrapper,
    set_schedule_level_without_transaction_wrapper,
)
from duHast.Revit.Family.family_symbol_lookup import activate_symbol_without_transaction_wrapper
from duHast.Revit.Family.family_utils import load_family
from duHast.Revit.Common.parameter_set_utils import set_parameter_without_transaction_wrapper_by_name

from room_m import apply_geometry as geo
from room_m import apply_update
from room_m import placed_check
from room_m.report import messages_of
from room_m import wall_face
from room_m import task_log
from room_m import task_plan
from room_m.utils.items import room_of
from room_m.utils.generic import element_id_str, phase_by_name
from room_m.utils.rooms import level_z_ft

MAX_NOTES_PER_KIND = 5


def _is_angle(parameter):
    """Whether a number parameter is an angle, which Revit holds in radians."""
    from Autodesk.Revit.DB import SpecTypeId

    try:
        return parameter.Definition.GetDataType().TypeId == SpecTypeId.Angle.TypeId
    except Exception:
        return False


class TaskWriter(object):
    def __init__(self, doc, facts):
        self.doc = doc
        self.facts = facts
        self._read_only_said = set()

    # -- the one entry point ----------------------------------------------------------------

    def __call__(self, verdict):
        """Write the task of `verdict`; return its notes. Raises, with the model rolled back,
        when it cannot."""
        task = verdict["task"]
        task_log.step("task {}: transaction group".format(task.get("id")))
        group = TransactionGroup(self.doc, "RoomMate task {}".format((task.get("room") or {}).get("number", "")))
        group.Start()
        self._written = []
        try:
            notes = self._write(task)
            group.Assimilate()
        except Exception:
            task_log.exception("task {}: rolled back".format(task.get("id")))
            group.RollBack()
            self.facts.refresh()
            raise
        # only now: a rolled back task wrote nothing
        verdict["placed"] = self._written
        self.facts.refresh()
        return notes

    def _record(self, item, instance, op):
        """Note an element written for `item`, for the report. One that cannot be read is left out and logged, never
        a reason to fail a task that has written the model."""
        try:
            self._written.append({
                "item_id": item["item_id"],
                "element_id": element_id_str(instance.Id),
                "unique_id": instance.UniqueId,
                "op": op,
            })
        except Exception:
            task_log.exception("could not record the element written for item {}".format(item.get("item_id")))

    def _write(self, task):
        room_ref = task.get("room") or {}
        room = self.facts.find_room(room_ref.get("number"), room_ref.get("room_id"))
        if room is None:
            raise ValueError("the room is no longer in the model")
        level = room.Level
        phase = phase_by_name(self.doc, task["phase"])
        notes = []

        if task.get("kind") == task_plan.POPULATE:
            if task.get("overwrite_layout"):
                self._clear_room(room, task["phase"], notes)
            self._place_items(task, room, level, phase, notes)
        elif task.get("kind") == task_plan.UPDATE:
            self._update(task, room, level, phase, notes)
        return notes

    # -- helpers ----------------------------------------------------------------------------

    def _in_transaction(self, name, work):
        task_log.step(name)
        t = Transaction(self.doc, name)
        t.Start()
        try:
            result = work()
            if t.Commit() != TransactionStatus.Committed:
                raise RuntimeError("Revit did not commit '{}'".format(name))
            return result
        except Exception:
            if t.HasStarted() and not t.HasEnded():
                t.RollBack()
            raise

    @staticmethod
    def _capped(notes, kind, messages):
        """Add `messages` to `notes`, at most `MAX_NOTES_PER_KIND`, then a count of the rest."""
        notes.extend(task_plan.capped(messages, MAX_NOTES_PER_KIND, kind))

    # -- items ------------------------------------------------------------------------------

    def _clear_room(self, room, phase_name, notes):
        existing = self.facts.room_items(room, phase_name)

        def work():
            gone = 0
            for instance in existing:
                try:
                    self.doc.Delete(instance.Id)
                    gone += 1
                except Exception:
                    pass
            return gone

        gone = self._in_transaction("RoomMate: clear room", work)
        # What was read about the room's content now names deleted elements.
        self.facts.refresh()
        notes.append(task_plan.info("removed {} existing item(s) from the room before placing".format(gone)))

    def _place_items(self, task, room, level, phase, notes):
        items = task.get("items") or []
        placed = []
        problems = []
        differences = []

        def work():
            for item in items:
                try:
                    instance = self._place_item(item, room, level, phase, differences)
                    if instance is not None:
                        placed.append(instance)
                        self._record(item, instance, apply_update.ADD)
                except Exception as e:
                    problems.append("item '{}' / '{}' not placed: {}".format(item.get("family_name"), item.get("type_name"), e))

        self._in_transaction("RoomMate: place items", work)
        self._capped(notes, "items not placed", problems)
        self._capped(notes, "items placed differently from the blueprint", differences)
        # a shortfall is a warning; its reasons are the notes above
        placed_note = "placed {} of {} item(s)".format(len(placed), len(items))
        notes.append(task_plan.info(placed_note) if len(placed) == len(items) else placed_note)
        self._in_transaction("RoomMate: regenerate", self.doc.Regenerate)
        # The room's content now includes what was placed; the next read must see it.
        self.facts.refresh()
        self._check_rooms(placed, room, phase, notes)
        return placed

    def _update(self, task, room, level, phase, notes):
        """The steps `room_m.apply_update` found, written; or only said, for a dry run."""
        live = self.facts.live_items(room, task["phase"])
        steps, found = apply_update.plan(task, live)
        notes.extend(found)
        for n in found:
            task_log.info("update: {}".format(n))
        if not steps:
            notes.append(task_plan.info("nothing to do"))
            return
        if task.get("dry_run"):
            # Every step, never a count of them: the update is the first thing a person checks line by line against the
            # room, and "and 26 more" hides exactly the lines they came to read. The log has each one too.
            for s in steps:
                line = "dry run: " + apply_update.describe(s)
                task_log.info("update: " + line)
                notes.append(task_plan.info(line))
            notes.append(task_plan.info("dry run: {} step(s) found, nothing was changed".format(len(steps))))
            return
        problems = []
        done = []
        written = []

        def work():
            for step in steps:
                task_log.step("update: " + apply_update.describe(step))
                try:
                    if step["op"] == apply_update.REMOVE:
                        # Recorded first: the ids are unreadable once the element is deleted. It is not checked for its room
                        # afterwards, because there is nothing left to check.
                        instance = live[step["element_id"]]["instance"]
                        self._record(step["item"], instance, step["op"])
                        self.doc.Delete(instance.Id)
                        done.append(step)
                        task_log.info("update: done: " + apply_update.describe(step).replace("would ", "", 1))
                        continue
                    if step["op"] == apply_update.ADD:
                        written.append(self._place_item(step["item"], room, level, phase, problems))
                    else:
                        instance = live[step["element_id"]]["instance"]
                        self._move(step, instance)
                        written.append(instance)
                    self._record(step["item"], written[-1], step["op"])
                    done.append(step)
                    task_log.info("update: done: " + apply_update.describe(step).replace("would ", "", 1))
                except Exception as e:
                    problems.append("{}: {}".format(apply_update.describe(step).replace("would ", "could not ", 1), e))
                    task_log.exception("update: step failed: " + apply_update.describe(step))

        self._in_transaction("RoomMate: update items", work)
        notes.extend(problems)
        summary = "{} of {} step(s) done".format(len(done), len(steps))
        notes.append(task_plan.info(summary) if len(done) == len(steps) else summary)
        self._in_transaction("RoomMate: regenerate", self.doc.Regenerate)
        self.facts.refresh()
        self._check_rooms(written, room, phase, notes)

    def _check_rooms(self, instances, room, phase, notes):
        """Say which of the instances just written Revit does not put in `room` (`room_m.placed_check`), asked the
        way the FF&E push asks it. Called after the regenerate. A check that fails is a warning, never a reason to
        roll the task back."""
        try:
            wanted = element_id_str(room.Id)
            strays = []
            for instance in instances:
                try:
                    found = get_room_or_space_id(instance, phase, "Room")
                    found = room_of(self.doc, phase, instance, None if found is None else str(found))
                except Exception:
                    task_log.exception("room check: lookup failed")
                    found = placed_check.UNREAD
                if found is not None and str(found) == wanted:
                    continue
                if found is not None and found != placed_check.UNREAD:
                    other = self.facts.find_room(None, found)
                    found = str(other.Number) if other is not None else "id {}".format(found)
                strays.append({"family": get_family_name(instance), "element_id": element_id_str(instance.Id), "found": found})
            if not strays:
                return
            lines = [placed_check.describe(s) for s in strays]
            for line in lines:
                task_log.info("room check: " + line)
            notes.append(placed_check.summary(strays, len(instances), room.Number))
            self._capped(notes, "items outside the room", lines)
        except Exception as e:
            task_log.exception("room check: failed")
            notes.append("could not check which room the items are in: {}".format(e))

    def _move(self, step, instance):
        """Move an instance by the step's offset, then turn it about its new point. A line based instance is given its new
        line instead, at the height it is at, which keeps the element (its id, work plane and parameters)."""
        if step.get("line"):
            curve = instance.Location.Curve
            (x1, y1), (x2, y2) = [(geo.mm_to_ft(x), geo.mm_to_ft(y)) for x, y in step["line"]]
            instance.Location.Curve = Line.CreateBound(
                XYZ(x1, y1, curve.GetEndPoint(0).Z), XYZ(x2, y2, curve.GetEndPoint(1).Z))
            return
        ElementTransformUtils.MoveElement(
            self.doc, instance.Id, XYZ(geo.mm_to_ft(step["dx_mm"]), geo.mm_to_ft(step["dy_mm"]), 0.0))
        if abs(step["turn"]) > apply_update.IN_PLACE_RAD:
            point = instance.Location.Point
            axis = Line.CreateBound(point, XYZ(point.X, point.Y, point.Z + 1.0))
            ElementTransformUtils.RotateElement(self.doc, instance.Id, axis, step["turn"])

    def _symbol(self, item):
        family = item.get("family_name")
        type_name = item.get("type_name")
        symbol = self.facts.symbol_for(family, type_name)
        if symbol is None:
            path = self.facts.library_path(family)
            if path is None:
                raise ValueError("family is not in the model or the library")
            loaded = load_family(self.doc, path, transaction_manager=None)
            if not loaded.status:
                raise ValueError("the library family could not be loaded")
            self.facts.forget_symbols()
            symbol = self.facts.symbol_for(family, type_name)
            if symbol is None:
                raise ValueError("the loaded family has no type '{}'".format(type_name))
        return symbol

    def _place_item(self, item, room, level, phase, notes):
        """A new instance of `item`; what it should be told about it goes into `notes`."""
        left_out = geo.unplaced_reason(item)
        if left_out is not None:
            raise ValueError("'{}' / '{}' is not placed: {}".format(item.get("family_name"), item.get("type_name"), left_out))
        symbol = self._symbol(item)
        kind = symbol.Family.FamilyPlacementType
        hosted = kind == FamilyPlacementType.OneLevelBasedHosted
        z = geo.placement_z_ft(hosted, level_z_ft(room, level) if hosted else None)
        point = XYZ(geo.mm_to_ft(item["x_mm"]), geo.mm_to_ft(item["y_mm"]), z)
        if kind == FamilyPlacementType.OneLevelBased:
            instance = place_instance_on_level_without_transaction_wrapper(
                self.doc, symbol, point, level, geo.facing_angle(item))
        elif kind == FamilyPlacementType.OneLevelBasedHosted:
            # decided 2026-12-20: only FACE based families are placed; one that needs a wall (or a ceiling) to host it is not
            raise ValueError("'{}' / '{}' needs a wall or ceiling to host it, and a task places only face based families".format(
                item.get("family_name"), item.get("type_name")))
        elif kind == FamilyPlacementType.WorkPlaneBased:
            instance = self._place_on_face(item, symbol, room, level)
        elif kind == FamilyPlacementType.CurveBased:
            instance = self._place_line(item, symbol, room, level)
        else:
            raise ValueError("placement type {} is not supported".format(kind))
        if kind in (FamilyPlacementType.WorkPlaneBased, FamilyPlacementType.CurveBased):
            note = self._set_schedule_level(item, instance, level)
            if note:
                notes.append(note)
        # the parameters first: some change the shape (a width), and the mirror is about the instance as it will be
        notes.extend(self._set_parameters(item, instance))
        # a face based instance is mirrored no more than a wall hosted one: neither has been measured
        on_face = kind in (FamilyPlacementType.WorkPlaneBased, FamilyPlacementType.CurveBased)
        note = self._set_mirrored(item, instance, hosted or on_face, line=kind == FamilyPlacementType.CurveBased)
        if note:
            notes.append(note)
        set_created_phase_without_transaction_wrapper(instance, phase)
        if not hosted and not on_face:
            note = self._set_height(item, instance)
            if note:
                notes.append(note)
        return instance

    def _set_schedule_level(self, item, instance, level):
        """Give a face or line based instance the room's level, as placing it by hand does; return a warning where that
        cannot be done, else None.

        The placement calls for these take no level, and an instance without one reads `Elevation from Level` 0 while
        standing at its face's height: wrong in every schedule and tag. duHast sets `Schedule Level`, which fills in the
        rest (measured on a ceiling face, scripts/probe_face_elevation.py; a floor, a level and a line are given the same
        and are not measured). An instance with no such writable parameter is left as it is."""
        label = "'{}' / '{}'".format(item.get("family_name"), item.get("type_name"))
        try:
            set_schedule_level_without_transaction_wrapper(self.doc, instance, level)
            return None
        except Exception as e:
            task_log.exception("could not set the schedule level of {}".format(label))
            return "{}: its level could not be set, so Elevation from Level may read 0: {}".format(label, e)

    def _place_on_face(self, item, symbol, room, level):
        """A new instance of a work plane based item, hung where the server said it hangs (`host_face`), or a ValueError saying
        why it is not placed.

        - A **ceiling** item goes on the underside of a ceiling at EXACTLY its height above the room's level, over its plan position:
          never the nearest ceiling (a search by nearest height put a ceiling item on a floor 2967 mm below). No such ceiling is
          reported and nothing is placed.
        - A **level** item (its host is a Level) goes on the plane of the level at its height, which is the room's level for a height
          of 0, and nowhere else: a level has no face to search.
        - A **wall** item goes on the side of a wall that looks into the room, within `wall_face.WALL_FACE_REACH_MM` of its point
          (`wall_face.find_wall_face_into_room`), at its height, its X axis along that face.
        - A **floor** item whose height is a level's goes on THAT LEVEL'S PLANE, not on a floor: the floor finish was 70 and 85 mm below
          the level in the instances measured. Any other height is searched on the top of a floor, exactly.

        Measured in Revit 2026 with the same calls (scripts/probe_hosted_faces.py), not run through this plug-in."""
        plan = geo.face_plan(item)
        label = "'{}' / '{}'".format(item.get("family_name"), item.get("type_name"))
        if plan is None:
            raise ValueError("{} hangs on something other than a ceiling, a floor or a wall (another family's face, or the "
                             "blueprint does not say), which is not placed yet".format(label))
        face, height = plan
        base = level_z_ft(room, level)
        z = base + geo.mm_to_ft(height)
        tolerance = geo.mm_to_ft(geo.HEIGHT_TOLERANCE_MM)
        dx, dy = geo.face_direction(item)
        direction = XYZ(dx, dy, 0.0)
        at = XYZ(geo.mm_to_ft(item["x_mm"]), geo.mm_to_ft(item["y_mm"]), z)
        if face == "wall":
            # the side of a wall that looks into this room, at the item's height; its X axis runs along that face
            reference, point, normal = wall_face.find_wall_face_into_room(self.doc, room, at)
            along = wall_face.direction_in_plane((dx, dy), (normal.X, normal.Y, normal.Z))
            return place_instance_on_face_without_transaction_wrapper(self.doc, symbol, reference, point, XYZ(along[0], along[1], 0.0))
        if face in ("floor", "level"):
            on_level = get_level_at_height(self.doc, z, tolerance)
            if on_level is not None:
                return place_instance_on_level_plane_without_transaction_wrapper(
                    self.doc, symbol, on_level, XYZ(at.X, at.Y, on_level.ProjectElevation), direction)
            if face == "level":
                raise ValueError("no level at {:.0f} mm above the room's level, so {} is not placed".format(height, label))
        found = find_horizontal_face_at_height(self.doc, at, z, "Ceilings" if face == "ceiling" else "Floors", tolerance)
        if found is None:
            raise ValueError("no {} at {:.0f} mm above the room's level under this point, so {} is not placed".format(
                face, height, label))
        return place_instance_on_face_without_transaction_wrapper(self.doc, symbol, found["reference"], found["point"], direction)

    def _place_line(self, item, symbol, room, level):
        """A new instance of a line based item along the task's line, on the face `host_face` names, by the same rule a
        point item's face is found by (`_place_on_face`): a floor or level item whose height is a level's goes on that
        level, any other ceiling or floor on the face at exactly that height under the line's middle, and a **wall** item
        on the side of a wall that looks into the room, under the line's middle, its ends brought onto that face
        (`wall_face.line_on_face`). A ValueError says why it is not placed.

        **A level is NOT given as a face here, unlike a point item's.** `NewFamilyInstance(plane reference, line, symbol)`
        refuses a level's plane ("does not coincide with the input face") even with the line at the plane's own height; the
        curve and level overload makes it, with the level as its work plane (scripts/probe_line_placement.py, Revit 2026).
        The floor face call was measured by the same probe."""
        label = "'{}' / '{}'".format(item.get("family_name"), item.get("type_name"))
        plan = geo.face_plan(item)
        ends = geo.line_ends(item)
        if plan is None or ends is None:
            raise ValueError("{} is a line based family and the task does not say where its line runs and on what, so it "
                             "is not placed".format(label))
        face, height = plan
        z = level_z_ft(room, level) + geo.mm_to_ft(height)
        tolerance = geo.mm_to_ft(geo.HEIGHT_TOLERANCE_MM)
        (x1, y1), (x2, y2) = [(geo.mm_to_ft(x), geo.mm_to_ft(y)) for x, y in ends]
        activate_symbol_without_transaction_wrapper(self.doc, symbol)

        def line_at(height_ft):
            return Line.CreateBound(XYZ(x1, y1, height_ft), XYZ(x2, y2, height_ft))

        if face in ("floor", "level"):
            on_level = get_level_at_height(self.doc, z, tolerance)
            if on_level is not None:
                return self.doc.Create.NewFamilyInstance(
                    line_at(on_level.ProjectElevation), symbol, on_level, StructuralType.NonStructural)
            if face == "level":
                raise ValueError("no level at {:.0f} mm above the room's level, so {} is not placed".format(height, label))
        middle = XYZ((x1 + x2) / 2.0, (y1 + y2) / 2.0, z)
        if face == "wall":
            reference, point, normal = wall_face.find_wall_face_into_room(self.doc, room, middle)
            try:
                on_face = wall_face.line_on_face(
                    ((x1, y1), (x2, y2)), (point.X, point.Y), (normal.X, normal.Y))
            except ValueError as e:
                raise ValueError("{}: {}, so it is not placed".format(label, e))
            (ax, ay), (bx, by) = on_face
            return self.doc.Create.NewFamilyInstance(
                reference, Line.CreateBound(XYZ(ax, ay, z), XYZ(bx, by, z)), symbol)
        found = find_horizontal_face_at_height(self.doc, middle, z, "Ceilings" if face == "ceiling" else "Floors", tolerance)
        if found is None:
            raise ValueError("no {} at {:.0f} mm above the room's level under this line, so {} is not placed".format(
                face, height, label))
        return self.doc.Create.NewFamilyInstance(found["reference"], line_at(found["point"].Z), symbol)

    def _set_parameters(self, item, instance):
        """Copy the instance parameters the task lists onto a new instance, as the blueprint had them, in whatever room: a
        value that should follow the room is a person's to fit afterwards (the audit reports it). Returns a warning for each
        that could not be set (the instance has no such parameter, it is read only, or Revit refused the value), else
        nothing. Written through duHast, which reads a length in the project's display units as the export wrote it."""
        notes = []
        label = "'{}' / '{}'".format(item.get("family_name"), item.get("type_name"))
        for name, value in geo.parameters_to_write(item):
            try:
                parameter = instance.LookupParameter(name)
                if parameter is None:
                    notes.append("{}: no parameter '{}' to copy the blueprint's value '{}' to".format(label, name, value))
                    continue
                if parameter.IsReadOnly:
                    # once per family and parameter, not once per item: a line's `Length` is read only on every one
                    note = "'{}': parameter '{}' is read only, so the blueprint's values were not copied".format(
                        item.get("family_name"), name)
                    if note not in self._read_only_said:
                        self._read_only_said.add(note)
                        notes.append(note)
                    continue
                if parameter.StorageType == StorageType.Double and _is_angle(parameter):
                    # the export writes an angle as Revit holds it (radians); a display-unit write reads it as degrees
                    parameter.Set(float(value))
                    continue
                flag = geo.yes_no_value(value)
                if parameter.StorageType == StorageType.Integer and flag is not None:
                    parameter.Set(flag)
                    continue
                result = set_parameter_without_transaction_wrapper_by_name(instance, name, value)
                if not result.status:
                    notes.append("{}: parameter '{}' could not be set to '{}': {}".format(
                        label, name, value, "; ".join(messages_of(result)) or "Revit refused it"))
            except Exception as e:
                task_log.exception("could not set parameter {} of {}".format(name, label))
                notes.append("{}: parameter '{}' could not be set to '{}': {}".format(label, name, value, e))
        return notes

    def _set_mirrored(self, item, instance, hosted, line=False):
        """Mirror a new instance where its item was captured mirrored (or the reverse), about its own point and
        keeping its facing; return a warning where it is not as captured afterwards, else None. A wall hosted
        instance is left alone: mirroring one has not been measured.

        A **line based** one is flipped instead (`flipFacing`): its mirrored state is its face being flipped, and
        unflipped it stands on the other side of its line, in the wall and in no room (measured 2027-01-01)."""
        label = "'{}' / '{}'".format(item.get("family_name"), item.get("type_name"))
        try:
            if not geo.wants_mirror(item, instance.Mirrored):
                return None
            if line and instance.CanFlipFacing:
                instance.flipFacing()
                self.doc.Regenerate()
                if not geo.wants_mirror(item, instance.Mirrored):
                    return None
            if hosted:
                return "{} is mirrored the other way from the blueprint: a wall hosted instance is not mirrored".format(label)
            mirror_instance_without_transaction_wrapper(self.doc, instance)
        except Exception as e:
            task_log.exception("could not mirror " + label)
            return "{} could not be mirrored as the blueprint has it: {}".format(label, e)
        return None

    def _set_height(self, item, instance):
        """Give a new level-based instance the height its item records, on the first of its offset parameters
        that can be set; return a warning where it is not at that height afterwards, else None. Which of the
        parameters an instance has, and whether it may be written, differs by family, so both are asked."""
        wanted = geo.recorded_height_mm(item)
        found = []
        for name in ("INSTANCE_FREE_HOST_OFFSET_PARAM", "INSTANCE_ELEVATION_PARAM"):
            try:
                parameter = instance.get_Parameter(getattr(BuiltInParameter, name))
            except Exception:
                parameter = None
            if parameter is not None:
                found.append(parameter)
        if not found:
            return geo.height_note(item, wanted, None)
        writable = [p for p in found if not p.IsReadOnly]
        read = (writable or found)[0]
        if writable and geo.height_differs(wanted or 0.0, read.AsDouble()):
            try:
                read.Set(geo.mm_to_ft(wanted or 0.0))
            except Exception:
                task_log.exception("could not set the height of '{}'".format(item.get("type_name")))
        return geo.height_note(item, wanted, read.AsDouble())
