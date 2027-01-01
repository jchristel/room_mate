# ------------------------------------------- the layouts ----------------------------------------

ZONE_CORRIDOR = 2.4  # metres, centre line to centre line
INSIDE = 1.5  # between rows of one zone
CLEAN_CORRIDOR = 1.5
THEATRE = "ORGN (PP-STH)"


def block(put, x, y, rows):
    """
    A zone: rows of rooms stacked from (x, y) upwards.

    :param rows: list of (items, face) or (items, face, extra space below), bottom row first
    :return: the zone's (width, depth)
    """

    width, at = 0.0, y
    for row in rows:
        items, face = row[0], row[1]
        at += row[2] if len(row) > 2 else 0.0  # extra space below this row, metres
        row_width, depth = put.row(x, at, items, face)
        width = max(width, row_width)
        at += depth + INSIDE
    depth = at - INSIDE - y
    return width, depth


def widest(put, *zones):
    return max(put.size(items, face)[0] for rows in zones for items, face in [r[:2] for r in rows])


def column(put, x, zones):
    """Zones above one another. Returns the x of the next column."""

    y = 0.0
    for name, rows in zones:
        put.zone = name
        depth = block(put, x, y, rows)[1]
        y += depth + ZONE_CORRIDOR
    return x + widest(put, *[rows for _, rows in zones]) + ZONE_CORRIDOR

def plan_inpatient(put):
    """A loop: bedrooms along two outer sides, support rooms in two rows in the middle."""

    beds_top = ["isolation", ("single", 7), ("two bed", 3), "bariatric"]
    beds_bottom = ["single accessible", ("single", 6), ("two bed", 3), "four bed"]
    core_top = ["LNPF-20", "INTV", "WCPU", "BHWS-B", "BBEV-OP", "BLIN", "SSTN-14", "OFF-CLN", "STPS-8",
                "MED-14", "CLN-10", "BRES", "BMEQ", "BHWS-B", "DTUR-14", "STEQ-20"]
    core_bottom = ["MEET-L-20", "OFF-S9", "SRM-15", "BPROP", "WCAC", "BHWS-B", "BLIN", "CLRM-5", "STGN",
                   "BMEQ", "BHWS-B", "DISP-10", "DTUR-10"]
    rows = [(beds_bottom, UP), (core_bottom, DOWN), (core_top, UP), (beds_top, DOWN)]
    sizes = [put.size(items, face) for items, face in rows]
    width = max(w for w, _ in sizes)
    y = 0.0
    zones = ["Patient bedrooms", "Staff and support", "Clinical support", "Patient bedrooms"]
    for number, ((items, face), (row_width, depth)) in enumerate(zip(rows, sizes)):
        put.zone = zones[number]
        indent = 0.0 if number in (0, 3) else (width - row_width) / 2.0
        put.row(indent, y, items, face)
        y += depth
        if number in (0, 2):
            y += 2.4  # the corridor


