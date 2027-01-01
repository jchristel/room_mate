# ------------------------------------------- geometry -------------------------------------------
# Plain numbers, millimetres, no Revit: the wall plan of a unit is worked out before anything is drawn.
#
# A component is a sample room, relative to its room point:
#   {"name", "area" (m2), "loop": [(x0, y0, x1, y1, kind)], "walls": [(x0, y0, x1, y1, width, type name)],
#    "doors": [{"at", "symbol", "facing", "hand"}]}
# kind is "w" (bounded by a wall), "sep" (by a separation line) or "none".

WALL = 110.0  # width of the one wall type used
SNAP = 150.0  # lines closer than this are the same line
NOT_WALLS = ("LAMINATE PANEL", "BULKHEAD")
DOWN, UP = 0, 180  # which way a room's entry faces

# rooms put together from samples. "slots": rooms inside walls the host already brings.
# "attach": rooms added beside the host as (code, turn, side), from the front backwards on each side.
# "turn" turns the host first; "at door" puts the added room where the host has a door on that side.
# "mirror": side by side, every second one is mirrored, so that two chamfered ensuites are back to back.
# "stack": side by side, two share a column with their ensuites one behind the other, the front one
# belonging to one room and the rear one to its mirrored neighbour
MODULES = {
    "single": {"host": "1BR-ST-A1", "mirror": True,
               "extra": [(-75, -3860, 1950, -3860), (-75, -3860, -75, -3540), (1950, -3860, 1950, -3540)],
               "slots": [("ENS-ST-A1", (955, -2170))]},
    "single accessible": {"host": "1BR-BA", "host_code": "1BR-ST-A1", "attach": [("ENS-ACC", -90, "left")]},
    "bariatric": {"host": "1BR-BA", "attach": [("ENS-BA", 0, "left")]},
    "isolation": {"host": "1BR-IS-N1", "attach": [("ANRM", 0, "left"), ("ENS-ST-C", 180, "left")]},
    "two bed": {"host": "2BR-ST-A1", "mirror": True, "extra": [(-75, -5015, 1950, -5015)],
                "slots": [("ENS-ST-A1", (1005, -3795))]},
    "four bed": {"host": "4BR-ST", "extra": [],
                 "slots": [("ENS-ST-A1", (-2900, -3300)), ("ENS-ST-A1", (2900, -3300))]},
    # rooms with an ensuite of their own, whose only door opens into the room
    "assessment": {"stack": True, "host": "1BR-H-12", "attach": [("ENS-ST-C", 180, "left")]},
    "birth": {"stack": True, "host": "BIRM-A", "turn": 90, "at door": True, "attach": [("ENS-BR", 90, "right")]},
    "isolation bay": {"stack": True, "host": "PBTR-AS", "attach": [("ENS-ST-C", 180, "left")]},
    "isolation bay with anteroom": {"host": "PBTR-AS",
                                    "attach": [("ANRM", 0, "left"), ("ENS-ST-C", 0, "right")]},
    "icu single": {"stack": True, "host": "1BR-IC", "attach": [("ENS-ACC", -90, "left")]},
    "icu single after anteroom": {"host": "1BR-IC", "attach": [("ENS-ACC", 90, "right")]},
}


def turn(angle, x, y):
    """Rotates about the origin by quarter turns."""

    angle = angle % 360
    if angle == 90:
        return -y, x
    if angle == 180:
        return -x, -y
    if angle == 270:
        return y, -x
    return x, y


def turn_segment(angle, s, dx=0.0, dy=0.0):
    x0, y0 = turn(angle, s[0], s[1])
    x1, y1 = turn(angle, s[2], s[3])
    return (x0 + dx, y0 + dy, x1 + dx, y1 + dy)


def bounds(segments):
    xs = [s[0] for s in segments] + [s[2] for s in segments]
    ys = [s[1] for s in segments] + [s[3] for s in segments]
    return min(xs), min(ys), max(xs), max(ys)


