"""Blueprints, assignments, populate and update tasks, and what the audit reads."""

import json
from collections import Counter

from rvtest.registry import step
from steps.common import export, revit_ok, room_of
from steps.tasks import queue

NAME = "TEST"
PARAMETER = "New%20Construction"


def blueprint(ctx):
    name = getattr(ctx, "bp_name", NAME)
    found = [b for b in ctx.server.get("/blueprints") if b["name"] == name]
    assert len(found) == 1, "{} blueprints named {}".format(len(found), name)
    return ctx.server.get("/blueprints/" + found[0]["id"])


def assignment(ctx):
    found = [a for a in ctx.server.get("/assignments") if a["blueprint_id"] == blueprint(ctx)["id"]]
    assert found, "the blueprint is assigned nowhere"
    return found[0]


def audit(ctx):
    reply = ctx.server.get("/assignments/{}/audit?phase={}".format(assignment(ctx)["id"], PARAMETER))
    return reply.get("verdicts") or reply["rooms"][0]["verdicts"]


@step(r'room "(.+)" is captured as the test blueprint with sheet "(.+)"')
def capture(ctx, number, sheet):
    export(ctx)
    revit_ok(ctx, "push_blueprint", number=number, sheets=[sheet], name=NAME)
    ctx.room = number


@step(r"the changed room is pushed as a new revision")
def push_revision(ctx):
    export(ctx)
    sheet = blueprint(ctx)
    revit_ok(ctx, "push_blueprint", number=ctx.room, sheets=["50H- " + ctx.room], name=sheet["name"])


def pending(ctx):
    found = blueprint(ctx)
    waiting = found.get("pending") or []
    assert waiting, "no pending revision"
    return found, waiting[-1]["pending_id"]


@step(r"the pending revision is (accepted|rejected)")
def settle(ctx, what):
    found, number = pending(ctx)
    verb = "accept" if what == "accepted" else "reject"
    ctx.server.post("/blueprints/{}/pending/{}/{}".format(found["id"], number, verb), {"base": found["taken_at"]})


@step(r"the blueprint is at revision (\d+)")
def revision(ctx, number):
    assert blueprint(ctx)["current_revision"] == int(number), blueprint(ctx)["current_revision"]


@step(r"the room is pinned to the current revision")
def repin(ctx):
    found, held = blueprint(ctx), assignment(ctx)
    body = {"blueprint_id": found["id"], "revision": found["current_revision"]}
    body.update(held["room"])
    if held.get("mapping"):
        body["mapping"] = held["mapping"]
    ctx.server.post("/assignments", body)


def queue_populate(ctx, overwrite, sheets=False, overwrite_sheet=False):
    queue(ctx, {"kind": "populate_room", "assignment_ids": [assignment(ctx)["id"]], "overwrite_layout": overwrite,
                "create_rls": sheets, "overwrite_rls": overwrite_sheet})


@step(r"a populate task is queued with overwrite (on|off)")
def populate(ctx, overwrite):
    queue_populate(ctx, overwrite == "on")


@step(r"a populate task with sheets is queued, overwrite layout (on|off) and overwrite sheet (on|off)")
def populate_sheets(ctx, overwrite, sheet):
    queue_populate(ctx, overwrite == "on", True, sheet == "on")


@step(r"an update task is queued")
def update(ctx):
    # an update is a dry run unless it says otherwise
    queue(ctx, {"kind": "update_room", "assignment_ids": [assignment(ctx)["id"]], "mode": "items", "dry_run": False})


@step(r"the audit reads every item in place")
def in_place(ctx):
    kinds = Counter(v["kind"] for v in audit(ctx))
    wrong = [v for v in audit(ctx) if v["kind"] not in ("in_place", "no_code", "unsupported_host")]
    assert not wrong and kinds["in_place"], "{} {}".format(dict(kinds), json.dumps(wrong[:8]))


@step(r'the audit reads (\d+) (?:item|items) as "(.+)"')
def reads(ctx, count, kind):
    kinds = Counter(v["kind"] for v in audit(ctx))
    assert kinds[kind] == int(count), dict(kinds)


@step(r'no item of family "(.+)" is unsupported')
def supported(ctx, family):
    flagged = [v for v in audit(ctx) if v["kind"] == "unsupported_host" and v.get("family_name") == family]
    assert not flagged, flagged


# -- hand edits in Revit ------------------------------------------------------------------------------------------

def pick(ctx, family, index=0):
    found = sorted((i for i in ctx.revit.call("room_items", number=ctx.room) if i["family"] == family),
                   key=lambda i: i["at"])
    assert len(found) > index, "{} {} in the room".format(len(found), family)
    return found[index]


@step(r'one "(.+)" is moved (-?\d+) mm by hand')
def nudge(ctx, family, mm):
    ctx.touched = pick(ctx, family)
    ctx.revit.call("move_item", element_id=ctx.touched["id"], mm=float(mm))


@step(r'one "(.+)" is deleted by hand')
def delete(ctx, family):
    ctx.deleted = pick(ctx, family)
    ctx.revit.call("delete_item", element_id=ctx.deleted["id"])


def verdict_item(ctx, kind):
    found = [v for v in audit(ctx) if v["kind"] == kind]
    assert len(found) == 1, "{} verdicts {}".format(len(found), kind)
    return found[0]["item_id"]


@step(r'the "(.+)" item is (kept where it is|left out of this room)')
def deviate(ctx, kind, how):
    ctx.item = verdict_item(ctx, kind)
    ctx.server.post("/assignments/{}/deviation".format(assignment(ctx)["id"]),
                    {"action": "keep" if how.startswith("kept") else "leave_out", "item_id": ctx.item})


@step(r"that choice is undone")
def undo(ctx):
    ctx.server.post("/assignments/{}/deviation".format(assignment(ctx)["id"]), {"action": "undo", "item_id": ctx.item})


# -- the library, no Revit ----------------------------------------------------------------------------------------

@step(r"the blueprint is marked not in use")
def retire(ctx):
    found = blueprint(ctx)
    reply = ctx.server.call("/blueprints/" + found["id"], {"base": found["taken_at"], "in_use": False}, "PUT")
    assert reply.ok, reply.body


@step(r'assigning it to room "(.+)" is refused')
def refused(ctx, number):
    found = blueprint(ctx)
    held = assignment(ctx)["room"]
    reply = ctx.server.call("/assignments", {"blueprint_id": found["id"], "revision": found["current_revision"],
                                             "model_id": held["model_id"], "room_id": room_of(ctx, number)})
    assert not reply.ok, "it was assigned: {}".format(reply.body)


@step(r"a rename made from an old reading of the blueprint is refused as a conflict")
def stale(ctx):
    found = blueprint(ctx)
    reply = ctx.server.call("/blueprints/" + found["id"], {"base": "1970-01-01T00:00:00Z", "name": "X"}, "PUT")
    assert reply.status == 409, "{} {}".format(reply.status, reply.body)
