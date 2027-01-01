# Lays out six AusHFG planning units and pushes them to a RoomMate server as the project "AusHFG Units",
# one level per unit, without Revit.
#   python push_roommate.py [server url]      (default http://127.0.0.1:5151)
# Needs Python 3 and shapely. The other files in this folder:
#   layouts.py       what goes in each unit, and where
#   geometry.py      turns the placed rooms into one wall plan, with doors
#   components.json  the sample rooms of the AusHFG standard components model (mm)
#   walls.json       the walls of those sample rooms (mm)
import io, json, os, sys, urllib.error, urllib.parse, urllib.request
from shapely.geometry import LineString, Point, Polygon, box
from shapely.ops import unary_union

SERVER = sys.argv[1] if len(sys.argv) > 1 else "http://127.0.0.1:5151"
PROJECT = {"id": "AusHFG Units", "name": "AusHFG Units"}
MODEL = {"id": "aushfg-units-design", "name": "AusHFG Units (design plan)", "source": "revit"}
PHASE = "New Construction"
HERE = os.path.dirname(os.path.abspath(__file__))
FOOT = 304.8


def read(*parts):
    with io.open(os.path.join(HERE, *parts), encoding="utf-8") as handle:
        return handle.read()


exec(read("geometry.py") + read("layouts.py"))
C = json.loads(read("components.json"))
W = json.loads(read("walls.json"))
comps = {}
for code, v in C.items():
    loop = max(v["loops"], key=len)
    ceilings = [c for c in v["ceilings"] or []]
    comps[code] = {
        "name": v["name"], "area": v["area"],
        "loop": [(s[0], s[1], s[2], s[3], {"SEP": "sep", "NoneType": "none"}.get(s[4], "w")) for s in loop],
        "walls": [tuple(w[:6]) for w in W[code] if not w[6]],
        "doors": [d for d in v["doors"] if d["bounds"]],
        "ceiling": max(ceilings, key=lambda c: ("bulkhead" not in c["type"].lower(),
                                                (c["box"][2] - c["box"][0]) * (c["box"][3] - c["box"][1])))
        if ceilings else None}


def feet(x, y):
    return {"x": round(x / FOOT, 6), "y": round(y / FOOT, 6)}


def rings(polygon):
    return [{"points": [feet(x, y) for x, y in ring.coords[:-1]]}
            for ring in [polygon.exterior] + list(polygon.interiors)]


def prop(value, storage="String"):
    return {"value": u"%s" % value, "storage_type": storage}


def post(path, body):
    request = urllib.request.Request(SERVER + path, json.dumps(body).encode("utf-8"),
                                     {"Content-Type": "application/json"})
    try:
        with urllib.request.urlopen(request, timeout=120) as answer:
            return answer.status, answer.read().decode("utf-8")
    except urllib.error.HTTPError as error:
        return error.code, error.read().decode("utf-8")


# AusHFG health planning unit numbers, and each unit's zones in the order of their zone numbers
HPU = {"inpatient": 340, "operating": 520, "emergency": 300, "intensive": 360, "neonatal": 390, "maternity": 510}
ZONES = {
    "inpatient": ["Patient bedrooms", "Clinical support", "Staff and support"],
    "operating": ["Entry and changing", "Preoperative holding", "Operating theatres", "Sterile core", "Recovery",
                  "Clinical support", "Staff"],
    "emergency": ["Entry and waiting", "Triage and registration", "Ambulance entry", "Ambulatory care",
                  "Paediatric", "Resuscitation", "Acute treatment", "Isolation and patient amenities", "Staff",
                  "Support", "Short stay"],
    "intensive": ["Family and entry", "Clinical support", "Patient pod", "Staff"],
    "neonatal": ["Entry and waiting", "Family support", "Clinical support", "Patient pod", "Staff"],
    "maternity": ["Entry and waiting", "Acute assessment", "Birth suite", "Inpatient unit", "Staff"],
}