def line_of(s):
    """A segment as (direction, offset, from, to): the direction has x > 0, or is straight up."""

    dx, dy = s[2] - s[0], s[3] - s[1]
    length = (dx * dx + dy * dy) ** 0.5
    ux, uy = dx / length, dy / length
    if abs(ux) <= 2e-3:
        ux, uy = 0.0, 1.0
    elif abs(uy) <= 2e-3:
        ux, uy = 1.0, 0.0
    elif ux < 0:
        ux, uy = -ux, -uy
    a = s[0] * ux + s[1] * uy
    b = s[2] * ux + s[3] * uy
    offset = -(s[0] + s[2]) / 2.0 * uy + (s[1] + s[3]) / 2.0 * ux
    return (ux, uy), offset, min(a, b), max(a, b)


def parallel(a, b):
    return abs(a[0] * b[1] - a[1] * b[0]) < 0.02


def is_square(s):
    """Runs along X or Y."""

    return abs(s[2] - s[0]) < 5 or abs(s[3] - s[1]) < 5


def distinct(segments):
    """Angled segments, each once. They are kept as the sample has them."""

    found = {}
    for s in segments:
        key = tuple(sorted([(round(s[0] / 50.0), round(s[1] / 50.0)), (round(s[2] / 50.0), round(s[3] / 50.0))]))
        found.setdefault(key, s)
    return list(found.values())


def segment_of(direction, offset, low, high):
    ux, uy = direction
    return (low * ux - offset * uy, low * uy + offset * ux, high * ux - offset * uy, high * uy + offset * ux)


def union(intervals, gap=1.0):
    result = []
    for low, high in sorted(intervals):
        if result and low <= result[-1][1] + gap:
            result[-1][1] = max(result[-1][1], high)
        else:
            result.append([low, high])
    return result


def subtract(low, high, holes):
    parts, at = [], low
    for a, b in union(holes):
        if b <= at or a >= high:
            continue
        if a > at:
            parts.append((at, a))
        at = max(at, b)
    if at < high:
        parts.append((at, high))
    return parts


def clip(s, box):
    """The part of a segment inside a box, or None."""

    start, end = 0.0, 1.0
    for axis in (0, 1):
        p, q = s[axis], s[axis + 2]
        low, high = box[axis], box[axis + 2]
        if abs(q - p) < 1e-6:
            if p < low or p > high:
                return None
            continue
        t0, t1 = sorted([(low - p) / float(q - p), (high - p) / float(q - p)])
        start, end = max(start, t0), min(end, t1)
    if end <= start:
        return None
    dx, dy = s[2] - s[0], s[3] - s[1]
    return (s[0] + dx * start, s[1] + dy * start, s[0] + dx * end, s[1] + dy * end)


def covered(edge, walls, reach=250.0):
    """The intervals of an edge, along its own line, which have a wall on or right beside them."""

    direction, offset, low, high = line_of(edge)
    parts = []
    for wall in walls:
        d, o, a, b = line_of(wall)
        if parallel(d, direction) and abs(o - offset) <= reach and b > low and a < high:
            parts.append((a, b))
    return parts


