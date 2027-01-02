"""Queuing tasks, having Revit run them, and what they say afterwards."""

from rvtest.registry import step
from steps.common import room_of, sheet_id

FINISHED = ("completed", "completed_with_warnings")


def all_tasks(ctx):
    listed = ctx.server.get("/tasks")
    return listed if isinstance(listed, list) else listed["tasks"]


def clear_queue(ctx):
    for task in all_tasks(ctx):
        if task["state"] in ("queued", "in_progress"):
            ctx.server.post("/tasks/{}/dismiss".format(task["id"]), {})


def queue(ctx, body):
    """Queue and remember what was made; refusals are kept to be asserted on."""
    clear_queue(ctx)
    made = ctx.server.post("/tasks", body)
    ctx.queued = [m["task"]["id"] for m in made if m.get("task")]
    ctx.refused = [m["refused"] for m in made if m.get("refused")]


def run(ctx, fail_step=None):
    assert ctx.queued, "nothing is queued: {}".format(ctx.refused)
    ctx.revit.call("run_tasks", fail_step=fail_step)
    ctx.tasks = [ctx.server.get("/tasks/" + i) for i in ctx.queued]


def task_of(ctx, kind):
    found = [t for t in ctx.tasks if t["kind"] == kind]
    assert len(found) == 1, "{} {} tasks in the last run".format(len(found), kind)
    return found[0]


def messages(task):
    return " | ".join((task.get("attempts") or [{}])[-1].get("messages") or task.get("last_messages") or [])


@step(r'a room layout sheet for room "(.+)" is queued from library sheet "(.+)" with overwrite (on|off)')
def queue_sheet(ctx, number, template, overwrite):
    queue(ctx, {"kind": "create_rls", "sheet_id": sheet_id(ctx, template), "room_ids": [room_of(ctx, number)],
                "overwrite_rls": overwrite == "on", "with_tags": True})


@step(r'a sheet of rooms "(.+)" and "(.+)" is queued from library sheet "(.+)" with overwrite (on|off)')
def queue_set(ctx, first, second, template, overwrite):
    rooms = [room_of(ctx, first), room_of(ctx, second)]
    preview = ctx.server.post("/tasks/rls-set-preview", {"room_ids": rooms, "sheet_id": sheet_id(ctx, template)})
    assert preview.get("valid"), "the set cannot be previewed: {}".format(preview)
    views = preview["views"]
    names = ["plan"] + (["three_d"] if views.get("three_d") else [])
    names += ["elevation:{}:{}".format(e["room_id"], e["marker_index"]) for e in views["elevations"]]
    names += ["schedule:{}".format(s["room_id"]) for s in views["schedules"]]
    queue(ctx, {"kind": "create_rls_set", "room_ids": rooms, "sheet_id": preview["sheet_id"], "sheet_size": "a1",
                "overwrite_rls": overwrite == "on",
                "sheets": [{"views": [{"view": n, "x_mm": 10.0, "y_mm": 10.0} for n in names]}]})


@step(r"Revit runs the queued tasks")
def run_queued(ctx):
    run(ctx)


@step(r'Revit runs the queued tasks and the sheet writer fails at its "(.+)" step')
def run_failing(ctx, step_name):
    run(ctx, fail_step=step_name)


@step(r"the (sheet|set|populate|update) task (completes|is aborted|fails)")
def outcome(ctx, which, what):
    kind = {"sheet": "create_rls", "set": "create_rls_set", "populate": "populate_room", "update": "update_room"}[which]
    task = task_of(ctx, kind)
    wanted = {"completes": FINISHED, "is aborted": ("aborted",), "fails": ("failed",)}[what]
    assert task["state"] in wanted, "{} is {}: {}".format(kind, task["state"], messages(task))
    ctx.last = task


@step(r'the task says "(.+)"')
def says(ctx, words):
    assert words in messages(ctx.last), "it says: " + messages(ctx.last)