levels, rooms, walls, doors, ceilings, problems = [], [], [], [], [], []
for number, (unit, plan_function, _) in enumerate(UNITS):
    key = unit.split()[0].lower()
    level = "L%d" % (number + 1)
    levels.append({"id": level, "name": unit, "elevation": round((100 + 10 * number) * 1000 / FOOT, 4)})
    placer = Placer(comps)
    plan_function(placer)
    plan = wall_plan(placer.placed)

    footprints = [LineString([s[:2], s[2:]]).buffer(WALL / 2, cap_style=3) for s in plan["walls"]]
    lines = [LineString([s[:2], s[2:]]).buffer(1.0, cap_style=3) for s in plan["openings"]]
    solid = unary_union(footprints + lines)
    x0, y0, x1, y1 = solid.bounds
    free = box(x0 - 1000, y0 - 1000, x1 + 1000, y1 + 1000).difference(solid)
    spaces = list(getattr(free, "geoms", [free]))

    made, taken, counted = [], set(), {}  # made: (room id, polygon)
    zones = [part["zone"] for part in placer.placed for _ in part["rooms"]]
    for (code, room_code, x, y, fitted), zone in zip(plan["rooms"], zones):
        found = [i for i, p in enumerate(spaces) if p.contains(Point(x, y))]
        if not found or found[0] in taken or spaces[found[0]].bounds[0] < x0 - 500:
            problems.append("%s: %s has no enclosed space of its own" % (key, code))
            continue
        taken.add(found[0])
        polygon = spaces[found[0]].simplify(1.0)
        room_id = "%s-%d" % (level, len(made) + 1)
        made.append((room_id, polygon))
        component = comps[code]
        name = room_code
        zone_number = ZONES[key].index(zone) + 1
        counted[zone] = counted.get(zone, 0) + 1
        number_text = "%d.%02d.%03d" % (HPU[key], zone_number, counted[zone])
        rooms.append({"id": room_id, "name": "%s %s" % (name, number_text), "level_id": level, "loops": rings(polygon),
                      "properties": {"Name": prop(name), "Number": prop(number_text),
                                     "Zone": prop(zone), "Zone Number": prop("%02d" % zone_number),
                                     "Standard Name": prop(component["name"]),
                                     "drofus_template_code": prop(room_code), "Unit": prop(unit),
                                     "Area": prop(round(polygon.area / FOOT ** 2, 4), "Double"),
                                     "Level": prop(unit)}})
        ceiling = component["ceiling"]
        if ceiling:
            ceilings.append({"id": "C" + room_id, "level_id": level, "height_offset": ceiling["offset"] / FOOT,
                             "polygons": [{"loops": rings(polygon)}], "type_name": ceiling["type"],
                             "type_id": ceiling["type"], "properties": {}})

    for index, s in enumerate(plan["walls"]):
        footprint = LineString([s[:2], s[2:]]).buffer(WALL / 2, cap_style=3)
        walls.append({"id": "W%s-%d" % (level, index), "level_id": level, "height_offset": 0.0,
                      "polygons": [{"loops": rings(footprint)}], "type_id": "wall",
                      "type_name": "Generic 90 Frame WITH LINING BOTHSIDES", "properties": {},
                      "bounds_rooms": [i for i, p in made if footprint.distance(p) < 5]})

    def room_at(x, y):
        found = [i for i, p in made if p.contains(Point(x, y))]
        return found[0] if found else None

    for index, door in enumerate(plan["doors"]):
        direction = line_of(plan["walls"][door["wall"]])[0]
        x, y = door["at"]
        fx, fy = door["facing"]
        half = door["width"] / 2.0
        ux, uy = direction
        corners = [(x + a * ux * half - b * uy * WALL / 2, y + a * uy * half + b * ux * WALL / 2)
                   for a, b in ((-1, -1), (1, -1), (1, 1), (-1, 1))]
        symbol = door["symbol"]
        doors.append({"id": "D%s-%d" % (level, index), "level_id": level,
                      "loops": rings(Polygon(corners)),
                      "to_room": room_at(x + fx * 250, y + fy * 250),
                      "from_room": room_at(x - fx * 250, y - fy * 250),
                      "insertion_point": feet(x, y), "through_wall_normal": {"x": fx, "y": fy},
                      "type_id": symbol, "type_name": symbol,
                      "properties": {"Width": prop(round(door["width"] / FOOT, 4), "Double")}})

print("%d levels, %d rooms, %d walls, %d doors, %d ceilings" % (len(levels), len(rooms), len(walls), len(doors),
                                                               len(ceilings)))
for p in problems:
    print("PROBLEM", p)

status, text = post("/api/settings/projects", {"project_id": PROJECT["id"], "name": PROJECT["name"],
                                               "is_default": False, "comparison_properties": [],
                                               "room_label": ["$name", "Area"]})
print("project:", status, "created" if status == 200 else text[:300])
for path, version, items, key in (("/rooms", 7, rooms, "rooms"), ("/doors", 2, doors, "doors"),
                                  ("/walls", 1, walls, "walls"), ("/ceilings", 1, ceilings, "ceilings")):
    model = dict(MODEL, levels=levels)
    model[key] = items
    status, text = post(path, {"schema_version": version, "project": PROJECT, "phase": PHASE, "models": [model]})
    print(path, status, text[:300])
