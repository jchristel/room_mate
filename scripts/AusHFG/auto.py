# Lays out a unit from its schedule of accommodation (schedules.json): one block per schedule section, rooms in rows
# facing shared corridors, blocks stacked into columns. Executed after geometry.py.
import math

ZONE_GAP = 2.4  # metres
CONFIG_GAP = 15.0  # metres between two sizes of a unit on one level

# bedrooms whose sample has the ensuite door but not the walls round the ensuite
MODULES.update({
    "mental health": {"host": "1BR-MH-A", "mirror": True, "extra": [(-255, -2600, 1930, -2600)],
                      "slots": [("ENS-MH-A", (900, -1700))]},
    "special inboard": {"host": "1BR-SP-A1", "mirror": True,
                        "extra": [(-160, -4100, 2100, -4100), (-160, -4100, -160, -3540), (2100, -4100, 2100, -3540)],
                        "slots": [("ENS-SP", (1000, -2600))]},
    "special outboard": {"host": "1BR-SP-B", "mirror": True,
                         "extra": [(-240, 4096, 1950, 4096), (-240, 3700, -240, 4096)],
                         "slots": [("ENS-ST-A1", (850, 2900))]},
})

# the sample rooms which are put together as a module, and how many of which separately listed rooms each brings
AS_MODULE = {"1BR-ST-A1": "single", "1BR-IS-N1": "isolation", "2BR-ST-A1": "two bed", "4BR-ST": "four bed",
             "1BR-IC": "icu single", "BIRM-A": "birth", "1BR-H-12": "assessment", "PBTR-AS": "isolation bay", "1BR-MH-A": "mental health",
             "1BR-SP-A1": "special inboard", "1BR-SP-B": "special outboard"}
BRINGS = {"single": {"ENS-ST-A1": 1}, "two bed": {"ENS-ST-A1": 1}, "four bed": {"ENS-ST-A1": 2},
          "isolation": {"ANRM": 1, "ENS-ST-C": 1}, "icu single": {"ENS-ACC": 1}, "birth": {"ENS-BR": 1},
          "assessment": {"ENS-ST-C": 1}, "isolation bay": {"ENS-ST-C": 1}, "mental health": {"ENS-MH-A": 1},
          "special inboard": {"ENS-SP": 1}, "special outboard": {"ENS-ST-A1": 1}}


def schedule_room(code, sample):
    """A sample room made up for a schedule line which has none: a rectangle of the line's area, with the door and
    ceiling of `sample`. A bay has an open front instead of a door."""
    name, area = code[1:].rsplit("|", 1)
    area = float(area)
    depth = min(max(math.sqrt(area), 1.2), 7.0)
    x, y = round(area / depth * 500.0), round(depth * 500.0)
    open_front = "bay" in name.lower() or "station" in name.lower()
    loop = [(x, y, -x, y, "w"), (-x, y, -x, -y, "w"), (-x, -y, x, -y, "sep" if open_front else "w"), (x, -y, x, y, "w")]
    t = WALL / 2
    walls = [(x + t, y + t, -x - t, y + t), (-x - t, y + t, -x - t, -y - t), (x + t, -y - t, x + t, y + t)]
    if not open_front:
        walls.append((-x - t, -y - t, x + t, -y - t))
    door = dict(sample["doors"][0], at=(0.0, -y - t), facing=(0.0, -1.0), hand=(1.0, 0.0))
    return {"name": name, "area": area, "loop": loop, "walls": [w + (WALL, "schedule") for w in walls],
            "doors": [] if open_front else [door], "ceiling": sample["ceiling"]}


def walled(component):
    """A sample bay which has no walls of its own, given three and an open front."""
    xs = [v for e in component["loop"] for v in (e[0], e[2])]
    ys = [v for e in component["loop"] for v in (e[1], e[3])]
    x0, y0, x1, y1 = min(xs), min(ys), max(xs), max(ys)
    loop = [(x1, y1, x0, y1, "w"), (x0, y1, x0, y0, "w"), (x0, y0, x1, y0, "sep"), (x1, y0, x1, y1, "w")]
    t = WALL / 2
    walls = [(x0 - t, y1 + t, x1 + t, y1 + t), (x0 - t, y0, x0 - t, y1 + t), (x1 + t, y0, x1 + t, y1 + t)]
    return dict(component, loop=loop, walls=[w + (WALL, "bay") for w in walls])


def modules_of(zones):
    """The zones as [(zone, [(module, quantity)])], without the rooms the modules bring with them."""
    zones = [(z["name"], [(AS_MODULE.get(code, code), quantity) for code, quantity in z["rooms"]]) for z in zones]
    brought = {}
    for _, items in zones:
        for name, quantity in items:
            for code, each in BRINGS.get(name, {}).items():
                brought[code] = brought.get(code, 0) + each * quantity

    def take(match, code):
        for _, items in zones:
            for index, (name, quantity) in enumerate(items):
                if match(name) and brought[code] and quantity:
                    used = min(quantity, brought[code])
                    brought[code] -= used
                    items[index] = (name, quantity - used)

    for code in list(brought):
        take(lambda name: name == code, code)
    for code in list(brought):
        if code.startswith("ENS-"):
            take(lambda name: name.startswith("ENS-"), code)
    return [(zone, [i for i in items if i[1]]) for zone, items in zones if any(i[1] for i in items)]


def rows_of(put, items, width):
    """Splits a zone's rooms into rows no wider than `width`, deepest rooms first."""
    measured = [(name, quantity) + put.size([name], UP) for name, quantity in items]
    rows, row, used = [], [], 0.0
    for name, quantity, one, depth in sorted(measured, key=lambda m: -m[3]):
        while quantity:
            fits = int((width - used) / one)
            if not fits:
                if row:
                    rows.append(row)
                    row, used = [], 0.0
                    continue
                fits = 1
            count = min(quantity, fits)
            row.append((name, count))
            used += count * one
            quantity -= count
    return rows + [row] if row else rows


def auto_layout(put, zones, left):
    """Places the zones of one unit size from x = `left` metres."""
    zones = modules_of(zones)
    blocks = []
    for zone, items in zones:
        sizes = [put.size([name], UP) + (quantity,) for name, quantity in items]
        area = sum(w * d * q for w, d, q in sizes)
        width = max(max(w for w, _, _ in sizes), min(40.0, math.sqrt(area * 3.0)))
        rows = [(row, put.size(row, UP)) for row in rows_of(put, items, width)]
        depth = sum(size[1] for _, size in rows) + ZONE_GAP * ((len(rows) + 1) // 2)
        blocks.append((zone, rows, max(size[0] for _, size in rows), depth))
    total = sum(w * d for _, _, w, d in blocks)
    height = max(max(d for _, _, _, d in blocks), math.sqrt(total / 1.5))
    x, y, column = left, 0.0, 0.0
    for zone, rows, width, depth in blocks:
        if y and y + depth > height:
            x, y, column = x + column + ZONE_GAP, 0.0, 0.0
        put.zone = zone
        at = y
        for number, (row, size) in enumerate(rows):
            # rows pair up across a corridor: the first faces up into it, the second down into it
            put.row(x, at, row, UP if number % 2 == 0 else DOWN)
            at += size[1] + (ZONE_GAP if number % 2 == 0 else 0.0)
        y += depth + (ZONE_GAP if len(rows) % 2 == 0 else 0.0)
        column = max(column, width)