def room_shape(component, extra=(), below=None, own_walls_only=True):
    """
    The wall centre lines and openings of one sample room, in its own coordinates.

    :return: (walls, separation lines, box)
    """

    loop = [tuple(e) for e in component["loop"]]
    x0, y0, x1, y1 = bounds(loop)
    sides = [x0, y0, x1, y1]
    box = [x0, y0, x1, y1]
    for index, sign in enumerate((-1, -1, 1, 1)):
        axis = index % 2
        along = [e for e in loop
                 if abs(e[axis] - sides[index]) < 5 and abs(e[axis + 2] - sides[index]) < 5]
        if any(e[4] != "sep" for e in along) or not along:
            box[index] += sign * WALL / 2
    if below is not None:
        box[1] = min(box[1], below)
        if extra:
            box[3] = max([box[3]] + [s[1] for s in extra] + [s[3] for s in extra])  # an ensuite behind the room

    walls = []
    reach = (box[0] - 70, box[1] - 70, box[2] + 70, box[3] + 70)
    for wall in component["walls"]:
        s, width, name = tuple(wall[:4]), wall[4], wall[5]
        if name.startswith(NOT_WALLS):
            continue
        if abs(width - WALL) > 1:
            # a thicker or thinner wall: move the line so that the face towards the room stays put
            direction, offset, low, high = line_of(s)
            own = 0.0  # the room point, where the sample is measured from
            offset += (own - offset) / abs(own - offset or 1) * (width - WALL) / 2
            s = segment_of(direction, offset, low, high)
        piece = clip(s, reach)
        if piece is not None and own_walls_only and not any(covered(e[:4], [piece], 250) for e in loop):
            continue  # a divider inside the room, which does not bound it
        if piece is not None and line_of(piece)[3] - line_of(piece)[2] > 150:
            walls.append(piece)
    walls.extend(tuple(s) for s in extra)

    # an edge which the sample bounds with a wall but which has none here still gets one
    middle = ((x0 + x1) / 2.0, (y0 + y1) / 2.0)
    for e in loop:
        if e[4] != "w":
            continue
        direction, offset, low, high = line_of(e[:4])
        if high - low < 150:
            continue
        have = covered(e[:4], walls, 200)
        missing = [(a, b) for a, b in subtract(low, high, have) if b - a > 300]
        if missing:
            centre = -middle[0] * direction[1] + middle[1] * direction[0]
            offset += -WALL / 2 if centre > offset else WALL / 2
            for a, b in missing:
                walls.append(segment_of(direction, offset, a - WALL / 2, b + WALL / 2))

    openings = []
    for e in loop:
        if e[4] != "sep":
            continue
        direction, offset, low, high = line_of(e[:4])
        have = covered(e[:4], walls)
        if not have and abs(e[0] - e[2]) < 5:
            # the open side of a bay: a neighbour's wall built on this line must not eat into the room
            for index, sign in ((0, -1), (2, 1)):
                if abs(e[0] - sides[index]) < 5:
                    offset = -(e[0] + sign * WALL / 2)
                    box[index] = e[0] + sign * WALL / 2
        for a, b in subtract(low, high, have):
            if b - a > 150:
                openings.append(segment_of(direction, offset, a, b))
    return walls, openings, tuple(box)


def door_side_turn(component, box):
    """The turn which brings a room's entry to the bottom. Rooms without a door stay as they are."""

    reach = 500.0
    sides = {0: 0, 270: 0, 180: 0, 90: 0}
    for door in component["doors"]:
        x, y = door["at"]
        near = [(d, angle) for d, angle in [
            (abs(y - box[1]), 0), (abs(x - box[2]), 270), (abs(y - box[3]), 180), (abs(x - box[0]), 90)
        ] if d < reach]
        if near:
            sides[min(near)[1]] += 1
    if sides[0] or not any(sides.values()):
        return 0
    return max(sides, key=sides.get)


def turned_door(door, angle, dx=0.0, dy=0.0):
    x, y = turn(angle, *door["at"])
    return {"at": (x + dx, y + dy), "symbol": door["symbol"], "width": door.get("width", 1000.0),
            "facing": turn(angle, *door["facing"]), "hand": turn(angle, *door["hand"])}


def mirrored(shape, about=0.0):
    """A module shape mirrored left to right, about the line x = about."""

    def x(value):
        return 2.0 * about - value

    def segments(found):
        return [(x(s[0]), s[1], x(s[2]), s[3]) for s in found]

    doors = [dict(d, at=(x(d["at"][0]), d["at"][1]), facing=(-d["facing"][0], d["facing"][1]),
                  hand=(-d["hand"][0], d["hand"][1])) for d in shape["doors"]]
    box = shape["box"]
    return {"walls": segments(shape["walls"]), "openings": segments(shape["openings"]), "doors": doors,
            "rooms": [(c, n, x(px), py, f) for c, n, px, py, f in shape["rooms"]],
            "box": (x(box[2]), box[1], x(box[0]), box[3])}


def joined(shapes):
    return {"walls": [s for p in shapes for s in p["walls"]],
            "openings": [s for p in shapes for s in p["openings"]],
            "doors": [d for p in shapes for d in p["doors"]],
            "rooms": [r for p in shapes for r in p["rooms"]],
            "box": bounds([p["box"] for p in shapes])}