def plan_operating(put):
    """
    Places every room. put.row(x, y, items, face) lays rooms side by side from (x, y), metres, and
    returns (width, depth). An item is a code, or (code, quantity).
    """

    # ---- theatre block: two rows of theatres, sterile core between them
    staff_depth = put.size([("SRM-35", 1), "CHST-35", "MEET-L-55"], DOWN)[1]
    support = [("STEQ-20", 4), ("STGN", 4), "CLRM-10", "DISP-10", "BPATH", "AHBBF", ("BMEQ", 2)]
    support_depth = put.size(support, DOWN)[1]

    left_width = 19.5
    x0 = left_width + ZONE_CORRIDOR  # theatre block
    y_staff = 0.0
    y_support = y_staff + staff_depth + ZONE_CORRIDOR
    y_theatres = y_support + support_depth + ZONE_CORRIDOR

    theatre_width, theatre_depth = put.size([THEATRE], DOWN)
    column = max(put.size(["CLUP-10"], DOWN)[0], put.size(["SCRB-4"], DOWN)[0])

    def theatre_row(y, face):
        x = x0
        for pair in range(2):
            x += put.row(x, y, [THEATRE], face)[0]
            # scrub bays at the entry side, clean-up room at the core side, opening to the core
            scrub_depth = put.size(["SCRB-4"], face)[1]
            clean_depth = put.size(["CLUP-10"], face)[1]
            if face == DOWN:
                put.row(x, y, ["SCRB-4"], DOWN)
                put.row(x, y + scrub_depth, ["SCRB-4"], DOWN)
                put.row(x, y + theatre_depth - clean_depth, ["CLUP-10"], UP)
            else:
                put.row(x, y, ["CLUP-10"], DOWN)
                put.row(x, y + theatre_depth - scrub_depth, ["SCRB-4"], UP)
                put.row(x, y + theatre_depth - 2 * scrub_depth, ["SCRB-4"], UP)
            x += column
            x += put.row(x, y, [THEATRE], face)[0]
            if pair == 0:
                x += ZONE_CORRIDOR
        return x - x0

    put.zone = "Operating theatres"
    block_width = theatre_row(y_theatres, DOWN)

    core = [("BMEQ", 1), ("BLIN", 2), ("BBW", 2), ("STSS-20", 8), ("BLIN", 2), ("BMEQ", 1)]
    core_width, core_depth = put.size(core, DOWN)
    y_core = y_theatres + theatre_depth + CLEAN_CORRIDOR
    put.zone = "Sterile core"
    put.row(x0 + (block_width - core_width) / 2.0, y_core, core, DOWN)
    put.zone = "Operating theatres"
    y_upper = y_core + core_depth + CLEAN_CORRIDOR
    theatre_row(y_upper, UP)
    top = y_upper + theatre_depth


    # ---- clinical support below the theatres, staff below that
    put.zone = "Clinical support"
    width = put.row(x0, y_support, support, UP)[0]
    staff = [("SRM-35", 1), "CHST-35", "MEET-L-55", "MEET-12", "OFF-S12", "OFF-S9"]
    put.zone = "Staff"
    width, depth = put.row(x0, y_staff, staff, UP)

    # ---- entry and preoperative holding, left of the theatres
    hold_depth = put.size(["PBTR-H-9"], DOWN)[1]
    y = y_theatres
    put.zone = "Preoperative holding"
    put.row(0.0, y, [("PBTR-H-9", 4)], UP)
    station = ["SSTN-10", "BHWS-B", "BHWS-B", "BLIN", "BBW"]
    station_depth = put.size(station, DOWN)[1]
    put.row(0.0, y + hold_depth + 1.2, station, DOWN)
    y_second = y + hold_depth + station_depth + 2.4
    put.row(0.0, y_second, [("PBTR-H-9", 4)], DOWN)
    holding_top = y_second + hold_depth

    y = holding_top + ZONE_CORRIDOR
    put.zone = "Entry and changing"
    changing = ["INTV", ("CHPT", 3), "WCPT", "WCAC", "SHPT"]
    width, depth = put.row(0.0, y, changing, UP)
    y_entry = y + depth + ZONE_CORRIDOR
    entry = ["WAIT-30", "RECL-15", "OFF-CLN", ("WCAC", 2), "WCPU", "WCPU"]
    width, depth = put.row(0.0, y_entry, entry, DOWN)

    # ---- recovery, right of the theatres: two rows of bays facing each other across the staff base
    # clear of both the theatre block and the support row below it
    x = x0 + max(block_width, put.size(support, UP)[0]) + ZONE_CORRIDOR
    bay_depth = put.size(["PBTR-RS1"], DOWN)[1]
    y = y_theatres
    put.zone = "Recovery"
    width = put.row(x, y, [("PBTR-RS1", 6)], UP)[0]
    base = ["SSTN-10", ("BHWS-B", 3), "BRES", "BLIN", ("BMEQ", 2), "BBW", "BBEV-OP"]
    base_depth = put.size(base, DOWN)[1]
    put.row(x, y + bay_depth + 2.0, base, DOWN)
    y_second = y + bay_depth + base_depth + 4.0
    put.row(x, y_second, [("PBTR-RS1", 5)], DOWN)
    recovery_top = y_second + bay_depth
    put.zone = "Clinical support"
    services = ["CLN-10", ("MED-14", 2), "DTUR-12", "WCAC"]
    width, depth = put.row(x, y_support, services, UP)


