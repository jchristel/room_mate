"""What is on the model's sheets. Sheets the tests make are numbered and named T1..."""

from rvtest.registry import step
from steps.tasks import queue_sheet, run, task_of, FINISHED


def state(ctx):
    return ctx.revit.call("sheet_state")


@step(r"no test sheet or test view exists")
def none_exist(ctx):
    ctx.revit.call("remove_test_sheets")


@step(r'room "(.+)" has a sheet made from library sheet "(.+)"')
def has_sheet(ctx, number, template):
    if "T1-" + number not in state(ctx)["sheets"]:
        queue_sheet(ctx, number, template, "off")
        run(ctx)
        assert task_of(ctx, "create_rls")["state"] in FINISHED, ctx.tasks


@step(r"the sheets, views and elevation markers are counted")
def counted(ctx):
    ctx.counted = state(ctx)


@step(r'sheet "(.+)" holds (\d+) tags')
def holds(ctx, number, tags):
    sheets = state(ctx)["sheets"]
    assert number in sheets, "no sheet {}: {}".format(number, sorted(sheets))
    assert sheets[number]["tags"] == int(tags), "{} tags, not {}".format(sheets[number]["tags"], tags)


@step(r'sheet "(.+)" does not exist')
def absent(ctx, number):
    assert number not in state(ctx)["sheets"]


@step(r'sheet "(.+)" is (still the same sheet|a new sheet)')
def identity(ctx, number, which):
    now, before = state(ctx)["sheets"].get(number), ctx.counted["sheets"].get(number)
    assert now and before, "before {} now {}".format(before, now)
    same = now["id"] == before["id"]
    assert same == (which == "still the same sheet"), "id {} then {}".format(before["id"], now["id"])


@step(r"the view and elevation marker counts are unchanged")
def unchanged(ctx):
    now = state(ctx)
    for key in ("views", "markers", "all_views"):
        assert now[key] == ctx.counted[key], "{}: {} then {}".format(key, ctx.counted[key], now[key])


@step(r"only the sheets are deleted, their views are kept")
def only_sheets(ctx):
    ctx.revit.call("remove_test_sheets", keep_views=True)


@step(r'view "(.+)" is moved to a sheet of another number')
def elsewhere(ctx, name):
    ctx.revit.call("move_view_to_other_sheet", name=name)