def module_shape(name, components, stacked=False):
    """
    Walls, separation lines, doors and rooms of a module, its entry at the bottom.

    :return: dict with "walls", "openings", "doors", "rooms" [(sample code, room code, x, y)], "box"
    """

    module = MODULES.get(name, {"host": name})
    host = components[module["host"]]
    extra = module.get("extra", ())
    below = None
    if module.get("slots"):
        ys = [s[1] for s in extra] + [s[3] for s in extra]
        below = min(ys) if ys else -4505.0
    walls, openings, box = room_shape(host, extra, below, not module.get("slots"))
    doors = [turned_door(d, 0) for d in host["doors"]]
    rooms = [(module["host"], module.get("host_code", module["host"]), 0.0, 0.0, False)]
    for code, point in module.get("slots", []):
        rooms.append((code, code, point[0], point[1], True))  # fitted into the host

    boxes = [box]
    if not module.get("slots"):
        angle = module.get("turn", door_side_turn(host, box))
        if angle:
            walls = [turn_segment(angle, s) for s in walls]
            openings = [turn_segment(angle, s) for s in openings]
            doors = [turned_door(d, angle) for d in doors]
            rooms = [(c, n) + turn(angle, x, y) + (f,) for c, n, x, y, f in rooms]
            box = bounds([turn_segment(angle, box)])
            boxes = [box]
    if module.get("attach"):
        left, front, right = box[0], box[1], box[2]
        host_doors = doors
        doors = [d for d in doors if abs(d["at"][1] - front) < 300]  # the way in from the corridor
        at = {"left": front, "right": front}
        host_part = (len(walls), len(openings), len(doors), len(rooms))
        for code, angle, side in module["attach"]:
            other = components[code]
            other_walls, other_openings, other_box = room_shape(other)
            low_x, low_y, high_x, high_y = bounds([turn_segment(angle, other_box)])
            dx = left - high_x if side == "left" else right - low_x
            dy = at[side] - low_y
            if module.get("at door") and not stacked:
                edge = left if side == "left" else right
                ours = [d for d in host_doors if abs(d["at"][0] - edge) < 300]
                theirs = [turned_door(d, angle) for d in other["doors"]]
                if ours and theirs:
                    dy = ours[0]["at"][1] - theirs[0]["at"][1]
            walls += [turn_segment(angle, s, dx, dy) for s in other_walls]
            openings += [turn_segment(angle, s, dx, dy) for s in other_openings]
            doors += [turned_door(d, angle, dx, dy) for d in other["doors"]]
            rooms.append((code, code, turn(angle, 0, 0)[0] + dx, turn(angle, 0, 0)[1] + dy, False))
            boxes.append((low_x + dx, low_y + dy, high_x + dx, high_y + dy))
            at[side] = high_y + dy
    shape = {"walls": walls, "openings": openings, "doors": doors, "rooms": rooms, "box": bounds(boxes)}
    if not stacked:
        return shape
    # this room and its mirror image, either side of one column which holds both ensuites
    low_x, low_y, high_x, high_y = boxes[1]
    w, o, d, r = host_part
    depth = high_y - low_y
    rear = {"walls": [(a, b + depth, c, e + depth) for a, b, c, e in walls[w:]],
            "openings": [(a, b + depth, c, e + depth) for a, b, c, e in openings[o:]],
            "doors": [turned_door(door, 0, 0.0, depth) for door in doors[d:]],
            "rooms": [(c, n, x, y + depth, f) for c, n, x, y, f in rooms[r:]],
            "box": (low_x, low_y + depth, high_x, high_y + depth)}
    other = mirrored(shape, (low_x + high_x) / 2.0)
    host = dict(shape, walls=walls[:w], openings=openings[:o], doors=doors[:d], rooms=rooms[:r], box=boxes[0])
    return joined([other, host, rear])


