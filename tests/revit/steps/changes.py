"""What a changed blueprint, a changed room and a person's own choices for a room do."""

from collections import Counter

from rvtest.registry import step
from steps import blueprints as bp
from steps.common import room_of
from steps.tasks import messages


def pending_change(ctx, what):
    found, number = bp.pending(ctx)
    return ctx.server.get("/blueprints/{}/{}?pending={}".format(found["id"], what, number))


@step(r"the pending revision differs in nothing")
def no_difference(ctx):
    diff = pending_change(ctx, "diff")
    changed = [i for i in diff["items"] if i.get("changes")]
    assert not changed and not diff["outline"]["changed"], "{} {}".format(diff["counts"], changed[:4])


@step(r'the pending revision has (\d+) items? "(.+)"')
def difference(ctx, count, kind):
    diff = pending_change(ctx, "diff")
    assert diff["counts"].get(kind, 0) == int(count), diff["counts"]


@step(r"the impact of the pending revision is changes in (\d+) rooms?")
def impact(ctx, count):
    found = pending_change(ctx, "impact")
    assert found["status_counts"].get("changes", 0) >= int(count), "{} {}".format(
        found["status_counts"], [(r["room_name"], r["status"], r.get("reason")) for r in found["rooms"]])


@step(r"a dry run of an update task is queued")
def dry(ctx):
    bp.queue(ctx, {"kind": "update_room", "assignment_ids": [bp.assignment(ctx)["id"]], "mode": "items",
                   "dry_run": True})


@step(r"the task lists what it would do and changes nothing")
def dry_said(ctx):
    said = messages(ctx.last)
    assert "dry run: would" in said and "nothing was changed" in said, said


# -- what one room does differently ------------------------------------------------------------------------------

def override(ctx, overrides):
    found, held = bp.blueprint(ctx), bp.assignment(ctx)
    body = {"blueprint_id": found["id"], "revision": held["revision"], "overrides": overrides}
    body.update(held["room"])
    if held.get("mapping"):
        body["mapping"] = held["mapping"]
    ctx.server.post("/assignments", body)


@step(r"one item is nudged (\d+) mm for this room only")
def nudge(ctx, mm):
    item = [v for v in bp.audit(ctx) if v["kind"] == "in_place" and v.get("item_id")][0]["item_id"]
    override(ctx, [{"item_id": item, "dx_mm": int(mm)}])


@step(r"the room's own choices are cleared")
def cleared(ctx):
    override(ctx, [])


@step(r'one "(.+)" is copied (-?\d+) mm aside by hand')
def copy(ctx, family, mm):
    ctx.revit.call("copy_item", element_id=bp.pick(ctx, family)["id"], mm=float(mm))


@step(r'only the "(.+)" item is added back')
def add_back(ctx, kind):
    item = bp.verdict_item(ctx, kind)
    bp.queue(ctx, {"kind": "update_room", "assignment_ids": [bp.assignment(ctx)["id"]], "mode": "items",
                   "dry_run": False, "only_items": [item]})


@step(r"one item each is retyped, turned, moved, added and removed in the source room")
def edit(ctx):
    ctx.edited = ctx.revit.call("edit_room", number=ctx.room)


# -- the library ------------------------------------------------------------------------------------------------

@step(r"the assignment is deleted")
def unassign(ctx):
    held = bp.assignment(ctx)
    reply = ctx.server.call("/assignments/" + held["id"], method="DELETE")
    assert reply.ok, "{} {}".format(reply.status, reply.body)


@step(r"the blueprint is assigned nowhere")
def nowhere(ctx):
    found = bp.blueprint(ctx)["id"]
    assert not [a for a in ctx.server.get("/assignments") if a["blueprint_id"] == found]


def exported(ctx, name, with_bundle):
    found = bp.blueprint(ctx)
    content = [r for r in found["revisions"] if r["number"] == found["current_revision"]][0]
    content = content.get("content") or content
    body = {"name": name, "source": found["source"], "outline": content["outline"], "items": content["items"],
            "doors": content.get("doors", [])}
    if with_bundle:
        body["bundle"] = ctx.server.get("/blueprints/{}/bundle".format(found["id"]))
        assert body["bundle"]["sheets"], "the bundle holds no sheet"
    return ctx.server.call("/blueprints", body)


@step(r"importing its export with its sheets is refused while they are bound to it")
def import_refused(ctx):
    reply = exported(ctx, "IMPORTED", True)
    assert reply.status == 409, "{} {}".format(reply.status, reply.body)


@step(r'its export without sheets imports and resolves into room "(.+)"')
def import_plain(ctx, number):
    reply = exported(ctx, "IMPORTED", False)
    assert reply.ok, "{} {}".format(reply.status, reply.body)
    resolved = ctx.server.get("/blueprints/{}/resolve?room_id={}".format(reply.body["id"], room_of(ctx, number)))
    original = ctx.server.get("/blueprints/{}/resolve?room_id={}".format(bp.blueprint(ctx)["id"], room_of(ctx, number)))
    assert len(resolved["placements"]) == len(original["placements"]) > 0


# -- level scoped pushes ----------------------------------------------------------------------------------------

def server_rooms(ctx):
    project = ctx.server.project.replace(" ", "%20")
    return len(ctx.server.get("/rooms?project=" + project, root=True)["rooms"])


@step(r"the rooms of one level only are pushed again")
def one_level(ctx):
    levels = ctx.revit.call("room_levels")
    assert len(levels) > 1, "the model has rooms on one level only: {}".format(levels)
    ctx.held = server_rooms(ctx)
    # the server also holds rooms that are not placed, which Revit's count here leaves out
    assert ctx.held >= sum(levels.values()), "{} rooms on the server, {} in Revit".format(ctx.held, levels)
    one = sorted(levels, key=levels.get)[0]
    answer = ctx.revit.call("export", entities=["rooms"], levels=[one])
    assert answer["ok"], answer["said"][-8:]


@step(r"the server still holds every room of every level")
def all_held(ctx):
    assert server_rooms(ctx) == ctx.held, "{} then {}".format(ctx.held, server_rooms(ctx))
