"""Setting up: the model's data on the server."""

import json
from pathlib import Path

from rvtest.registry import step

FIXTURES = Path(__file__).resolve().parents[1] / "fixtures"


def revit_ok(ctx, function, **arguments):
    answer = ctx.revit.call(function, **arguments)
    assert answer["ok"], "{} did not succeed: {}".format(function, " | ".join(answer["said"][-8:]))
    return answer


def export(ctx):
    # one script may run for 1200 s, so each entity is a push of its own; a large model names its levels too
    for entity in ("rooms", "doors", "ffe"):
        revit_ok(ctx, "export", entities=[entity], levels=ctx.export_levels)


@step(r"the add-in has pushed the rooms, doors and FF&E")
def pushed(ctx):
    export(ctx)


@step(r"the add-in pushes the rooms, doors and FF&E again")
def pushed_again(ctx):
    export(ctx)


@step(r'the model has room layout sheet settings with a schedule for room "(.+)"')
def settings(ctx, number):
    values = json.loads((FIXTURES / "sheet_settings.json").read_text(encoding="utf-8"))
    answer = ctx.revit.call("sheet_settings", values=values, schedule_room=number)
    assert answer["written"] and not answer["missing"], answer


@step(r"the model's sheets are in the sheet library")
def library(ctx):
    revit_ok(ctx, "push_sheets")


def sheet_id(ctx, number):
    listed = ctx.server.get("/sheets")
    listed = listed if isinstance(listed, list) else listed["sheets"]
    found = [s for s in listed if s["sheet_number"] == number]
    assert len(found) == 1, "{} library sheets numbered {}".format(len(found), number)
    return found[0]["id"]


def room_of(ctx, number):
    """The server's id for a room by its number: the id is the element's."""
    return ctx.revit.call("room_id", number=number)
