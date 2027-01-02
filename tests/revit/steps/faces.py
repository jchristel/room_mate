"""Line based items on a room's wall, floor and ceiling faces."""

from rvtest.registry import step

FAMILY = "WindowShadeFlashing"
CODE = {"code_parameter": "ItemCode", "code": "WSF-01"}


def lines(ctx):
    found = [i for i in ctx.revit.call("room_items", number=ctx.room) if i["family"] == FAMILY]
    return sorted(found, key=lambda i: sorted(i["at"]))


def shape(line):
    return dict((k, line[k]) for k in ("at", "x", "flipped", "host"))


def same(before, now, tolerance=1.0):
    assert len(before) == len(now), "{} lines then {}".format(len(before), len(now))
    for old, new in zip(before, now):
        far = max(abs(a - b) for p, q in zip(old["at"], new["at"]) for a, b in zip(p, q))
        assert far <= tolerance, "a line is {} mm off: {} then {}".format(far, old["at"], new["at"])
        for key in ("x", "flipped", "host"):
            assert old[key] == new[key], "{}: {} then {}".format(key, old[key], new[key])


@step(r'room "(.+)" has no line items and (\d+) level lines are drawn on its walls')
def draw_walls(ctx, number, count):
    ctx.room = number
    ctx.revit.call("remove_family_instances", family=FAMILY)
    made = ctx.revit.call("wall_lines", number=number, family=FAMILY, count=int(count), **CODE)
    assert len(made) == int(count), "{} walls took a line".format(len(made))


@step(r'a line is drawn on the floor and another on the ceiling of room "(.+)"')
def draw_flat(ctx, number):
    ctx.room = number
    made = ctx.revit.call("horizontal_lines", number=number, family=FAMILY, **CODE)
    assert sorted(made) == ["ceiling", "floor"], made


@step(r"the first line is flipped")
def flip(ctx):
    ctx.revit.call("flip_item", element_id=lines(ctx)[0]["id"])


@step(r"the positions of the lines are remembered")
def remember(ctx):
    ctx.lines = [shape(line) for line in lines(ctx)]


@step(r"the lines are where they were")
def unmoved(ctx):
    same(ctx.lines, lines(ctx))


@step(r"one line is moved (\d+) mm along itself and another is deleted by hand")
def disturb(ctx, mm):
    found = lines(ctx)
    ctx.revit.call("move_item", element_id=found[1]["id"], mm=float(mm))
    ctx.revit.call("delete_item", element_id=found[0]["id"])


@step(r"a wall line may be moved along its wall but neither onto another wall nor off it")
def guard(ctx):
    answers = ctx.revit.call("move_guard", number=ctx.room)
    assert answers, "no wall lines"
    for answer in answers:
        assert answer == {"along": True, "other": False, "off": False}, answer