def plan_emergency(put):
    front = [
        ("Entry and waiting", [
            (["AIRLE-12", "WAIT-30", "PAR"], UP),
            (["BVM-3", "BWD-1", ("WCPU", 3), "WCAC"], UP),
        ]),
        ("Triage and registration", [
            (["RECL-15", ("TRIAGE-2", 3)], DOWN),
            (["BHW", "BMEQ", "BLIN"], DOWN),
        ]),
        ("Ambulance entry", [
            (["AIRLE-12", ("PBAT", 3), "BHWS-B"], DOWN),
        ]),
    ]
    treatment = [
        ("Ambulatory care", [
            ([("PBTR-FT", 9)], UP),
            (["SSTN-10", ("BHWS-B", 3), "BLIN", "BMEQ", "WCPT", "WCAC"], DOWN),
            (["WAIT-SUB", ("CONS", 3), "CONS-ENT-OP", "PLST"], UP),
        ]),
        ("Paediatric", [
            ([("PBTR-A", 4), ("isolation bay", 2)], UP),
            (["SSTN-10", "MED-14", "CLN-10", "DTUR-10", "BHWS-B", "BMEQ", "BBEV-OP"], DOWN),
            (["WAIT-SUB", "PLAP-10", "PROC", ("WCAC", 2), "SHAC"], DOWN),
        ]),
        ("Resuscitation", [
            ([("PBTR-R", 3)], DOWN),
            (["MED-14", "CLN-10", "INTV", "OFF-WI-5", ("BMEQ", 2)], DOWN),
        ]),
    ]
    acute = [
        ("Acute treatment", [
            ([("PBTR-A", 7)], UP),
            (["SSTN-20", "OFF-CLN", "MED-14", "CLN-10", ("BHWS-B", 3), "BRES", "BLIN"], DOWN),
            (["DTUR-10", "BPATH", "BPTS", "BBEV-OP", ("BMEQ", 2), "INTV"], UP),
            ([("PBTR-A", 7)], DOWN),
        ]),
        ("Isolation and patient amenities", [
            (["isolation bay with anteroom", ("isolation bay", 2), "ENS-BA"], UP),
            ([("WCPT", 2), "WCAC", "SHAC"], DOWN),
        ]),
    ]
    rear = [
        ("Staff", [
            (["SRM-15", "CHST-35", "MEET-L-30"], UP),
            (["MEET-12", "OFF-S12", "PAR", "WCAC", "BPROP", ("WCST", 2)], DOWN),
        ]),
        ("Support", [
            (["STGN", "STEQ-20", "DISP-10", "CLRM-10"], UP),
        ]),
        ("Short stay", [
            ([("PBTR-NA", 6), "isolation bay", "ENS-ST-C"], UP),
            (["SSTN-10", "MED-14", "CLN-10", "DTUR-10", ("BHWS-B", 3), "BRES"], DOWN),
            (["STEQ-14", "BMT-4", "BBEV-OP", "BLIN", "ENS-ACC"], UP),
            ([("PBTR-NA", 5)], DOWN),
        ]),
    ]

    x = 0.0
    for zones in [front, treatment, acute, rear]:
        x = column(put, x, zones)


def plan_icu(put):
    family = ("Family and entry", [
        (["RECL-10", "WAIT-30", "PAR"], UP),
        (["BVM-3", "BWD-1", "WCPU", "WCAC", "BPROP"], DOWN),
        (["INTV", "MEET-L-20", "LNPF-20", "OVES"], DOWN),
    ])
    support = ("Clinical support", [
        (["MED-14", ("CLN-10", 2), "STEQ-20", "STGN", "DTUR-12", "CLUP-7", "CLRM-5", "DISP-10",
          ("WCST", 2), "BBEV-OP", "BMT-4"], UP),
    ])
    pod = ("Patient pod", [
        ([("PBIC", 4), ("icu single", 2)], UP),
        (["SSTN-20", "OFF-CLN", ("BHWS-A", 2), "BLIN", "BRES", "BPATH", "BPTS", ("BMEQ", 3), "BBW", "BATH"], DOWN),
        ([("1BR-IC", 4), "icu single", "ANRM", "icu single after anteroom"], DOWN),
    ])
    staff = ("Staff", [
        (["SRM-15", "CHST-35"], UP),
        (["MEET-L-15"], DOWN),
    ])

    x = 0.0
    for zones in [[family], [support, pod], [staff]]:
        x = column(put, x, zones)


def plan_neonatal(put):
    entry = ("Entry and waiting", [
        (["RECL-10", "WAIT-10"], UP),
        (["BVM-3", "BWD-1", "WCPU", "WCAC", "BPROP"], UP),
    ])
    family = ("Family support", [
        (["PAR", "PAR", "LAUN-PT", "PLAP-10"], UP),
        (["INTV", ("OVES", 3), "CONS"], DOWN),
    ])
    support = ("Clinical support", [
        (["MED-14", "CLN-10", ("STEQ-20", 2), ("STEQ-14", 2), "DTUR-10", "ECL-10", "CLRM-5", "DISP-10"], UP),
    ])
    pod = ("Patient pod", [
        ([("NBIC-HD", 8)], UP),
        (["SSTN-14", "OFF-CLN", ("BHWS-A", 5), "BPATH", "BPTS", "BRES", ("BMEQ", 2), "BLIN"], DOWN),
        ([("NBIC-HD", 8), "ANRM", "PROC"], DOWN),
    ])
    staff = ("Staff", [
        (["SRM-15", "CHST-10"], UP),
        (["MEET-L-15"], DOWN),
    ])

    x = 0.0
    for zones in [[entry, family], [support, pod], [staff]]:
        x = column(put, x, zones)