class Placer(object):
    """Puts modules side by side, sharing their side walls, with their entries on one line."""

    def __init__(self, components):
        self.components = components
        self.placed = []  # module shapes where they go
        self.zone = None  # name of the zone being placed

    def _items(self, items, face):
        for item in items:
            name, quantity = item if isinstance(item, tuple) else (item, 1)
            module = MODULES.get(name, {})
            shapes = []
            if module.get("stack") and quantity > 1:
                shapes += [module_shape(name, self.components, True)] * (quantity // 2)
                quantity %= 2
            shape = module_shape(name, self.components)
            for number in range(quantity):
                # turning a row to face the other way also reverses which one comes first
                flip = module.get("mirror") and (number % 2 == 1) != (face == UP)
                shapes.append(mirrored(shape) if flip else shape)
            for shape in shapes:
                yield shape, bounds([turn_segment(face, shape["box"])])

    def size(self, items, face):
        parts = list(self._items(items, face))
        width = sum(b[2] - b[0] for _, b in parts) / 1000.0
        depth = max(b[3] - b[1] for _, b in parts) / 1000.0
        return width, depth

    def row(self, x, y, items, face):
        width, depth = self.size(items, face)
        at = x * 1000.0
        for shape, box in self._items(items, face):
            # entries in line: at the bottom of the row if they face down, else at its top
            lift = 0.0 if face == DOWN else depth * 1000.0 - (box[3] - box[1])
            dx, dy = at - box[0], y * 1000.0 + lift - box[1]
            self.placed.append({
                "zone": self.zone,
                "walls": [turn_segment(face, s, dx, dy) for s in shape["walls"]],
                "openings": [turn_segment(face, s, dx, dy) for s in shape["openings"]],
                "doors": [turned_door(d, face, dx, dy) for d in shape["doors"]],
                "rooms": [(c, n, turn(face, px, py)[0] + dx, turn(face, px, py)[1] + dy, f)
                          for c, n, px, py, f in shape["rooms"]],
            })
            at += box[2] - box[0]
        return width, depth


class Codes(object):
    """Stands in for the placer on a first pass, to learn which sample rooms a plan needs."""

    def __init__(self):
        self.codes = set()

    def size(self, items, face):
        for item in items:
            name = item[0] if isinstance(item, tuple) else item
            module = MODULES.get(name, {"host": name})
            self.codes.add(module["host"])
            self.codes.update(a[0] for a in module.get("attach", []))
            self.codes.update(s[0] for s in module.get("slots", []))
        return 1.0, 1.0

    def row(self, x, y, items, face):
        return self.size(items, face)


def merge(segments):
    """Segments on the same line, or nearly, as one set of lines which do not overlap."""

    lines = sorted((line_of(s) for s in segments), key=lambda l: l[3] - l[2], reverse=True)
    merged = {}  # direction -> [offset, intervals]
    for direction, offset, low, high in lines:
        for line in merged.setdefault(direction, []):
            if abs(line[0] - offset) < SNAP and any(a <= high + SNAP and low <= b + SNAP for a, b in line[1]):
                line[1].append((low, high))
                break
        else:
            merged[direction].append([offset, [(low, high)]])
    # two lines may only have come to touch through a third
    for direction, group in merged.items():
        group.sort()
        index = 0
        while index + 1 < len(group):
            a, b = group[index], group[index + 1]
            if b[0] - a[0] < WALL + 5 and any(c < f and e < d for c, d in a[1] for e, f in b[1]):
                a[1].extend(b[1])
                del group[index + 1]
            else:
                index += 1
    return merged


def snap_ends(lines, targets):
    """Ends which stop just short of, or just past, a crossing line are moved onto it."""

    result = {}
    for direction, group in lines.items():
        axis = 0 if direction[0] else 1
        result[direction] = []
        for offset, intervals in group:
            moved = []
            for interval in intervals:
                ends = list(interval)
                for index in (0, 1):
                    best = None
                    for other, others in targets.items():
                        if other == direction:
                            continue
                        for o, spans in others:
                            # a square line crossing: its offset is a position along this one
                            position = -o if other[1] else o
                            here = offset if axis == 0 else -offset
                            move = position - ends[index]
                            if abs(move) < SNAP and any(a - SNAP < here < b + SNAP for a, b in spans):
                                if best is None or abs(move) < abs(best):
                                    best = move
                    if best is not None:
                        ends[index] += best
                if ends[1] - ends[0] > 1:
                    moved.append((ends[0], ends[1]))
            result[direction].append([offset, union(moved)])
    return result


def together(a, b):
    """Two sets of lines as one, to snap to."""

    return dict((d, a.get(d, []) + b.get(d, [])) for d in set(a) | set(b))


def gap_to(point, s):
    """The nearest point of a segment to a point, and how far it is."""

    dx, dy = s[2] - s[0], s[3] - s[1]
    t = max(0.0, min(1.0, ((point[0] - s[0]) * dx + (point[1] - s[1]) * dy) / float(dx * dx + dy * dy)))
    x, y = s[0] + dx * t, s[1] + dy * t
    return ((point[0] - x) ** 2 + (point[1] - y) ** 2) ** 0.5, (x, y)


def closing(openings, walls):
    """Short separation lines where one stops just short of what it should meet."""

    added = []
    for index, s in enumerate(openings):
        for point in ((s[0], s[1]), (s[2], s[3])):
            others = walls + openings[:index] + openings[index + 1:] + added
            near = min([gap_to(point, o) for o in others] or [(1e9, None)])
            if near[0] <= 5:
                continue
            if near[0] < 200:
                added.append((point[0], point[1], near[1][0], near[1][1]))
    return [a for a in added if ((a[2] - a[0]) ** 2 + (a[3] - a[1]) ** 2) ** 0.5 > 5]


def clear_of_junctions(at, width, host, walls):
    """A door is moved along its wall until no other wall runs into its opening."""

    direction, offset, low, high = line_of(walls[host])
    ux, uy = direction
    along = at[0] * ux + at[1] * uy
    need = width / 2.0 + WALL / 2 + 40  # from the door's middle to the middle of the other wall
    meeting = []
    for index, s in enumerate(walls):
        other, o, a, b = line_of(s)
        if index == host or parallel(other, direction):
            continue
        for end in ((s[0], s[1]), (s[2], s[3])):
            if gap_to(end, walls[host])[0] < 5:
                meeting.append(end[0] * ux + end[1] * uy)
    if all(abs(along - m) >= need - 1 for m in meeting):
        return at
    spots = [m + side * need for m in meeting for side in (-1, 1)]
    free = [p for p in spots
            if low + width / 2.0 + 50 <= p <= high - width / 2.0 - 50
            and all(abs(p - m) >= need - 1 for m in meeting)]
    if not free:
        return at
    best = min(free, key=lambda p: abs(p - along))
    if abs(best - along) > 900:
        return at
    return (at[0] + ux * (best - along), at[1] + uy * (best - along))


def wall_plan(placed):
    """
    The walls, separation lines, doors and rooms of a whole unit. No two walls overlap, and no
    separation line runs along a wall.
    """

    every_wall = [s for m in placed for s in m["walls"]]
    every_opening = [s for m in placed for s in m["openings"]]
    walls = merge([s for s in every_wall if is_square(s)])
    openings = merge([s for s in every_opening if is_square(s)])
    walls = snap_ends(walls, walls)
    openings = snap_ends(openings, together(openings, walls))
    walls = snap_ends(walls, together(walls, openings))

    wall_segments, opening_segments = [], []
    for direction, group in walls.items():
        for offset, intervals in group:
            wall_segments += [segment_of(direction, offset, a, b) for a, b in union(intervals) if b - a > 20]
    for direction, group in openings.items():
        for offset, intervals in group:
            built = [(a, b) for o, spans in walls.get(direction, []) if abs(o - offset) < SNAP
                     for a, b in spans]
            for low, high in union(intervals):
                for a, b in subtract(low, high, built):
                    if b - a > 20:
                        opening_segments.append(segment_of(direction, offset, a, b))
    wall_segments += distinct([s for s in every_wall if not is_square(s)])
    opening_segments += distinct([s for s in every_opening if not is_square(s)])

    opening_segments += closing(opening_segments, wall_segments)

    doors, clashes = [], 0
    for door in [d for m in placed for d in m["doors"]]:
        x, y = door["at"]
        fx, fy = door["facing"]
        best = None
        for index, s in enumerate(wall_segments):
            direction, offset, low, high = line_of(s)
            ux, uy = direction
            if abs(ux * fx + uy * fy) > 0.15:
                continue
            gap = offset - (-x * uy + y * ux)
            along = x * ux + y * uy
            if abs(gap) < 250 and low - 50 < along < high + 50 and (best is None or abs(gap) < best[0]):
                best = (abs(gap), index, (x - gap * uy, y + gap * ux))
        if best is None:
            clashes += 1
            continue
        at = best[2]
        if any(((at[0] - d["at"][0]) ** 2 + (at[1] - d["at"][1]) ** 2) ** 0.5 < 900 for d in doors):
            clashes += 1
            continue
        at = clear_of_junctions(at, door.get("width", 1000.0), best[1], wall_segments)
        doors.append({"at": at, "wall": best[1], "symbol": door["symbol"], "width": door.get("width", 1000.0),
                      "facing": door["facing"], "hand": door["hand"]})
    return {"walls": wall_segments, "openings": opening_segments, "doors": doors,
            "rooms": [r for m in placed for r in m["rooms"]], "doors_left_out": clashes}