def plan_maternity(put):
    entry = ("Entry and waiting", [
        (["RECL-10", "WAIT-10", "PAR"], UP),
        (["BVM-3", "BWD-1", ("WCPU", 2), "WCAC"], UP),
    ])
    assessment = ("Acute assessment", [
        ([("WAIT-10", 2), "WAIT-SUB", "INTV", ("CONS", 5)], UP),
        (["SSTN-10", "OFF-CLN", "CLN-MED-20", "CLN-10", "DTUR-10", "STGN", "CLRM-5", "DISP-8"], DOWN),
        (["BHWS-B", "BHWS-B", "BMEQ", "BLIN", "BRES", "BPTS", "BWC", "BBEV-OP", "CLUP-7", "WCPT", "ENS-ACC"], UP),
        ([("PBTR-H-9", 8)], DOWN),
        ([("assessment", 4), "PROC", "ULTR"], DOWN),
    ])
    birth = ("Birth suite", [
        ([("birth", 5)], UP),
        (["SSTN-14", "OFF-CLN", "MED-14", "CLN-MED-20", "CLN-10", "DTUR-10", "BPATH", ("BHWS-B", 4),
          ("BMEQ", 2), ("BLIN", 2), ("BBW", 2), "BRES"], DOWN),
        ([("STEQ-14", 2), "STGN", "CLRM-5", "DISP-10", ("LNPT-10", 2), "BBEV-ENC", "OFF-S9"], UP),
        ([("birth", 5)], DOWN, 3.0),
    ])
    inpatient = ("Inpatient unit", [
        ([("single", 12), "single accessible"], UP),
        (["SSTN-14", "OFF-CLN", "MED-14", "CLN-10", "DTUR-12", ("BHWS-B", 2), ("BLIN", 2), ("BMEQ", 3),
          "BRES", "BMT-4"], DOWN),
        ([("STEQ-14", 2), "STGN", "CLRM-5", "DISP-10", ("LNPT-10", 2), "BBEV-OP", "isolation"], UP),
        ([("single", 12)], DOWN),
    ])
    staff = ("Staff", [
        (["MEET-L-20", "SRM-15", "OFF-S9"], UP),
        ([("WCST", 2), "SHST", "BPROP", "STFS-10"], DOWN),
    ])

    x = 0.0
    for zones in [[entry, assessment], [birth], [inpatient], [staff]]:
        x = column(put, x, zones)


# name (also the unit's level), plan, and rooms of the schedule which the standard rooms have nothing for
UNITS = [
    ("Inpatient Unit - Adult Acute 32 Beds", plan_inpatient, []),
    ("Operating Suite - 8 Theatres", plan_operating, [
        "Patient property bay",
        "Exit bays",
        "AV server cupboards",
        "Anaesthetic and Biomedical workroom",
    ]),
    ("Emergency Unit - 36 Bays", plan_emergency, [
        "Ambulance decontamination shower",
        "Ambulance write up",
        "Bariatric acute treatment bay",
        "Safe assessment room",
        "Store - Orthotics and Mobility Aids",
        "Bay - PPE",
        "Outdoor space",
    ]),
    ("Intensive Care Unit - Adult 12 Beds", plan_icu, [
        "Activity area (shared)",
        "Decentralised staff workstations",
        "Bay - Bulk Fluids",
        "Respiratory / biomedical workroom",
        "Outdoor area and its airlock",
        "Workroom - Telehealth",
        "Bay - Multifunction Device",
    ]),
    ("Neonatal Care Unit - 16 Cots", plan_neonatal, [
        "Family bereavement room",
        "Parent / newborn rooms (2): their ensuites are placed",
        "Family lounge",
        "Parent resource area",
        "Bathing / examination area",
        "Milk preparation and clean up rooms",
        "Biomedical workroom",
        "Store - Gases",
        "Bay - Storage",
        "Bay - Multifunction Device",
    ]),
    ("Maternity Unit - 28 Beds 10 Birth Rooms", plan_maternity, [
        "Assessment rooms (3) and their ensuites",
        "Family bereavement rooms",
        "Bay - PPE",
        "Neonatal resuscitation rooms",
        "Bay - Storage",
        "Newborn bathing room",
        "Multipurpose / parent education room",
        "Milk preparation and storage",
        "Bay - Multifunction Device",
    ]),
]
